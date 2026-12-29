//! Offline validation tests: MongoBackend::new does not need a live server;
//! import_from_json validates JSON before touching the collection.
use super::*;
use flowdesk_common::config::MongoConfig;

fn cfg() -> MongoConfig {
    MongoConfig {
        database: "input_validation_test".into(),
        hosts: Some(vec!["127.0.0.1:1".into()]),
        server_selection_timeout_ms: 50,
        ..MongoConfig::default()
    }
}

#[test]
fn plaintext_import_rejects_invalid_nested_and_flat_counts() {
    let mut backend = MongoBackend::new(&cfg(), None);
    for json in [
        r#"{"records":{"2024-01-01":{"a":-1}}}"#,
        r#"{"records":{"2024-01-01":{"a":9223372036854775808}}}"#,
        r#"{"records":{"2024-1-1":{"a":1}}}"#,
    ] {
        assert!(backend.import_from_json(json, ImportMode::Overwrite).is_err(), "{json}");
    }
    let flat = format!(
        r#"{{"records":[{{"date":"2024-01-01","key":"a","count":{}}}]}}"#,
        i64::MAX as u64 + 1
    );
    assert!(backend.import_from_json(&flat, ImportMode::Overwrite).is_err());
}

#[test]
fn plaintext_import_plan_validates_merge_before_any_write() {
    let mut incoming = HashMap::new();
    incoming.insert(
        "2024-01-01".to_string(),
        HashMap::from([("a".to_string(), i64::MAX as u64)]),
    );
    let existing = HashMap::from([(
        "2024-01-01".to_string(),
        HashMap::from([("a".to_string(), 10u64)]),
    )]);
    assert!(
        build_plaintext_import_docs(&incoming, existing.clone(), ImportMode::Merge).is_err(),
        "overflow must fail before any document mutation"
    );

    // Overwrite replaces exactly and ignores the stored value.
    let docs =
        build_plaintext_import_docs(&incoming, existing.clone(), ImportMode::Overwrite)
            .unwrap();
    assert_eq!(docs.len(), 1);
    assert_eq!(
        wide_doc_to_map(&docs[0].1).get("a"),
        Some(&(i64::MAX as u64))
    );

    // Merge adds incoming counts to existing labels and keeps the rest.
    let mut small = HashMap::new();
    small.insert(
        "2024-01-01".to_string(),
        HashMap::from([("b".to_string(), 3u64)]),
    );
    let docs = build_plaintext_import_docs(&small, existing, ImportMode::Merge).unwrap();
    let map = wide_doc_to_map(&docs[0].1);
    assert_eq!(map.get("a"), Some(&10));
    assert_eq!(map.get("b"), Some(&3));
}

#[test]
fn import_records_parser_supports_nested_and_flat_exports() {
    let nested: serde_json::Value =
        serde_json::from_str(r#"{"records":{"2024-01-01":{"a":2,"b":3}}}"#).unwrap();
    let map = parse_import_records(&nested).unwrap();
    assert_eq!(map["2024-01-01"]["a"], 2);
    assert_eq!(map["2024-01-01"]["b"], 3);

    let flat: serde_json::Value = serde_json::from_str(
        r#"{"records":[{"date":"2024-01-02","key":"a","count":4}]}"#,
    )
    .unwrap();
    let map = parse_import_records(&flat).unwrap();
    assert_eq!(map["2024-01-02"]["a"], 4);

    let bad_date: serde_json::Value =
        serde_json::from_str(r#"{"records":{"2024-1-1":{"a":1}}}"#).unwrap();
    assert!(parse_import_records(&bad_date).is_err());
    let missing_records = serde_json::json!({});
    assert!(parse_import_records(&missing_records).is_err());
}
