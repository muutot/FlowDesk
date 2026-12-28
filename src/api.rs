use std::collections::HashMap;
use std::convert::Infallible;
use std::net::IpAddr;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

use axum::{
    extract::{DefaultBodyLimit, Query, Request, State},
    http::{HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{
        sse::{Event, Sse},
        IntoResponse, Json, Response,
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
    config::Config,
    data::MonitorData,
    database::{Database, ExportProgress, ImportMode},
    runtime::Runtime,
    tdebug, terror, tinfo,
};

/// Finished export sessions keep their channel as a short-lived tombstone so
/// polling and late SSE subscribers still observe the terminal `done` state.
const EXPORT_TOMBSTONE_TTL: Duration = Duration::from_secs(60);
const EXPORT_DONE: (u64, u64, bool) = (0, 0, true);

pub struct ExportSession {
    sender: watch::Sender<Option<(u64, u64, bool)>>,
    /// Keeping one receiver alive makes `watch::Sender::send` retain the latest
    /// progress even when no SSE client or polling request is attached yet.
    _receiver: watch::Receiver<Option<(u64, u64, bool)>>,
    done_at: Option<Instant>,
}

/// Per-session export progress channels. Key = session id,
/// value = sender plus completion tombstone timestamp.
type ExportSessions = Arc<RwLock<HashMap<String, ExportSession>>>;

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

fn prune_expired_sessions(sessions: &mut HashMap<String, ExportSession>, now: Instant) {
    sessions.retain(|_, session| {
        session
            .done_at
            .map_or(true, |done_at| now.saturating_duration_since(done_at) < EXPORT_TOMBSTONE_TTL)
    });
}

fn session_sender(
    sessions: &ExportSessions,
    sid: &str,
) -> Option<watch::Sender<Option<(u64, u64, bool)>>> {
    if sid.is_empty() {
        return None;
    }
    let mut map = sessions.write();
    prune_expired_sessions(&mut map, Instant::now());
    map.get(sid).map(|session| session.sender.clone())
}

fn normalize_host(host: &str) -> String {
    let lower = host.trim().to_ascii_lowercase();
    let unbracketed = lower
        .strip_prefix('[')
        .and_then(|inner| inner.strip_suffix(']'))
        .unwrap_or(lower.as_str());
    unbracketed.trim_end_matches('.').to_string()
}

fn is_wildcard_host(host: &str) -> bool {
    matches!(normalize_host(host).as_str(), "0.0.0.0" | "::" | "*")
}

/// Whether a configured bind host only accepts loopback connections.
pub fn is_loopback_host(host: &str) -> bool {
    let normalized = normalize_host(host);
    if normalized.is_empty() {
        return false;
    }
    if normalized == "localhost" {
        return true;
    }
    matches!(normalized.parse::<IpAddr>(), Ok(ip) if ip.is_loopback())
}

fn parse_port(port: &str) -> Option<u16> {
    if port.is_empty() || !port.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let parsed: u16 = port.parse().ok()?;
    (parsed != 0).then_some(parsed)
}

/// Parse an HTTP `Host`/authority value into a normalized hostname and an
/// optional explicit port. Rejects paths, userinfo, whitespace and unbracketed
/// IPv6 literals.
fn split_authority(authority: &str) -> Option<(String, Option<u16>)> {
    if authority.is_empty()
        || authority.len() > 255
        || authority.chars().any(|ch| {
            ch.is_control()
                || ch.is_whitespace()
                || matches!(ch, '/' | '\\' | '@' | '?' | '#' | ',' | ';')
        })
    {
        return None;
    }
    if let Some(rest) = authority.strip_prefix('[') {
        let (inside, after) = rest.split_once(']')?;
        inside.parse::<std::net::Ipv6Addr>().ok()?;
        let host = format!("[{}]", inside);
        if after.is_empty() {
            return Some((normalize_host(&host), None));
        }
        let port = parse_port(after.strip_prefix(':')?)?;
        return Some((normalize_host(&host), Some(port)));
    }
    if authority.matches(':').count() > 1 {
        return None;
    }
    let (host_part, port) = match authority.split_once(':') {
        Some((host, port)) => (host, Some(parse_port(port)?)),
        None => (authority, None),
    };
    if host_part.is_empty() {
        return None;
    }
    let normalized = normalize_host(host_part);
    if normalized.is_empty()
        || !normalized
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '.' | '_'))
    {
        return None;
    }
    Some((normalized, port))
}

fn is_allowed_hostname(config: &Config, hostname: &str) -> bool {
    let configured = normalize_host(&config.host);
    hostname == configured
        || is_loopback_host(hostname)
        || (is_wildcard_host(&configured) && hostname.parse::<IpAddr>().is_ok())
}

fn host_allowed(config: &Config, authority: &str) -> bool {
    let Some((hostname, port)) = split_authority(authority) else {
        return false;
    };
    // Plain HTTP default port is 80 when the Host header omits it.
    if port.unwrap_or(80) != config.port {
        return false;
    }
    is_allowed_hostname(config, &hostname)
}

fn origin_allowed(config: &Config, host_header: &str, origin: &str) -> bool {
    let Some((scheme, authority)) = origin.split_once("://") else {
        return false;
    };
    // This compatibility server is plain HTTP; an HTTPS page is a different
    // origin even if host and port collide.
    if !scheme.eq_ignore_ascii_case("http") {
        return false;
    }
    let Some((origin_host, origin_port)) = split_authority(authority) else {
        return false;
    };
    let origin_effective_port = origin_port.unwrap_or(80);
    if origin_effective_port != config.port || !is_allowed_hostname(config, &origin_host) {
        return false;
    }
    let Some((host_hostname, host_port)) = split_authority(host_header) else {
        return false;
    };
    host_hostname == origin_host && host_port.unwrap_or(80) == origin_effective_port
}

fn sec_fetch_site_allowed(value: &str) -> bool {
    !matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "cross-site" | "same-site"
    )
}

fn configured_api_token(config: &Config) -> Option<&str> {
    config
        .api_token
        .as_deref()
        .filter(|token| !token.trim().is_empty())
}

fn tokens_match(expected: &str, provided: &str) -> bool {
    let expected = expected.as_bytes();
    let provided = provided.as_bytes();
    if expected.len() != provided.len() {
        return false;
    }
    let mut diff = 0u8;
    for (left, right) in expected.iter().zip(provided.iter()) {
        diff |= left ^ right;
    }
    diff == 0
}

fn request_has_token(headers: &HeaderMap, expected: &str) -> bool {
    let header_token_ok = headers.get_all("x-api-token").iter().any(|value| {
        value
            .to_str()
            .ok()
            .is_some_and(|token| tokens_match(expected, token.trim()))
    });
    if header_token_ok {
        return true;
    }
    headers
        .get_all(axum::http::header::AUTHORIZATION)
        .iter()
        .any(|value| {
            value.to_str().ok().is_some_and(|raw| {
                raw.trim()
                    .split_once(' ')
                    .is_some_and(|(scheme, token)| {
                        scheme.eq_ignore_ascii_case("bearer")
                            && tokens_match(expected, token.trim())
                    })
            })
        })
}

fn is_sensitive_path(path: &str) -> bool {
    let normalized = path.trim_end_matches('/');
    matches!(
        normalized,
        "/keycounts"
            | "/history"
            | "/events"
            | "/api/daily-totals"
            | "/api/daily-summary"
            | "/api/daily-app-stats"
            | "/api/network"
            | "/api/export"
            | "/api/export/progress"
            | "/api/export/progress/stream"
            | "/api/import"
    )
}

fn request_guard_error(status: StatusCode, message: &str) -> (StatusCode, Json<Value>) {
    (status, Json(json!({ "error": message })))
}

fn validate_request_headers(
    config: &Config,
    headers: &HeaderMap,
    path: &str,
) -> Result<(), (StatusCode, Json<Value>)> {
    let normalized_path = path.trim_end_matches('/');
    if normalized_path == "/api/import" {
        if let Some(length) = headers
            .get(axum::http::header::CONTENT_LENGTH)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse::<u64>().ok())
        {
            if length > crate::runtime::MAX_IMPORT_BYTES as u64 {
                return Err(request_guard_error(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "Import body exceeds the 100MB limit.",
                ));
            }
        }
    }

    let host_values: Vec<&str> = headers
        .get_all(axum::http::header::HOST)
        .iter()
        .map(|value| value.to_str().ok().map(str::trim))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| request_guard_error(StatusCode::FORBIDDEN, "Invalid Host header."))?;
    if host_values.len() != 1 || host_values[0].is_empty() {
        return Err(request_guard_error(
            StatusCode::FORBIDDEN,
            "Missing or duplicate Host header.",
        ));
    }
    let host_header = host_values[0];
    if !host_allowed(config, host_header) {
        return Err(request_guard_error(
            StatusCode::FORBIDDEN,
            "Host header is not allowed.",
        ));
    }

    for origin in headers.get_all(axum::http::header::ORIGIN) {
        let origin = origin
            .to_str()
            .map_err(|_| request_guard_error(StatusCode::FORBIDDEN, "Invalid Origin header."))?;
        if !origin_allowed(config, host_header, origin) {
            return Err(request_guard_error(
                StatusCode::FORBIDDEN,
                "Origin is not allowed.",
            ));
        }
    }

    for site in headers.get_all("sec-fetch-site") {
        let site = site.to_str().map_err(|_| {
            request_guard_error(StatusCode::FORBIDDEN, "Invalid Sec-Fetch-Site header.")
        })?;
        if !sec_fetch_site_allowed(site) {
            return Err(request_guard_error(
                StatusCode::FORBIDDEN,
                "Cross-site requests are not allowed.",
            ));
        }
    }

    if is_sensitive_path(path) {
        if let Some(expected) = configured_api_token(config) {
            if !request_has_token(headers, expected) {
                return Err(request_guard_error(
                    StatusCode::UNAUTHORIZED,
                    "Missing or invalid API token.",
                ));
            }
        }
    }
    Ok(())
}

async fn request_guard(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let path = request.uri().path().to_string();
    if let Err((status, body)) =
        validate_request_headers(&state.runtime.config, request.headers(), &path)
    {
        return (status, body).into_response();
    }
    next.run(request).await
}

#[derive(Deserialize)]
pub struct HistoryParams {
    pub start: String,
    pub end: String,
}

pub fn create_router(state: AppState) -> Router {
    // No CORS layer: the SPA is served by this same server, so requests are
    // same-origin. Requests still pass through `request_guard`, which rejects
    // DNS-rebinding Host headers, cross-origin browser requests and (when
    // configured) missing API tokens on sensitive routes.
    let guard_state = state.clone();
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
        .route(
            "/api/import",
            post(import_handler).layer(DefaultBodyLimit::max(crate::runtime::MAX_IMPORT_BYTES)),
        )
        .route("/api/version", get(version_handler))
        .nest_service("/static", ServeDir::new("static"))
        .fallback_service(ServeDir::new("dist").append_index_html_on_directories(true))
        .layer(middleware::from_fn_with_state(guard_state, request_guard))
        .with_state(state)
}

async fn get_keycounts(
    State(state): State<AppState>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    state.runtime.ensure_day_bases().map_err(|error| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": error })),
        )
    })?;
    let guard = state.data.read();
    let counts = guard.get_key_counts();
    Ok(Json(json!(counts)))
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
    for value in [params.start.as_deref(), params.end.as_deref()]
        .into_iter()
        .flatten()
    {
        NaiveDate::parse_from_str(value, "%Y-%m-%d").map_err(|_| {
            (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": "Invalid date format, please use YYYY-MM-DD."})),
            )
        })?;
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

    // Create a fresh per-session progress channel so SSE clients and polling
    // observe this export's progress. A new export always starts a new channel.
    let tx = if !session_id.is_empty() {
        let (tx, rx) = watch::channel(None);
        let mut sessions = state.export_sessions.write();
        prune_expired_sessions(&mut sessions, Instant::now());
        sessions.insert(
            session_id.clone(),
            ExportSession {
                sender: tx.clone(),
                _receiver: rx,
                done_at: None,
            },
        );
        Some(tx)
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

    // Mark export as done (pushes the completion sentinel) and keep a
    // short-lived tombstone so late progress polls / SSE subscribers still
    // observe `done: true` instead of hanging on a producer-less channel.
    let signal_done = |progress: &ExportProgress, sessions: &ExportSessions, sid: &str| {
        progress.finish();
        tdebug!("export", "done flag set");
        if !sid.is_empty() {
            let now = Instant::now();
            let mut map = sessions.write();
            if let Some(session) = map.get_mut(sid) {
                session.done_at = Some(now);
                let _ = session.sender.send(Some(EXPORT_DONE));
            }
            prune_expired_sessions(&mut map, now);
            tdebug!("export", "session {} marked done", sid);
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
        let tx = session_sender(&state.export_sessions, sid)?;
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

enum SsePhase {
    Initial,
    Active,
    Closed,
}

async fn export_progress_sse_handler(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, (StatusCode, Json<Value>)> {
    let session_id = params.get("session").cloned().unwrap_or_default();
    let tx = session_sender(&state.export_sessions, &session_id).ok_or_else(|| {
        (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "Unknown or expired export session."})),
        )
    })?;
    tdebug!("export", "SSE client connected, session={}", session_id);

    let rx = tx.subscribe();
    let stream = futures::stream::unfold(
        (rx, SsePhase::Initial),
        |(mut rx, phase)| async move {
            match phase {
                SsePhase::Closed => return None,
                SsePhase::Initial => {
                    let current = *rx.borrow_and_update();
                    if let Some(val) = current {
                        let closed = matches!(val, (_, _, true));
                        return Some((
                            Ok(Event::default().data(progress_value(Some(val)))),
                            (rx, if closed { SsePhase::Closed } else { SsePhase::Active }),
                        ));
                    }
                }
                SsePhase::Active => {}
            }
            loop {
                if rx.changed().await.is_err() {
                    return None;
                }
                let val = *rx.borrow_and_update();
                if let Some(val) = val {
                    let closed = matches!(val, (_, _, true));
                    return Some((
                        Ok(Event::default().data(progress_value(Some(val)))),
                        (rx, if closed { SsePhase::Closed } else { SsePhase::Active }),
                    ));
                }
            }
        },
    );

    Ok(Sse::new(stream).keep_alive(
        axum::response::sse::KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("keep-alive"),
    ))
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
    body: String,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let mode = ImportMode::from_str(params.mode.as_deref().unwrap_or("overwrite"))
        .map_err(|e| (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))))?;
    // Validate JSON syntax here so malformed bodies keep their 400 response,
    // then hand the original text straight to Runtime::import without the old
    // Value -> String -> Value round trip or an extra body copy.
    serde_json::from_str::<serde::de::IgnoredAny>(&body).map_err(|e| {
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
    tokio::task::spawn_blocking(move || runtime.import(&body, mode))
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
    let runtime = state.runtime.clone();
    let rx = state.change_tx.subscribe();
    let guard = SseConnectionGuard::new(state.client_count.clone());

    let stream = futures::stream::unfold(
        (
            data,
            runtime,
            rx,
            true,
            HashMap::<String, u64>::new(),
            guard,
        ),
        |(data, runtime, mut rx, first, mut last, guard)| async move {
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
            // Load any deferred persisted base before publishing absolute
            // counts, so a day rollback never exposes delta-only totals.
            if let Err(error) = runtime.ensure_day_bases() {
                terror!("api", "实时事件基础统计加载失败: {error}");
                return None;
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
                (data, runtime, rx, false, last, guard),
            ))
        },
    );

    Sse::new(stream)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::{to_bytes, Body, Bytes};
    use std::pin::Pin;
    use tower::ServiceExt;

    const DEFAULT_HOST: &str = "127.0.0.1:5000";
    const VALID_IMPORT_JSON: &str = r#"{"schema":"flowdesk-desktop/v1","legacy":{"records":{"2000-01-10":{"a":1}}},"metadata":[],"activity":[]}"#;

    fn test_app(config: Config) -> (Arc<Runtime>, AppState, Router) {
        let runtime = Arc::new(crate::runtime::tests::runtime_with_config(
            config,
            Database::new(":memory:"),
        ));
        let state = AppState {
            runtime: runtime.clone(),
            data: runtime.data.clone(),
            db: runtime.db.clone(),
            change_tx: runtime.change_tx.clone(),
            client_count: runtime.client_count.clone(),
            export_sessions: Arc::new(RwLock::new(HashMap::new())),
        };
        let router = create_router(state.clone());
        (runtime, state, router)
    }

    fn request(
        method: &str,
        uri: &str,
        host: &str,
        headers: &[(&str, &str)],
        body: Body,
    ) -> Request<Body> {
        let mut builder = Request::builder()
            .method(method)
            .uri(uri)
            .header("host", host);
        for (name, value) in headers {
            builder = builder.header(*name, *value);
        }
        builder.body(body).unwrap()
    }

    fn get_request(uri: &str) -> Request<Body> {
        request("GET", uri, DEFAULT_HOST, &[], Body::empty())
    }

    fn post_json(uri: &str, body: &str) -> Request<Body> {
        request(
            "POST",
            uri,
            DEFAULT_HOST,
            &[("content-type", "application/json")],
            Body::from(body.to_string()),
        )
    }

    async fn send_request(router: &Router, request: Request<Body>) -> (StatusCode, Vec<u8>) {
        let response = router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, bytes.to_vec())
    }

    struct SseReader {
        stream: Pin<Box<dyn Stream<Item = Result<Bytes, axum::Error>> + Send>>,
        buffer: String,
    }

    impl SseReader {
        fn new(response: Response) -> Self {
            Self {
                stream: Box::pin(response.into_body().into_data_stream()),
                buffer: String::new(),
            }
        }

        async fn next_data(&mut self) -> Option<String> {
            loop {
                while let Some(index) = self.buffer.find("\n\n") {
                    let frame = self.buffer[..index].to_string();
                    self.buffer.drain(..index + 2);
                    for line in frame.lines() {
                        if let Some(data) = line.strip_prefix("data:") {
                            return Some(data.trim_start().to_string());
                        }
                    }
                }
                let next = tokio::time::timeout(
                    Duration::from_secs(5),
                    futures::StreamExt::next(&mut self.stream),
                )
                .await
                .expect("timed out waiting for SSE data");
                let chunk = match next {
                    Some(Ok(chunk)) => chunk,
                    Some(Err(error)) => panic!("SSE stream error: {error}"),
                    None => return None,
                };
                self.buffer.push_str(&String::from_utf8_lossy(&chunk));
            }
        }
    }

    #[test]
    fn sse_delta_reports_changed_and_removed_keys() {
        let last = HashMap::from([("a".to_string(), 1), ("b".to_string(), 2)]);
        let current = HashMap::from([("a".to_string(), 4)]);
        let delta: serde_json::Value = serde_json::from_str(&count_delta(&last, &current)).unwrap();
        assert_eq!(delta["a"], 4);
        assert_eq!(delta["b"], 0);
    }

    #[tokio::test(start_paused = true)]
    async fn fixed_window_coalescing_emits_during_continuous_changes() {
        // Mirrors src-tauri/src/stats_events.rs::next_refresh. The HTTP stream
        // uses the same wait-first-change-then-fixed-sleep shape so sustained
        // input cannot postpone every event indefinitely.
        let start = tokio::time::Instant::now();
        let (tx, mut rx) = watch::channel(());
        let (armed_tx, armed_rx) = tokio::sync::oneshot::channel();
        let refreshed = tokio::spawn(async move {
            rx.changed().await.unwrap();
            let _ = rx.borrow_and_update();
            let _ = armed_tx.send(());
            tokio::time::sleep(Duration::from_millis(50)).await;
        });

        tx.send_modify(|_| ());
        armed_rx.await.unwrap();
        // Sustained changes every 2ms must not postpone the fixed 50ms window.
        for _ in 0..20 {
            tx.send_modify(|_| ());
            tokio::time::advance(Duration::from_millis(2)).await;
            tokio::task::yield_now().await;
            assert!(
                !refreshed.is_finished(),
                "continuous changes must not postpone the coalescing window"
            );
        }
        tokio::time::advance(Duration::from_millis(10)).await;
        refreshed.await.unwrap();
        assert_eq!(start.elapsed(), Duration::from_millis(50));
    }

    #[test]
    fn loopback_host_detection_rejects_lan_and_dns_hosts() {
        assert!(is_loopback_host("127.0.0.1"));
        assert!(is_loopback_host("127.0.0.2"));
        assert!(is_loopback_host("localhost"));
        assert!(is_loopback_host("LOCALHOST"));
        assert!(is_loopback_host("::1"));
        assert!(is_loopback_host("[::1]"));
        assert!(!is_loopback_host("0.0.0.0"));
        assert!(!is_loopback_host("192.168.1.2"));
        assert!(!is_loopback_host("evil.example"));
    }

    #[test]
    fn host_and_origin_helpers_enforce_configured_port_and_host() {
        let config = Config::default();
        assert!(host_allowed(&config, "127.0.0.1:5000"));
        assert!(host_allowed(&config, "localhost:5000"));
        assert!(host_allowed(&config, "[::1]:5000"));
        assert!(!host_allowed(&config, "127.0.0.1"));
        assert!(!host_allowed(&config, "127.0.0.1:5001"));
        assert!(!host_allowed(&config, "evil.example:5000"));

        assert!(origin_allowed(
            &config,
            "127.0.0.1:5000",
            "http://127.0.0.1:5000"
        ));
        assert!(origin_allowed(
            &config,
            "localhost:5000",
            "http://localhost:5000"
        ));
        assert!(!origin_allowed(
            &config,
            "127.0.0.1:5000",
            "http://127.0.0.1"
        ));
        assert!(!origin_allowed(
            &config,
            "127.0.0.1:5000",
            "http://evil.example:5000"
        ));
        assert!(!origin_allowed(
            &config,
            "127.0.0.1:5000",
            "https://127.0.0.1:5000"
        ));
        assert!(!origin_allowed(
            &config,
            "127.0.0.1:5000",
            "http://localhost:5000"
        ));
    }

    #[test]
    fn wildcard_bind_allows_ip_literals_but_not_dns_hosts() {
        let config = Config {
            host: "0.0.0.0".to_string(),
            ..Config::default()
        };
        assert!(host_allowed(&config, "192.168.1.20:5000"));
        assert!(host_allowed(&config, "127.0.0.1:5000"));
        assert!(host_allowed(&config, "localhost:5000"));
        assert!(host_allowed(&config, "[::1]:5000"));
        assert!(host_allowed(&config, "[fe80::1]:5000"));
        assert!(!host_allowed(&config, "evil.example:5000"));
    }

    #[tokio::test]
    async fn host_origin_and_fetch_site_guards_block_cross_site_requests() {
        let (_runtime, _state, router) = test_app(Config::default());
        for (host, expected) in [
            ("evil.example:5000", StatusCode::FORBIDDEN),
            ("127.0.0.1:5001", StatusCode::FORBIDDEN),
            ("127.0.0.1:5000", StatusCode::OK),
            ("localhost:5000", StatusCode::OK),
            ("[::1]:5000", StatusCode::OK),
        ] {
            let req = request("GET", "/api/version", host, &[], Body::empty());
            let (status, _) = send_request(&router, req).await;
            assert_eq!(status, expected, "Host: {host}");
        }

        let missing_host = Request::builder()
            .method("GET")
            .uri("/api/version")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            send_request(&router, missing_host).await.0,
            StatusCode::FORBIDDEN
        );

        let cross_origin = request(
            "POST",
            "/api/import?mode=overwrite",
            DEFAULT_HOST,
            &[
                ("origin", "http://evil.example"),
                ("content-type", "application/json"),
            ],
            Body::from(VALID_IMPORT_JSON),
        );
        assert_eq!(
            send_request(&router, cross_origin).await.0,
            StatusCode::FORBIDDEN
        );

        let same_origin = request(
            "POST",
            "/api/import?mode=overwrite",
            DEFAULT_HOST,
            &[
                ("origin", "http://127.0.0.1:5000"),
                ("content-type", "application/json"),
            ],
            Body::from(VALID_IMPORT_JSON),
        );
        assert_eq!(send_request(&router, same_origin).await.0, StatusCode::OK);

        let no_origin = post_json("/api/import?mode=overwrite", VALID_IMPORT_JSON);
        assert_eq!(send_request(&router, no_origin).await.0, StatusCode::OK);

        for site in ["cross-site", "same-site"] {
            let req = request(
                "GET",
                "/api/version",
                DEFAULT_HOST,
                &[("sec-fetch-site", site)],
                Body::empty(),
            );
            assert_eq!(
                send_request(&router, req).await.0,
                StatusCode::FORBIDDEN,
                "Sec-Fetch-Site: {site}"
            );
        }
        let same_origin_fetch = request(
            "GET",
            "/api/version",
            DEFAULT_HOST,
            &[("sec-fetch-site", "same-origin")],
            Body::empty(),
        );
        assert_eq!(
            send_request(&router, same_origin_fetch).await.0,
            StatusCode::OK
        );
    }

    #[tokio::test]
    async fn api_token_guards_sensitive_routes_when_configured() {
        let config = Config {
            api_token: Some("s3cret".to_string()),
            ..Config::default()
        };
        let (_runtime, _state, router) = test_app(config);

        let (status, body) = send_request(&router, get_request("/api/export")).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert!(serde_json::from_slice::<Value>(&body).unwrap()["error"].is_string());

        let (status, _) = send_request(
            &router,
            post_json("/api/import?mode=overwrite", VALID_IMPORT_JSON),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);

        let (status, _) = send_request(
            &router,
            request(
                "GET",
                "/api/daily-totals?start=2026-01-01&end=2026-01-02",
                DEFAULT_HOST,
                &[("x-api-token", "wrong")],
                Body::empty(),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);

        let bearer = request(
            "GET",
            "/keycounts",
            DEFAULT_HOST,
            &[("authorization", "Bearer s3cret")],
            Body::empty(),
        );
        assert_eq!(send_request(&router, bearer).await.0, StatusCode::OK);

        let header_token = request(
            "POST",
            "/api/import?mode=overwrite",
            DEFAULT_HOST,
            &[
                ("x-api-token", "s3cret"),
                ("content-type", "application/json"),
            ],
            Body::from(VALID_IMPORT_JSON),
        );
        assert_eq!(
            send_request(&router, header_token).await.0,
            StatusCode::OK
        );

        let (status, _) = send_request(&router, get_request("/api/version")).await;
        assert_eq!(status, StatusCode::OK);

        let bad_host = request(
            "GET",
            "/api/export",
            "evil.example:5000",
            &[("authorization", "Bearer s3cret")],
            Body::empty(),
        );
        assert_eq!(
            send_request(&router, bad_host).await.0,
            StatusCode::FORBIDDEN
        );
    }

    #[tokio::test]
    async fn export_validates_date_and_format_parameters() {
        let (_runtime, _state, router) = test_app(Config::default());
        for uri in [
            "/api/export?format=xml",
            "/api/export?start=not-a-date&end=2026-01-01",
            "/api/export?start=2026-01-01&end=2026-13-40",
            "/api/export?start=2026-01-02&end=2026-01-01",
        ] {
            let (status, body) = send_request(&router, get_request(uri)).await;
            assert_eq!(
                status,
                StatusCode::BAD_REQUEST,
                "{uri}: {}",
                String::from_utf8_lossy(&body)
            );
            assert!(serde_json::from_slice::<Value>(&body).unwrap()["error"].is_string());
        }
    }

    #[tokio::test]
    async fn import_accepts_bodies_above_axum_default_limit() {
        let (_runtime, _state, router) = test_app(Config::default());
        let padding = "x".repeat(3 * 1024 * 1024);
        let body = format!(
            r#"{{"schema":"flowdesk-desktop/v1","legacy":{{"records":{{"2000-01-10":{{"a":1}}}}}},"metadata":[],"activity":[],"padding":"{padding}"}}"#
        );
        let content_length = body.len().to_string();
        assert!(body.len() > 2 * 1024 * 1024);
        let req = request(
            "POST",
            "/api/import?mode=overwrite",
            DEFAULT_HOST,
            &[
                ("content-type", "application/json"),
                ("content-length", content_length.as_str()),
            ],
            Body::from(body),
        );
        let (status, response) = send_request(&router, req).await;
        assert_eq!(
            status,
            StatusCode::OK,
            "{}",
            String::from_utf8_lossy(&response)
        );
    }

    #[tokio::test]
    async fn import_rejects_declared_body_over_runtime_limit() {
        let (_runtime, _state, router) = test_app(Config::default());
        let content_length = (crate::runtime::MAX_IMPORT_BYTES + 1).to_string();
        let req = request(
            "POST",
            "/api/import?mode=overwrite",
            DEFAULT_HOST,
            &[("content-length", content_length.as_str())],
            Body::empty(),
        );
        let (status, body) = send_request(&router, req).await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
        assert!(serde_json::from_slice::<Value>(&body).unwrap()["error"].is_string());
    }

    #[tokio::test]
    async fn date_range_routes_validate_parameters_and_serve_valid_requests() {
        let (_runtime, _state, router) = test_app(Config::default());
        for route in [
            "/api/daily-totals",
            "/api/daily-summary",
            "/api/daily-app-stats",
            "/api/network",
            "/history",
        ] {
            let (status, body) = send_request(
                &router,
                get_request(&format!("{route}?start=bad&end=2026-01-01")),
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{route} invalid start");
            assert!(serde_json::from_slice::<Value>(&body).unwrap()["error"].is_string());

            let (status, _) = send_request(
                &router,
                get_request(&format!("{route}?start=2026-01-01&end=2026-13-01")),
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{route} invalid end");

            let (status, body) = send_request(
                &router,
                get_request(&format!("{route}?start=2026-01-01&end=2026-01-02")),
            )
            .await;
            assert_eq!(
                status,
                StatusCode::OK,
                "{route} valid: {}",
                String::from_utf8_lossy(&body)
            );
            assert!(serde_json::from_slice::<Value>(&body).is_ok());
        }
    }

    #[tokio::test]
    async fn import_route_maps_modes_and_errors() {
        let (_runtime, _state, router) = test_app(Config::default());
        let (status, body) = send_request(
            &router,
            post_json("/api/import?mode=bad", VALID_IMPORT_JSON),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(serde_json::from_slice::<Value>(&body).unwrap()["error"].is_string());

        let (status, body) =
            send_request(&router, post_json("/api/import?mode=overwrite", "not json")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(serde_json::from_slice::<Value>(&body).unwrap()["error"]
            .as_str()
            .unwrap()
            .contains("Invalid JSON body"));

        let (status, body) = send_request(
            &router,
            post_json("/api/import?mode=overwrite", VALID_IMPORT_JSON),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::OK,
            "{}",
            String::from_utf8_lossy(&body)
        );
        let json: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["status"], "ok");
        assert_eq!(json["mode"], "Overwrite");

        let (status, _) = send_request(
            &router,
            post_json("/api/import?mode=merge", VALID_IMPORT_JSON),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let (status, body) = send_request(
            &router,
            post_json("/api/import?mode=overwrite", r#"{"schema":"unknown/v9"}"#),
        )
        .await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(serde_json::from_slice::<Value>(&body).unwrap()["error"]
            .as_str()
            .unwrap()
            .contains("Import failed"));
    }

    #[tokio::test]
    async fn export_session_progress_and_sse_survive_completion() {
        let (_runtime, state, router) = test_app(Config::default());

        let (status, body) =
            send_request(&router, get_request("/api/export?session=done-session")).await;
        assert_eq!(
            status,
            StatusCode::OK,
            "{}",
            String::from_utf8_lossy(&body)
        );
        assert!(serde_json::from_slice::<Value>(&body).is_ok());
        {
            let sessions = state.export_sessions.read();
            let session = sessions
                .get("done-session")
                .expect("completed session tombstone must remain");
            assert!(session.done_at.is_some());
            assert_eq!(*session.sender.subscribe().borrow(), Some(EXPORT_DONE));
        }

        let (status, body) = send_request(
            &router,
            get_request("/api/export/progress?session=done-session"),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let progress: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(progress["done"], true);
        assert_eq!(progress["idle"], false);

        let response = router
            .clone()
            .oneshot(get_request(
                "/api/export/progress/stream?session=done-session",
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let mut reader = SseReader::new(response);
        let done_event = reader
            .next_data()
            .await
            .expect("tombstone must emit done immediately");
        let done_json: Value = serde_json::from_str(&done_event).unwrap();
        assert_eq!(done_json["done"], true);
        assert!(
            reader.next_data().await.is_none(),
            "SSE stream must close after done"
        );
        assert!(state.export_sessions.read().contains_key("done-session"));

        let (status, body) = send_request(
            &router,
            get_request("/api/export/progress/stream?session=missing-session"),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(serde_json::from_slice::<Value>(&body).unwrap()["error"].is_string());
        assert!(!state
            .export_sessions
            .read()
            .contains_key("missing-session"));

        let (status, body) = send_request(
            &router,
            get_request("/api/export/progress?session=missing-session"),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let idle: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(idle["idle"], true);
        assert!(!state
            .export_sessions
            .read()
            .contains_key("missing-session"));
    }

    #[tokio::test]
    async fn export_sse_disconnect_keeps_session_alive_for_reconnect() {
        let (_runtime, state, router) = test_app(Config::default());
        let (tx, rx) = watch::channel(None);
        state.export_sessions.write().insert(
            "active-session".to_string(),
            ExportSession {
                sender: tx.clone(),
                _receiver: rx,
                done_at: None,
            },
        );

        let response = router
            .clone()
            .oneshot(get_request(
                "/api/export/progress/stream?session=active-session",
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let mut reader = SseReader::new(response);
        tx.send(Some((1, 10, false))).unwrap();
        let first = reader.next_data().await.expect("first progress event");
        let first_json: Value = serde_json::from_str(&first).unwrap();
        assert_eq!(first_json["current"], 1);
        assert_eq!(first_json["total"], 10);
        assert_eq!(first_json["done"], false);
        drop(reader);

        assert!(state.export_sessions.read().contains_key("active-session"));

        let response = router
            .clone()
            .oneshot(get_request(
                "/api/export/progress/stream?session=active-session",
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let mut reader = SseReader::new(response);
        let initial = reader.next_data().await.expect("immediate progress");
        let initial_json: Value = serde_json::from_str(&initial).unwrap();
        assert_eq!(initial_json["current"], 1);

        tx.send(Some((2, 10, false))).unwrap();
        let second = reader.next_data().await.expect("second progress event");
        let second_json: Value = serde_json::from_str(&second).unwrap();
        assert_eq!(second_json["current"], 2);

        tx.send(Some(EXPORT_DONE)).unwrap();
        let done = reader.next_data().await.expect("done event");
        let done_json: Value = serde_json::from_str(&done).unwrap();
        assert_eq!(done_json["done"], true);
        assert!(reader.next_data().await.is_none());
        assert!(state.export_sessions.read().contains_key("active-session"));
    }

    #[test]
    fn prune_expired_sessions_removes_only_stale_tombstones() {
        let now = Instant::now();
        let prune_at = now + EXPORT_TOMBSTONE_TTL + Duration::from_secs(1);
        let fresh_done_at = prune_at - (EXPORT_TOMBSTONE_TTL - Duration::from_secs(1));
        let stale_done_at = prune_at - EXPORT_TOMBSTONE_TTL;

        let (active_tx, active_rx) = watch::channel(None);
        let (fresh_tx, fresh_rx) = watch::channel(Some(EXPORT_DONE));
        let (stale_tx, stale_rx) = watch::channel(Some(EXPORT_DONE));
        let mut sessions = HashMap::new();
        sessions.insert(
            "active".to_string(),
            ExportSession {
                sender: active_tx,
                _receiver: active_rx,
                done_at: None,
            },
        );
        sessions.insert(
            "fresh".to_string(),
            ExportSession {
                sender: fresh_tx,
                _receiver: fresh_rx,
                done_at: Some(fresh_done_at),
            },
        );
        sessions.insert(
            "stale".to_string(),
            ExportSession {
                sender: stale_tx,
                _receiver: stale_rx,
                done_at: Some(stale_done_at),
            },
        );

        prune_expired_sessions(&mut sessions, prune_at);
        assert!(sessions.contains_key("active"));
        assert!(sessions.contains_key("fresh"));
        assert!(!sessions.contains_key("stale"));
    }

    #[tokio::test]
    async fn keycounts_and_events_load_persisted_base_after_day_rollback() {
        let (runtime, _state, router) = test_app(Config::default());
        let date = "2000-01-10";
        let mut counts = HashMap::new();
        counts.insert("a".to_string(), 100u64);
        runtime
            .db
            .lock()
            .upsert_day_snapshot(date, &counts, (0, 0), &HashMap::new())
            .unwrap();
        {
            let mut data = runtime.data.write();
            data.force_current_need_base_for_test(date);
            data.record_event_on_day_for_test(
                date,
                947_462_400,
                "a",
                crate::data::EventKind::Keyboard,
                &Arc::from("test.exe"),
            );
        }
        assert!(runtime.data.read().needs_base());

        let (status, body) = send_request(&router, get_request("/keycounts")).await;
        assert_eq!(
            status,
            StatusCode::OK,
            "{}",
            String::from_utf8_lossy(&body)
        );
        let json: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["a"], 101);
        assert!(!runtime.data.read().needs_base());

        // Simulate another rollback: the initial /events snapshot must load the
        // persisted base before publishing absolute counts.
        {
            let mut data = runtime.data.write();
            data.force_current_need_base_for_test(date);
            data.record_event_on_day_for_test(
                date,
                947_462_460,
                "a",
                crate::data::EventKind::Keyboard,
                &Arc::from("test.exe"),
            );
        }
        assert!(runtime.data.read().needs_base());
        let response = router
            .clone()
            .oneshot(get_request("/events"))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let mut reader = SseReader::new(response);
        let snapshot = reader.next_data().await.expect("initial snapshot");
        let snapshot_json: Value = serde_json::from_str(&snapshot).unwrap();
        assert_eq!(snapshot_json["a"], 101);
        assert!(!runtime.data.read().needs_base());
    }
}
