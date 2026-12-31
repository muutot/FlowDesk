use super::*;

use crate::api::tests::*;

use tower::ServiceExt;

#[tokio::test]
async fn export_validates_date_and_format_parameters() {
    let (_runtime, _state, router) = test_app(Config::default());
    for uri in [
        "/api/export?format=xml",
        "/api/export?start=not-a-date&end=2026-01-01",
        "/api/export?start=2026-01-01&end=2026-13-40",
        "/api/export?start=2026-1-5&end=2026-01-01",
        "/api/export?start=2026-01-01&end=%2B2026-01-02",
        "/api/export?start=2026-%201-05&end=2026-01-02",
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
