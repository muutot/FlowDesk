use super::*;

#[test]
fn import_rebuilds_hourly_so_24h_chart_matches_daily() {
    let store = test_store();
    let snap = vec![UsageBackupRow {
        date: "2026-11-30".into(),
        app: "code.exe".into(),
        seconds: 90,
    }];
    store.replace_import(&snap).unwrap();
    let hours = store.report_by_hour("2026-11-30").unwrap();
    let hour_total: u64 = hours
        .iter()
        .flat_map(|h| h.categories.iter().map(|c| c.seconds))
        .sum();
    assert_eq!(hour_total, 90, "restored 24h chart must match daily total");
    // Repeated restore is idempotent (no double count).
    store.replace_import(&snap).unwrap();
    let hours = store.report_by_hour("2026-11-30").unwrap();
    let hour_total: u64 = hours
        .iter()
        .flat_map(|h| h.categories.iter().map(|c| c.seconds))
        .sum();
    assert_eq!(hour_total, 90);
}

#[test]
fn replace_import_only_touches_backup_dates_and_keeps_other_hourly_samples() {
    let store = test_store();
    let day1_epoch = Local
        .with_ymd_and_hms(2026, 1, 14, 15, 0, 0)
        .single()
        .unwrap()
        .timestamp();
    let day2_epoch = Local
        .with_ymd_and_hms(2026, 1, 15, 9, 0, 0)
        .single()
        .unwrap()
        .timestamp();
    store.add_at("code.exe", day1_epoch, 30).unwrap();
    store.add_at("chrome.exe", day2_epoch, 20).unwrap();
    let day1 = date_of(day1_epoch);
    let day2 = date_of(day2_epoch);
    let day1_hour = Local.timestamp_opt(day1_epoch, 0).single().unwrap().hour() as usize;

    let backup = vec![UsageBackupRow {
        date: day2.clone(),
        app: "code.exe".into(),
        seconds: 90,
    }];
    store.replace_import(&backup).unwrap();

    // Day outside the backup keeps its daily total and accurate hour.
    let day1_rows = store.report(&day1, &day1).unwrap();
    assert_eq!(day1_rows.len(), 1);
    assert_eq!(day1_rows[0].app, "code.exe");
    assert_eq!(day1_rows[0].seconds, 30);
    let day1_hours = store.report_by_hour(&day1).unwrap();
    assert_eq!(
        day1_hours.iter().flat_map(|h| h.categories.iter().map(|c| c.seconds)).sum::<u64>(),
        30
    );
    assert!(day1_hours[day1_hour]
        .categories
        .iter()
        .any(|c| c.seconds == 30));

    // Imported date is fully replaced (old chrome row disappears) and
    // its hourly rows are rebuilt from the backup inside the same tx.
    let day2_rows = store.report(&day2, &day2).unwrap();
    assert_eq!(day2_rows.len(), 1);
    assert_eq!(day2_rows[0].app, "code.exe");
    assert_eq!(day2_rows[0].seconds, 90);
    let day2_hours = store.report_by_hour(&day2).unwrap();
    assert_eq!(
        day2_hours.iter().flat_map(|h| h.categories.iter().map(|c| c.seconds)).sum::<u64>(),
        90
    );
    assert!(day2_hours[0].categories.iter().any(|c| c.seconds == 90));
}

#[test]
fn import_hourly_failure_rolls_back_daily_changes() {
    let store = test_store();
    store.add("code.exe", "2026-01-02", 60).unwrap();
    store
        .conn
        .lock()
        .execute_batch(
            "CREATE TRIGGER fail_hourly BEFORE INSERT ON hourly_usage
             WHEN NEW.process_name = 'boom.exe'
             BEGIN SELECT RAISE(ABORT, 'boom'); END;",
        )
        .unwrap();
    let backup = vec![UsageBackupRow {
        date: "2026-01-02".into(),
        app: "boom.exe".into(),
        seconds: 90,
    }];
    assert!(store.replace_import(&backup).is_err());
    let rows = store.report("2026-01-02", "2026-01-02").unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].app, "code.exe");
    assert_eq!(rows[0].seconds, 60);

    let merge = vec![UsageBackupRow {
        date: "2026-01-02".into(),
        app: "boom.exe".into(),
        seconds: 10,
    }];
    assert!(store.merge_import(&merge).is_err());
    let rows = store.report("2026-01-02", "2026-01-02").unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].app, "code.exe");
    assert_eq!(rows[0].seconds, 60);
    let hours: u64 = store
        .report_by_hour("2026-01-02")
        .unwrap()
        .iter()
        .flat_map(|h| h.categories.iter().map(|c| c.seconds))
        .sum();
    assert_eq!(hours, 0, "failed merge must not leave hourly rows behind");
}

#[test]
fn merge_import_adds_instead_of_replacing() {
    let store = test_store();
    store.add("code.exe", "2026-11-30", 60).unwrap();
    let backup = vec![UsageBackupRow {
        date: "2026-11-30".into(),
        app: "code.exe".into(),
        seconds: 40,
    }];
    store.merge_import(&backup).unwrap();
    let rows = store.report("2026-11-30", "2026-11-30").unwrap();
    assert_eq!(rows[0].seconds, 100, "merge must add 40 to existing 60");
    // overwrite should still replace
    store.replace_import(&backup).unwrap();
    let rows = store.report("2026-11-30", "2026-11-30").unwrap();
    assert_eq!(rows[0].seconds, 40, "overwrite must replace with 40");
}

#[test]
fn snapshot_and_import_roundtrip_preserves_date_and_app() {
    let store = test_store();
    store.add("code.exe", "2026-11-30", 60).unwrap();
    let snap = store.snapshot().unwrap();
    assert_eq!(snap.len(), 1);
    store.replace_import(&snap).unwrap();
    store.replace_import(&snap).unwrap(); // idempotent
    let rows = store.report("0001-01-01", "9999-12-31").unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].seconds, 60);
}

#[test]
fn import_fences_and_resets_open_session_before_restoring() {
    let sampler = test_sampler();
    let base = Local
        .with_ymd_and_hms(2026, 1, 15, 10, 0, 0)
        .single()
        .unwrap()
        .timestamp();
    let date = date_of(base);
    // A 30-second session is open when the user restores a backup whose
    // same date contains 60 seconds for another app.
    sampler
        .on_focus_change(Arc::from("code.exe"), 0, base)
        .unwrap();
    // Keep the 5s tick cadence so import does not treat the gap as sleep.
    sampler.tick(Some("code.exe"), 0, base + 10).unwrap();
    sampler.tick(Some("code.exe"), 0, base + 20).unwrap();
    let backup = vec![UsageBackupRow {
        date: date.clone(),
        app: "chrome.exe".into(),
        seconds: 60,
    }];
    sampler
        .import_at(&backup, crate::database::ImportMode::Overwrite, base + 30)
        .unwrap();
    // Finishing after the import must not seal the old session into the
    // freshly restored day (that used to report 60 + 90 = 150).
    sampler.finish_at(base + 90).unwrap();
    let rows = sampler.report(&date, &date).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].app, "chrome.exe");
    assert_eq!(rows[0].seconds, 60);

    // Merge keeps the sealed pre-import session and adds backup values.
    sampler
        .on_focus_change(Arc::from("code.exe"), 0, base + 100)
        .unwrap();
    sampler.tick(Some("code.exe"), 0, base + 110).unwrap();
    sampler.tick(Some("code.exe"), 0, base + 120).unwrap();
    let merge = vec![UsageBackupRow {
        date: date.clone(),
        app: "chrome.exe".into(),
        seconds: 40,
    }];
    sampler
        .import_at(&merge, crate::database::ImportMode::Merge, base + 130)
        .unwrap();
    sampler.finish_at(base + 200).unwrap();
    let rows = sampler.report(&date, &date).unwrap();
    let code = rows.iter().find(|r| r.app == "code.exe").unwrap();
    let chrome = rows.iter().find(|r| r.app == "chrome.exe").unwrap();
    assert_eq!(code.seconds, 30, "pre-import open session is sealed once");
    assert_eq!(chrome.seconds, 100, "merge adds 40 to the restored 60");
}

#[test]
fn overwrite_import_rejects_duplicate_and_invalid_rows() {
    let duplicate = vec![
        UsageBackupRow {
            date: "2000-01-10".into(),
            app: "dupe.exe".into(),
            seconds: 30,
        },
        UsageBackupRow {
            date: "2000-01-10".into(),
            app: "dupe.exe".into(),
            seconds: 40,
        },
    ];
    let err = UsageStore::validate_backup_rows(
        &duplicate,
        crate::database::ImportMode::Overwrite,
    )
    .unwrap_err();
    assert!(err.contains("重复"), "{err}");
    assert!(UsageStore::validate_backup_rows(
        &duplicate,
        crate::database::ImportMode::Merge
    )
    .is_ok());
    let invalid_app = vec![UsageBackupRow {
        date: "2000-01-10".into(),
        app: "   ".into(),
        seconds: 10,
    }];
    assert!(UsageStore::validate_backup_rows(
        &invalid_app,
        crate::database::ImportMode::Overwrite
    )
    .is_err());
    for bad in ["2000-13-40", "2000-1-5", "2000- 1-05", "+2000-01-05"] {
        let invalid_date = vec![UsageBackupRow {
            date: bad.into(),
            app: "code.exe".into(),
            seconds: 10,
        }];
        assert!(
            UsageStore::validate_backup_rows(
                &invalid_date,
                crate::database::ImportMode::Overwrite
            )
            .is_err(),
            "{bad:?} must be rejected"
        );
    }
}

#[test]
fn rejected_import_keeps_open_session_and_store_unchanged() {
    let sampler = test_sampler();
    sampler
        .on_focus_change(Arc::from("code.exe"), 0, 1_000)
        .unwrap();
    let duplicate = vec![
        UsageBackupRow {
            date: "2000-01-10".into(),
            app: "dupe.exe".into(),
            seconds: 30,
        },
        UsageBackupRow {
            date: "2000-01-10".into(),
            app: "dupe.exe".into(),
            seconds: 30,
        },
    ];
    assert!(sampler
        .import_at(&duplicate, crate::database::ImportMode::Overwrite, 1_030)
        .is_err());
    assert_eq!(
        sampler.open_session_for_test(),
        Some(("code.exe".to_string(), 1_000))
    );
    assert!(sampler
        .report("0001-01-01", "9999-12-31")
        .unwrap()
        .is_empty());
}
