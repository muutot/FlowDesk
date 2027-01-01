use super::*;

fn local_secs(y: i32, m: u32, d: u32, h: u32, min: u32, s: u32) -> i64 {
    Local
        .with_ymd_and_hms(y, m, d, h, min, s)
        .single()
        .unwrap()
        .timestamp()
}

#[test]
fn adjacent_same_app_segments_merge_and_keep_hour_and_day_boundaries() {
    let store = test_store();
    let t = local_secs(2026, 12, 15, 10, 0, 0);
    store.add_at("code.exe", t, 30).unwrap();
    store.add_at("code.exe", t + 30, 30).unwrap();
    store.add_at("chrome.exe", t + 60, 30).unwrap();
    store.add_at("code.exe", t + 90, 30).unwrap();
    let rows = store.segments_for_day("2026-12-15").unwrap();
    assert_eq!(
        rows,
        vec![
            ForegroundSegment {
                start_secs: t,
                end_secs: t + 60,
                app: "code.exe".into(),
            },
            ForegroundSegment {
                start_secs: t + 60,
                end_secs: t + 90,
                app: "chrome.exe".into(),
            },
            ForegroundSegment {
                start_secs: t + 90,
                end_secs: t + 120,
                app: "code.exe".into(),
            },
        ]
    );

    // Splitting at local hour/day boundaries keeps each segment inside one day.
    let late = local_secs(2026, 12, 15, 23, 59, 30);
    let chunks = split_session_segments(late, late + 60);
    assert_eq!(chunks.len(), 2);
    store
        .add_segments_at("code.exe", &chunks)
        .unwrap();
    let day1 = store.segments_for_day("2026-12-15").unwrap();
    let day2 = store.segments_for_day("2026-12-16").unwrap();
    let midnight = local_secs(2026, 12, 16, 0, 0, 0);
    assert!(day1.iter().any(|s| s.start_secs == late && s.end_secs == midnight));
    assert!(day2.iter().any(|s| s.start_secs == midnight && s.end_secs == midnight + 30));
    assert!(day1.iter().all(|s| date_of(s.end_secs - 1) == "2026-12-15"));
    assert!(day2.iter().all(|s| date_of(s.start_secs) == "2026-12-16"));
}

#[test]
fn retention_prunes_old_segments_but_keeps_daily_and_hourly_aggregates() {
    let store = test_store();
    let now = now_secs();
    let old = now - 3 * 86_400;
    let today = now - 5;
    store.add_at("code.exe", old, 30).unwrap();
    store.add_at("code.exe", today, 20).unwrap();
    let old_date = date_of(old);
    let today_date = date_of(today);
    assert!(!store.segments_for_day(&old_date).unwrap().is_empty());
    let removed = store.configure_segments(1).unwrap();
    assert!(removed >= 1);
    assert!(store.segments_for_day(&old_date).unwrap().is_empty());
    assert!(!store.segments_for_day(&today_date).unwrap().is_empty());
    // Aggregates remain untouched after segment pruning.
    let total: u64 = store
        .report("0001-01-01", "9999-12-31")
        .unwrap()
        .iter()
        .map(|r| r.seconds)
        .sum();
    assert_eq!(total, 50);
    assert!(store.configure_segments(0).is_err());
}

#[test]
fn hourly_restore_and_compact_import_clear_segments_for_restored_dates() {
    let store = test_store();
    let t = local_secs(2026, 12, 15, 10, 0, 0);
    store.add_at("code.exe", t, 30).unwrap();
    let date = "2026-12-15".to_string();
    store
        .replace_hourly(&[HourlyBackupRow {
            date: date.clone(),
            hour: 10,
            app: "code.exe".into(),
            seconds: 30,
        }])
        .unwrap();
    assert!(store.segments_for_day(&date).unwrap().is_empty());

    let rows = vec![SegmentBackupRow {
        date: date.clone(),
        start_secs: t,
        end_secs: t + 30,
        app: "code.exe".into(),
    }];
    store.replace_segments(&rows).unwrap();
    assert_eq!(store.segments_for_day(&date).unwrap().len(), 1);
    assert_eq!(store.snapshot_segments().unwrap(), rows);

    store
        .replace_import(&[UsageBackupRow {
            date: date.clone(),
            app: "code.exe".into(),
            seconds: 30,
        }])
        .unwrap();
    assert!(store.segments_for_day(&date).unwrap().is_empty());
}

#[test]
fn segment_validation_and_restore_are_strict_and_date_scoped() {
    let store = test_store();
    let t = local_secs(2026, 12, 15, 10, 0, 0);
    store.add_at("code.exe", t, 30).unwrap();
    let other = local_secs(2026, 12, 14, 10, 0, 0);
    store.add_at("chrome.exe", other, 20).unwrap();
    let rows = vec![SegmentBackupRow {
        date: "2026-12-15".into(),
        start_secs: t,
        end_secs: t + 60,
        app: "code.exe".into(),
    }];
    store.replace_segments(&rows).unwrap();
    assert_eq!(store.segments_for_day("2026-12-15").unwrap()[0].end_secs, t + 60);
    // Other dates are untouched.
    assert_eq!(store.segments_for_day("2026-12-14").unwrap().len(), 1);

    let overlap = vec![
        SegmentBackupRow {
            date: "2026-12-15".into(),
            start_secs: t,
            end_secs: t + 30,
            app: "code.exe".into(),
        },
        SegmentBackupRow {
            date: "2026-12-15".into(),
            start_secs: t + 20,
            end_secs: t + 40,
            app: "code.exe".into(),
        },
    ];
    assert!(UsageStore::validate_segments(&overlap).unwrap_err().contains("重叠"));
    let cross_day = vec![SegmentBackupRow {
        date: "2026-12-15".into(),
        start_secs: local_secs(2026, 12, 15, 23, 59, 30),
        end_secs: local_secs(2026, 12, 16, 0, 0, 30),
        app: "code.exe".into(),
    }];
    assert!(UsageStore::validate_segments(&cross_day).unwrap_err().contains("同一天"));
    let bad_app = vec![SegmentBackupRow {
        date: "2026-12-15".into(),
        start_secs: t,
        end_secs: t + 1,
        app: " ".into(),
    }];
    assert!(UsageStore::validate_segments(&bad_app).is_err());
}

#[test]
fn merge_app_moves_and_merges_precise_segments() {
    let store = test_store();
    let t = local_secs(2026, 12, 15, 10, 0, 0);
    store.add_at("Old Tool.exe", t, 20).unwrap();
    store.add_at("New Tool.exe", t + 20, 20).unwrap();
    store.merge_app_time("Old Tool.exe", "New Tool.exe").unwrap();
    let rows = store.segments_for_day("2026-12-15").unwrap();
    assert_eq!(
        rows,
        vec![ForegroundSegment {
            start_secs: t,
            end_secs: t + 40,
            app: "New Tool.exe".into(),
        }]
    );
}

#[test]
fn sampler_pause_and_ignored_apps_write_no_segments() {
    let dir = TempDir::new("fg-segments-sampler");
    let paused = Arc::new(AtomicBool::new(false));
    let pause_flag = Arc::clone(&paused);
    let ignored: Arc<dyn Fn(&str) -> bool + Send + Sync> =
        Arc::new(|app: &str| app.eq_ignore_ascii_case("secret.exe"));
    let sampler = Sampler::new_with_policy(
        &dir.path().join("foreground.sqlite"),
        Arc::new(crate::app_monitor::AppMonitor::new()),
        Arc::new(move || pause_flag.load(Ordering::Relaxed)),
        ignored,
    )
    .unwrap();
    let t = local_secs(2026, 12, 15, 9, 0, 0);
    sampler.on_focus_change(Arc::from("code.exe"), 0, t).unwrap();
    paused.store(true, Ordering::Relaxed);
    sampler.sync_pause_at(t + 10).unwrap();
    sampler.on_focus_change(Arc::from("code.exe"), 0, t + 20).unwrap();
    sampler.tick(Some("code.exe"), 0, t + 25).unwrap();
    paused.store(false, Ordering::Relaxed);
    sampler.sync_pause_at(t + 30).unwrap();
    sampler
        .on_focus_change(Arc::from("secret.exe"), 0, t + 30)
        .unwrap();
    sampler.tick(Some("secret.exe"), 0, t + 40).unwrap();
    sampler.on_focus_change(Arc::from("chrome.exe"), 0, t + 50).unwrap();
    sampler.finish_at(t + 60).unwrap();
    let date = date_of(t);
    let rows = sampler.store().segments_for_day(&date).unwrap();
    assert_eq!(
        rows,
        vec![
            ForegroundSegment {
                start_secs: t,
                end_secs: t + 10,
                app: "code.exe".into(),
            },
            ForegroundSegment {
                start_secs: t + 50,
                end_secs: t + 60,
                app: "chrome.exe".into(),
            },
        ]
    );
}
