use super::*;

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

pub(super) async fn version_handler() -> Json<Value> {
    Json(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "name": env!("CARGO_PKG_NAME"),
    }))
}
