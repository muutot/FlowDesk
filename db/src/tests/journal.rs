#[allow(unused_imports)]
use super::*;

#[test]
pub(super) fn sync_journal_persist_failure_keeps_pending_and_recovers() {
    let dir = temp_data_dir("sync-journal-persist-fail");
    let primary = FakeBackend::new(BackendType::MongoDb);
    let fallback = FakeBackend::new(BackendType::Sqlite);
    let mut db = Database::with_backends(
        Box::new(primary.clone()),
        Some(Box::new(fallback.clone())),
        Some(&dir),
    );
    primary.set_fail_all_writes(true);
    primary.set_ping_ok(false);
    db.upsert_day_stats("2024-01-01", &HashMap::from([("a".into(), 1)]))
        .unwrap();
    db.upsert_day_stats("2024-01-02", &HashMap::from([("a".into(), 2)]))
        .unwrap();
    assert_eq!(db.pending_primary.len(), 2);
    let journal_path = dir.join("sync_journal.json");
    assert!(journal_path.exists());

    // Block the temp file path with a directory so the journal write fails.
    let blocker = dir.join("sync_journal.json.tmp");
    std::fs::create_dir(&blocker).unwrap();
    primary.set_fail_all_writes(false);
    primary.set_ping_ok(true);
    db.clear_remote_backoff_for_test();
    assert!(!db.try_reconnect());
    assert!(db.disconnected);
    assert_eq!(
        db.pending_primary.len(),
        1,
        "the applied operation must be removed even when journal persist fails"
    );
    assert_eq!(db.pending_primary[0].date(), "2024-01-02");
    assert_eq!(primary.day("2024-01-01").get("a"), Some(&1));
    assert!(!primary.has_day("2024-01-02"));
    assert!(journal_path.exists());

    // Once the journal path is writable again the retry drains the queue
    // and removes the journal.
    std::fs::remove_dir(&blocker).unwrap();
    db.clear_remote_backoff_for_test();
    assert!(db.try_reconnect());
    assert!(!db.disconnected);
    assert!(db.pending_primary.is_empty());
    assert_eq!(primary.day("2024-01-02").get("a"), Some(&2));
    assert!(!journal_path.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
pub(super) fn corrupt_sync_journal_is_preserved_and_reported() {
    let dir = temp_data_dir("sync-journal-corrupt");
    let path = dir.join("sync_journal.json");
    let corrupt = "{\"backend\":\"mongodb\",\"dirty_dates\":[";
    std::fs::write(&path, corrupt).unwrap();

    let db = Database::with_backends(
        Box::new(FakeBackend::new(BackendType::MongoDb)),
        None,
        Some(&dir),
    );
    let err = db.journal_error.clone().expect("corrupt journal error");
    assert!(err.contains("Corrupt sync journal"), "{err}");
    assert!(db.pending_primary.is_empty());
    assert!(db.dirty_dates.is_empty());
    let preserved = dir.join("sync_journal.json.corrupt");
    assert!(!path.exists(), "corrupt journal must be moved aside");
    assert_eq!(std::fs::read_to_string(&preserved).unwrap(), corrupt);

    // connect must surface the corrupt-journal error explicitly.
    std::fs::write(&path, corrupt).unwrap();
    let result = Database::connect_with_backends_for_test(
        Box::new(FakeBackend::new(BackendType::MongoDb)),
        None,
        Some(&dir),
    );
    let err = result.err().expect("connect must fail on corrupt journal");
    assert!(err.contains("Corrupt sync journal"), "{err}");
    assert!(preserved.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
pub(super) fn sync_journal_identity_mismatch_is_refused_without_replay() {
    let dir = temp_data_dir("sync-journal-identity");
    let primary = FakeBackend::new(BackendType::MongoDb);
    let journal = SyncJournal {
        backend: "mongodb".into(),
        identity: "fake:mongodb-other|".into(),
        dirty_dates: vec!["2024-10-01".into()],
        pending_primary: vec![PendingPrimaryWrite::Counts {
            date: "2024-10-01".into(),
            data: HashMap::from([("a".into(), 1)]),
        }],
    };
    let text = serde_json::to_string(&journal).unwrap();
    let path = dir.join("sync_journal.json");
    std::fs::write(&path, &text).unwrap();

    let db = Database::with_backends(
        Box::new(primary.clone()),
        None,
        Some(&dir),
    );
    let err = db.journal_error.clone().expect("identity mismatch error");
    assert!(err.contains("different target"), "{err}");
    assert!(db.pending_primary.is_empty());
    assert!(db.dirty_dates.is_empty());
    assert!(!primary.has_day("2024-10-01"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);

    let result = Database::connect_with_backends_for_test(
        Box::new(primary.clone()),
        None,
        Some(&dir),
    );
    let err = result
        .err()
        .expect("connect must refuse mismatched journal");
    assert!(err.contains("different target"), "{err}");
    assert!(!primary.has_day("2024-10-01"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
pub(super) fn legacy_sync_journal_without_identity_is_loaded() {
    let dir = temp_data_dir("sync-journal-legacy");
    let primary = FakeBackend::new(BackendType::MongoDb);
    let legacy = r#"{"backend":"mongodb","dirty_dates":[],"pending_primary":[{"Counts":{"date":"2024-10-02","data":{"a":2}}}]}"#;
    std::fs::write(dir.join("sync_journal.json"), legacy).unwrap();
    let db = Database::connect_with_backends_for_test(
        Box::new(primary.clone()),
        None,
        Some(&dir),
    )
    .unwrap();
    assert_eq!(primary.day("2024-10-02").get("a"), Some(&2));
    assert!(db.pending_primary.is_empty());
    assert!(!db.needs_sync());
    assert!(!dir.join("sync_journal.json").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
pub(super) fn offline_snapshot_write_surfaces_journal_persist_failure() {
    let dir = temp_data_dir("sync-journal-offline-snapshot");
    let primary = FakeBackend::new(BackendType::MongoDb);
    let fallback = FakeBackend::new(BackendType::Sqlite);
    let mut db = Database::with_backends(
        Box::new(primary.clone()),
        Some(Box::new(fallback.clone())),
        Some(&dir),
    );
    primary.set_fail_all_writes(true);
    primary.set_ping_ok(false);
    let blocker = dir.join("sync_journal.json.tmp");
    std::fs::create_dir(&blocker).unwrap();

    let result = db.upsert_day_snapshot(
        "2024-01-01",
        &HashMap::from([("a".into(), 5)]),
        (2, 3),
        &HashMap::new(),
    );
    assert!(
        result.is_err(),
        "a failed durable queue persist must surface to the flush caller"
    );
    assert_eq!(db.pending_primary.len(), 1);
    assert_eq!(db.pending_primary[0].date(), "2024-01-01");
    assert_eq!(fallback.day("2024-01-01").get("a"), Some(&5));
    assert!(!primary.has_day("2024-01-01"));

    std::fs::remove_dir(&blocker).unwrap();
    primary.set_fail_all_writes(false);
    primary.set_ping_ok(true);
    db.clear_remote_backoff_for_test();
    assert!(db.try_reconnect());
    assert!(db.pending_primary.is_empty());
    assert_eq!(primary.day("2024-01-01").get("a"), Some(&5));
    assert!(!dir.join("sync_journal.json").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
pub(super) fn write_after_journal_replay_failure_does_not_revert_newer_primary_state() {
    let dir = temp_data_dir("sync-journal-replay-order");
    let primary = FakeBackend::new(BackendType::MongoDb);
    let fallback = FakeBackend::new(BackendType::Sqlite);
    let mut db = Database::with_backends(
        Box::new(primary.clone()),
        Some(Box::new(fallback.clone())),
        Some(&dir),
    );
    primary.set_fail_all_writes(true);
    primary.set_ping_ok(false);
    db.upsert_day_stats("2024-01-01", &HashMap::from([("a".into(), 1)]))
        .unwrap();
    db.upsert_day_stats("2024-01-02", &HashMap::from([("b".into(), 2)]))
        .unwrap();
    assert_eq!(db.pending_primary.len(), 2);

    let blocker = dir.join("sync_journal.json.tmp");
    std::fs::create_dir(&blocker).unwrap();
    primary.set_fail_all_writes(false);
    primary.set_ping_ok(true);
    db.clear_remote_backoff_for_test();
    assert!(!db.try_reconnect());
    assert_eq!(primary.day("2024-01-01").get("a"), Some(&1));
    assert_eq!(db.pending_primary.len(), 1);
    assert_eq!(db.pending_primary[0].date(), "2024-01-02");

    // The older pending op must replay before this newer direct write, and
    // the already-applied op1 must not overwrite the newer {a:10} state.
    db.upsert_day_stats("2024-01-01", &HashMap::from([("a".into(), 10)]))
        .unwrap();
    assert_eq!(primary.day("2024-01-01").get("a"), Some(&10));
    // The direct write first drained op2 (active primary), then wrote date1.
    assert_eq!(primary.day("2024-01-02").get("b"), Some(&2));
    assert!(db.pending_primary.is_empty());

    std::fs::remove_dir(&blocker).unwrap();
    db.clear_remote_backoff_for_test();
    assert!(db.try_reconnect());
    assert_eq!(primary.day("2024-01-01").get("a"), Some(&10));
    assert_eq!(primary.day("2024-01-02").get("b"), Some(&2));
    assert!(!dir.join("sync_journal.json").exists());
    let _ = std::fs::remove_dir_all(&dir);
}
