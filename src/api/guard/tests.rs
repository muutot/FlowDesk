use super::*;

use crate::api::tests::*;

use axum::body::Body;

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
