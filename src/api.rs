use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::{
        sse::{Event, Sse},
        Json,
    },
    routing::{get, post},
    Router,
};
use chrono::NaiveDate;
use futures::stream::Stream;
use parking_lot::{Mutex, RwLock};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::watch;
use tower_http::services::ServeDir;

use crate::{
    data::MonitorData,
    database::{Database, ExportProgress, ImportMode},
    runtime::Runtime,
    tdebug, tinfo,
};

/// Per-session export progress channels. Key = session id,
/// value = sender that the export handler pushes to.
type ExportSessions = Arc<RwLock<HashMap<String, watch::Sender<Option<(u64, u64, bool)>>>>>;

#[derive(Clone)]
pub struct AppState {
    pub runtime: Arc<Runtime>,
    pub data: Arc<RwLock<MonitorData>>,
    pub db: Arc<Mutex<Database>>,
    pub change_tx: watch::Sender<()>,
    pub client_count: Arc<AtomicUsize>,
    pub export_sessions: ExportSessions,
}

struct SseConnectionGuard {
    count: Arc<AtomicUsize>,
}

impl SseConnectionGuard {
    fn new(count: Arc<AtomicUsize>) -> Self {
        count.fetch_add(1, Ordering::Relaxed);
        SseConnectionGuard { count }
    }
}

impl Drop for SseConnectionGuard {
    fn drop(&mut self) {
        self.count.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Ensures the per-session entry is cleaned up when the SSE stream
/// is dropped (client disconnect) or completes normally.
struct SessionGuard {
    sessions: ExportSessions,
    sid: String,
    cleaned: bool,
}

impl SessionGuard {
    fn new(sessions: ExportSessions, sid: String) -> Self {
        Self {
            sessions,
            sid,
            cleaned: false,
        }
    }
}

impl Drop for SessionGuard {
    fn drop(&mut self) {
        if !self.cleaned {
            self.sessions.write().remove(&self.sid);
        }
    }
}

#[derive(Deserialize)]
pub struct HistoryParams {
    pub start: String,
    pub end: String,
}

pub fn create_router(state: AppState) -> Router {
    // No CORS layer: the SPA is served by this same server, so requests are
    // same-origin. A permissive CORS policy would let any website read the
    // (sensitive, unauthenticated) keystroke statistics from a visitor's
    // browser.
    Router::new()
        .route("/keycounts", get(get_keycounts))
        .route("/history", get(get_history))
        .route("/api/daily-totals", get(get_daily_totals))
        .route("/api/daily-summary", get(get_daily_summary))
        .route("/api/daily-app-stats", get(get_daily_app_stats))
        .route("/api/network", get(get_network))
        .route("/events", get(sse_handler))
        .route("/api/export", get(export_handler))
        .route("/api/export/progress", get(export_progress_handler))
        .route(
            "/api/export/progress/stream",
            get(export_progress_sse_handler),
        )
        .route("/api/import", post(import_handler))
        .route("/api/version", get(version_handler))
        .nest_service("/static", ServeDir::new("static"))
        .fallback_service(ServeDir::new("dist").append_index_html_on_directories(true))
        .with_state(state)
}

async fn get_keycounts(State(state): State<AppState>) -> Json<Value> {
    let guard = state.data.read();
    let counts = guard.get_key_counts();
    Json(json!(counts))
}

/// Daily total keystroke counts across a date range, used by the trend chart.
async fn get_daily_totals(
    State(state): State<AppState>,
    Query(params): Query<HistoryParams>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    NaiveDate::parse_from_str(&params.start, "%Y-%m-%d").map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "Invalid date format, please use YYYY-MM-DD."})),
        )
    })?;
    NaiveDate::parse_from_str(&params.end, "%Y-%m-%d").map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "Invalid date format, please use YYYY-MM-DD."})),
        )
    })?;

    let db = state.db.clone();
    let start = params.start.clone();
    let end = params.end.clone();
    let result = match tokio::task::spawn_blocking(move || {
        let db = db.lock();
        db.daily_totals_checked(&start, &end)
    })
    .await
    {
        Ok(Ok(result)) => result,
        Ok(Err(err)) => {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": err})),
            ));
        }
        Err(_) => {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "Database query failed."})),
            ));
        }
    };
    let series: Vec<Value> = result
        .into_iter()
        .map(|(date, total)| json!({ "date": date, "total": total }))
        .collect();
    Ok(Json(json!(series)))
}

/// Per-day peak KPS/CPS across a date range, used by the stats page.
async fn get_daily_summary(
    State(state): State<AppState>,
    Query(params): Query<HistoryParams>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    NaiveDate::parse_from_str(&params.start, "%Y-%m-%d").map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "Invalid date format, please use YYYY-MM-DD."})),
        )
    })?;
    NaiveDate::parse_from_str(&params.end, "%Y-%m-%d").map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "Invalid date format, please use YYYY-MM-DD."})),
        )
    })?;

    let db = state.db.clone();
    let start = params.start.clone();
    let end = params.end.clone();
    let result = match tokio::task::spawn_blocking(move || {
        let db = db.lock();
        db.peaks_checked(&start, &end)
    })
    .await
    {
        Ok(Ok(result)) => result,
        Ok(Err(err)) => {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": err})),
            ));
        }
        Err(_) => {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "Database query failed."})),
            ));
        }
    };
    let series: Vec<Value> = result
        .into_iter()
        .map(|(date, kps, cps)| json!({ "date": date, "peak_kps": kps, "peak_cps": cps }))
        .collect();
    Ok(Json(json!(series)))
}

/// Per-app (keys, clicks) aggregated across a date range, used by the
/// stats page "top apps" ranking.
async fn get_daily_app_stats(
    State(state): State<AppState>,
    Query(params): Query<HistoryParams>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    NaiveDate::parse_from_str(&params.start, "%Y-%m-%d").map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "Invalid date format, please use YYYY-MM-DD."})),
        )
    })?;
    NaiveDate::parse_from_str(&params.end, "%Y-%m-%d").map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "Invalid date format, please use YYYY-MM-DD."})),
        )
    })?;

    let db = state.db.clone();
    let start = params.start.clone();
    let end = params.end.clone();
    let result = match tokio::task::spawn_blocking(move || {
        let db = db.lock();
        db.apps_checked(&start, &end)
    })
    .await
    {
        Ok(Ok(result)) => result,
        Ok(Err(err)) => {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": err})),
            ));
        }
        Err(_) => {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "Database query failed."})),
            ));
        }
    };

    // Sort by total activity (keys + clicks) descending for a ranking view.
    let mut ranked: Vec<(String, u64, u64)> = result
        .into_iter()
        .map(|(app, (keys, clicks))| (app, keys, clicks))
        .collect();
    ranked.sort_by(|a, b| (b.1 + b.2).cmp(&(a.1 + a.2)));

    let series: Vec<Value> = ranked
        .into_iter()
        .map(|(app, keys, clicks)| {
            json!({ "app": app, "keys": keys, "clicks": clicks, "total": keys + clicks })
        })
        .collect();
    Ok(Json(json!(series)))
}

/// Daily aggregate upload/download traffic plus live speed, range and
/// all-time totals. Same report shape as the desktop `get_network_report`.
async fn get_network(
    State(state): State<AppState>,
    Query(params): Query<HistoryParams>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    NaiveDate::parse_from_str(&params.start, "%Y-%m-%d").map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "Invalid date format, please use YYYY-MM-DD."})),
        )
    })?;
    NaiveDate::parse_from_str(&params.end, "%Y-%m-%d").map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "Invalid date format, please use YYYY-MM-DD."})),
        )
    })?;
    let runtime = state.runtime.clone();
    let start = params.start.clone();
    let end = params.end.clone();
    match tokio::task::spawn_blocking(move || runtime.network_report(&start, &end)).await {
        Ok(Ok(report)) => Ok(Json(report)),
        Ok(Err(err)) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err})),
        )),
        Err(_) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "Network report failed."})),
        )),
    }
}

async fn get_history(
    State(state): State<AppState>,
    Query(params): Query<HistoryParams>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    NaiveDate::parse_from_str(&params.start, "%Y-%m-%d").map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "Invalid date format, please use YYYY-MM-DD."})),
        )
    })?;
    NaiveDate::parse_from_str(&params.end, "%Y-%m-%d").map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "Invalid date format, please use YYYY-MM-DD."})),
        )
    })?;

    let db = state.db.clone();
    let start = params.start.clone();
    let end = params.end.clone();
    let result = match tokio::task::spawn_blocking(move || {
        let db = db.lock();
        db.stats_range_checked(&start, &end)
    })
    .await
    {
        Ok(Ok(result)) => result,
        Ok(Err(err)) => {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": err})),
            ));
        }
        Err(_) => {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "Database query failed."})),
            ));
        }
    };
    Ok(Json(json!(result)))
}

#[derive(Deserialize)]
pub struct ExportParams {
    pub format: Option<String>,
    pub pretty: Option<bool>,
    pub start: Option<String>,
    pub end: Option<String>,
    pub session: Option<String>,
}

async fn export_handler(
    State(state): State<AppState>,
    Query(params): Query<ExportParams>,
) -> Result<axum::response::Response, (StatusCode, Json<Value>)> {
    let fmt = params.format.as_deref().unwrap_or("nested");
    if fmt != "nested" && fmt != "flat" {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "Invalid format, use 'nested' or 'flat'."})),
        ));
    }
    if let (Some(start), Some(end)) = (params.start.as_deref(), params.end.as_deref()) {
        if start > end {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(json!({"error": "start must not be after end"})),
            ));
        }
    }
    let pretty = params.pretty.unwrap_or(false);
    let db = state.db.clone();
    let fmt_owned = fmt.to_string();
    let start = params.start.clone();
    let end = params.end.clone();
    let session_id = params.session.clone().unwrap_or_default();

    // Create a per-session progress channel so SSE clients can subscribe
    let tx = if !session_id.is_empty() {
        Some(
            state
                .export_sessions
                .write()
                .entry(session_id.clone())
                .or_insert_with(|| watch::channel(None).0)
                .clone(),
        )
    } else {
        None
    };

    tdebug!(
        "export",
        "Starting export: format={}, start={:?}, end={:?}, pretty={}, session={}",
        fmt,
        start,
        end,
        pretty,
        session_id,
    );

    // Progress is pushed by the exporter itself through this watch channel;
    // no timer polls atomics any more.
    let progress = Arc::new(ExportProgress::with_sink(tx.clone()));

    let export_prog = progress.clone();

    // Mark export as done (pushes the completion sentinel) and clean up the
    // session map entry.
    let signal_done = |progress: &ExportProgress, sessions: &ExportSessions, sid: &str| {
        progress.finish();
        tdebug!("export", "done flag set");
        if !sid.is_empty() {
            sessions.write().remove(sid);
            tdebug!("export", "session {} cleaned up", sid);
        }
    };

    let json_result = match tokio::task::spawn_blocking(move || {
        let db = db.lock();
        db.export_range_checked(
            &fmt_owned,
            start.as_deref(),
            end.as_deref(),
            &export_prog,
        )
    })
    .await
    {
        Ok(Ok(result)) => result,
        Ok(Err(err)) => {
            signal_done(&progress, &state.export_sessions, &session_id);
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": err})),
            ));
        }
        Err(_) => {
            signal_done(&progress, &state.export_sessions, &session_id);
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "Database export task panicked."})),
            ));
        }
    };

    tdebug!(
        "export",
        "export_to_json returned {} bytes",
        json_result.len()
    );
    signal_done(&progress, &state.export_sessions, &session_id);

    if json_result.is_empty() {
        return Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "Export returned no data — check server logs for details."})),
        ));
    }

    let body = if pretty {
        // Stream a pretty representation directly from the compact JSON,
        // avoiding a second full parse into `Value` and re-serialization.
        pretty_json(&json_result)
    } else {
        json_result
    };
    Ok(axum::response::Response::builder()
        .header("content-type", "application/json")
        .header("cache-control", "no-store, no-cache, must-revalidate")
        .body(axum::body::Body::from(body))
        .expect("static response builder"))
}

async fn export_progress_handler(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Json<Value> {
    let val = (|| -> Option<(u64, u64, bool)> {
        let sid = params.get("session")?;
        let sessions = state.export_sessions.read();
        let tx = sessions.get(sid)?;
        *tx.subscribe().borrow()
    })();
    progress_json(val)
}

fn progress_json(val: Option<(u64, u64, bool)>) -> Json<Value> {
    Json(progress_value_inner(val))
}

fn progress_value_inner(val: Option<(u64, u64, bool)>) -> Value {
    match val {
        Some((_current, _total, true)) => {
            json!({ "current": 0, "total": 0, "done": true, "idle": false })
        }
        Some((current, total, false)) => {
            let done = total > 0 && current >= total;
            json!({
                "current": current.min(total),
                "total": total,
                "done": done,
            })
        }
        None => json!({ "current": 0, "total": 0, "done": false, "idle": true }),
    }
}

async fn export_progress_sse_handler(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Sse<impl futures::stream::Stream<Item = Result<Event, Infallible>>> {
    let session_id = params.get("session").cloned().unwrap_or_default();
    tdebug!("export", "SSE client connected, session={}", session_id);

    // If the export handler already created a channel (started before SSE
    // connected), reuse it; otherwise create one now.
    let rx = if !session_id.is_empty() {
        let mut map = state.export_sessions.write();
        let tx = map
            .entry(session_id.clone())
            .or_insert_with(|| watch::channel(None).0);
        tx.subscribe()
    } else {
        let (_, rx) = watch::channel(None);
        rx
    };

    let guard = SessionGuard::new(state.export_sessions.clone(), session_id.clone());

    let stream = futures::stream::unfold(
        (rx, guard, false),
        |(mut rx, mut guard, mut done)| async move {
            if done {
                guard.cleaned = true;
                let _ = guard.sessions.write().remove(&guard.sid);
                return None;
            }
            rx.changed().await.ok()?;
            let val = *rx.borrow_and_update();
            let json = progress_value(val);
            if let Some((_, _, true)) = val {
                done = true;
            }
            Some((Ok(Event::default().data(json)), (rx, guard, done)))
        },
    );

    Sse::new(stream).keep_alive(
        axum::response::sse::KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("keep-alive"),
    )
}

fn progress_value(val: Option<(u64, u64, bool)>) -> String {
    progress_value_inner(val).to_string()
}

/// Pretty-print compact JSON without parsing it into a `Value` first.
/// Walk bytes once, tracking string literals, and insert newlines/indentation
/// for object and array structure. Escapes are copied verbatim.
fn pretty_json(src: &str) -> String {
    let mut out = String::with_capacity(src.len() * 2);
    let mut indent = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for ch in src.chars() {
        if in_string {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => {
                in_string = true;
                out.push(ch);
            }
            '{' | '[' => {
                out.push(ch);
                indent += 1;
                out.push('\n');
                out.push_str(&"  ".repeat(indent));
            }
            '}' | ']' => {
                indent = indent.saturating_sub(1);
                out.push('\n');
                out.push_str(&"  ".repeat(indent));
                out.push(ch);
            }
            ',' => {
                out.push(',');
                out.push('\n');
                out.push_str(&"  ".repeat(indent));
            }
            ':' => {
                out.push(':');
                out.push(' ');
            }
            c if c.is_whitespace() => {}
            c => out.push(c),
        }
    }
    out
}

#[derive(Deserialize)]
pub struct ImportParams {
    pub mode: Option<String>,
}

async fn import_handler(
    State(state): State<AppState>,
    Query(params): Query<ImportParams>,
    Json(payload): Json<Value>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let mode = ImportMode::from_str(params.mode.as_deref().unwrap_or("overwrite"))
        .map_err(|e| (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))))?;
    let json_str = serde_json::to_string(&payload).map_err(|e| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": format!("Invalid JSON body: {}", e)})),
        )
    })?;
    let runtime = state.runtime.clone();
    let start = Instant::now();
    // Route through Runtime::import so the HTTP path obeys the same guard
    // discipline as the desktop command: pause capture, flush the pending
    // snapshot first, hold the operation lock, and reload the in-memory
    // snapshot from the database afterwards. Calling the database directly
    // here raced the save loop and dropped imported data.
    tokio::task::spawn_blocking(move || runtime.import(&json_str, mode))
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "Database import task panicked."})),
            )
        })?
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": format!("Import failed: {}", e)})),
            )
        })?;
    let duration_ms = start.elapsed().as_millis();
    tinfo!(
        "api",
        "Import successful (mode: {:?}, duration: {}ms).",
        mode,
        duration_ms
    );
    Ok(Json(
        json!({ "status": "ok", "message": "Import successful", "mode": format!("{:?}", mode), "duration_ms": duration_ms }),
    ))
}

async fn version_handler() -> Json<Value> {
    Json(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "name": env!("CARGO_PKG_NAME"),
    }))
}

fn count_delta(last: &HashMap<String, u64>, current: &HashMap<String, u64>) -> String {
    // Counts are monotonic; emit only keys whose value changed.
    let mut delta = serde_json::Map::new();
    for (key, count) in current {
        if last.get(key) != Some(count) {
            delta.insert(key.clone(), serde_json::json!(count));
        }
    }
    for key in last.keys() {
        if !current.contains_key(key) {
            delta.insert(key.clone(), serde_json::json!(0));
        }
    }
    serde_json::to_string(&delta).unwrap()
}

async fn sse_handler(
    State(state): State<AppState>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let data = state.data.clone();
    let rx = state.change_tx.subscribe();
    let guard = SseConnectionGuard::new(state.client_count.clone());

    let stream = futures::stream::unfold(
        (data, rx, true, HashMap::<String, u64>::new(), guard),
        |(data, mut rx, first, mut last, guard)| async move {
            if !first {
                // Fixed coalescing window: after the first change, wait a
                // bounded time and emit even if input keeps arriving. A quiet
                // window would starve forever during continuous typing.
                if rx.changed().await.is_err() {
                    return None;
                }
                let _ = rx.borrow_and_update();
                tokio::time::sleep(Duration::from_millis(50)).await;
                let _ = rx.borrow_and_update();
            }
            let json = {
                let current = {
                    let guard = data.read();
                    guard.get_key_counts()
                };
                if first {
                    // Initial connection: send the entire snapshot.
                    last = current.clone();
                    serde_json::to_string(&current).unwrap()
                } else {
                    let json = count_delta(&last, &current);
                    last = current;
                    json
                }
            };
            Some((
                Ok(Event::default().data(json)),
                (data, rx, false, last, guard),
            ))
        },
    );

    Sse::new(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sse_delta_reports_changed_and_removed_keys() {
        let last = HashMap::from([("a".to_string(), 1), ("b".to_string(), 2)]);
        let current = HashMap::from([("a".to_string(), 4)]);
        let delta: serde_json::Value = serde_json::from_str(&count_delta(&last, &current)).unwrap();
        assert_eq!(delta["a"], 4);
        assert_eq!(delta["b"], 0);
    }

    #[test]
    fn fixed_window_coalescing_emits_during_continuous_changes() {
        // Mirrors src-tauri/src/stats_events.rs::next_refresh. The HTTP stream
        // uses the same wait-first-change-then-fixed-sleep shape so sustained
        // input cannot postpone every event indefinitely.
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let (tx, mut rx) = watch::channel(());
                let producer = tokio::spawn(async move {
                    for _ in 0..100 {
                        tx.send_modify(|_| ());
                        tokio::time::sleep(Duration::from_millis(2)).await;
                    }
                });
                let refreshed = tokio::time::timeout(
                    Duration::from_millis(150),
                    async {
                        rx.changed().await.unwrap();
                        let _ = rx.borrow_and_update();
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    },
                )
                .await;
                assert!(refreshed.is_ok());
                assert!(!producer.is_finished());
                producer.abort();
            });
    }
}
