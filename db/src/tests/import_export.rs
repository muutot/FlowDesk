#[allow(unused_imports)]
use super::*;

#[test]
pub(super) fn import_daily_summary_overwrite_lowers_peaks_and_merge_keeps_max() {
    let mut db = Database::new(":memory:");
    let date = "2026-01-03";
    db.upsert_daily_summary(date, 100, 80).unwrap();
    // Live upsert remains monotonic.
    db.upsert_daily_summary(date, 10, 20).unwrap();
    assert_eq!(db.get_daily_summary(date), Some((100, 80)));
    // Overwrite import replaces exactly, allowing a lower peak backup.
    db.import_daily_summary(date, 20, 10, ImportMode::Overwrite)
        .unwrap();
    assert_eq!(db.get_daily_summary(date), Some((20, 10)));
    // Merge keeps the per-component maximum.
    db.import_daily_summary(date, 30, 5, ImportMode::Merge)
        .unwrap();
    assert_eq!(db.get_daily_summary(date), Some((30, 10)));
}

#[test]
pub(super) fn import_without_fallback_still_succeeds() {
    let mut db = Database::new(":memory:");
    let json = r#"{"records":{"2024-01-01":{"a":5}}}"#;
    db.import_from_json(json, ImportMode::Overwrite).unwrap();
    assert_eq!(db.get_stats_for_day("2024-01-01").get("a"), Some(&5));
}

#[test]
pub(super) fn import_daily_app_stats_merge_adds_and_overwrite_replaces() {
    let mut db = Database::new(":memory:");
    let date = "2026-01-02";
    let base = HashMap::from([("code.exe".to_string(), (3u64, 1u64))]);
    db.upsert_daily_app_stats(date, &base).unwrap();
    db.import_daily_app_stats(
        date,
        &HashMap::from([
            ("code.exe".to_string(), (2u64, 4u64)),
            ("browser.exe".to_string(), (1u64, 0u64)),
        ]),
        ImportMode::Merge,
    )
    .unwrap();
    let merged = db.get_daily_app_stats_range(date, date);
    assert_eq!(merged.get("code.exe"), Some(&(5, 5)));
    assert_eq!(merged.get("browser.exe"), Some(&(1, 0)));

    // Overflow is rejected before the stored totals change.
    assert!(db
        .import_daily_app_stats(
            date,
            &HashMap::from([("code.exe".to_string(), (i64::MAX as u64, 0u64))]),
            ImportMode::Merge,
        )
        .is_err());
    assert_eq!(db.get_daily_app_stats_range(date, date), merged);

    db.import_daily_app_stats(
        date,
        &HashMap::from([("code.exe".to_string(), (7u64, 0u64))]),
        ImportMode::Overwrite,
    )
    .unwrap();
    let replaced = db.get_daily_app_stats_range(date, date);
    assert_eq!(replaced.len(), 1);
    assert_eq!(replaced.get("code.exe"), Some(&(7, 0)));
}

#[test]
pub(super) fn import_with_failing_fallback_does_not_let_stale_fallback_overwrite_primary() {
    let primary = FakeBackend::new(BackendType::MongoDb);
    let fallback = FakeBackend::new(BackendType::Sqlite);
    fallback.seed_day(
        "2024-01-02",
        HashMap::from([("a".into(), 50)]),
        Some((1, 1)),
        HashMap::new(),
    );
    fallback.set_fail_import(true);
    fallback.set_fail_write("2024-01-02", true);
    let mut db = Database {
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
    db.import_from_json_with_dates(
        r#"{"records":{"2024-01-02":{"a":200}}}"#,
        ImportMode::Overwrite,
        vec!["2024-01-02".into()],
    )
    .unwrap();
    assert_eq!(primary.day("2024-01-02").get("a"), Some(&200));
    // A later successful primary write used to trigger a reconnect that
    // replayed every stale fallback date over the freshly imported data.
    db.upsert_day_snapshot(
        "2024-01-03",
        &HashMap::from([("b".into(), 1)]),
        (2, 2),
        &HashMap::new(),
    )
    .unwrap();
    assert_eq!(
        primary.day("2024-01-02").get("a"),
        Some(&200),
        "imported primary value must not be overwritten by stale fallback"
    );
    assert_eq!(
        fallback.day("2024-01-02").get("a"),
        Some(&50),
        "stale fallback data must not be cleared while compensation is pending"
    );
    assert_eq!(
        db.dirty_dates,
        HashSet::from(["2024-01-02".into()]),
        "pending compensation must remain queued"
    );
}

#[test]
pub(super) fn import_mirror_failure_is_compensated_primary_to_backup() {
    let primary = FakeBackend::new(BackendType::Sqlite);
    let fallback = FakeBackend::new(BackendType::Sqlite);
    fallback.set_fail_import(true);
    let mut db = Database {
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
    db.import_from_json_with_dates(
        r#"{"records":{"2024-03-01":{"a":200}}}"#,
        ImportMode::Overwrite,
        vec!["2024-03-01".into()],
    )
    .unwrap();
    assert_eq!(primary.day("2024-03-01").get("a"), Some(&200));
    assert!(db.disconnected);
    assert_eq!(db.dirty_dates, HashSet::from(["2024-03-01".into()]));
    assert!(
        db.pending_primary.is_empty(),
        "primary-authoritative import must never queue reverse replay"
    );
    fallback.set_fail_import(false);
    assert!(db.try_reconnect());
    assert!(!db.disconnected);
    assert!(db.dirty_dates.is_empty());
    assert_eq!(
        fallback.day("2024-03-01").get("a"),
        Some(&200),
        "backup must receive the imported value"
    );
    assert_eq!(primary.day("2024-03-01").get("a"), Some(&200));
}

#[test]
pub(super) fn import_metadata_mirrors_to_fallback_and_survives_offline_flush() {
    let date = "2024-12-01";
    let primary = FakeBackend::new(BackendType::MongoDb);
    let fallback = FakeBackend::new(BackendType::Sqlite);
    let mut db = Database::with_backends(
        Box::new(primary.clone()),
        Some(Box::new(fallback.clone())),
        None,
    );
    db.import_from_json_with_dates(
        r#"{"records":{"2024-12-01":{"a":5}}}"#,
        ImportMode::Overwrite,
        vec![date.into()],
    )
    .unwrap();
    db.import_daily_summary(date, 50, 40, ImportMode::Overwrite)
        .unwrap();
    db.import_daily_app_stats(
        date,
        &HashMap::from([("code.exe".to_string(), (7u64, 2u64))]),
        ImportMode::Overwrite,
    )
    .unwrap();

    assert_eq!(fallback.day(date).get("a"), Some(&5));
    assert_eq!(
        fallback.get_daily_summary(date).unwrap(),
        Some((50, 40)),
        "summary import must be mirrored to fallback"
    );
    assert_eq!(
        fallback
            .get_daily_app_stats_range(date, date)
            .unwrap()
            .get("code.exe"),
        Some(&(7, 2)),
        "app attribution import must be mirrored to fallback"
    );
    assert!(fallback.is_day_mirrored(date).unwrap());

    // Primary becomes unreachable: the base comes from the mirrored
    // fallback and must carry the imported apps and summary.
    primary.set_fail_reads(true);
    primary.set_fail_all_writes(true);
    let base = db.load_day_base_checked(date).unwrap();
    assert_eq!(base.counts.get("a"), Some(&5));
    assert_eq!(base.peaks, Some((50, 40)));
    assert_eq!(base.apps.get("code.exe"), Some(&(7, 2)));

    // Overlay a new local event and flush offline as a full-day snapshot.
    let mut counts = base.counts.clone();
    counts.insert("b".into(), 3);
    let mut apps = base.apps.clone();
    apps.insert("code.exe".into(), (9, 2));
    db.upsert_day_snapshot(date, &counts, (60, 45), &apps)
        .unwrap();
    assert!(db.primary_offline);
    assert!(db.pending_primary.iter().any(|p| matches!(
        p,
        PendingPrimaryWrite::Snapshot { date: d, .. } if d == date
    )));

    primary.set_fail_reads(false);
    primary.set_fail_all_writes(false);
    db.clear_remote_backoff_for_test();
    assert!(db.try_reconnect());
    assert_eq!(primary.day(date).get("a"), Some(&5));
    assert_eq!(primary.day(date).get("b"), Some(&3));
    assert_eq!(
        primary
            .get_daily_app_stats_range(date, date)
            .unwrap()
            .get("code.exe"),
        Some(&(9, 2)),
        "replayed snapshot must keep imported apps plus new local keys"
    );
    assert_eq!(primary.get_daily_summary(date).unwrap(), Some((60, 45)));
}

#[test]
pub(super) fn import_app_stats_merge_replay_is_idempotent_after_ambiguous_failure() {
    let primary = FakeBackend::new(BackendType::MongoDb);
    let fallback = FakeBackend::new(BackendType::Sqlite);
    let mut db = Database::with_backends(
        Box::new(primary.clone()),
        Some(Box::new(fallback.clone())),
        None,
    );
    let date = "2024-03-01";
    let incoming = HashMap::from([("code.exe".to_string(), (2u64, 4u64))]);
    primary.set_fail_all_writes(true);
    primary.set_ping_ok(false);
    db.import_daily_app_stats(date, &incoming, ImportMode::Merge)
        .unwrap();
    assert!(db.primary_offline);
    assert_eq!(db.pending_primary.len(), 1);
    assert!(matches!(
        &db.pending_primary[0],
        PendingPrimaryWrite::ImportAppStats {
            mode,
            op_id: Some(_),
            ..
        } if *mode == ImportMode::Merge
    ));

    // Primary applies the merge and records the op id, but the response
    // is lost (ambiguous failure).
    primary.set_fail_all_writes(false);
    primary.set_ping_ok(true);
    primary.set_fail_import_app_after_apply(true);
    db.clear_remote_backoff_for_test();
    assert!(!db.try_reconnect());
    assert_eq!(
        primary
            .get_daily_app_stats_range(date, date)
            .unwrap()
            .get("code.exe"),
        Some(&(2, 4))
    );
    assert_eq!(db.pending_primary.len(), 1);

    // Replaying the same op must not add the totals a second time.
    primary.set_fail_import_app_after_apply(false);
    db.clear_remote_backoff_for_test();
    assert!(db.try_reconnect());
    assert_eq!(
        primary
            .get_daily_app_stats_range(date, date)
            .unwrap()
            .get("code.exe"),
        Some(&(2, 4)),
        "replayed Merge must be applied at most once"
    );
    assert!(db.pending_primary.is_empty());
    assert!(!db.needs_sync());
    assert!(fallback
        .get_daily_app_stats_range(date, date)
        .unwrap()
        .is_empty());
}

#[test]
pub(super) fn import_mirrors_authoritative_day_state_to_stale_backup() {
    let date = "2024-06-01";
    let primary = FakeBackend::new(BackendType::Sqlite);
    let backup = FakeBackend::new(BackendType::MongoDb);
    primary.seed_day(
        date,
        HashMap::from([("a".into(), 5)]),
        Some((1, 1)),
        HashMap::new(),
    );
    let mut db = database_with_fake_backends(primary.clone(), backup.clone());

    // The backup is failing writes: a snapshot write lands on the primary but
    // leaves the date dirty while the backup stays empty.
    backup.set_fail_write(date, true);
    db.upsert_day_snapshot(
        date,
        &HashMap::from([("a".into(), 5)]),
        (2, 2),
        &HashMap::new(),
    )
    .unwrap();
    assert!(db.disconnected);
    assert!(db.dirty_dates.contains(date));
    assert!(backup.day(date).is_empty());

    // The backup heals before the next reconnect tick. The import must mirror
    // the full-day primary state rather than replay the Merge delta into the
    // stale backup; replaying would produce {a:10} on the backup and clear
    // the dirty marker, permanently diverging from the primary ({a:15}).
    backup.set_fail_write(date, false);
    db.clear_remote_backoff_for_test();
    db.import_from_json_with_dates(
        r#"{"records":{"2024-06-01":{"a":10}}}"#,
        ImportMode::Merge,
        vec![date.into()],
    )
    .unwrap();

    assert_eq!(primary.day(date).get("a"), Some(&15));
    assert_eq!(
        backup.day(date).get("a"),
        Some(&15),
        "backup must converge to the authoritative primary state"
    );
    assert!(db.dirty_dates.is_empty());
    assert!(!db.disconnected);
}

#[test]
pub(super) fn import_queues_dates_when_backup_mirror_fails() {
    let date = "2024-06-02";
    let primary = FakeBackend::new(BackendType::Sqlite);
    let backup = FakeBackend::new(BackendType::MongoDb);
    primary.seed_day(
        date,
        HashMap::from([("a".into(), 5)]),
        Some((1, 1)),
        HashMap::new(),
    );
    let mut db = database_with_fake_backends(primary.clone(), backup.clone());

    backup.set_fail_write(date, true);
    db.upsert_day_snapshot(
        date,
        &HashMap::from([("a".into(), 5)]),
        (2, 2),
        &HashMap::new(),
    )
    .unwrap();
    assert!(db.dirty_dates.contains(date));

    // The backup circuit is open again (backoff elapsed, writes still fail):
    // the failed mirror must keep the date dirty instead of clearing it.
    db.clear_remote_backoff_for_test();
    db.import_from_json_with_dates(
        r#"{"records":{"2024-06-02":{"a":10}}}"#,
        ImportMode::Merge,
        vec![date.into()],
    )
    .unwrap();
    assert_eq!(primary.day(date).get("a"), Some(&15));
    assert!(backup.day(date).is_empty());
    assert!(db.dirty_dates.contains(date));
    assert!(db.disconnected);

    backup.set_fail_write(date, false);
    db.clear_remote_backoff_for_test();
    assert!(db.try_reconnect());
    assert_eq!(backup.day(date).get("a"), Some(&15));
    assert!(db.dirty_dates.is_empty());
    assert!(!db.disconnected);
}

#[test]
pub(super) fn cancelled_sqlite_export_stops_early_and_releases_work() {
    let mut db = Database::new(":memory:");
    for day in 1..=20u32 {
        let date = format!("2026-01-{day:02}");
        db.upsert_day_stats(
            &date,
            &HashMap::from([("a".to_string(), day as u64)]),
        )
        .unwrap();
    }
    let progress = ExportProgress::new();
    progress.cancel_after_progress_for_test(2);
    let err = db
        .export_range_checked("nested", None, None, &progress)
        .expect_err("cancelled export must fail instead of returning partial JSON");
    assert_eq!(err, crate::EXPORT_CANCELLED);
    assert!(progress.is_cancelled());
    assert!(
        progress.current.load(Ordering::Relaxed) < 20,
        "export must stop at the first cancelled progress boundary"
    );
}
