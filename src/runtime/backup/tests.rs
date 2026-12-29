use super::*;

use crate::runtime::tests::*;

#[test]
fn read_only_snapshot_keeps_pending_and_restores_exactly_once() {
    let rt = runtime();
    seed(&rt);
    rt.flush().unwrap();
    seed(&rt);
    let revision = rt.data.read().revision();
    let backup = rt.export_snapshot().unwrap();
    assert!(rt.data.read().has_pending_changes());
    assert_eq!(rt.data.read().revision(), revision);
    let value: Value = serde_json::from_str(&backup).unwrap();
    assert_eq!(value["unflushed_snapshot"], true);
    assert!(value["save_error"].is_null());
    let restored = runtime();
    restored.import(&backup, ImportMode::Overwrite).unwrap();
    restored.import(&backup, ImportMode::Overwrite).unwrap();
    let today = Local::now().format("%Y-%m-%d").to_string();
    let r = restored.report(&today, &today).unwrap();
    assert_eq!(r["current"]["totals"]["total"], 22);
    assert_eq!(r["current"]["apps"][0]["keys"], 14);
    assert_eq!(r["current"]["activity"]["apps"][0]["keys"], 14);
}

#[test]
fn failed_companion_save_still_exports_live_data_without_double_counting() {
    let rt = runtime();
    seed(&rt);
    rt.activity.lock().block_writes_for_test();
    let backup = rt.export().unwrap();
    assert!(rt.data.read().has_pending_changes());
    let value: Value = serde_json::from_str(&backup).unwrap();
    assert_eq!(value["unflushed_snapshot"], true);
    assert!(value["save_error"].as_str().unwrap().contains("readonly"));
    // The day DB already saved successfully; the backup must not add it.
    let restored = runtime();
    restored.import(&backup, ImportMode::Overwrite).unwrap();
    let today = Local::now().format("%Y-%m-%d").to_string();
    let r = restored.report(&today, &today).unwrap();
    assert_eq!(r["current"]["totals"]["total"], 11);
    assert_eq!(r["current"]["apps"][0]["keys"], 7);
    assert_eq!(r["current"]["activity"]["apps"][0]["keys"], 7);
}

#[test]
fn snapshot_backup_rejects_degraded_reads() {
    let today = Local::now().format("%Y-%m-%d").to_string();
    let primary = crate::database::tests::FakeBackend::new(
        crate::database::BackendType::MongoDb,
    );
    primary.seed_day(
        &today,
        HashMap::from([("a".into(), 5)]),
        Some((1, 1)),
        HashMap::new(),
    );
    let fallback = crate::database::tests::FakeBackend::new(
        crate::database::BackendType::Sqlite,
    );
    fallback.seed_day(
        &today,
        HashMap::from([("a".into(), 3)]),
        Some((1, 1)),
        HashMap::new(),
    );
    let db = crate::database::tests::database_with_fake_backends(
        primary.clone(),
        fallback,
    );
    let rt = runtime_with_db(db);
    primary.set_fail_reads(true);
    rt.export_snapshot()
        .expect_err("degraded reads must not be frozen into a backup");
    // Once the primary recovers the same runtime can export a complete backup.
    primary.set_fail_reads(false);
    rt.db.lock().clear_remote_backoff_for_test();
    let backup = rt.export_snapshot().unwrap();
    let value: Value = serde_json::from_str(&backup).unwrap();
    assert_eq!(value["schema"], "flowdesk-desktop/v1");
    assert_eq!(value["legacy"]["records"][today.as_str()]["a"], 5);
}
