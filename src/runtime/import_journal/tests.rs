use super::*;

use crate::runtime::tests::*;

#[test]
fn import_journal_survives_restart_and_clears_after_success() {
    let base = std::env::temp_dir().join(format!(
        "flowdesk-import-journal-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&base).unwrap();
    let db_path = base.join("monitor.sqlite");
    let db_path_str = db_path.to_string_lossy().to_string();
    let journal_path = base.join("import_journal.json");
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

    {
        let mut rt = runtime_with_db(Database::new(&db_path_str));
        rt.data_dir = base.clone();
        rt.activity.lock().block_writes_for_test();
        assert!(rt.import(&backup, ImportMode::Merge).is_err());
        assert!(journal_path.exists(), "failed import must leave a journal");
    }
    let mut rt = runtime_with_db(Database::new(&db_path_str));
    rt.data_dir = base.clone();
    assert_eq!(rt.data.read().get_key_counts().get("a"), Some(&100));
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
    assert_eq!(report["current"]["activity"]["apps"][0]["keys"], 9);
    let fg = rt.foreground.snapshot().unwrap();
    assert_eq!(fg.len(), 1);
    assert_eq!(fg[0].seconds, 30);
    assert!(
        !journal_path.exists(),
        "successful import must clear the journal"
    );

    drop(rt);
    let _ = std::fs::remove_file(&db_path);
    let _ = std::fs::remove_file(base.join("monitor.sqlite-wal"));
    let _ = std::fs::remove_file(base.join("monitor.sqlite-shm"));
    let _ = std::fs::remove_file(&journal_path);
    let _ = std::fs::remove_dir(&base);
}

#[test]
fn merge_import_with_unconfirmed_stage_requires_overwrite_after_restart() {
    let base = std::env::temp_dir().join(format!(
        "flowdesk-merge-pending-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&base).unwrap();
    let db_path = base.join("monitor.sqlite");
    let db_path_str = db_path.to_string_lossy().to_string();
    let journal_path = base.join("import_journal.json");
    let day = "2000-01-10".to_string();
    let minute = 947_462_400i64;
    let backup = json!({
        "schema": "flowdesk-desktop/v1",
        "legacy": { "records": { &day: { "a": 100u64 } } },
        "metadata": [{
            "date": &day,
            "peak_kps": 50u64,
            "peak_cps": 40u64,
            "apps": { "test.exe": [3u64, 2u64] }
        }],
        "activity": [{
            "minute": minute,
            "date": &day,
            "app": "test.exe",
            "keys": 9,
            "clicks": 2,
            "scrolls": 1,
            "active_mask": 1
        }],
        "foreground": [{ "date": &day, "app": "test.exe", "seconds": 30u64 }]
    })
    .to_string();
    {
        let mut rt = runtime_with_db(Database::new(&db_path_str));
        rt.data_dir = base.clone();
        *rt.journal_completion_failure.lock() = Some("day_stats".into());
        let err = rt
            .import(&backup, ImportMode::Merge)
            .expect_err("injected completion-journal failure");
        assert!(err.contains("写入导入日志失败"), "{err}");
        assert_eq!(rt.db.lock().get_stats_for_day(&day).get("a"), Some(&100));
        let on_disk: ImportJournal = serde_json::from_str(
            &std::fs::read_to_string(&journal_path).unwrap(),
        )
        .unwrap();
        assert_eq!(on_disk.pending_stage.as_deref(), Some("day_stats"));
        assert!(on_disk.completed.is_empty());
        let memory = (*rt.import_journal.lock()).clone().unwrap();
        assert!(memory.is_done("day_stats"));
        assert!(memory.pending_stage.is_none());
    }
    {
        let mut rt = runtime_with_db(Database::new(&db_path_str));
        rt.data_dir = base.clone();
        let err = rt
            .import(&backup, ImportMode::Merge)
            .expect_err("unconfirmed stage must block automatic Merge retry");
        assert!(err.contains("Overwrite") || err.contains("覆盖"), "{err}");
        assert_eq!(rt.db.lock().get_stats_for_day(&day).get("a"), Some(&100));
        assert_eq!(rt.db.lock().get_daily_summary(&day), None);
        assert!(rt
            .foreground
            .snapshot()
            .unwrap()
            .iter()
            .all(|r| r.date.as_str() != day.as_str()));
        assert!(rt.activity.lock().range(&day, &day).unwrap().is_empty());

        rt.import(&backup, ImportMode::Overwrite).unwrap();
        assert!(!journal_path.exists());
        {
            let db = rt.db.lock();
            assert_eq!(db.get_stats_for_day(&day).get("a"), Some(&100));
            assert_eq!(db.get_daily_summary(&day), Some((50, 40)));
            assert_eq!(
                db.get_daily_app_stats_range(&day, &day).get("test.exe"),
                Some(&(3, 2))
            );
        }
        let report = rt.report(&day, &day).unwrap();
        assert_eq!(report["current"]["counts"]["a"], 100);
        assert_eq!(report["current"]["activity"]["apps"][0]["keys"], 9);
        let fg = rt.foreground.snapshot().unwrap();
        assert_eq!(
            fg.iter()
                .filter(|r| r.date.as_str() == day.as_str())
                .map(|r| r.seconds)
                .sum::<u64>(),
            30
        );

        rt.import(&backup, ImportMode::Overwrite).unwrap();
        {
            let db = rt.db.lock();
            assert_eq!(db.get_stats_for_day(&day).get("a"), Some(&100));
            assert_eq!(db.get_daily_summary(&day), Some((50, 40)));
            assert_eq!(
                db.get_daily_app_stats_range(&day, &day).get("test.exe"),
                Some(&(3, 2))
            );
        }
        let report = rt.report(&day, &day).unwrap();
        assert_eq!(report["current"]["counts"]["a"], 100);
        assert_eq!(report["current"]["activity"]["apps"][0]["keys"], 9);
        let fg = rt.foreground.snapshot().unwrap();
        assert_eq!(
            fg.iter()
                .filter(|r| r.date.as_str() == day.as_str())
                .map(|r| r.seconds)
                .sum::<u64>(),
            30
        );
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn import_journal_write_failure_preserves_previous_checkpoint() {
    let base = std::env::temp_dir().join(format!(
        "flowdesk-journal-atomic-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&base).unwrap();
    let path = base.join("import_journal.json");
    let old = ImportJournal {
        signature: "old".into(),
        mode: "merge".into(),
        completed: vec!["day_stats".into()],
        pending_stage: None,
        import_id: "old-import".into(),
    };
    Runtime::persist_import_journal_at(Some(&path), Some(&old)).unwrap();
    let old_text = std::fs::read_to_string(&path).unwrap();
    let tmp = path.with_extension("json.tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let next = ImportJournal {
        signature: "new".into(),
        mode: "merge".into(),
        completed: Vec::new(),
        pending_stage: Some("day_stats".into()),
        import_id: "new-import".into(),
    };
    let err = Runtime::persist_import_journal_at(Some(&path), Some(&next)).unwrap_err();
    assert!(err.contains("写入导入日志失败"), "{err}");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        old_text,
        "failed write must leave the previous checkpoint intact"
    );
    std::fs::remove_dir_all(&tmp).unwrap();
    Runtime::persist_import_journal_at(Some(&path), Some(&next)).unwrap();
    assert!(!tmp.exists(), "atomic replace must not leave the temp file");
    let parsed: ImportJournal =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(parsed.signature, "new");
    assert_eq!(parsed.pending_stage.as_deref(), Some("day_stats"));
    Runtime::persist_import_journal_at(Some(&path), None).unwrap();
    assert!(!path.exists());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn failed_journal_clear_is_reported_and_retried_without_reapplying() {
    let base = std::env::temp_dir().join(format!(
        "flowdesk-journal-clear-failure-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&base).unwrap();
    let db_path = base.join("monitor.sqlite");
    let db_path_str = db_path.to_string_lossy().to_string();
    let journal_path = base.join("import_journal.json");
    let day = "2000-01-11".to_string();
    let backup = json!({
        "schema": "flowdesk-desktop/v1",
        "legacy": { "records": { &day: { "a": 100u64 } } },
        "metadata": [],
        "activity": []
    })
    .to_string();

    let mut rt = runtime_with_db(Database::new(&db_path_str));
    rt.data_dir = base.clone();
    super::fail_next_journal_clear_for_test();
    let err = rt
        .import(&backup, ImportMode::Merge)
        .expect_err("failed journal clear must not report success");
    assert!(err.contains("清除导入日志失败"), "{err}");
    assert!(journal_path.exists(), "completed journal must remain on disk");
    assert_eq!(rt.db.lock().get_stats_for_day(&day).get("a"), Some(&100));
    assert!(rt.import_journal.lock().is_some());

    // Retrying the identical Merge removes the completed journal without
    // applying the already-committed stages a second time.
    rt.import(&backup, ImportMode::Merge).unwrap();
    assert!(!journal_path.exists());
    assert_eq!(rt.db.lock().get_stats_for_day(&day).get("a"), Some(&100));

    // Once genuinely cleared, a fresh identical Merge applies again.
    rt.import(&backup, ImportMode::Merge).unwrap();
    assert_eq!(rt.db.lock().get_stats_for_day(&day).get("a"), Some(&200));
    assert!(!journal_path.exists());

    // Overwrite also reports a failed clear and succeeds on retry instead of
    // silently skipping while the completed journal is still present.
    super::fail_next_journal_clear_for_test();
    let err = rt
        .import(&backup, ImportMode::Overwrite)
        .expect_err("failed overwrite journal clear must be reported");
    assert!(err.contains("清除导入日志失败"), "{err}");
    assert!(journal_path.exists());
    assert_eq!(rt.db.lock().get_stats_for_day(&day).get("a"), Some(&100));
    rt.import(&backup, ImportMode::Overwrite).unwrap();
    assert!(!journal_path.exists());
    assert_eq!(rt.db.lock().get_stats_for_day(&day).get("a"), Some(&100));

    drop(rt);
    let _ = std::fs::remove_dir_all(&base);
}
