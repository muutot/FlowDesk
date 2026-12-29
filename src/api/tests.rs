use super::*;

use axum::body::{to_bytes, Body, Bytes};

use std::pin::Pin;

use tower::ServiceExt;

pub(super) const DEFAULT_HOST: &str = "127.0.0.1:5000";

pub(super) const VALID_IMPORT_JSON: &str = r#"{"schema":"flowdesk-desktop/v1","legacy":{"records":{"2000-01-10":{"a":1}}},"metadata":[],"activity":[]}"#;

pub(super) fn test_app(config: Config) -> (Arc<Runtime>, AppState, Router) {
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

pub(super) fn request(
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

pub(super) fn get_request(uri: &str) -> Request<Body> {
    request("GET", uri, DEFAULT_HOST, &[], Body::empty())
}

pub(super) fn post_json(uri: &str, body: &str) -> Request<Body> {
    request(
        "POST",
        uri,
        DEFAULT_HOST,
        &[("content-type", "application/json")],
        Body::from(body.to_string()),
    )
}

pub(super) async fn send_request(router: &Router, request: Request<Body>) -> (StatusCode, Vec<u8>) {
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, bytes.to_vec())
}

pub(super) struct SseReader {
    stream: Pin<Box<dyn Stream<Item = Result<Bytes, axum::Error>> + Send>>,
    buffer: String,
}

impl SseReader {
    pub(super) fn new(response: Response) -> Self {
        Self {
            stream: Box::pin(response.into_body().into_data_stream()),
            buffer: String::new(),
        }
    }

    pub(super) async fn next_data(&mut self) -> Option<String> {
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
