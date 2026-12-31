use super::*;

use crate::runtime::tests::*;

#[test]
fn backup_restore_is_idempotent_and_includes_activity() {
    let rt = runtime();
    seed(&rt);
    let text = rt.export().unwrap();
    let restored = runtime();
    restored.import(&text, ImportMode::Overwrite).unwrap();
    restored.import(&text, ImportMode::Overwrite).unwrap();
    let today = Local::now().format("%Y-%m-%d").to_string();
    let r = restored.report(&today, &today).unwrap();
    assert_eq!(r["current"]["totals"]["total"], 11);
    assert_eq!(r["current"]["activity"]["session_count"], 1);
    assert_eq!(r["current"]["apps"][0]["keys"], 7);
}

#[test]
fn import_rejects_negative_minute_timestamps() {
    // -60 % 60 == 0 in Rust, so the modulo check alone accepted negative
    // minutes and produced pre-1970 session timestamps.
    let rt = runtime();
    let bad = json!({
        "schema": "flowdesk-desktop/v1",
        "legacy": {},
        "activity": [{
            "minute": -60,
            "date": "2026-01-01",
            "app": "test.exe",
            "keys": 1,
            "clicks": 0,
            "scrolls": 0,
            "active_mask": 1
        }],
        "metadata": []
    })
    .to_string();
    assert!(rt.import(&bad, ImportMode::Overwrite).is_err());
}

/// Regression for the old HTTP import path: it called the database
/// directly without pausing capture or flushing first, so a save batch
/// captured before the import replayed a stale full-day replace over the
/// imported day and silently dropped it. The shared guard (pause → flush →
/// import → reload snapshot) must leave the live view EXACTLY at the
/// imported counts, with no residue from the unflushed session.
#[test]
fn import_overwrite_replaces_unflushed_live_counts() {
    let rt = runtime();
    seed(&rt); // 7 keys + 3 clicks + 1 scroll, all unflushed
    assert!(rt.data.read().has_pending_changes());
    let today = Local::now().format("%Y-%m-%d").to_string();
    let imported = json!({
        "records": { &today: { "a": 100u64 } }
    })
    .to_string();
    rt.import(&imported, ImportMode::Overwrite).unwrap();
    let live = rt.data.read().get_key_counts();
    assert_eq!(
        live.get("a"),
        Some(&100),
        "live view must equal the imported snapshot"
    );
    assert_eq!(
        live.len(),
        1,
        "no residue from the unflushed session may survive"
    );
    assert!(
        !rt.data.read().has_pending_changes(),
        "imported snapshot is the persisted truth"
    );
    // The saved database holds the imported day too.
    assert_eq!(rt.db.lock().get_stats_for_day(&today).get("a"), Some(&100));
    // And a fresh report does not resurrect the pre-import counts.
    let r = rt.report(&today, &today).unwrap();
    assert_eq!(r["current"]["totals"]["total"], 100);
}

#[test]
fn partial_import_failure_reloads_snapshot_from_database() {
    let today = Local::now().format("%Y-%m-%d").to_string();
    let mut db = Database::new(":memory:");
    db.upsert_daily_summary(&today, 500, 400).unwrap();
    let rt = runtime_with_db(db);
    seed(&rt);
    rt.flush().unwrap();

    // Fail the activity stage after day-stats and metadata have already
    // been written to the database.
    rt.activity.lock().block_writes_for_test();
    let minute = Utc::now().timestamp().div_euclid(60) * 60;
    let imported = json!({
        "schema": "flowdesk-desktop/v1",
        "legacy": { "records": { &today: { "a": 100u64 } } },
        "metadata": [{
            "date": &today,
            "peak_kps": 5u64,
            "peak_cps": 4u64,
            "apps": { "test.exe": [3u64, 2u64] }
        }],
        "activity": [{
            "minute": minute,
            "date": &today,
            "app": "test.exe",
            "keys": 9,
            "clicks": 0,
            "scrolls": 0,
            "active_mask": 1
        }]
    })
    .to_string();
    rt.import(&imported, ImportMode::Overwrite)
        .expect_err("activity store is blocked");
    assert!(!rt.data.read().paused, "previous paused state restored");
    let live = rt.data.read().get_key_counts();
    assert_eq!(live.get("a"), Some(&100));
    assert_eq!(live.len(), 1, "snapshot must match committed DB rows");
    {
        let db = rt.db.lock();
        assert_eq!(db.get_daily_summary(&today), Some((5, 4)));
        assert_eq!(
            db.get_daily_app_stats_range(&today, &today).get("test.exe"),
            Some(&(3, 2))
        );
    }

    // Unblock and add a live event: flushing must preserve the imported
    // rows instead of replaying the pre-import snapshot (a=7 + clicks).
    rt.activity.lock().unblock_writes_for_test();
    rt.data.write().record_event(
        "a",
        crate::data::EventKind::Keyboard,
        &std::sync::Arc::from("test.exe"),
    );
    rt.flush().unwrap();
    assert_eq!(
        rt.db.lock().get_stats_for_day(&today).get("a"),
        Some(&101)
    );
    let report = rt.report(&today, &today).unwrap();
    assert_eq!(report["current"]["totals"]["total"], 101);
}

#[test]
fn merge_import_retry_after_activity_failure_applies_once() {
    let rt = runtime();
    let today = Local::now().format("%Y-%m-%d").to_string();
    let minute = Utc::now().timestamp().div_euclid(60) * 60;
    let backup = json!({
        "schema": "flowdesk-desktop/v1",
        "legacy": { "records": { &today: { "a": 100u64 } } },
        "metadata": [{
            "date": &today,
            "peak_kps": 50u64,
            "peak_cps": 40u64,
            "apps": { "test.exe": [3u64, 2u64] }
        }],
        "activity": [{
            "minute": minute,
            "date": &today,
            "app": "test.exe",
            "keys": 9,
            "clicks": 2,
            "scrolls": 1,
            "active_mask": 1
        }],
        "foreground": [{ "date": &today, "app": "test.exe", "seconds": 30u64 }]
    })
    .to_string();

    rt.activity.lock().block_writes_for_test();
    assert!(rt.import(&backup, ImportMode::Merge).is_err());
    // Day stats and metadata committed before activity failed.
    assert_eq!(rt.data.read().get_key_counts().get("a"), Some(&100));
    rt.activity.lock().unblock_writes_for_test();

    rt.import(&backup, ImportMode::Merge).unwrap();
    {
        let db = rt.db.lock();
        assert_eq!(db.get_stats_for_day(&today).get("a"), Some(&100));
        assert_eq!(
            db.get_daily_app_stats_range(&today, &today).get("test.exe"),
            Some(&(3, 2))
        );
        assert_eq!(db.get_daily_summary(&today), Some((50, 40)));
    }
    let report = rt.report(&today, &today).unwrap();
    assert_eq!(report["current"]["activity"]["apps"][0]["keys"], 9);
    let fg = rt.foreground.snapshot().unwrap();
    assert_eq!(fg.len(), 1);
    assert_eq!(fg[0].seconds, 30);
}

#[test]
fn merge_import_retry_after_foreground_failure_applies_once() {
    let rt = runtime();
    let today = Local::now().format("%Y-%m-%d").to_string();
    let minute = Utc::now().timestamp().div_euclid(60) * 60;
    let backup = json!({
        "schema": "flowdesk-desktop/v1",
        "legacy": { "records": { &today: { "a": 100u64 } } },
        "metadata": [{
            "date": &today,
            "peak_kps": 50u64,
            "peak_cps": 40u64,
            "apps": { "test.exe": [3u64, 2u64] }
        }],
        "activity": [{
            "minute": minute,
            "date": &today,
            "app": "test.exe",
            "keys": 9,
            "clicks": 2,
            "scrolls": 1,
            "active_mask": 1
        }],
        "foreground": [{ "date": &today, "app": "test.exe", "seconds": 30u64 }]
    })
    .to_string();

    rt.foreground.block_writes_for_test();
    assert!(rt.import(&backup, ImportMode::Merge).is_err());
    rt.foreground.unblock_writes_for_test();

    rt.import(&backup, ImportMode::Merge).unwrap();
    {
        let db = rt.db.lock();
        assert_eq!(db.get_stats_for_day(&today).get("a"), Some(&100));
        assert_eq!(
            db.get_daily_app_stats_range(&today, &today).get("test.exe"),
            Some(&(3, 2))
        );
    }
    let report = rt.report(&today, &today).unwrap();
    assert_eq!(
        report["current"]["activity"]["apps"][0]["keys"], 9,
        "activity must not be re-applied on retry"
    );
    let fg = rt.foreground.snapshot().unwrap();
    assert_eq!(fg.len(), 1);
    assert_eq!(fg[0].seconds, 30);
}

#[test]
fn merge_import_same_backup_twice_applies_twice() {
    let rt = runtime();
    let today = Local::now().format("%Y-%m-%d").to_string();
    let backup = json!({
        "schema": "flowdesk-desktop/v1",
        "legacy": { "records": { &today: { "a": 100u64 } } },
        "metadata": [{
            "date": &today,
            "peak_kps": 50u64,
            "peak_cps": 40u64,
            "apps": { "test.exe": [3u64, 2u64] }
        }],
        "activity": []
    })
    .to_string();
    rt.import(&backup, ImportMode::Merge).unwrap();
    rt.import(&backup, ImportMode::Merge).unwrap();
    let db = rt.db.lock();
    assert_eq!(db.get_stats_for_day(&today).get("a"), Some(&200));
    assert_eq!(
        db.get_daily_app_stats_range(&today, &today).get("test.exe"),
        Some(&(6, 4))
    );
}

#[test]
fn network_backup_field_roundtrips_and_old_backups_keep_traffic() {
    let rt = runtime();
    let today = Local::now().format("%Y-%m-%d").to_string();
    let backup = json!({
        "schema": "flowdesk-desktop/v1",
        "legacy": {"records": {}},
        "activity": [],
        "metadata": [],
        "foreground": [],
        "network": [
            {"date": today.clone(), "up_bytes": 123, "down_bytes": 456},
            {"date": "2020-01-02", "up_bytes": 1, "down_bytes": 2}
        ]
    })
    .to_string();
    rt.import(&backup, ImportMode::Overwrite).unwrap();
    let report = rt.network_report(&today, &today).unwrap();
    assert_eq!(report["today"]["up_bytes"], 123);
    assert_eq!(report["today"]["down_bytes"], 456);
    let exported: Value = serde_json::from_str(&rt.export().unwrap()).unwrap();
    assert_eq!(
        exported["network"],
        json!([
            {"date": "2020-01-02", "up_bytes": 1, "down_bytes": 2},
            {"date": today.clone(), "up_bytes": 123, "down_bytes": 456}
        ])
    );

    // Old backups without a network field keep collected traffic.
    let old = json!({
        "schema": "flowdesk-desktop/v1",
        "legacy": {"records": {}},
        "activity": [],
        "metadata": [],
        "foreground": []
    })
    .to_string();
    rt.import(&old, ImportMode::Overwrite).unwrap();
    assert_eq!(
        rt.network_report(&today, &today).unwrap()["today"]["up_bytes"],
        123
    );

    // Duplicate/invalid network rows are rejected before any stage runs.
    let bad = json!({
        "schema": "flowdesk-desktop/v1",
        "legacy": {"records": {}},
        "activity": [],
        "metadata": [],
        "network": [
            {"date": "2020-01-02", "up_bytes": 1, "down_bytes": 2},
            {"date": "2020-01-02", "up_bytes": 3, "down_bytes": 4}
        ]
    })
    .to_string();
    assert!(rt.import(&bad, ImportMode::Overwrite).is_err());
    assert_eq!(
        rt.network_report(&today, &today).unwrap()["today"]["up_bytes"],
        123
    );
}

#[test]
fn import_reload_failure_keeps_previous_snapshot_and_pauses() {
    let today = Local::now().format("%Y-%m-%d").to_string();
    let path = std::env::temp_dir().join(format!(
        "flowdesk-import-reload-{}-{}.sqlite",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let path_str = path.to_string_lossy().to_string();
    let mut db = Database::new(&path_str);
    db.upsert_day_stats(&today, &HashMap::from([("a".to_string(), 1u64)]))
        .unwrap();
    let rt = runtime_with_db(db);
    assert_eq!(rt.data.read().get_key_counts().get("a"), Some(&1));

    // Corrupt today's row after the snapshot was loaded so the import
    // itself can commit another date, but the post-import reload fails.
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute(
            "UPDATE daily_stats SET c41 = 'broken' WHERE date = ?1",
            [&today],
        )
        .unwrap();
    }
    let imported = json!({
        "records": { "2024-01-02": { "a": 5u64 } }
    })
    .to_string();
    let err = rt
        .import(&imported, ImportMode::Merge)
        .expect_err("corrupt today row must fail the reload");
    assert!(err.contains("重新加载今日统计失败"), "{err}");

    // The committed import stays in the database, today's row was not
    // overwritten and the previous in-memory snapshot remains paused
    // instead of being swapped for an empty base.
    let conn = rusqlite::Connection::open(&path).unwrap();
    let imported_a: i64 = conn
        .query_row(
            "SELECT c41 FROM daily_stats WHERE date = '2024-01-02'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(imported_a, 5);
    let today_a: String = conn
        .query_row(
            "SELECT c41 FROM daily_stats WHERE date = ?1",
            [&today],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(today_a, "broken");
    drop(conn);
    assert_eq!(rt.data.read().get_key_counts().get("a"), Some(&1));
    assert!(rt.data.read().paused);

    drop(rt);
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("sqlite-wal"));
    let _ = std::fs::remove_file(path.with_extension("sqlite-shm"));
}

#[test]
fn invalid_foreground_import_is_rejected_before_any_stage_or_session_change() {
    let day = "2000-01-10".to_string();
    let minute = 947_462_400i64;
    let rt = runtime();
    let base = crate::foreground_time::now_secs() - 10;
    rt.foreground
        .on_focus_change(Arc::from("code.exe"), 0, base)
        .unwrap();
    let backup_with_foreground = |foreground: Value| {
        json!({
            "schema": "flowdesk-desktop/v1",
            "legacy": { "records": { &day: { "a": 50u64 } } },
            "metadata": [{
                "date": &day,
                "peak_kps": 5u64,
                "peak_cps": 4u64,
                "apps": { "test.exe": [3u64, 2u64] }
            }],
            "activity": [{
                "minute": minute,
                "date": &day,
                "app": "test.exe",
                "keys": 9,
                "clicks": 0,
                "scrolls": 0,
                "active_mask": 1
            }],
            "foreground": foreground
        })
        .to_string()
    };
    let duplicate = backup_with_foreground(json!([
        { "date": &day, "app": "dupe.exe", "seconds": 30u64 },
        { "date": &day, "app": "dupe.exe", "seconds": 40u64 }
    ]));
    let err = rt
        .import(&duplicate, ImportMode::Overwrite)
        .expect_err("duplicate foreground rows must be rejected");
    assert!(err.contains("重复"), "{err}");
    assert!(!rt.data.read().paused);
    {
        let db = rt.db.lock();
        assert!(db.get_stats_for_day(&day).is_empty());
        assert_eq!(db.get_daily_summary(&day), None);
        assert!(db.get_daily_app_stats_range(&day, &day).is_empty());
    }
    assert!(rt.foreground.snapshot().unwrap().is_empty());
    assert!(rt.activity.lock().range(&day, &day).unwrap().is_empty());
    assert_eq!(
        rt.foreground.open_session_for_test(),
        Some(("code.exe".to_string(), base))
    );

    let invalid_date = backup_with_foreground(json!([
        { "date": "2000-13-40", "app": "code.exe", "seconds": 30u64 }
    ]));
    assert!(rt
        .import(&invalid_date, ImportMode::Overwrite)
        .is_err());
    assert!(!rt.data.read().paused);
    assert_eq!(
        rt.foreground.open_session_for_test(),
        Some(("code.exe".to_string(), base))
    );

    let corrected = backup_with_foreground(json!([
        { "date": &day, "app": "code.exe", "seconds": 40u64 },
        { "date": &day, "app": "chrome.exe", "seconds": 60u64 }
    ]));
    rt.import(&corrected, ImportMode::Overwrite).unwrap();
    assert_eq!(rt.foreground.open_session_for_test(), None);
    {
        let db = rt.db.lock();
        assert_eq!(db.get_stats_for_day(&day).get("a"), Some(&50));
        assert_eq!(db.get_daily_summary(&day), Some((5, 4)));
        assert_eq!(
            db.get_daily_app_stats_range(&day, &day).get("test.exe"),
            Some(&(3, 2))
        );
    }
    let fg_rows: HashMap<String, u64> = rt
        .foreground
        .snapshot()
        .unwrap()
        .into_iter()
        .filter(|r| r.date.as_str() == day.as_str())
        .map(|r| (r.app, r.seconds))
        .collect();
    assert_eq!(fg_rows.get("code.exe"), Some(&40));
    assert_eq!(fg_rows.get("chrome.exe"), Some(&60));
    assert!(!rt.activity.lock().range(&day, &day).unwrap().is_empty());
    let report = rt.report(&day, &day).unwrap();
    assert_eq!(report["current"]["counts"]["a"], 50);
    assert_eq!(report["current"]["activity"]["apps"][0]["keys"], 9);
}

#[test]
fn overwrite_import_replaces_activity_for_every_covered_date() {
    use chrono::TimeZone;
    let minute = Local
        .with_ymd_and_hms(2000, 1, 10, 12, 0, 0)
        .single()
        .unwrap()
        .timestamp()
        .div_euclid(60)
        * 60;
    let day = Local
        .timestamp_opt(minute, 0)
        .single()
        .unwrap()
        .format("%Y-%m-%d")
        .to_string();
    let meta_only_day = "2000-01-11";
    let fg_day = "2000-01-12";
    let rt = runtime();
    {
        let mut activity = rt.activity.lock();
        activity
            .replace_import(&[
                analytics::Bucket {
                    minute,
                    date: day.clone(),
                    app: "a.exe".into(),
                    keys: 5,
                    clicks: 0,
                    scrolls: 0,
                    active_mask: 1,
                },
                analytics::Bucket {
                    minute: minute + 60,
                    date: day.clone(),
                    app: "b.exe".into(),
                    keys: 20,
                    clicks: 0,
                    scrolls: 0,
                    active_mask: 1,
                },
                analytics::Bucket {
                    minute: minute + 86_400,
                    date: meta_only_day.into(),
                    app: "stale-meta.exe".into(),
                    keys: 1,
                    clicks: 0,
                    scrolls: 0,
                    active_mask: 1,
                },
                analytics::Bucket {
                    minute: minute + 172_800,
                    date: fg_day.into(),
                    app: "stale-fg.exe".into(),
                    keys: 1,
                    clicks: 0,
                    scrolls: 0,
                    active_mask: 1,
                },
            ])
            .unwrap();
    }
    let backup = json!({
        "schema": "flowdesk-desktop/v1",
        "legacy": { "records": { &day: { "a": 5u64 } } },
        "metadata": [
            {
                "date": &day,
                "peak_kps": 1u64,
                "peak_cps": 0u64,
                "apps": { "a.exe": [5u64, 0u64] }
            },
            {
                "date": meta_only_day,
                "peak_kps": 0u64,
                "peak_cps": 0u64,
                "apps": {}
            }
        ],
        "activity": [{
            "minute": minute,
            "date": &day,
            "app": "a.exe",
            "keys": 5,
            "clicks": 0,
            "scrolls": 0,
            "active_mask": 1
        }],
        "foreground": [{ "date": fg_day, "app": "fg.exe", "seconds": 10u64 }]
    })
    .to_string();
    rt.import(&backup, ImportMode::Overwrite).unwrap();
    let rows = rt.activity.lock().range(&day, &day).unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].app, "a.exe");
    assert_eq!(rows[0].keys, 5);
    assert!(rt
        .activity
        .lock()
        .range(meta_only_day, meta_only_day)
        .unwrap()
        .is_empty());
    assert!(rt
        .activity
        .lock()
        .range(fg_day, fg_day)
        .unwrap()
        .is_empty());
    let report = rt.report(&day, &day).unwrap();
    assert_eq!(report["current"]["counts"]["a"], 5);
    let apps = report["current"]["activity"]["apps"].as_array().unwrap();
    assert_eq!(apps.len(), 1, "{apps:?}");
    assert_eq!(apps[0]["app"], "a.exe");
    assert_eq!(apps[0]["keys"], 5);
    // Repeating the identical overwrite is idempotent.
    rt.import(&backup, ImportMode::Overwrite).unwrap();
    let rows = rt.activity.lock().range(&day, &day).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].keys, 5);
}

#[test]
fn merge_import_remote_partial_day_stats_failure_keeps_pending_intent() {
    use crate::database::tests::{database_with_fake_backends, FakeBackend};
    use crate::database::BackendType;

    let dir = config_test_dir("merge-remote-partial");
    let primary = FakeBackend::new(BackendType::MongoDb);
    let fallback = FakeBackend::new(BackendType::Sqlite);
    let mut rt = runtime_with_db(database_with_fake_backends(primary.clone(), fallback));
    rt.data_dir = dir.clone();
    let day1 = "2025-01-01";
    let day2 = "2025-01-02";
    primary.seed_day(day1, HashMap::from([("a".into(), 10)]), None, HashMap::new());
    primary.set_fail_write(day2, true);
    let backup = json!({
        "schema": "flowdesk-desktop/v1",
        "legacy": { "records": { day1: { "a": 5u64 }, day2: { "a": 7u64 } } },
        "metadata": [],
        "activity": []
    })
    .to_string();

    rt.import(&backup, ImportMode::Merge)
        .expect_err("second date fails after the first date committed");
    assert_eq!(
        primary.day(day1).get("a"),
        Some(&15),
        "the first date was already merged on the remote primary"
    );
    assert!(!primary.has_day(day2));
    let journal_path = dir.join("import_journal.json");
    let on_disk: ImportJournal =
        serde_json::from_str(&std::fs::read_to_string(&journal_path).unwrap()).unwrap();
    assert_eq!(on_disk.pending_stage.as_deref(), Some("day_stats"));
    assert!(!on_disk.import_id.is_empty());

    // Retrying the same Merge must be refused before touching the remote
    // primary, because its first date has already been merged once.
    primary.set_fail_write(day2, false);
    let err = rt
        .import(&backup, ImportMode::Merge)
        .expect_err("a partially committed Merge requires Overwrite");
    assert!(err.contains("Overwrite") || err.contains("覆盖"), "{err}");
    assert_eq!(primary.day(day1).get("a"), Some(&15));
    assert!(!primary.has_day(day2));

    rt.db.lock().clear_remote_backoff_for_test();
    rt.import(&backup, ImportMode::Overwrite).unwrap();
    assert_eq!(primary.day(day1).get("a"), Some(&5));
    assert_eq!(primary.day(day2).get("a"), Some(&7));
    assert!(!journal_path.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn merge_import_metadata_retry_reuses_app_stats_op_id() {
    use crate::database::tests::{database_with_fake_backends, FakeBackend};
    use crate::database::{BackendType, DatabaseBackend};

    let dir = config_test_dir("merge-metadata-op-id");
    let primary = FakeBackend::new(BackendType::MongoDb);
    let fallback = FakeBackend::new(BackendType::Sqlite);
    let mut rt = runtime_with_db(database_with_fake_backends(
        primary.clone(),
        fallback.clone(),
    ));
    rt.data_dir = dir.clone();
    let day = "2025-01-03";
    let backup = json!({
        "schema": "flowdesk-desktop/v1",
        "legacy": { "records": {} },
        "metadata": [{
            "date": day,
            "peak_kps": 50u64,
            "peak_cps": 40u64,
            "apps": { "test.exe": [3u64, 2u64] }
        }],
        "activity": []
    })
    .to_string();

    // The remote applies the app-stats Merge but reports an error; the
    // fallback is also unavailable, so the stage fails after committing.
    fallback.set_fail_all_writes(true);
    primary.set_fail_import_app_after_apply(true);
    rt.import(&backup, ImportMode::Merge)
        .expect_err("ambiguous app-stats failure");
    assert_eq!(
        primary
            .get_daily_app_stats_range(day, day)
            .unwrap()
            .get("test.exe"),
        Some(&(3, 2))
    );
    let journal_path = dir.join("import_journal.json");
    let on_disk: ImportJournal =
        serde_json::from_str(&std::fs::read_to_string(&journal_path).unwrap()).unwrap();
    assert!(
        on_disk.pending_stage.is_none(),
        "idempotent metadata stage can retry from the journal"
    );
    assert!(on_disk.completed.iter().any(|stage| stage == "day_stats"));

    primary.set_fail_import_app_after_apply(false);
    fallback.set_fail_all_writes(false);
    rt.db.lock().clear_remote_backoff_for_test();
    rt.import(&backup, ImportMode::Merge).unwrap();
    assert_eq!(
        primary
            .get_daily_app_stats_range(day, day)
            .unwrap()
            .get("test.exe"),
        Some(&(3, 2)),
        "retry must reuse the journal import id and not merge app stats twice"
    );
    assert_eq!(primary.get_daily_summary(day).unwrap(), Some((50, 40)));
    assert!(!journal_path.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn local_import_failure_does_not_leave_pending_intent() {
    use crate::database::tests::{database_with_fake_backends, FakeBackend};
    use crate::database::BackendType;

    let dir = config_test_dir("merge-local-failure");
    let primary = FakeBackend::new(BackendType::MongoDb);
    let fallback = FakeBackend::new(BackendType::Sqlite);
    let mut rt = runtime_with_db(database_with_fake_backends(primary.clone(), fallback));
    rt.data_dir = dir.clone();
    let day = "2025-01-04";
    let backup = json!({
        "schema": "flowdesk-desktop/v1",
        "legacy": { "records": { day: { "a": 4u64 } } },
        "metadata": [],
        "activity": []
    })
    .to_string();
    primary.set_fail_import(true);
    rt.import(&backup, ImportMode::Merge)
        .expect_err("local validation failure");
    let journal_path = dir.join("import_journal.json");
    let on_disk: ImportJournal =
        serde_json::from_str(&std::fs::read_to_string(&journal_path).unwrap()).unwrap();
    assert!(
        on_disk.pending_stage.is_none(),
        "a locally rejected import never wrote any date"
    );

    primary.set_fail_import(false);
    rt.import(&backup, ImportMode::Merge).unwrap();
    assert_eq!(primary.day(day).get("a"), Some(&4));
    assert!(!journal_path.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn import_acquires_operation_before_pausing_or_writing_journal() {
    let dir = config_test_dir("import-operation-order");
    let mut rt = runtime();
    rt.data_dir = dir.clone();
    let rt = Arc::new(rt);
    let today = Local::now().format("%Y-%m-%d").to_string();
    let backup = json!({
        "schema": "flowdesk-desktop/v1",
        "legacy": { "records": { &today: { "a": 1u64 } } },
        "metadata": [],
        "activity": []
    })
    .to_string();
    let guard = rt.operation.lock();
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let worker = rt.clone();
    let worker_backup = backup.clone();
    let handle = std::thread::spawn(move || {
        started_tx.send(()).unwrap();
        worker.import(&worker_backup, ImportMode::Merge)
    });
    started_rx.recv().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(30));
    assert!(
        !rt.data.read().paused,
        "import must not pause before holding the operation lock"
    );
    assert!(
        !dir.join("import_journal.json").exists(),
        "import must not write the journal before holding the operation lock"
    );
    drop(guard);
    handle.join().unwrap().unwrap();
    assert!(!rt.data.read().paused);
    assert_eq!(rt.db.lock().get_stats_for_day(&today).get("a"), Some(&1));
    assert!(!dir.join("import_journal.json").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn successful_import_notifies_change_watchers_and_wakes_network() {
    let rt = runtime();
    let _ = rt.network.take_wake_for_test();
    let mut rx = rt.change_receiver();
    rx.borrow_and_update();
    rt.import(
        r#"{"records":{"2026-01-03":{"a":10}}}"#,
        ImportMode::Overwrite,
    )
    .unwrap();
    assert!(
        rx.has_changed().unwrap(),
        "successful import must notify subscribers after swapping the snapshot"
    );
    assert!(
        rt.network.take_wake_for_test(),
        "successful import must wake the network sampler"
    );
    assert!(!rt.data.read().paused);
}

#[test]
fn failed_import_notifies_change_watchers_and_wakes_network() {
    let rt = runtime();
    let today = Local::now().format("%Y-%m-%d").to_string();
    rt.flush().unwrap();
    let _ = rt.network.take_wake_for_test();
    let mut rx = rt.change_receiver();
    rx.borrow_and_update();
    rt.activity.lock().block_writes_for_test();
    let backup = json!({
        "schema": "flowdesk-desktop/v1",
        "legacy": { "records": { &today: { "a": 100u64 } } },
        "metadata": [],
        "activity": [{
            "minute": 60,
            "date": &today,
            "app": "test.exe",
            "keys": 1,
            "clicks": 0,
            "scrolls": 0,
            "active_mask": 1
        }]
    })
    .to_string();
    assert!(rt.import(&backup, ImportMode::Overwrite).is_err());
    rt.activity.lock().unblock_writes_for_test();
    assert!(
        rx.has_changed().unwrap(),
        "failed import must still notify subscribers"
    );
    assert!(
        rt.network.take_wake_for_test(),
        "failed import must wake the network sampler"
    );
    assert!(!rt.data.read().paused, "previous paused state restored");
}

#[test]
fn non_canonical_backup_dates_are_rejected_before_writing() {
    let rt = runtime();
    for bad in ["2026-1-5", "2026- 1-05", "+2026-01-05", "2026-02-30"] {
        let metadata = json!({
            "schema": "flowdesk-desktop/v1",
            "legacy": { "records": {} },
            "metadata": [{ "date": bad, "peak_kps": 1u64, "peak_cps": 1u64, "apps": {} }],
            "activity": []
        })
        .to_string();
        let err = rt.import(&metadata, ImportMode::Merge).unwrap_err();
        assert!(err.contains("日统计日期无效"), "{bad}: {err}");

        let activity = json!({
            "schema": "flowdesk-desktop/v1",
            "legacy": { "records": {} },
            "metadata": [],
            "activity": [{
                "minute": 0, "date": bad, "app": "a.exe",
                "keys": 1u64, "clicks": 1u64, "scrolls": 1u64, "active_mask": 1u64
            }]
        })
        .to_string();
        let err = rt.import(&activity, ImportMode::Merge).unwrap_err();
        assert!(err.contains("活动记录格式无效"), "{bad}: {err}");

        let foreground = json!({
            "schema": "flowdesk-desktop/v1",
            "legacy": { "records": {} },
            "metadata": [],
            "activity": [],
            "foreground": [{ "date": bad, "app": "a.exe", "seconds": 1u64 }]
        })
        .to_string();
        let err = rt.import(&foreground, ImportMode::Merge).unwrap_err();
        assert!(err.contains("前台时长记录日期无效"), "{bad}: {err}");

        let network = json!({
            "schema": "flowdesk-desktop/v1",
            "legacy": { "records": {} },
            "metadata": [],
            "activity": [],
            "network": [{ "date": bad, "up_bytes": 1u64, "down_bytes": 2u64 }]
        })
        .to_string();
        let err = rt.import(&network, ImportMode::Merge).unwrap_err();
        assert!(err.contains("网络流量记录日期无效"), "{bad}: {err}");
    }
    assert!(rt
        .db
        .lock()
        .get_stats_for_day("2026-01-05")
        .is_empty());
    assert!(rt
        .db
        .lock()
        .get_stats_for_day("2026-01-01")
        .is_empty());
}
