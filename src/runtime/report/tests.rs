use super::*;

use crate::runtime::tests::*;

#[test]
fn live_count_baseline_matches_report_and_memory_snapshot_without_saving() {
    let rt = runtime();
    seed(&rt);
    let day = rt.data.read().today.clone();
    let report = rt.report(&day, &day).unwrap();
    let baseline = &report["current"]["live_counts"];
    assert_eq!(baseline["days"][&day]["a"], 7);
    let revision = baseline["revision"].as_u64().unwrap();
    seed(&rt);
    let updates = rt.live_key_counts();
    let a = updates.iter().find(|u| u.key == "a").unwrap();
    assert_eq!(a.count, 14);
    assert_eq!(a.date, day);
    assert!(a.revision > revision);
    assert!(rt.data.read().has_pending_changes());
    rt.flush().unwrap();
    let fresh = rt.report(&day, &day).unwrap();
    assert_eq!(fresh["current"]["counts"]["a"], 14);
    assert_eq!(fresh["current"]["live_counts"]["days"][&day]["a"], 14);
    assert!(
        fresh["current"]["live_counts"]["revision"]
            .as_u64()
            .unwrap()
            > a.revision
    );
}

#[test]
fn tray_releases_ui_caches_without_affecting_capture() {
    let rt = runtime();
    seed(&rt);
    let today = Local::now().format("%Y-%m-%d").to_string();
    let before = rt.report(&today, &today).unwrap();
    assert!(rt.report_cache.lock().is_some());
    rt.release_ui_memory();
    assert!(rt.report_cache.lock().is_none());
    assert!(rt.previous_cache.lock().is_none());
    assert_eq!(rt.report(&today, &today).unwrap(), before);
    assert!(!rt.data.read().paused);
}

#[test]
fn live_counts_do_not_double_count_after_flush() {
    let rt = runtime();
    seed(&rt);
    let today = Local::now().format("%Y-%m-%d").to_string();
    let before = rt.report(&today, &today).unwrap();
    rt.flush().unwrap();
    let after = rt.report(&today, &today).unwrap();
    assert_eq!(before["current"]["totals"], after["current"]["totals"]);
    assert_eq!(after["current"]["totals"]["total"], 11);
    assert_eq!(
        before["current"]["activity"]["active_seconds"],
        after["current"]["activity"]["active_seconds"]
    );
}

#[test]
fn report_cache_reuses_result_and_invalidates_on_new_event() {
    let rt = runtime();
    seed(&rt);
    let today = Local::now().format("%Y-%m-%d").to_string();

    let first = rt.report(&today, &today).unwrap();
    // No data changed: the cached value must be served unchanged.
    let second = rt.report(&today, &today).unwrap();
    assert_eq!(first, second);

    // A new input event bumps the revision and must invalidate the cache.
    rt.data.write().record_event(
        "b",
        crate::data::EventKind::Keyboard,
        &std::sync::Arc::from("test.exe"),
    );
    let third = rt.report(&today, &today).unwrap();
    assert_eq!(third["current"]["totals"]["total"], 12);
    assert_ne!(third, first);
}

#[test]
fn live_events_reuse_persisted_report_and_archived_day_summaries() {
    let rt = runtime();
    let archived_at = Local::now() - Duration::days(2);
    let archived_minute = archived_at.timestamp().div_euclid(60) * 60;
    let archived_date = archived_at.format("%Y-%m-%d").to_string();
    let today = Local::now().format("%Y-%m-%d").to_string();
    {
        let mut activity = rt.activity.lock();
        activity
            .replace_import(&[crate::analytics::Bucket {
                minute: archived_minute,
                date: archived_date.clone(),
                app: "old.exe".into(),
                keys: 7,
                clicks: 2,
                scrolls: 0,
                active_mask: 3,
            }])
            .unwrap();
        let cutoff = crate::activity_archive::utc_day(archived_minute) + 1;
        activity.archive_one_day(cutoff).unwrap().unwrap();
    }
    let first = rt.report(&archived_date, &today).unwrap();
    assert_eq!(first["current"]["activity"]["apps"][0]["app"], "old.exe");
    let base_calls = rt.activity.lock().persisted_base_calls_for_test();
    assert_eq!(rt.activity.lock().archive_decode_count_for_test(), 1);

    for _ in 0..3 {
        rt.data.write().record_event(
            "a",
            crate::data::EventKind::Keyboard,
            &Arc::from("live.exe"),
        );
    }
    let second = rt.report(&archived_date, &today).unwrap();
    assert_eq!(second["current"]["totals"]["total"], 3);
    assert_eq!(rt.activity.lock().persisted_base_calls_for_test(), base_calls);
    assert_eq!(rt.activity.lock().archive_decode_count_for_test(), 1);

    rt.flush().unwrap();
    let third = rt.report(&archived_date, &today).unwrap();
    assert_eq!(third["current"]["totals"]["total"], 3);
    assert_eq!(
        rt.activity.lock().persisted_base_calls_for_test(),
        base_calls + 2
    );
    // The save rescans raw rows but reuses cached archive day summaries
    // instead of decompressing historical payloads again.
    assert_eq!(rt.activity.lock().archive_decode_count_for_test(), 1);

    rt.data.write().record_event(
        "b",
        crate::data::EventKind::Keyboard,
        &Arc::from("live.exe"),
    );
    let fourth = rt.report(&archived_date, &today).unwrap();
    assert_eq!(fourth["current"]["totals"]["total"], 4);
    assert_eq!(
        rt.activity.lock().persisted_base_calls_for_test(),
        base_calls + 2
    );
    assert_eq!(rt.activity.lock().archive_decode_count_for_test(), 1);
}

#[test]
fn scroll_is_not_a_click() {
    let t = classify(&HashMap::from([
        ("a".into(), 10),
        ("m_left".into(), 3),
        ("m_scroll_up".into(), 8),
    ]));
    assert_eq!((t.keys, t.clicks, t.scrolls, t.total), (10, 3, 8, 21));
}

#[test]
fn report_fails_instead_of_zeros_when_primary_unavailable_and_fallback_empty() {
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
    let db = crate::database::tests::database_with_fake_backends(
        primary.clone(),
        fallback,
    );
    let rt = runtime_with_db(db);
    primary.set_fail_reads(true);
    let err = rt
        .report(&today, &today)
        .expect_err("report must not silently return zeros");
    assert!(err.contains("fallback returned no data"), "{err}");
}

#[test]
fn report_loads_deferred_day_base_without_blocking_input_hot_path() {
    use std::sync::atomic::AtomicBool;
    use std::sync::Barrier;
    use std::time::{Duration as StdDuration, Instant};

    let today = Local::now().format("%Y-%m-%d").to_string();
    let mut db = Database::new(":memory:");
    db.upsert_day_snapshot(
        &today,
        &HashMap::from([("a".to_string(), 100u64)]),
        (0, 0),
        &HashMap::new(),
    )
    .unwrap();
    let rt = Arc::new(runtime_with_db(db));
    rt.data
        .write()
        .force_current_need_base_for_test(&today);

    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let first = Arc::new(AtomicBool::new(true));
    {
        let entered = Arc::clone(&entered);
        let release = Arc::clone(&release);
        let first = Arc::clone(&first);
        let target = today.clone();
        *rt.day_base_load_hook.lock() = Some(Arc::new(move |date: &str| {
            if date == target && first.swap(false, Ordering::SeqCst) {
                let _ = entered.wait();
                let _ = release.wait();
            }
        }));
    }

    let report_rt = Arc::clone(&rt);
    let report_day = today.clone();
    let report_handle =
        std::thread::spawn(move || report_rt.report(&report_day, &report_day));
    let _ = entered.wait();

    let data = Arc::clone(&rt.data);
    let (event_done_tx, event_done_rx) = std::sync::mpsc::channel();
    let event_handle = std::thread::spawn(move || {
        data.write().record_event(
            "b",
            crate::data::EventKind::Keyboard,
            &Arc::from("test.exe"),
        );
        event_done_tx.send(()).unwrap();
    });
    let started = Instant::now();
    let event_result = event_done_rx.recv_timeout(StdDuration::from_millis(1000));
    let elapsed = started.elapsed();
    let _ = release.wait();
    let report = report_handle
        .join()
        .unwrap()
        .expect("report must finish after the base load resumes");
    event_handle.join().unwrap();

    assert!(
        event_result.is_ok(),
        "record_event must not block while a day base is loading ({elapsed:?})"
    );
    assert!(elapsed < StdDuration::from_millis(1000), "{elapsed:?}");
    assert_eq!(report["current"]["counts"]["a"], 100);
    assert_eq!(report["current"]["counts"]["b"], 1);
    assert_eq!(report["current"]["totals"]["total"], 101);
    assert!(!rt.data.read().needs_base());

    rt.flush().unwrap();
    {
        let db = rt.db.lock();
        assert_eq!(db.get_stats_for_day(&today).get("a"), Some(&100));
        assert_eq!(db.get_stats_for_day(&today).get("b"), Some(&1));
    }
    assert!(!rt.data.read().needs_base());
    assert!(!rt.data.read().has_pending_changes());
}

#[test]
fn report_cache_does_not_keep_degraded_fallback_results() {
    let day = "2000-01-10";
    let prev = "2000-01-09";
    let apps_for = |app: &str, date: &str| {
        HashMap::from([(
            date.to_string(),
            HashMap::from([(app.to_string(), (1u64, 0u64))]),
        )])
    };
    let primary =
        crate::database::tests::FakeBackend::new(crate::database::BackendType::MongoDb);
    primary.seed_day(
        day,
        HashMap::from([("a".into(), 5)]),
        Some((1, 1)),
        apps_for("app.exe", day),
    );
    primary.seed_day(
        prev,
        HashMap::from([("a".into(), 7)]),
        Some((1, 1)),
        apps_for("prev.exe", prev),
    );
    let fallback =
        crate::database::tests::FakeBackend::new(crate::database::BackendType::Sqlite);
    fallback.seed_day(
        day,
        HashMap::from([("a".into(), 3)]),
        Some((1, 1)),
        apps_for("fb.exe", day),
    );
    fallback.seed_day(
        prev,
        HashMap::from([("a".into(), 4)]),
        Some((1, 1)),
        apps_for("fbprev.exe", prev),
    );
    let db = crate::database::tests::database_with_fake_backends(primary.clone(), fallback);
    let rt = runtime_with_db(db);

    primary.set_fail_reads(true);
    let degraded = rt.report(day, day).unwrap();
    assert_eq!(degraded["degraded"], true);
    assert_eq!(degraded["current"]["counts"]["a"], 3);
    assert_eq!(degraded["previous"]["counts"]["a"], 4);
    assert!(rt.report_cache.lock().is_none());
    assert!(
        rt.previous_cache.lock().is_none(),
        "fallback previous result must not be cached"
    );

    primary.set_fail_reads(false);
    rt.db.lock().clear_remote_backoff_for_test();
    let recovered = rt.report(day, day).unwrap();
    assert_eq!(recovered["degraded"], false);
    assert_eq!(recovered["current"]["counts"]["a"], 5);
    assert_eq!(recovered["previous"]["counts"]["a"], 7);
    assert!(rt.report_cache.lock().is_some());
    assert!(rt.previous_cache.lock().is_some());

    // Another observed primary failure invalidates the healthy caches
    // instead of serving them indefinitely.
    primary.set_fail_reads(true);
    rt.db
        .lock()
        .stats_by_day_checked(day, day)
        .expect("fallback has data");
    let degraded_again = rt.report(day, day).unwrap();
    assert_eq!(degraded_again["degraded"], true);
    assert_eq!(degraded_again["current"]["counts"]["a"], 3);
    assert_eq!(degraded_again["previous"]["counts"]["a"], 7);
    assert_ne!(degraded_again["previous"]["counts"]["a"], 4);
    assert!(rt.report_cache.lock().is_none());
    assert!(rt.history_cache.lock().is_empty());
}

#[test]
fn live_key_counts_loads_persisted_base_after_day_rollback() {
    let d1 = "2000-01-10";
    let d2 = Local::now().format("%Y-%m-%d").to_string();
    let mut db = Database::new(":memory:");
    db.upsert_day_snapshot(
        d1,
        &HashMap::from([("a".to_string(), 100u64)]),
        (0, 0),
        &HashMap::new(),
    )
    .unwrap();
    let rt = runtime_with_db(db);
    rt.data.write().rotate_day_for_test(d1);
    let loaded = rt.live_key_counts();
    assert!(
        loaded
            .iter()
            .any(|u| u.key == "a" && u.date.as_str() == d1 && u.count == 100),
        "{loaded:?}"
    );

    rt.data.write().rotate_day_for_test(&d2);
    let now_sec = Local::now().timestamp();
    rt.data.write().record_event_on_day_for_test(
        &d2,
        now_sec,
        "b",
        crate::data::EventKind::Keyboard,
        &Arc::from("test.exe"),
    );
    rt.flush().unwrap();

    rt.data.write().rotate_day_for_test(d1);
    rt.data.write().record_event_on_day_for_test(
        d1,
        947_462_400,
        "a",
        crate::data::EventKind::Keyboard,
        &Arc::from("test.exe"),
    );
    assert!(rt.data.read().needs_base());
    let updates = rt.live_key_counts();
    assert!(
        updates
            .iter()
            .any(|u| u.key == "a" && u.date.as_str() == d1 && u.count == 101),
        "{updates:?}"
    );
    assert_eq!(rt.data.read().get_key_counts().get("a"), Some(&101));
    assert!(!rt.data.read().needs_base());
    let report = rt.report(d1, d1).unwrap();
    assert_eq!(report["current"]["counts"]["a"], 101);
}

#[test]
fn release_ui_memory_clears_decoded_archive_cache() {
    let rt = runtime();
    let archived_at = Local::now() - Duration::days(2);
    let archived_minute = archived_at.timestamp().div_euclid(60) * 60;
    let archived_date = archived_at.format("%Y-%m-%d").to_string();
    {
        let mut activity = rt.activity.lock();
        activity
            .replace_import(&[crate::analytics::Bucket {
                minute: archived_minute,
                date: archived_date.clone(),
                app: "old.exe".into(),
                keys: 7,
                clicks: 2,
                scrolls: 0,
                active_mask: 3,
            }])
            .unwrap();
        let cutoff = crate::activity_archive::utc_day(archived_minute) + 1;
        activity.archive_one_day(cutoff).unwrap().unwrap();
    }
    let first = rt.report(&archived_date, &archived_date).unwrap();
    assert_eq!(first["current"]["activity"]["apps"][0]["app"], "old.exe");
    assert!(rt.activity.lock().archive_cache_len_for_test() > 0);
    assert_eq!(rt.activity.lock().archive_decode_count_for_test(), 1);

    rt.release_ui_memory();
    assert_eq!(rt.activity.lock().archive_cache_len_for_test(), 0);
    assert!(rt.report_cache.lock().is_none());
    assert!(rt.previous_cache.lock().is_none());
    assert!(rt.history_cache.lock().is_empty());

    let second = rt.report(&archived_date, &archived_date).unwrap();
    assert_eq!(second, first);
    assert_eq!(rt.activity.lock().archive_decode_count_for_test(), 2);
    assert_eq!(rt.activity.lock().archive_cache_len_for_test(), 1);
}

#[test]
fn report_accepts_ranges_longer_than_a_year_with_equal_length_previous_period() {
    let rt = runtime();
    seed(&rt);
    let today = Local::now().date_naive();
    let start = (today - Duration::days(400)).to_string();
    let end = today.to_string();
    let previous_start = (today - Duration::days(801)).to_string();
    let previous_end = (today - Duration::days(401)).to_string();
    let previous_day = (today - Duration::days(500)).to_string();
    rt.db
        .lock()
        .upsert_day_snapshot(
            &previous_day,
            &HashMap::from([("a".to_string(), 5u64)]),
            (0, 0),
            &HashMap::new(),
        )
        .unwrap();
    let report = rt.report(&start, &end).unwrap();
    assert_eq!(report["previous_start"], previous_start);
    assert_eq!(report["previous_end"], previous_end);
    let current_daily = report["current"]["daily"].as_array().unwrap();
    let previous_daily = report["previous"]["daily"].as_array().unwrap();
    assert_eq!(current_daily.len(), 401);
    assert_eq!(previous_daily.len(), 401);
    assert_eq!(current_daily[0]["date"], start);
    assert_eq!(current_daily[400]["date"], end);
    assert_eq!(previous_daily[0]["date"], previous_start);
    assert_eq!(previous_daily[400]["date"], previous_end);
    assert_eq!(report["current"]["totals"]["total"], 11);
    assert_eq!(report["previous"]["totals"]["total"], 5);
}

#[test]
fn report_rejects_ranges_whose_previous_period_predates_year_one() {
    let rt = runtime();
    for (start, end) in [
        ("0001-01-01", "9999-12-31"),
        ("0001-01-01", "0001-01-01"),
        ("1013-12-31", "2026-12-29"),
    ] {
        let err = rt.report(start, end).unwrap_err();
        assert!(err.contains("0001-01-01"), "{start}..{end}: {err}");
    }
}
