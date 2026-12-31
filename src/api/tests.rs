use super::*;

use axum::body::{to_bytes, Body, Bytes};

use std::pin::Pin;

use tower::ServiceExt;

pub(super) const DEFAULT_HOST: &str = "127.0.0.1:5000";

pub(super) const VALID_IMPORT_JSON: &str = r#"{"schema":"flowdesk-desktop/v1","legacy":{"records":{"2000-01-10":{"a":1}}},"metadata":[],"activity":[]}"#;

pub(super) fn test_app(config: Config) -> (Arc<Runtime>, AppState, Router) {
    test_app_with_db(config, Database::new(":memory:"))
}

pub(super) fn test_app_with_db(
    config: Config,
    db: Database,
) -> (Arc<Runtime>, AppState, Router) {
    let runtime = Arc::new(crate::runtime::tests::runtime_with_config(config, db));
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
    let (status, _, bytes) = send_request_full(router, request).await;
    (status, bytes)
}

pub(super) async fn send_request_full(
    router: &Router,
    request: Request<Body>,
) -> (StatusCode, HeaderMap, Vec<u8>) {
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, headers, bytes.to_vec())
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

    pub(super) async fn next_event(&mut self) -> Option<(Option<String>, String)> {
        loop {
            while let Some(index) = self.buffer.find("\n\n") {
                let frame = self.buffer[..index].to_string();
                self.buffer.drain(..index + 2);
                let mut event = None;
                let mut data = None;
                for line in frame.lines() {
                    if let Some(name) = line.strip_prefix("event:") {
                        event = Some(name.trim().to_string());
                    } else if let Some(value) = line.strip_prefix("data:") {
                        data = Some(value.trim_start().to_string());
                    }
                }
                if let Some(data) = data {
                    return Some((event, data));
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

    pub(super) async fn next_data(&mut self) -> Option<String> {
        self.next_event().await.map(|(_, data)| data)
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

        for (start, end) in [
            ("2026-1-5", "2026-01-02"),
            ("2026-01-01", "2026-01-2"),
            ("2026-%201-05", "2026-01-02"),
            ("2026-01-01", "%2B2026-01-02"),
            ("2023-02-29", "2026-01-02"),
        ] {
            let (status, body) = send_request(
                &router,
                get_request(&format!("{route}?start={start}&end={end}")),
            )
            .await;
            assert_eq!(
                status,
                StatusCode::BAD_REQUEST,
                "{route} non-canonical {start}..{end}: {}",
                String::from_utf8_lossy(&body)
            );
            assert!(serde_json::from_slice::<Value>(&body).unwrap()["error"].is_string());
        }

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

#[tokio::test]
async fn degraded_fallback_reads_are_flagged_on_http_responses() {
    use crate::database::tests::{database_with_fake_backends, FakeBackend};
    use crate::database::BackendType;
    let date = "2024-01-02";
    let primary = FakeBackend::new(BackendType::MongoDb);
    let fallback = FakeBackend::new(BackendType::Sqlite);
    fallback.seed_day(
        date,
        HashMap::from([("a".into(), 5)]),
        Some((10, 20)),
        HashMap::from([(
            date.to_string(),
            HashMap::from([("code.exe".to_string(), (3u64, 2u64))]),
        )]),
    );
    let db = database_with_fake_backends(primary.clone(), fallback);
    let (_runtime, _state, router) = test_app_with_db(Config::default(), db);
    // Start the runtime while the primary is still healthy, then take it down.
    primary.set_fail_reads(true);
    let routes = [
        format!("/api/daily-totals?start={date}&end={date}"),
        format!("/api/daily-summary?start={date}&end={date}"),
        format!("/api/daily-app-stats?start={date}&end={date}"),
        format!("/history?start={date}&end={date}"),
    ];
    for route in &routes {
        let (status, headers, body) = send_request_full(&router, get_request(route)).await;
        assert_eq!(
            status,
            StatusCode::OK,
            "{route}: {}",
            String::from_utf8_lossy(&body)
        );
        assert_eq!(
            headers
                .get("x-flowdesk-degraded")
                .and_then(|value| value.to_str().ok()),
            Some("true"),
            "{route} must flag fallback data as degraded"
        );
        let json: Value = serde_json::from_slice(&body).unwrap();
        let non_empty = if route.starts_with("/history") {
            json.as_object().is_some_and(|rows| !rows.is_empty())
        } else {
            json.as_array().is_some_and(|rows| !rows.is_empty())
        };
        assert!(non_empty, "{route} must still return the fallback data");
    }

    // A healthy primary keeps the same response shape without the flag.
    let (_runtime, _state, healthy) = test_app(Config::default());
    for route in &routes {
        let (status, headers, body) = send_request_full(&healthy, get_request(route)).await;
        assert_eq!(
            status,
            StatusCode::OK,
            "{route}: {}",
            String::from_utf8_lossy(&body)
        );
        assert!(headers.get("x-flowdesk-degraded").is_none());
        let json: Value = serde_json::from_slice(&body).unwrap();
        if route.starts_with("/history") {
            assert!(json.is_object());
        } else {
            assert!(json.is_array());
        }
    }
}

#[tokio::test]
async fn keycounts_and_events_flag_fallback_base_as_degraded() {
    use crate::database::tests::{database_with_fake_backends, FakeBackend};
    use crate::database::BackendType;
    let date = "2000-01-10";
    let primary = FakeBackend::new(BackendType::MongoDb);
    let fallback = FakeBackend::new(BackendType::Sqlite);
    fallback.seed_day(
        date,
        HashMap::from([("a".into(), 100)]),
        Some((0, 0)),
        HashMap::new(),
    );
    let db = database_with_fake_backends(primary.clone(), fallback);
    let (runtime, _state, router) = test_app_with_db(Config::default(), db);
    primary.set_fail_reads(true);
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
    let (status, headers, body) = send_request_full(&router, get_request("/keycounts")).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&body)
    );
    assert_eq!(
        headers
            .get("x-flowdesk-degraded")
            .and_then(|value| value.to_str().ok()),
        Some("true"),
        "fallback base load must flag /keycounts as degraded"
    );
    let json: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["a"], 101);
    assert!(!runtime.data.read().needs_base());

    // Another rollback: the SSE stream announces the degraded base before
    // publishing the absolute snapshot.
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
    let response = router
        .clone()
        .oneshot(get_request("/events"))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let mut reader = SseReader::new(response);
    let (event, notice) = reader.next_event().await.expect("degraded event");
    assert_eq!(event.as_deref(), Some("degraded"));
    assert_eq!(notice, r#"{"degraded":true}"#);
    let (event, snapshot) = reader.next_event().await.expect("snapshot");
    assert!(event.is_none());
    let snapshot_json: Value = serde_json::from_str(&snapshot).unwrap();
    assert_eq!(snapshot_json["a"], 101);
    assert!(!runtime.data.read().needs_base());
}
