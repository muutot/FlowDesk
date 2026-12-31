use super::*;
fn row(minute: i64, app: &str, mask: u64) -> Bucket {
    Bucket {
        minute,
        date: "2026-11-28".into(),
        app: app.into(),
        keys: 2,
        active_mask: mask,
        ..Default::default()
    }
}
#[test]
fn active_seconds_are_deduplicated_across_apps() {
    let r = summarize(&[row(0, "a", 3), row(0, "b", 6)], None);
    assert_eq!(r.active_seconds, 3);
    assert_eq!(r.active_minutes, 1);
    assert_eq!(r.keys_per_active_minute, 4.0);
}
#[test]
fn sessions_split_after_five_minutes() {
    let r = summarize(&[row(0, "a", 1), row(60, "a", 1), row(360, "a", 1)], None);
    assert_eq!(r.session_count, 2);
    assert_eq!(r.longest_session_seconds, 2);
}
#[test]
fn merge_import_adds_counters_and_unions_active_masks() {
    let mut store = ActivityStore::open(std::path::Path::new(":memory:")).unwrap();
    let base = Bucket {
        minute: 0,
        date: "2026-11-28".into(),
        app: "a.exe".into(),
        keys: 3,
        clicks: 1,
        scrolls: 2,
        active_mask: 0b0011,
    };
    store.replace_import(&[base.clone()]).unwrap();
    store.merge_import(&[base.clone()]).unwrap();
    let got = store.range("2026-11-28", "2026-11-28").unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].keys, 6);
    assert_eq!(got[0].clicks, 2);
    assert_eq!(got[0].scrolls, 4);
    assert_eq!(got[0].active_mask, 0b0011, "same seconds are not double counted");
    let extra = Bucket {
        active_mask: 0b0100,
        keys: 1,
        clicks: 1,
        scrolls: 1,
        ..base
    };
    store.merge_import(&[extra]).unwrap();
    let got = store.range("2026-11-28", "2026-11-28").unwrap();
    assert_eq!(got[0].keys, 7);
    assert_eq!(got[0].active_mask, 0b0111);
}

#[test]
fn pending_flush_is_atomic_and_masks_union() {
    let mut s = ActivityStore::open(std::path::Path::new(":memory:")).unwrap();
    let p = BTreeMap::from([((0, "a".into()), row(0, "a", 3))]);
    s.flush(&p).unwrap();
    s.flush(&p).unwrap();
    let r = s.range("2026-11-28", "2026-11-28").unwrap();
    assert_eq!(r[0].keys, 4);
    assert_eq!(r[0].active_mask, 3);
}
#[test]
fn invalid_ranges_are_rejected() {
    assert!(validate_range("2026-12-01", "2026-11-01").is_err());
    assert!(validate_range("bad", "2026-11-01").is_err());
    assert!(validate_range("+2026-01-01", "2026-01-02").is_err());
    assert!(validate_range("2026-1-5", "2026-01-06").is_err());
    assert!(validate_range("2026-01-01", "2026- 1-05").is_err());
    assert!(validate_range("-0001-01-01", "0001-01-01").is_err());
    assert!(validate_range("10000-01-01", "10000-01-02").is_err());
    assert!(validate_range("2026-02-31", "2026-03-01").is_err());
}
#[test]
fn ranges_longer_than_a_year_are_accepted() {
    let (a, b) = validate_range("2020-01-01", "2026-11-01").unwrap();
    assert_eq!((b - a).num_days(), 2496);
    let (a, b) = validate_range("0001-01-01", "9999-12-31").unwrap();
    assert_eq!(a.to_string(), "0001-01-01");
    assert_eq!(b.to_string(), "9999-12-31");
}
#[test]
fn previous_period_is_limited_to_one_year_and_the_calendar() {
    let date = |value: &str| NaiveDate::parse_from_str(value, "%Y-%m-%d").unwrap();
    let previous = |start: &str, end: &str| {
        previous_period(date(start), date(end)).map(|(a, b)| (a.to_string(), b.to_string()))
    };
    // 2024 is a leap year: 366 days still compares, 367 days does not.
    assert_eq!(
        previous("2024-01-01", "2024-12-31"),
        Some(("2022-12-31".into(), "2023-12-31".into()))
    );
    assert_eq!(
        previous("2025-01-01", "2025-12-31"),
        Some(("2024-01-02".into(), "2024-12-31".into()))
    );
    assert_eq!(previous("2024-01-01", "2025-01-01"), None);
    assert_eq!(previous("2024-02-28", "2025-02-28"), None);
    // The previous period must stay inside the representable calendar.
    assert_eq!(
        previous("0001-01-02", "0001-01-02"),
        Some(("0001-01-01".into(), "0001-01-01".into()))
    );
    assert_eq!(previous("0001-01-01", "0001-01-01"), None);
    assert_eq!(previous("1013-12-31", "2026-12-29"), None);
    assert_eq!(
        previous("9999-12-31", "9999-12-31"),
        Some(("9999-12-30".into(), "9999-12-30".into()))
    );
    assert_eq!(previous("0001-01-01", "9999-12-31"), None);
}
#[test]
fn pending_merges_without_double_counting() {
    let p = BTreeMap::from([((0, "a".into()), row(0, "a", 6))]);
    let r = merge_pending(vec![row(0, "a", 3)], &p, "2026-11-28", "2026-11-28");
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].keys, 4);
    assert_eq!(r[0].active_mask, 7);
    assert_eq!(r[0].app, "a");
}
#[test]
fn archived_reports_and_streamed_backups_keep_live_merges_and_restore_exactly() {
    let mut store = ActivityStore::open(std::path::Path::new(":memory:")).unwrap();
    let rows = vec![
        row(0, "a.exe", 3),
        row(0, "b.exe", 6),
        row(60, "a.exe", 1),
        row(86400, "c.exe", 1),
    ];
    store.replace_import(&rows).unwrap();
    let pending = BTreeMap::from([
        ((0, Arc::from("a.exe")), row(0, "a.exe", 4)),
        ((120, Arc::from("live.exe")), row(120, "live.exe", 1)),
    ]);
    let before = store.report("2026-11-28", "2026-11-28", &pending).unwrap();
    let snapshot = store.snapshot(&pending).unwrap();
    assert_eq!(store.archive_one_day(1).unwrap().unwrap().rows, 3);
    let after = store.report("2026-11-28", "2026-11-28", &pending).unwrap();
    assert_eq!(
        serde_json::to_value(before).unwrap(),
        serde_json::to_value(after).unwrap()
    );
    assert_eq!(store.coverage_start().as_deref(), Some("2026-11-28"));
    let backup = serde_json::to_string(&store.snapshot_rows(&pending)).unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&backup).unwrap(),
        serde_json::to_value(&snapshot).unwrap()
    );
    let restored_rows: Vec<Bucket> = serde_json::from_str(&backup).unwrap();
    let mut restored = ActivityStore::open(std::path::Path::new(":memory:")).unwrap();
    restored.replace_import(&restored_rows).unwrap();
    restored.replace_import(&restored_rows).unwrap();
    assert_eq!(
        serde_json::to_value(restored.snapshot(&BTreeMap::new()).unwrap()).unwrap(),
        serde_json::to_value(snapshot).unwrap()
    );
    assert!(!crate::activity_archive::table_exists(&restored.conn).unwrap());
}

#[test]
fn writes_to_archived_days_rehydrate_before_delta_or_absolute_import() {
    let mut store = ActivityStore::open(std::path::Path::new(":memory:")).unwrap();
    store
        .replace_import(&[row(0, "a.exe", 3), row(60, "b.exe", 1)])
        .unwrap();
    store.archive_one_day(1).unwrap();
    let pending = BTreeMap::from([((0, Arc::from("a.exe")), row(0, "a.exe", 6))]);
    store.flush(&pending).unwrap();
    let got = store.range("2026-11-28", "2026-11-28").unwrap();
    assert_eq!(got.len(), 2);
    assert_eq!((got[0].keys, got[0].active_mask), (4, 7));
    assert_eq!(
        store
            .conn
            .query_row("SELECT COUNT(*) FROM activity_archive", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
    store.archive_one_day(1).unwrap();
    let mut replacement = row(0, "a.exe", 1);
    replacement.keys = 1;
    store.replace_import(&[replacement.clone()]).unwrap();
    store.replace_import(&[replacement]).unwrap();
    let got = store.range("2026-11-28", "2026-11-28").unwrap();
    assert_eq!(got.len(), 1, "overwrite is date-level: stale b.exe row must go");
    assert_eq!(got[0].app, "a.exe");
    assert_eq!((got[0].keys, got[0].active_mask), (1, 1));
    store.archive_one_day(1).unwrap();
    assert_eq!(store.range("2026-11-28", "2026-11-28").unwrap()[0].keys, 1);
}

#[test]
fn failed_write_after_rehydration_keeps_archive_and_retries_once() {
    let mut store = ActivityStore::open(std::path::Path::new(":memory:")).unwrap();
    store.replace_import(&[row(0, "a.exe", 1)]).unwrap();
    store.archive_one_day(1).unwrap();
    store.conn.execute_batch(
        "CREATE TRIGGER reject_archived_update BEFORE UPDATE ON minute_activity BEGIN SELECT RAISE(ABORT,'injected update failure'); END;"
    ).unwrap();
    let pending = BTreeMap::from([((0, Arc::from("a.exe")), row(0, "a.exe", 2))]);
    assert!(store.flush(&pending).is_err());
    assert_eq!(
        store
            .conn
            .query_row("SELECT COUNT(*) FROM activity_archive", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        store
            .conn
            .query_row("SELECT COUNT(*) FROM minute_activity", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(store.range("2026-11-28", "2026-11-28").unwrap()[0].keys, 2);
    store
        .conn
        .execute_batch("DROP TRIGGER reject_archived_update")
        .unwrap();
    store.flush(&pending).unwrap();
    assert_eq!(store.range("2026-11-28", "2026-11-28").unwrap()[0].keys, 4);
    store.archive_one_day(1).unwrap();
    store
        .conn
        .execute(
            "UPDATE activity_archive SET payload=?1",
            [b"corrupt".as_slice()],
        )
        .unwrap();
    assert!(store
        .report("2026-11-28", "2026-11-28", &BTreeMap::new())
        .is_err());
    assert!(serde_json::to_string(&store.snapshot_rows(&BTreeMap::new())).is_err());
    assert!(store.flush(&pending).is_err());
    assert_eq!(
        store
            .conn
            .query_row("SELECT COUNT(*) FROM activity_archive", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        1
    );
}

#[test]
fn streamed_report_merges_live_rows_and_preserves_app_names() {
    let mut store = ActivityStore::open(std::path::Path::new(":memory:")).unwrap();
    store
        .flush(&BTreeMap::from([
            ((0, "a".into()), row(0, "a", 3)),
            ((60, "b".into()), row(60, "b", 1)),
            ((360, "a".into()), row(360, "a", 1)),
        ]))
        .unwrap();
    let mut outside = row(120, "outside", 1);
    outside.date = "2026-11-29".into();
    let pending = BTreeMap::from([
        ((0, "a".into()), row(0, "a", 6)),
        ((0, "b".into()), row(0, "b", 8)),
        ((120, "outside".into()), outside),
    ]);
    let report = store.report("2026-11-28", "2026-11-28", &pending).unwrap();
    assert_eq!(report.active_seconds, 6);
    assert_eq!(report.active_minutes, 3);
    assert_eq!(report.keys_per_active_minute, 10.0 / 3.0);
    assert_eq!(report.session_count, 2);
    assert_eq!(report.longest_session_seconds, 5);
    assert_eq!(report.daily[0].keys, 10);
    assert_eq!(report.apps.len(), 2);
    assert_eq!(report.apps[0].app, "a");
    assert_eq!(report.apps[0].keys, 6);
    assert_eq!(report.apps[0].active_seconds, 4);
    assert_eq!(report.apps[1].app, "b");
    assert_eq!(report.apps[1].keys, 4);
    assert_eq!(report.apps[1].active_seconds, 2);
}
#[test]
fn streamed_report_handles_pending_only_and_keeps_backup_names() {
    let store = ActivityStore::open(std::path::Path::new(":memory:")).unwrap();
    let pending = BTreeMap::from([
        ((60, "b".into()), row(60, "b", 1)),
        ((0, "a".into()), row(0, "a", 3)),
    ]);
    let report = store.report("2026-11-28", "2026-11-28", &pending).unwrap();
    assert_eq!(report.active_minutes, 2);
    assert_eq!(report.active_seconds, 3);
    assert_eq!(report.coverage_start.as_deref(), Some("2026-11-28"));
    let snapshot = store.snapshot(&pending).unwrap();
    assert_eq!(
        snapshot.iter().map(|b| b.app.as_str()).collect::<Vec<_>>(),
        ["a", "b"]
    );
    assert!(store
        .report("2026-11-29", "2026-11-29", &pending)
        .unwrap()
        .apps
        .is_empty());
    let streamed: Vec<Bucket> =
        serde_json::from_str(&serde_json::to_string(&store.snapshot_rows(&pending)).unwrap())
            .unwrap();
    assert_eq!(
        serde_json::to_value(&streamed).unwrap(),
        serde_json::to_value(&snapshot).unwrap()
    );
}
#[test]
fn streaming_summary_keeps_only_recent_sessions_and_full_statistics() {
    let mut summary = ActivitySummary::new();
    // The oldest session is longest and must remain in aggregate stats
    // after it falls outside the 30 returned sessions.
    for minute in [0, 60, 120] {
        summary.push(row(minute, "a", 3));
    }
    for index in 1..=50 {
        summary.push(row(120 + index * 300, "a", 1));
        assert!(summary.sessions.len() <= 30);
    }
    let report = summary.finish(None);
    assert_eq!(report.session_count, 51);
    assert_eq!(report.sessions.len(), 30);
    assert_eq!(report.longest_session_seconds, 6);
    assert_eq!(report.active_minutes, 53);
    assert_eq!(report.active_seconds, 56);
    assert!(report.sessions[0].start > report.sessions[29].start);
}
#[test]
fn streaming_report_rejects_corrupt_counts() {
    let store = ActivityStore::open(std::path::Path::new(":memory:")).unwrap();
    store
        .conn
        .execute(
            "INSERT INTO minute_activity VALUES(0,'2026-11-28','a',-1,0,0,0)",
            [],
        )
        .unwrap();
    assert!(store
        .report("2026-11-28", "2026-11-28", &BTreeMap::new())
        .is_err());
}
#[test]
fn report_aggregation_saturates_imported_counter_overflow() {
    let max = i64::MAX as u64;
    let mut rows = Vec::new();
    for minute in [0_i64, 60, 120] {
        rows.push(Bucket {
            minute,
            date: "2026-11-28".into(),
            app: "a.exe".into(),
            keys: max,
            clicks: max,
            scrolls: max,
            active_mask: 1,
        });
    }
    let mut store = ActivityStore::open(std::path::Path::new(":memory:")).unwrap();
    store.replace_import(&rows).unwrap();

    let report = store
        .report("2026-11-28", "2026-11-28", &BTreeMap::new())
        .unwrap();
    assert_eq!(report.daily.len(), 1);
    assert_eq!(report.daily[0].keys, u64::MAX);
    assert_eq!(report.daily[0].clicks, u64::MAX);
    assert_eq!(report.daily[0].scrolls, u64::MAX);
    assert_eq!(report.daily[0].active_seconds, 3);
    assert_eq!(report.apps.len(), 1);
    assert_eq!(report.apps[0].keys, u64::MAX);
    assert_eq!(report.apps[0].clicks, u64::MAX);
    assert_eq!(report.apps[0].scrolls, u64::MAX);
    assert_eq!(report.apps[0].active_seconds, 3);
    assert_eq!(
        report.hourly.iter().fold(0u64, |acc, p| acc.saturating_add(p.keys)),
        u64::MAX
    );
    assert_eq!(
        report.hourly.iter().map(|p| p.active_seconds).sum::<u64>(),
        3
    );
    assert_eq!(report.sessions.len(), 1);
    assert_eq!(report.sessions[0].keys, u64::MAX);
    assert_eq!(report.sessions[0].clicks, u64::MAX);
    assert_eq!(report.sessions[0].active_seconds, 3);

    // The pending overlay path merges an in-memory bucket into the stored row
    // (Bucket::merge) before the same saturated rollup.
    let pending = BTreeMap::from([(
        (0, Arc::from("a.exe")),
        Bucket {
            minute: 0,
            date: "2026-11-28".into(),
            app: "a.exe".into(),
            keys: max,
            clicks: max,
            scrolls: max,
            active_mask: 1,
        },
    )]);
    let merged = store
        .report("2026-11-28", "2026-11-28", &pending)
        .unwrap();
    assert_eq!(merged.daily[0].keys, u64::MAX);
    assert_eq!(merged.apps[0].keys, u64::MAX);
    assert_eq!(
        merged.hourly.iter().fold(0u64, |acc, p| acc.saturating_add(p.keys)),
        u64::MAX
    );
    assert_eq!(merged.daily[0].active_seconds, 3);

    // Compatibility summarize helper also saturates all six rollup sums.
    let summary = summarize(&rows, None);
    assert_eq!(summary.daily[0].keys, u64::MAX);
    assert_eq!(
        summary.hourly.iter().fold(0u64, |acc, p| acc.saturating_add(p.keys)),
        u64::MAX
    );
    assert_eq!(summary.apps[0].keys, u64::MAX);
    assert_eq!(summary.sessions[0].keys, u64::MAX);
}

#[test]
fn merged_segments_match_full_stream_summary() {
    let mut rows = Vec::new();
    for day in 0..3 {
        for session in 0..25 {
            let base = day * 86_400 + session * 600;
            for step in 0..3 {
                let minute = base + step * 60;
                let app = if (session + step) % 2 == 0 {
                    "a.exe"
                } else {
                    "b.exe"
                };
                let mut bucket =
                    row(minute, app, 1_u64 << (step + (session % 20)));
                bucket.date = format!("2026-11-{:02}", 27 + day);
                bucket.keys = (session + step + 1) as u64;
                bucket.clicks = step as u64;
                rows.push(bucket);
            }
        }
    }
    let expected = summarize(&rows, None);
    let cuts = [0, 50, 101, rows.len()];
    let mut merged = ActivitySummary::new();
    for pair in cuts.windows(2) {
        let mut segment = ActivitySummary::new();
        for bucket in &rows[pair[0]..pair[1]] {
            segment.push(bucket.clone());
        }
        segment.close_minute();
        merged.merge_closed_from(&segment);
    }
    let actual = merged.finish(None);
    assert_eq!(
        serde_json::to_value(actual).unwrap(),
        serde_json::to_value(expected).unwrap()
    );
}
#[test]
fn archived_day_rollups_are_composed_cached_and_overlaid() {
    let mut store = ActivityStore::open(std::path::Path::new(":memory:")).unwrap();
    let earlier = row(0, "a.exe", 4);
    let before = row(86_160, "a.exe", 1);
    let after = row(86_400, "b.exe", 2);
    store
        .replace_import(&[earlier.clone(), before.clone(), after.clone()])
        .unwrap();
    store.archive_one_day(2).unwrap().unwrap();
    store.archive_one_day(2).unwrap().unwrap();
    let base = store.persisted_base("2026-11-28", "2026-11-28").unwrap();
    assert_eq!(store.archive_decode_count_for_test(), 2);
    // Archived summaries are reused across any number of reports.
    let _ = store.persisted_base("2026-11-28", "2026-11-28").unwrap();
    assert_eq!(store.archive_decode_count_for_test(), 2);

    let appended = row(86_460, "live.exe", 8);
    let report = store
        .report_with_base(
            &base,
            "2026-11-28",
            "2026-11-28",
            std::slice::from_ref(&appended),
        )
        .unwrap();
    let expected = summarize(&[earlier.clone(), before.clone(), after.clone(), appended.clone()], Some("2026-11-28".into()));
    assert_eq!(
        serde_json::to_value(report).unwrap(),
        serde_json::to_value(expected).unwrap()
    );

    let overlapping = row(86_400, "b.exe", 4);
    let report = store
        .report_with_base(
            &base,
            "2026-11-28",
            "2026-11-28",
            std::slice::from_ref(&overlapping),
        )
        .unwrap();
    let mut merged_overlap = after;
    merged_overlap.merge(&overlapping);
    let expected = summarize(
        &[earlier, before, merged_overlap],
        Some("2026-11-28".into()),
    );
    assert_eq!(
        serde_json::to_value(report).unwrap(),
        serde_json::to_value(expected).unwrap()
    );
}

#[test]
fn replace_import_dates_overwrites_whole_dates_and_is_idempotent() {
    let mut store = ActivityStore::open(std::path::Path::new(":memory:")).unwrap();
    let mut a = row(0, "a.exe", 1);
    a.keys = 5;
    let mut b = row(60, "b.exe", 2);
    b.keys = 20;
    let mut other_day = row(86_400, "keep.exe", 1);
    other_day.date = "2026-11-29".into();
    store
        .replace_import(&[a.clone(), b.clone(), other_day.clone()])
        .unwrap();
    let affected = BTreeSet::from(["2026-11-28".to_string()]);
    store
        .replace_import_dates(std::slice::from_ref(&a), &affected)
        .unwrap();
    let got = store.range("2026-11-28", "2026-11-29").unwrap();
    assert_eq!(got.len(), 2, "{got:?}");
    assert_eq!(got[0].app, "a.exe");
    assert_eq!(got[0].keys, 5);
    assert_eq!(got[1].app, "keep.exe");
    assert_eq!(got[1].date, "2026-11-29");
    let summary = store
        .report("2026-11-28", "2026-11-28", &BTreeMap::new())
        .unwrap();
    let apps: Vec<&str> = summary
        .apps
        .iter()
        .map(|app| app.app.as_str())
        .collect();
    assert_eq!(apps, vec!["a.exe"]);
    assert_eq!(summary.apps[0].keys, 5);
    // Repeating the same overwrite is idempotent.
    store
        .replace_import_dates(std::slice::from_ref(&a), &affected)
        .unwrap();
    let again = store.range("2026-11-28", "2026-11-29").unwrap();
    assert_eq!(again.len(), 2);
    assert_eq!(again[0].keys, 5);
}

#[test]
fn additive_writes_overflowing_i64_are_rejected_without_partial_changes() {
    let mut store = ActivityStore::open(std::path::Path::new(":memory:")).unwrap();
    store
        .conn
        .execute(
            "INSERT INTO minute_activity VALUES(0,'2026-11-28','a.exe',?1,0,0,1)",
            params![i64::MAX - 1],
        )
        .unwrap();
    let too_much = row(0, "a.exe", 2);
    assert!(store.merge_import(&[too_much.clone()]).is_err());
    let pending = BTreeMap::from([((0, Arc::from("a.exe")), too_much)]);
    assert!(store.flush(&pending).is_err());
    let got = store.range("2026-11-28", "2026-11-28").unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(
        got[0].keys,
        (i64::MAX - 1) as u64,
        "overflow must not turn the integer column into REAL"
    );
    let mut one = row(0, "a.exe", 2);
    one.keys = 1;
    store.merge_import(&[one]).unwrap();
    let got = store.range("2026-11-28", "2026-11-28").unwrap();
    assert_eq!(got[0].keys, i64::MAX as u64);
    assert_eq!(got[0].active_mask, 3);
}
