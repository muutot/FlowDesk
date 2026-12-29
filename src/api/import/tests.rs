use super::*;

use crate::api::tests::*;

use axum::body::Body;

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
