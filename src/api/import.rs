use super::*;

#[cfg(test)]
mod tests;

#[derive(Deserialize)]
pub struct ImportParams {
    pub mode: Option<String>,
}

pub(super) async fn import_handler(
    State(state): State<AppState>,
    Query(params): Query<ImportParams>,
    body: String,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let mode = ImportMode::from_str(params.mode.as_deref().unwrap_or("overwrite"))
        .map_err(|e| (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))))?;
    // Parse the body exactly once here so malformed bodies keep their 400
    // response; pass the parsed value plus the raw text (still needed for the
    // journal signature) into the runtime instead of scanning the body twice.
    let value: Value = serde_json::from_str(&body).map_err(|e| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": format!("Invalid JSON body: {}", e)})),
        )
    })?;
    let runtime = state.runtime.clone();
    let start = Instant::now();
    // Route through Runtime::import_value so the HTTP path obeys the same
    // guard discipline as the desktop command: pause capture, flush the pending
    // snapshot first, hold the operation lock, and reload the in-memory
    // snapshot from the database afterwards. Calling the database directly
    // here raced the save loop and dropped imported data.
    tokio::task::spawn_blocking(move || runtime.import_value(&body, value, mode))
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
