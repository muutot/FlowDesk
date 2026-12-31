//! Offline tests for MongoDB client construction failures.
use super::*;
use flowdesk_common::config::MongoConfig;

#[test]
fn malformed_uri_surfaces_parse_error_from_ensure_ready_and_ping() {
    let cfg = MongoConfig {
        protocol: "http".into(),
        database: "input_bad_uri_test".into(),
        hosts: Some(vec!["127.0.0.1:27017".into()]),
        ..MongoConfig::default()
    };
    let backend = MongoBackend::new(&cfg, None);
    for result in [backend.ensure_ready(), backend.try_ping()] {
        let err = result.expect_err("malformed URI must not initialize");
        assert!(
            err.contains("invalid MongoDB client URI"),
            "expected the URI parse error, got: {err}"
        );
        assert!(
            !err.contains("127.0.0.1:1"),
            "must not fall back to a dummy host: {err}"
        );
    }
}
