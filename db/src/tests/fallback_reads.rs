#[allow(unused_imports)]
use super::*;

#[test]
pub(super) fn empty_fallback_reads_fail_instead_of_returning_zero() {
    let primary = FakeBackend::new(BackendType::MongoDb);
    primary.seed_day(
        "2024-05-01",
        HashMap::from([("a".into(), 10)]),
        Some((2, 3)),
        HashMap::from([(
            "2024-05-01".to_string(),
            HashMap::from([("app.exe".to_string(), (5u64, 2u64))]),
        )]),
    );
    primary.set_fail_reads(true);
    let fallback = FakeBackend::new(BackendType::Sqlite);
    let db = Database {
        inner: Box::new(primary.clone()),
        fallback: Some(Box::new(fallback.clone())),
        disconnected: false,
        primary_offline: false,
        dirty_dates: HashSet::new(),
        pending_primary: Vec::new(),
        journal_path: None,
        journal_error: None,
        read_degraded: AtomicBool::new(false),
        remote_health: Mutex::new(RemoteHealth::default()),
    };
    assert!(db.load_day_base_checked("2024-05-01").is_err());
    assert!(db
        .stats_by_day_checked("2024-05-01", "2024-05-01")
        .is_err());
    assert!(db
        .apps_by_day_checked("2024-05-01", "2024-05-01")
        .is_err());
    assert!(db.peaks_checked("2024-05-01", "2024-05-01").is_err());
    assert!(db
        .stats_range_checked("2024-05-01", "2024-05-01")
        .is_err());
    assert!(db
        .daily_totals_checked("2024-05-01", "2024-05-01")
        .is_err());
    assert!(db
        .export_range_checked("nested", None, None, &ExportProgress::new())
        .is_err());
    assert!(!db.read_degraded());
}

#[test]
pub(super) fn degraded_export_refuses_partial_fallback() {
    let primary = FakeBackend::new(BackendType::MongoDb);
    primary.seed_day(
        "2024-05-01",
        HashMap::from([("a".into(), 10)]),
        Some((2, 3)),
        HashMap::new(),
    );
    primary.set_fail_reads(true);
    let fallback = FakeBackend::new(BackendType::Sqlite);
    fallback.seed_day(
        "2024-05-01",
        HashMap::from([("a".into(), 7)]),
        Some((1, 2)),
        HashMap::new(),
    );
    let db = Database::with_backends(
        Box::new(primary.clone()),
        Some(Box::new(fallback.clone())),
        None,
    );
    let err = db
        .export_checked()
        .expect_err("primary failure must not export fallback");
    assert!(err.contains("simulated read failure"), "{err}");
    assert!(db
        .export_range_checked("nested", None, None, &ExportProgress::new())
        .is_err());
    assert!(db
        .export_range_checked("flat", None, None, &ExportProgress::new())
        .is_err());
    assert!(!db.read_degraded());

    // Once the primary recovers, export returns the real wrapper envelope.
    primary.set_fail_reads(false);
    db.clear_remote_backoff_for_test();
    let exported = db.export_checked().unwrap();
    let value: serde_json::Value = serde_json::from_str(&exported).unwrap();
    assert_eq!(value["backend"], "mongodb");
    assert_eq!(value["records"]["2024-05-01"]["a"], 10);
    assert!(!db.read_degraded());
}

#[test]
pub(super) fn export_string_empty_check_uses_records_field() {
    assert!("{}".to_string().read_is_empty());
    assert!("".to_string().read_is_empty());
    assert!("not json".to_string().read_is_empty());
    assert!(r#"{"backend":"sqlite","records":{}}"#.to_string().read_is_empty());
    assert!(r#"{"backend":"sqlite","records":[]}"#.to_string().read_is_empty());
    assert!(
        !r#"{"backend":"sqlite","records":{"2024-05-01":{"a":1}}}"#
            .to_string()
            .read_is_empty()
    );
    assert!(
        !r#"{"backend":"sqlite","records":[{"date":"2024-05-01"}]}"#
            .to_string()
            .read_is_empty()
    );
}

#[test]
pub(super) fn fallback_with_data_is_read_but_marked_degraded() {
    let primary = FakeBackend::new(BackendType::MongoDb);
    primary.seed_day(
        "2024-05-01",
        HashMap::from([("a".into(), 10)]),
        Some((2, 3)),
        HashMap::from([(
            "2024-05-01".to_string(),
            HashMap::from([("app.exe".to_string(), (5u64, 2u64))]),
        )]),
    );
    primary.set_fail_reads(true);
    let fallback = FakeBackend::new(BackendType::Sqlite);
    fallback.seed_day(
        "2024-05-01",
        HashMap::from([("a".into(), 7)]),
        Some((1, 2)),
        HashMap::from([(
            "2024-05-01".to_string(),
            HashMap::from([("app.exe".to_string(), (3u64, 1u64))]),
        )]),
    );
    fallback.mark_day_mirrored("2024-05-01").unwrap();
    let db = Database {
        inner: Box::new(primary.clone()),
        fallback: Some(Box::new(fallback.clone())),
        disconnected: false,
        primary_offline: false,
        dirty_dates: HashSet::new(),
        pending_primary: Vec::new(),
        journal_path: None,
        journal_error: None,
        read_degraded: AtomicBool::new(false),
        remote_health: Mutex::new(RemoteHealth::default()),
    };
    let base = db.load_day_base_checked("2024-05-01").unwrap();
    assert_eq!(base.counts.get("a"), Some(&7));
    assert_eq!(base.peaks, Some((1, 2)));
    assert_eq!(base.apps.get("app.exe"), Some(&(3, 1)));
    assert!(db.read_degraded());
    db.reset_read_degraded();
    assert!(!db.read_degraded());
    let stats = db
        .stats_by_day_checked("2024-05-01", "2024-05-01")
        .unwrap();
    assert_eq!(stats["2024-05-01"]["a"], 7);
    assert!(db.read_degraded());
}

#[test]
pub(super) fn sqlite_primary_read_failure_does_not_use_empty_backup() {
    let primary = FakeBackend::new(BackendType::Sqlite);
    primary.seed_day(
        "2024-05-01",
        HashMap::from([("a".into(), 10)]),
        Some((2, 3)),
        HashMap::new(),
    );
    primary.set_fail_reads(true);
    let backup = FakeBackend::new(BackendType::MongoDb);
    let db = Database {
        inner: Box::new(primary.clone()),
        fallback: Some(Box::new(backup.clone())),
        disconnected: false,
        primary_offline: false,
        dirty_dates: HashSet::new(),
        pending_primary: Vec::new(),
        journal_path: None,
        journal_error: None,
        read_degraded: AtomicBool::new(false),
        remote_health: Mutex::new(RemoteHealth::default()),
    };
    assert!(db.load_day_base_checked("2024-05-01").is_err());
    assert!(db
        .stats_by_day_checked("2024-05-01", "2024-05-01")
        .is_err());
}
