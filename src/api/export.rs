use super::*;

#[cfg(test)]
mod tests;

/// RAII completion guard for an export handler. Every exit path — success,
/// error, or dropping the handler future on client disconnect — cancels the
/// blocking export and publishes the terminal tombstone exactly once.
struct ExportSessionGuard {
    progress: Arc<ExportProgress>,
    sessions: ExportSessions,
    session_id: String,
    token: Option<u64>,
}

impl Drop for ExportSessionGuard {
    fn drop(&mut self) {
        // cancel() atomically marks the export cancelled and publishes the
        // done sentinel; any late progress update sees the flag and is ignored.
        self.progress.cancel();
        tdebug!("export", "done flag set");
        if self.token.is_some() && !self.session_id.is_empty() {
            let now = Instant::now();
            let mut map = self.sessions.write();
            if let Some(session) = map.get_mut(&self.session_id) {
                if Some(session.token) == self.token {
                    session.done_at = Some(now);
                    let _ = session.sender.send(Some(EXPORT_DONE));
                }
            }
            prune_expired_sessions(&mut map, now);
            tdebug!("export", "session {} marked done", self.session_id);
        }
    }
}

#[derive(Deserialize)]
pub struct ExportParams {
    pub format: Option<String>,
    pub pretty: Option<bool>,
    pub start: Option<String>,
    pub end: Option<String>,
    pub session: Option<String>,
}

pub(super) async fn export_handler(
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
        validate_api_date(value)?;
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
    // observe this export's progress. A new export always starts a new channel
    // and a fresh generation token so stale completions cannot touch it.
    let (session_token, tx) = if !session_id.is_empty() {
        let token = NEXT_EXPORT_SESSION_TOKEN.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = watch::channel(None);
        let now = Instant::now();
        let mut sessions = state.export_sessions.write();
        prune_expired_sessions(&mut sessions, now);
        sessions.insert(
            session_id.clone(),
            ExportSession {
                sender: tx.clone(),
                _receiver: rx,
                done_at: None,
                token,
                created_at: now,
            },
        );
        (Some(token), Some(tx))
    } else {
        (None, None)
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
    let progress = Arc::new(ExportProgress::with_sink(tx));
    // The guard owns completion: normal return, handler error and future drop
    // (client disconnect) all cancel the blocking task and publish the done
    // tombstone instead of leaving the session (and its SSE subscribers) hung.
    let session_guard = ExportSessionGuard {
        progress: Arc::clone(&progress),
        sessions: Arc::clone(&state.export_sessions),
        session_id: session_id.clone(),
        token: session_token,
    };

    let export_prog = progress.clone();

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
            drop(session_guard);
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": err})),
            ));
        }
        Err(_) => {
            drop(session_guard);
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
    drop(session_guard);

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

pub(super) async fn export_progress_handler(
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

pub(super) fn progress_json(val: Option<(u64, u64, bool)>) -> Json<Value> {
    Json(progress_value_inner(val))
}

pub(super) fn progress_value_inner(val: Option<(u64, u64, bool)>) -> Value {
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

pub(super) enum SsePhase {
    Initial,
    Active,
    Closed,
}

pub(super) async fn export_progress_sse_handler(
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

pub(super) fn progress_value(val: Option<(u64, u64, bool)>) -> String {
    progress_value_inner(val).to_string()
}

/// Pretty-print compact JSON without parsing it into a `Value` first.
/// Walk bytes once, tracking string literals, and insert newlines/indentation
/// for object and array structure. Escapes are copied verbatim.
pub(super) fn pretty_json(src: &str) -> String {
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
