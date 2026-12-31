#[allow(unused_imports)]
use super::*;

#[test]
pub(super) fn tick_sync_mode_flushes_dirty_dates_on_reconnect() {
    let inner: Box<dyn DatabaseBackend> = Box::new(SqliteBackend::new(&SqliteConfig {
        path: ":memory:".into(),
        table: "daily_stats".into(),
        backup: None,
    }));
    inner
        .upsert_day_stats("2024-01-01", &HashMap::from([("a".into(), 1)]))
        .unwrap();
    let backup: Box<dyn DatabaseBackend> = Box::new(SqliteBackend::new(&SqliteConfig {
        path: ":memory:".into(),
        table: "daily_stats".into(),
        backup: None,
    }));
    let mut db = Database {
        inner,
        fallback: Some(backup),
        disconnected: true,
        primary_offline: false,
        dirty_dates: HashSet::from(["2024-01-01".into()]),
        pending_primary: Vec::new(),
        journal_path: None,
        journal_error: None,
        read_degraded: AtomicBool::new(false),
        remote_health: Mutex::new(RemoteHealth::default()),
    };
    db.on_reconnect();
    assert!(db.dirty_dates.is_empty());
    assert_eq!(
        db.fallback
            .as_ref()
            .unwrap()
            .get_stats_for_day("2024-01-01")
            .unwrap()
            .get("a"),
        Some(&1)
    );
}

#[test]
pub(super) fn reconnect_keeps_unsynced_dirty_dates() {
    // Primary has two dirty dates; the backup fails on the second one.
    let inner: Box<dyn DatabaseBackend> = Box::new(SqliteBackend::new(&SqliteConfig {
        path: ":memory:".into(),
        table: "daily_stats".into(),
        backup: None,
    }));
    inner
        .upsert_day_stats("2024-01-01", &HashMap::from([("a".into(), 1)]))
        .unwrap();
    inner
        .upsert_day_stats("2024-01-02", &HashMap::from([("a".into(), 2)]))
        .unwrap();
    let failing: Box<dyn DatabaseBackend> = Box::new(FailingBackend {
        fail_date: "2024-01-02".into(),
        data: std::sync::Mutex::new(HashMap::new()),
    });
    let mut db = Database {
        inner,
        fallback: Some(failing),
        disconnected: true,
        primary_offline: false,
        dirty_dates: HashSet::from(["2024-01-01".into(), "2024-01-02".into()]),
        pending_primary: Vec::new(),
        journal_path: None,
        journal_error: None,
        read_degraded: AtomicBool::new(false),
        remote_health: Mutex::new(RemoteHealth::default()),
    };
    db.on_reconnect();
    // 2024-01-01 synced fine; 2024-01-02 failed and must stay dirty so a
    // later reconnect retries it instead of silently dropping it.
    assert_eq!(
        db.dirty_dates,
        HashSet::from(["2024-01-02".into()]),
        "failed date must remain dirty for a later retry"
    );
    assert!(
        db.disconnected,
        "partial backup sync must keep the connection degraded"
    );
    assert!(
        !db.try_reconnect(),
        "retry must report failure while a dirty date cannot sync"
    );
    assert_eq!(
        db.dirty_dates,
        HashSet::from(["2024-01-02".into()])
    );
}

#[test]
pub(super) fn mongo_reconnect_does_not_overwrite_primary_with_stale_fallback() {
    let primary = FakeBackend::new(BackendType::MongoDb);
    primary.seed_day(
        "2024-01-01",
        HashMap::from([("a".into(), 100)]),
        Some((5, 5)),
        HashMap::new(),
    );
    let fallback = FakeBackend::new(BackendType::Sqlite);
    fallback.seed_day(
        "2024-01-01",
        HashMap::from([("a".into(), 50)]),
        Some((1, 1)),
        HashMap::new(),
    );
    let mut db = Database {
        inner: Box::new(primary.clone()),
        fallback: Some(Box::new(fallback.clone())),
        disconnected: true,
        primary_offline: false,
        dirty_dates: HashSet::new(),
        pending_primary: Vec::new(),
        journal_path: None,
        journal_error: None,
        read_degraded: AtomicBool::new(false),
        remote_health: Mutex::new(RemoteHealth::default()),
    };
    db.on_reconnect();
    assert_eq!(
        primary.day("2024-01-01").get("a"),
        Some(&100),
        "stale fallback must not lower primary data"
    );
    assert_eq!(
        fallback.day("2024-01-01").get("a"),
        Some(&50),
        "fallback must not be cleared when it was not replayed"
    );
}

#[test]
pub(super) fn reconnect_retries_dirty_backup_dates_until_all_succeed() {
    let primary = FakeBackend::new(BackendType::Sqlite);
    primary.seed_day(
        "2024-01-01",
        HashMap::from([("a".into(), 1)]),
        None,
        HashMap::new(),
    );
    primary.seed_day(
        "2024-01-02",
        HashMap::from([("a".into(), 2)]),
        None,
        HashMap::new(),
    );
    let fallback = FakeBackend::new(BackendType::Sqlite);
    fallback.set_fail_write("2024-01-02", true);
    let mut db = Database {
        inner: Box::new(primary.clone()),
        fallback: Some(Box::new(fallback.clone())),
        disconnected: true,
        primary_offline: false,
        dirty_dates: HashSet::from(["2024-01-01".into(), "2024-01-02".into()]),
        pending_primary: Vec::new(),
        journal_path: None,
        journal_error: None,
        read_degraded: AtomicBool::new(false),
        remote_health: Mutex::new(RemoteHealth::default()),
    };
    db.on_reconnect();
    assert!(db.disconnected, "partial sync must stay degraded");
    assert_eq!(db.dirty_dates, HashSet::from(["2024-01-02".into()]));
    assert_eq!(fallback.day("2024-01-01").get("a"), Some(&1));
    assert!(!fallback.has_day("2024-01-02"));
    assert!(
        !db.try_reconnect(),
        "retry must report false while a dirty date still fails"
    );
    assert!(db.disconnected);
    fallback.set_fail_write("2024-01-02", false);
    assert!(
        db.try_reconnect(),
        "retry that syncs every date must succeed"
    );
    assert!(!db.disconnected);
    assert!(db.dirty_dates.is_empty());
    assert_eq!(fallback.day("2024-01-02").get("a"), Some(&2));
}

#[test]
pub(super) fn mongo_fallback_buffers_offline_writes_and_replays_them_on_reconnect() {
    let primary = FakeBackend::new(BackendType::MongoDb);
    primary.set_fail_all_writes(true);
    primary.set_ping_ok(false);
    let fallback = FakeBackend::new(BackendType::Sqlite);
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
    let apps = HashMap::from([("code.exe".to_string(), (7u64, 1u64))]);
    db.upsert_day_snapshot(
        "2024-02-01",
        &HashMap::from([("a".into(), 7)]),
        (3, 4),
        &apps,
    )
    .unwrap();
    assert!(db.primary_offline);
    assert!(db.disconnected);
    assert!(!primary.has_day("2024-02-01"));
    assert_eq!(fallback.day("2024-02-01").get("a"), Some(&7));
    // A newer full snapshot for the same date supersedes the queued one.
    db.upsert_day_snapshot(
        "2024-02-01",
        &HashMap::from([("a".into(), 9)]),
        (3, 4),
        &HashMap::from([("code.exe".to_string(), (9u64, 1u64))]),
    )
    .unwrap();
    db.upsert_day_stats("2024-02-02", &HashMap::from([("b".into(), 2)]))
        .unwrap();
    assert_eq!(db.pending_primary.len(), 2);
    assert!(!db.try_reconnect());
    assert!(db.primary_offline);

    primary.set_fail_all_writes(false);
    primary.set_ping_ok(true);
    db.clear_remote_backoff_for_test();
    db.upsert_day_snapshot(
        "2024-02-01",
        &HashMap::from([("a".into(), 12)]),
        (4, 4),
        &HashMap::from([("code.exe".to_string(), (12u64, 1u64))]),
    )
    .unwrap();
    assert!(!db.disconnected);
    assert!(!db.primary_offline);
    assert!(db.pending_primary.is_empty());
    assert_eq!(
        primary.day("2024-02-01").get("a"),
        Some(&12),
        "buffered snapshot replays before the new primary write"
    );
    assert_eq!(primary.day("2024-02-02").get("b"), Some(&2));
    assert!(
        !fallback.has_day("2024-02-01") && !fallback.has_day("2024-02-02"),
        "fallback days are cleared only after primary confirmation"
    );
}

#[test]
pub(super) fn mongo_fallback_writes_survive_restart_and_replay_before_use() {
    let dir = temp_data_dir("sync-journal-mongo");
    let primary = FakeBackend::new(BackendType::MongoDb);
    primary.set_fail_all_writes(true);
    primary.set_ping_ok(false);
    let fallback = FakeBackend::new(BackendType::Sqlite);
    {
        let mut db = Database::with_backends(
            Box::new(primary.clone()),
            Some(Box::new(fallback.clone())),
            Some(&dir),
        );
        db.upsert_day_stats(
            "2024-03-01",
            &HashMap::from([("a".to_string(), 7u64)]),
        )
        .unwrap();
        db.upsert_daily_summary("2024-03-01", 50, 40).unwrap();
        assert!(!primary.has_day("2024-03-01"));
        assert_eq!(fallback.day("2024-03-01").get("a"), Some(&7));
        assert!(dir.join("sync_journal.json").exists());
    }

    // Simulate a restart: primary is reachable again, no in-memory state.
    primary.set_fail_all_writes(false);
    primary.set_ping_ok(true);
    let db = Database::connect_with_backends_for_test(
        Box::new(primary.clone()),
        Some(Box::new(fallback.clone())),
        Some(&dir),
    )
    .unwrap();
    assert_eq!(primary.day("2024-03-01").get("a"), Some(&7));
    assert_eq!(db.get_daily_summary("2024-03-01"), Some((50, 40)));
    assert!(
        !fallback.has_day("2024-03-01"),
        "fallback day clears only after primary confirmed the replay"
    );
    assert!(!db.needs_sync());
    assert!(!dir.join("sync_journal.json").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
pub(super) fn sqlite_backup_dirty_journal_survives_until_backup_sync_succeeds() {
    let dir = temp_data_dir("sync-journal-sqlite");
    let primary = FakeBackend::new(BackendType::Sqlite);
    primary.seed_day(
        "2024-04-01",
        HashMap::from([("a".into(), 9)]),
        None,
        HashMap::new(),
    );
    let fallback = FakeBackend::new(BackendType::MongoDb);
    fallback.set_fail_all_writes(true);
    {
        let mut db = Database::with_backends(
            Box::new(primary.clone()),
            Some(Box::new(fallback.clone())),
            Some(&dir),
        );
        db.upsert_day_stats(
            "2024-04-01",
            &HashMap::from([("a".to_string(), 10u64)]),
        )
        .unwrap();
        assert_eq!(db.dirty_dates, HashSet::from(["2024-04-01".into()]));
        assert!(dir.join("sync_journal.json").exists());
    }

    // Restart while the backup is still failing: dirty state stays durable.
    let mut db = Database::connect_with_backends_for_test(
        Box::new(primary.clone()),
        Some(Box::new(fallback.clone())),
        Some(&dir),
    )
    .unwrap();
    assert_eq!(db.dirty_dates, HashSet::from(["2024-04-01".into()]));
    assert!(db.needs_sync());
    assert!(dir.join("sync_journal.json").exists());
    assert!(!fallback.has_day("2024-04-01"));

    // Backup recovers: the next retry syncs and clears the journal.
    fallback.set_fail_all_writes(false);
    db.clear_remote_backoff_for_test();
    assert!(db.try_reconnect());
    assert_eq!(fallback.day("2024-04-01").get("a"), Some(&10));
    assert!(!db.needs_sync());
    assert!(!dir.join("sync_journal.json").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
pub(super) fn mongo_replay_failure_keeps_remaining_writes_and_fallback_day() {
    let primary = FakeBackend::new(BackendType::MongoDb);
    primary.set_fail_all_writes(true);
    primary.set_ping_ok(false);
    let fallback = FakeBackend::new(BackendType::Sqlite);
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
    db.upsert_day_stats("2024-02-01", &HashMap::from([("a".into(), 1)]))
        .unwrap();
    db.upsert_day_stats("2024-02-02", &HashMap::from([("b".into(), 2)]))
        .unwrap();
    // Primary accepts the first date but rejects the second during replay.
    primary.set_fail_all_writes(false);
    primary.set_fail_write("2024-02-02", true);
    primary.set_ping_ok(true);
    db.clear_remote_backoff_for_test();
    assert!(!db.try_reconnect());
    assert!(db.primary_offline);
    assert!(db.disconnected);
    assert_eq!(primary.day("2024-02-01").get("a"), Some(&1));
    assert!(!primary.has_day("2024-02-02"));
    assert!(!fallback.has_day("2024-02-01"));
    assert_eq!(fallback.day("2024-02-02").get("b"), Some(&2));
    assert_eq!(db.pending_primary.len(), 1);
    assert_eq!(db.pending_primary[0].date(), "2024-02-02");

    primary.set_fail_write("2024-02-02", false);
    db.clear_remote_backoff_for_test();
    assert!(db.try_reconnect());
    assert!(!db.disconnected);
    assert!(!db.primary_offline);
    assert!(db.pending_primary.is_empty());
    assert_eq!(primary.day("2024-02-02").get("b"), Some(&2));
    assert!(!fallback.has_day("2024-02-02"));
}

#[test]
pub(super) fn sync_on_start_stops_on_first_failure_and_queues_dates() {
    use flowdesk_common::config::BackupConfig;
    let dir = temp_data_dir("sync-start");
    let db_path = dir.join("monitor.sqlite");
    let path_str = db_path.to_string_lossy().to_string();
    {
        let mut seed = Database::new(&path_str);
        for day in 1..=6 {
            seed.upsert_day_snapshot(
                &format!("2024-09-0{day}"),
                &HashMap::from([("a".into(), day)]),
                (1, 1),
                &HashMap::new(),
            )
            .unwrap();
        }
    }
    let cfg = DatabaseConfig {
        backend: "sqlite".into(),
        sqlite: SqliteConfig {
            path: path_str,
            table: "daily_stats".into(),
            backup: Some(BackupConfig {
                enable: true,
                target: "mongodb".into(),
                sync_on_start: true,
                sync_mode: Default::default(),
            }),
        },
        mongodb: MongoConfig {
            database: "input_sync_start_test".into(),
            hosts: Some(vec!["127.0.0.1:1".into()]),
            ssl: false,
            connect_timeout_ms: 30_000,
            server_selection_timeout_ms: 30_000,
            ..MongoConfig::default()
        },
    };
    let start = Instant::now();
    let db = Database::connect(&cfg, None).unwrap();
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "initial sync must fail fast instead of timing out per date"
    );
    assert!(db.disconnected);
    for day in 1..=6 {
        assert!(
            db.dirty_dates.contains(&format!("2024-09-0{day}")),
            "remaining initial-sync day {day} must be queued"
        );
    }
    drop(db);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
pub(super) fn initial_sync_batches_remote_rows_and_uses_watermark() {
    use flowdesk_common::config::BackupConfig;
    let dir = temp_data_dir("sync-start-watermark");
    let cfg = DatabaseConfig {
        backend: "sqlite".into(),
        sqlite: SqliteConfig {
            path: "primary.sqlite".into(),
            table: "daily_stats".into(),
            backup: Some(BackupConfig {
                enable: true,
                target: "mongodb".into(),
                sync_on_start: true,
                sync_mode: Default::default(),
            }),
        },
        mongodb: MongoConfig::default(),
    };
    let seed = |primary: &FakeBackend| {
        for day in 1..=6u64 {
            primary.seed_day(
                &format!("2024-09-0{day}"),
                HashMap::from([("a".into(), day)]),
                Some((day, day + 1)),
                HashMap::new(),
            );
        }
    };

    let primary = FakeBackend::new(BackendType::Sqlite);
    let backup = FakeBackend::new(BackendType::MongoDb);
    seed(&primary);
    {
        let mut db = Database::connect_with_backends_for_test(
            Box::new(primary.clone()),
            Some(Box::new(backup.clone())),
            Some(&dir),
        )
        .unwrap();
        db.maybe_initial_sync(&cfg);
    }
    assert_eq!(
        primary.batch_read_calls(),
        1,
        "initial sync must read all local rows in one batch call"
    );
    assert_eq!(
        backup.batch_write_calls(),
        1,
        "initial sync must write all remote rows in one batch call"
    );
    assert_eq!(backup.write_calls(), 6);
    assert_eq!(backup.day("2024-09-06").get("a"), Some(&6));
    assert_eq!(
        backup.state.lock().unwrap().summaries.get("2024-09-06"),
        Some(&(6, 7))
    );
    assert!(dir.join("backup_sync_watermark.json").exists());

    // Same primary content and backup target on a second connect: the
    // watermark skips the remote write phase entirely.
    let primary_again = FakeBackend::new(BackendType::Sqlite);
    let backup_again = FakeBackend::new(BackendType::MongoDb);
    seed(&primary_again);
    {
        let mut db = Database::connect_with_backends_for_test(
            Box::new(primary_again.clone()),
            Some(Box::new(backup_again.clone())),
            Some(&dir),
        )
        .unwrap();
        db.maybe_initial_sync(&cfg);
    }
    assert_eq!(
        backup_again.batch_write_calls(),
        0,
        "unchanged rows must not be re-pushed on the next startup"
    );
    assert_eq!(backup_again.write_calls(), 0);

    // A changed day is the only row re-pushed while the watermark stays
    // valid for the rest of the primary history.
    let primary_changed = FakeBackend::new(BackendType::Sqlite);
    let backup_changed = FakeBackend::new(BackendType::MongoDb);
    seed(&primary_changed);
    primary_changed.seed_day(
        "2024-09-06",
        HashMap::from([("a".into(), 60)]),
        Some((60, 61)),
        HashMap::new(),
    );
    {
        let mut db = Database::connect_with_backends_for_test(
            Box::new(primary_changed.clone()),
            Some(Box::new(backup_changed.clone())),
            Some(&dir),
        )
        .unwrap();
        db.maybe_initial_sync(&cfg);
    }
    assert_eq!(backup_changed.batch_write_calls(), 1);
    assert_eq!(backup_changed.write_calls(), 1);
    assert_eq!(backup_changed.day("2024-09-06").get("a"), Some(&60));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
pub(super) fn reconnect_local_read_failure_does_not_trip_remote_breaker() {
    let primary = FakeBackend::new(BackendType::Sqlite);
    primary.seed_day(
        "2024-01-01",
        HashMap::from([("a".into(), 1)]),
        None,
        HashMap::new(),
    );
    let backup = FakeBackend::new(BackendType::MongoDb);
    let mut db = Database::with_backends(
        Box::new(primary.clone()),
        Some(Box::new(backup.clone())),
        None,
    );
    db.dirty_dates.insert("2024-01-01".into());
    db.disconnected = true;
    primary.set_fail_reads(true);
    assert!(!db.try_reconnect());
    assert_eq!(db.dirty_dates, HashSet::from(["2024-01-01".into()]));
    assert!(db.disconnected);
    assert_eq!(
        db.health_guard().failures,
        0,
        "local SQLite read failure must not mark the remote backup unhealthy"
    );
    assert!(db.remote_can_attempt());
    assert!(!backup.has_day("2024-01-01"));
    primary.set_fail_reads(false);
    assert!(db.try_reconnect());
    assert!(db.dirty_dates.is_empty());
    assert!(!db.disconnected);
    assert_eq!(backup.day("2024-01-01").get("a"), Some(&1));
}

#[test]
pub(super) fn sync_date_to_replaces_lowered_peak() {
    let src = FakeBackend::new(BackendType::Sqlite);
    src.seed_day(
        "2024-01-01",
        HashMap::from([("a".into(), 5)]),
        Some((100, 80)),
        HashMap::new(),
    );
    let dst = FakeBackend::new(BackendType::MongoDb);
    dst.seed_day(
        "2024-01-01",
        HashMap::from([("a".into(), 5)]),
        Some((500, 400)),
        HashMap::new(),
    );
    let src_box: Box<dyn DatabaseBackend> = Box::new(src);
    let dst_box: Box<dyn DatabaseBackend> = Box::new(dst.clone());
    Database::sync_date_to(src_box.as_ref(), dst_box.as_ref(), "2024-01-01").unwrap();
    assert_eq!(
        dst.get_daily_summary("2024-01-01").unwrap(),
        Some((100, 80)),
        "full-day sync must overwrite stale destination peaks"
    );
}

#[test]
pub(super) fn stale_fallback_peak_is_not_replayed_to_primary() {
    let primary = FakeBackend::new(BackendType::MongoDb);
    primary.seed_day(
        "2024-11-01",
        HashMap::from([("a".into(), 10)]),
        Some((100, 80)),
        HashMap::from([(
            "2024-11-01".to_string(),
            HashMap::from([("code.exe".to_string(), (4u64, 2u64))]),
        )]),
    );
    let fallback = FakeBackend::new(BackendType::Sqlite);
    fallback.seed_day(
        "2024-11-01",
        HashMap::from([("a".into(), 10)]),
        Some((500, 400)),
        HashMap::from([(
            "2024-11-01".to_string(),
            HashMap::from([("code.exe".to_string(), (4u64, 2u64))]),
        )]),
    );
    primary.set_fail_reads(true);
    let mut db = Database::with_backends(
        Box::new(primary.clone()),
        Some(Box::new(fallback.clone())),
        None,
    );
    let base = db.load_day_base_checked("2024-11-01").unwrap();
    assert_eq!(base.counts.get("a"), Some(&10));
    assert_eq!(base.apps.get("code.exe"), Some(&(4, 2)));
    assert_eq!(
        base.peaks, None,
        "unmirrored fallback peaks must not become the in-memory base"
    );

    let mut counts = base.counts.clone();
    counts.insert("b".into(), 3);
    let mut apps = base.apps.clone();
    apps.insert("code.exe".into(), (6, 2));
    db.upsert_day_snapshot("2024-11-01", &counts, (120, 90), &apps)
        .unwrap();
    assert!(db.primary_offline);
    assert!(db.pending_primary.iter().any(|p| matches!(
        p,
        PendingPrimaryWrite::Snapshot { date, .. } if date == "2024-11-01"
    )));

    primary.set_fail_reads(false);
    primary.set_fail_all_writes(false);
    db.clear_remote_backoff_for_test();
    assert!(db.try_reconnect());
    assert_eq!(
        primary.get_daily_summary("2024-11-01").unwrap(),
        Some((120, 90)),
        "stale fallback peak must not raise the primary peak"
    );
    assert_eq!(primary.day("2024-11-01").get("b"), Some(&3));
}

#[test]
pub(super) fn fallback_counts_only_base_is_rejected() {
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
        None,
        HashMap::new(),
    );
    let db = Database::with_backends(
        Box::new(primary.clone()),
        Some(Box::new(fallback.clone())),
        None,
    );
    let err = db
        .load_day_base_checked("2024-05-01")
        .expect_err("counts-only fallback base must be rejected");
    assert!(err.contains("no base summary"), "{err}");
}

#[test]
pub(super) fn mongo_replay_without_fallback_keeps_pending_writes() {
    let dir = temp_data_dir("sync-journal-no-fallback");
    let primary = FakeBackend::new(BackendType::MongoDb);
    let journal = SyncJournal {
        backend: "mongodb".into(),
        identity: format!("{}|", primary.identity()),
        dirty_dates: Vec::new(),
        pending_primary: vec![
            PendingPrimaryWrite::Counts {
                date: "2024-10-01".into(),
                data: HashMap::from([("a".into(), 1)]),
            },
            PendingPrimaryWrite::Snapshot {
                date: "2024-10-02".into(),
                data: HashMap::from([("b".into(), 2)]),
                peaks: (3, 4),
                apps: HashMap::new(),
            },
        ],
    };
    std::fs::write(
        dir.join("sync_journal.json"),
        serde_json::to_string(&journal).unwrap(),
    )
    .unwrap();
    let db = Database::connect_with_backends_for_test(
        Box::new(primary.clone()),
        None,
        Some(&dir),
    )
    .unwrap();
    assert_eq!(primary.day("2024-10-01").get("a"), Some(&1));
    assert_eq!(primary.day("2024-10-02").get("b"), Some(&2));
    assert_eq!(
        primary.get_daily_summary("2024-10-02").unwrap(),
        Some((3, 4))
    );
    assert!(db.pending_primary.is_empty());
    assert!(!db.disconnected);
    assert!(!dir.join("sync_journal.json").exists());
    let _ = std::fs::remove_dir_all(&dir);

    // A failing primary keeps the queued operations and the journal.
    let dir = temp_data_dir("sync-journal-no-fallback-fail");
    let primary = FakeBackend::new(BackendType::MongoDb);
    primary.set_fail_all_writes(true);
    let journal = SyncJournal {
        backend: "mongodb".into(),
        identity: format!("{}|", primary.identity()),
        dirty_dates: Vec::new(),
        pending_primary: vec![PendingPrimaryWrite::Counts {
            date: "2024-10-03".into(),
            data: HashMap::from([("c".into(), 3)]),
        }],
    };
    std::fs::write(
        dir.join("sync_journal.json"),
        serde_json::to_string(&journal).unwrap(),
    )
    .unwrap();
    let db = Database::connect_with_backends_for_test(
        Box::new(primary.clone()),
        None,
        Some(&dir),
    )
    .unwrap();
    assert!(!primary.has_day("2024-10-03"));
    assert_eq!(db.pending_primary.len(), 1);
    assert_eq!(db.pending_primary[0].date(), "2024-10-03");
    assert!(db.needs_sync());
    assert!(dir.join("sync_journal.json").exists());
    let _ = std::fs::remove_dir_all(&dir);
}
