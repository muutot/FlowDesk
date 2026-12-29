#[allow(unused_imports)]
use super::*;

#[test]
pub(super) fn backup_circuit_breaker_skips_remote_during_cooldown_and_batches_recovery() {
    let primary = FakeBackend::new(BackendType::Sqlite);
    let backup = FakeBackend::new(BackendType::MongoDb);
    backup.set_fail_all_writes(true);
    let mut db = Database::with_backends(
        Box::new(primary.clone()),
        Some(Box::new(backup.clone())),
        None,
    );

    db.upsert_day_stats("2024-06-01", &HashMap::from([("a".into(), 1)]))
        .unwrap();
    assert!(db.disconnected);
    assert_eq!(db.dirty_dates, HashSet::from(["2024-06-01".into()]));
    let writes_after_first = backup.write_calls();
    assert!(writes_after_first >= 1);

    // Circuit open: the next primary write must not touch the remote at all.
    db.upsert_day_snapshot(
        "2024-06-02",
        &HashMap::from([("a".into(), 2)]),
        (1, 1),
        &HashMap::new(),
    )
    .unwrap();
    assert_eq!(
        backup.write_calls(),
        writes_after_first,
        "remote write must be skipped during backoff cooldown"
    );
    assert_eq!(primary.day("2024-06-02").get("a"), Some(&2));
    assert_eq!(
        db.dirty_dates,
        HashSet::from(["2024-06-01".into(), "2024-06-02".into()])
    );

    let pings_before = backup.ping_calls();
    assert!(!db.try_reconnect());
    assert_eq!(
        backup.ping_calls(),
        pings_before,
        "cooldown must also suppress reconnect pings"
    );

    // Cooldown expires and remote recovers: every dirty day is replayed in
    // one batch call, not three round trips per date.
    backup.set_fail_all_writes(false);
    db.clear_remote_backoff_for_test();
    assert!(db.try_reconnect());
    assert!(!db.disconnected);
    assert!(db.dirty_dates.is_empty());
    assert_eq!(backup.batch_write_calls(), 1);
    assert_eq!(backup.day("2024-06-01").get("a"), Some(&1));
    assert_eq!(backup.day("2024-06-02").get("a"), Some(&2));
}

#[test]
pub(super) fn mongo_primary_circuit_breaker_routes_reads_and_writes_to_fallback() {
    let primary = FakeBackend::new(BackendType::MongoDb);
    primary.seed_day(
        "2024-06-01",
        HashMap::from([("a".into(), 10)]),
        Some((2, 3)),
        HashMap::new(),
    );
    primary.set_fail_reads(true);
    primary.set_fail_all_writes(true);
    primary.set_ping_ok(false);
    let fallback = FakeBackend::new(BackendType::Sqlite);
    fallback.seed_day(
        "2024-06-01",
        HashMap::from([("a".into(), 7)]),
        Some((1, 2)),
        HashMap::new(),
    );
    let mut db = Database::with_backends(
        Box::new(primary.clone()),
        Some(Box::new(fallback.clone())),
        None,
    );

    let base = db.load_day_base_checked("2024-06-01").unwrap();
    assert_eq!(base.counts.get("a"), Some(&7));
    assert!(db.read_degraded());
    let reads_after_failure = primary.read_calls();
    assert!(reads_after_failure >= 1);

    // Subsequent reads while the circuit is open skip the primary and use
    // the fallback immediately.
    let stats = db
        .stats_by_day_checked("2024-06-01", "2024-06-01")
        .unwrap();
    assert_eq!(stats["2024-06-01"]["a"], 7);
    assert_eq!(
        primary.read_calls(),
        reads_after_failure,
        "circuit-open read must not touch the primary"
    );

    // Writes go straight to the local fallback and buffer for replay.
    let writes_before = primary.write_calls();
    db.upsert_day_snapshot(
        "2024-06-02",
        &HashMap::from([("a".into(), 3)]),
        (1, 1),
        &HashMap::new(),
    )
    .unwrap();
    assert_eq!(
        primary.write_calls(),
        writes_before,
        "circuit-open write must not touch the primary"
    );
    assert!(db.pending_primary.iter().any(|p| p.date() == "2024-06-02"));
    assert_eq!(fallback.day("2024-06-02").get("a"), Some(&3));

    let pings_before = primary.ping_calls();
    assert!(!db.try_reconnect());
    assert_eq!(
        primary.ping_calls(),
        pings_before,
        "ping probe must respect backoff cooldown"
    );

    // Recovery replays buffered writes and clears the fallback day.
    primary.set_fail_reads(false);
    primary.set_fail_all_writes(false);
    primary.set_ping_ok(true);
    db.clear_remote_backoff_for_test();
    assert!(db.try_reconnect());
    assert!(!db.primary_offline);
    assert!(!db.disconnected);
    assert!(db.pending_primary.is_empty());
    assert_eq!(primary.day("2024-06-02").get("a"), Some(&3));
    assert!(!fallback.has_day("2024-06-02"));
}

#[test]
pub(super) fn mongo_primary_fallback_mirror_reads_dirty_dates_in_one_batch() {
    let primary = FakeBackend::new(BackendType::MongoDb);
    let fallback = FakeBackend::new(BackendType::Sqlite);
    let dates = [
        "2024-07-01",
        "2024-07-02",
        "2024-07-03",
        "2024-07-04",
        "2024-07-05",
    ];
    for (i, date) in dates.iter().enumerate() {
        primary.seed_day(
            date,
            HashMap::from([("a".into(), (i + 1) as u64)]),
            Some((1, 1)),
            HashMap::new(),
        );
    }
    let mut db = Database::with_backends(
        Box::new(primary.clone()),
        Some(Box::new(fallback.clone())),
        None,
    );
    db.dirty_dates = dates.iter().map(|d| (*d).to_string()).collect();
    db.disconnected = true;

    db.on_reconnect();
    assert_eq!(
        primary.batch_read_calls(),
        1,
        "dirty mirror must read all remote dates in one batch"
    );
    assert!(db.dirty_dates.is_empty());
    assert!(!db.disconnected);
    for (i, date) in dates.iter().enumerate() {
        assert_eq!(
            fallback.day(date).get("a"),
            Some(&((i + 1) as u64)),
            "fallback mirror missing {date}"
        );
    }
}

#[test]
pub(super) fn lazy_mongo_backup_startup_and_first_remote_write_are_bounded() {
    use flowdesk_common::config::BackupConfig;
    let mongo = MongoConfig {
        database: "input_circuit_test".into(),
        hosts: Some(vec!["192.0.2.1:27017".into()]),
        ssl: false,
        connect_timeout_ms: 30_000,
        server_selection_timeout_ms: 30_000,
        ..MongoConfig::default()
    };
    let sqlite = SqliteConfig {
        path: ":memory:".into(),
        table: "daily_stats".into(),
        backup: Some(BackupConfig {
            enable: true,
            target: "mongodb".into(),
            sync_on_start: false,
            sync_mode: Default::default(),
        }),
    };
    let start = Instant::now();
    let mut db = Database::new_sqlite(&sqlite, Some(&mongo), None);
    assert!(
        start.elapsed() < Duration::from_secs(1),
        "constructing the runtime must not wait on remote MongoDB"
    );

    let start = Instant::now();
    db.upsert_day_stats("2024-08-01", &HashMap::from([("a".to_string(), 1)]))
        .unwrap();
    let first = start.elapsed();
    assert!(
        first < Duration::from_secs(3),
        "first remote attempt should be bounded by the short probe timeout, took {first:?}"
    );
    assert!(db.disconnected);
    assert!(db.dirty_dates.contains("2024-08-01"));

    let start = Instant::now();
    db.upsert_day_stats("2024-08-02", &HashMap::from([("a".to_string(), 2)]))
        .unwrap();
    let second = start.elapsed();
    assert!(
        second < Duration::from_millis(250),
        "cooldown write should skip remote immediately, took {second:?}"
    );
    assert_eq!(db.dirty_dates.len(), 2);
}

#[test]
pub(super) fn circuit_open_base_read_does_not_extend_backoff() {
    let primary = FakeBackend::new(BackendType::MongoDb);
    primary.seed_day(
        "2024-06-01",
        HashMap::from([("a".into(), 10)]),
        Some((2, 3)),
        HashMap::new(),
    );
    primary.set_fail_reads(true);
    let fallback = FakeBackend::new(BackendType::Sqlite);
    fallback.seed_day(
        "2024-06-01",
        HashMap::from([("a".into(), 7)]),
        Some((1, 2)),
        HashMap::new(),
    );
    fallback.mark_day_mirrored("2024-06-01").unwrap();
    let db = Database::with_backends(
        Box::new(primary.clone()),
        Some(Box::new(fallback.clone())),
        None,
    );
    assert!(db.load_day_base_checked("2024-06-01").is_ok());
    let failures = db.health_guard().failures;
    let retry_at = db.health_guard().retry_at;
    assert_eq!(failures, 1);
    assert!(retry_at.is_some());
    let reads_after_first = primary.read_calls();

    // Circuit is open: the synthetic error must not count as another
    // remote failure or push the retry deadline out.
    assert!(db.load_day_base_checked("2024-06-01").is_ok());
    assert_eq!(primary.read_calls(), reads_after_first);
    assert_eq!(db.health_guard().failures, failures);
    assert_eq!(db.health_guard().retry_at, retry_at);
}

#[test]
pub(super) fn local_import_failure_does_not_open_remote_circuit() {
    let primary = FakeBackend::new(BackendType::MongoDb);
    let mut db = Database::with_backends(Box::new(primary.clone()), None, None);
    primary.set_fail_import(true);
    let err = db
        .import_from_json(
            r#"{"records":{"2024-01-01":{"a":1}}}"#,
            ImportMode::Overwrite,
        )
        .expect_err("local failure must surface");
    assert_eq!(err, "simulated import failure");
    assert!(db.remote_can_attempt());
    assert_eq!(db.health_guard().failures, 0);
    assert!(db.health_guard().retry_at.is_none());

    primary.set_fail_import(false);
    primary.set_fail_import_remote(true);
    let err = db
        .import_from_json(
            r#"{"records":{"2024-01-01":{"a":1}}}"#,
            ImportMode::Overwrite,
        )
        .expect_err("remote failure must surface");
    assert_eq!(err, "simulated remote import failure");
    assert!(!db.remote_can_attempt());
    assert_eq!(db.health_guard().failures, 1);
    assert!(db.health_guard().retry_at.is_some());
}
