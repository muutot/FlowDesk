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
fn cached_previous_period_is_serialized_without_deep_cloning() {
    let rt = runtime();
    let seed_day = |date: &str, count: u64| {
        rt.db
            .lock()
            .upsert_day_snapshot(
                date,
                &HashMap::from([("a".to_string(), count)]),
                (0, 0),
                &HashMap::new(),
            )
            .unwrap();
    };
    seed_day("2024-01-01", 5);
    seed_day("2024-01-02", 3);
    seed_day("2023-12-31", 7);

    let first = rt.report("2024-01-01", "2024-01-02").unwrap();
    assert_eq!(first["previous"]["totals"]["total"], 7);
    let cached_previous = rt.previous_cache.lock().as_ref().unwrap().1.clone();
    assert!(Arc::ptr_eq(first.previous_arc(), &cached_previous));

    // A live revision outside the compared range misses report_cache but
    // still reuses the cached previous Arc by pointer rather than cloning it.
    rt.data.write().record_event(
        "b",
        crate::data::EventKind::Keyboard,
        &Arc::from("test.exe"),
    );
    let after = rt.report("2024-01-01", "2024-01-02").unwrap();
    assert_eq!(after["previous"], first["previous"]);
    assert!(Arc::ptr_eq(after.previous_arc(), &cached_previous));
    let serialized = serde_json::to_value(&*after).unwrap();
    assert_eq!(serialized["previous"], after["previous"]);
    assert_eq!(serialized["current"], after["current"]);
}

#[test]
fn live_report_ticks_reuse_persisted_effective_start_until_data_is_persisted() {
    let today = Local::now().format("%Y-%m-%d").to_string();
    let older = (Local::now() - Duration::days(5))
        .format("%Y-%m-%d")
        .to_string();
    let apps_for = |app: &str, date: &str| {
        HashMap::from([(
            date.to_string(),
            HashMap::from([(app.to_string(), (1u64, 0u64))]),
        )])
    };
    let primary =
        crate::database::tests::FakeBackend::new(crate::database::BackendType::MongoDb);
    primary.seed_day(
        &older,
        HashMap::from([("a".into(), 5u64)]),
        Some((1, 1)),
        apps_for("old.exe", &older),
    );
    primary.seed_day(
        &today,
        HashMap::from([("a".into(), 2u64)]),
        Some((1, 1)),
        apps_for("today.exe", &today),
    );
    let fallback =
        crate::database::tests::FakeBackend::new(crate::database::BackendType::Sqlite);
    let db = crate::database::tests::database_with_fake_backends(primary.clone(), fallback);
    let rt = runtime_with_db(db);

    let first = rt.report(&older, &today).unwrap();
    assert_eq!(first["start"], older);
    assert_eq!(first["current"]["totals"]["total"], 7);
    let reads_after_first = primary.read_calls();
    let dates_after_first = primary.dates_read_calls();
    assert!(dates_after_first >= 1);

    // Live input revisions change only the in-memory overlay: the persisted
    // effective-start inputs stay cached and trigger no backend reads.
    for step in 1..=3u64 {
        rt.data.write().record_event(
            "b",
            crate::data::EventKind::Keyboard,
            &Arc::from("live.exe"),
        );
        let report = rt.report(&older, &today).unwrap();
        assert_eq!(report["start"], older);
        assert_eq!(report["current"]["totals"]["total"], 7 + step);
        assert_eq!(primary.read_calls(), reads_after_first);
        assert_eq!(primary.dates_read_calls(), dates_after_first);
    }

    rt.flush().unwrap();
    let after_flush = rt.report(&older, &today).unwrap();
    assert_eq!(after_flush["current"]["totals"]["total"], 10);
    assert!(
        primary.dates_read_calls() > dates_after_first,
        "flush must invalidate the persisted effective-start cache"
    );
    let reads_after_flush = primary.read_calls();
    let dates_after_flush = primary.dates_read_calls();

    // A day rollback bumps persist_revision as well, so the next report must
    // refresh persisted inputs instead of reusing the previous day's cache.
    let yesterday = (Local::now() - Duration::days(1))
        .format("%Y-%m-%d")
        .to_string();
    rt.data.write().rotate_day_for_test(&yesterday);
    let _ = rt.report(&older, &today).unwrap();
    assert!(primary.dates_read_calls() > dates_after_flush);
    assert!(primary.read_calls() > reads_after_flush);
}

#[test]
fn effective_start_cache_invalidates_on_import_and_uses_live_dates() {
    let rt = runtime();
    let today = Local::now().format("%Y-%m-%d").to_string();
    let chosen_start = (Local::now() - Duration::days(30))
        .format("%Y-%m-%d")
        .to_string();
    let imported_day = (Local::now() - Duration::days(5))
        .format("%Y-%m-%d")
        .to_string();

    let empty = rt.report(&chosen_start, &today).unwrap();
    assert_eq!(empty["start"], chosen_start);

    // Live-only events can move the effective start without a persisted
    // change: the cached persisted input is empty, but the live scan sees
    // today's delta.
    seed(&rt);
    let live = rt.report(&chosen_start, &today).unwrap();
    assert_eq!(live["start"], today);
    assert_eq!(live["current"]["totals"]["total"], 11);

    let backup = json!({
        "records": { &imported_day: { "a": 5u64 } }
    })
    .to_string();
    rt.import(&backup, ImportMode::Overwrite).unwrap();
    let imported = rt.report(&chosen_start, &today).unwrap();
    assert_eq!(imported["start"], imported_day);
    assert_eq!(imported["current"]["counts"]["a"], 12);
    assert_eq!(imported["current"]["totals"]["total"], 16);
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
    // Archived activity still counts as data, so the effective range keeps
    // its start even though the only live events are today's.
    assert_eq!(second["start"], archived_date);
    assert_eq!(second["current"]["activity"]["apps"][0]["app"], "old.exe");
    assert_eq!(rt.activity.lock().persisted_base_calls_for_test(), base_calls);
    assert_eq!(rt.activity.lock().archive_decode_count_for_test(), 1);

    rt.flush().unwrap();
    let third = rt.report(&archived_date, &today).unwrap();
    assert_eq!(third["current"]["totals"]["total"], 3);
    assert_eq!(
        rt.activity.lock().persisted_base_calls_for_test(),
        base_calls + 1
    );
    // The save refreshes only the changed day for the current range; the
    // cached previous range is untouched and archive day summaries are reused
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
        base_calls + 1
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
fn report_compares_up_to_366_days_and_skips_longer_ranges() {
    let rt = runtime();
    let seed_day = |date: &str, count: u64| {
        rt.db
            .lock()
            .upsert_day_snapshot(
                date,
                &HashMap::from([("a".to_string(), count)]),
                (0, 0),
                &HashMap::new(),
            )
            .unwrap();
    };
    seed_day("2024-01-01", 5);
    seed_day("2024-12-31", 3);
    seed_day("2023-06-01", 7);

    // 2024 is a leap year: 366 inclusive days still compare with the equal
    // length previous period, zero-filled to all 366 dates.
    let report = rt.report("2024-01-01", "2024-12-31").unwrap();
    assert_eq!(report["start"], "2024-01-01");
    assert_eq!(report["compare"], true);
    assert_eq!(report["previous_start"], "2022-12-31");
    assert_eq!(report["previous_end"], "2023-12-31");
    assert_eq!(report["current"]["totals"]["total"], 8);
    assert_eq!(report["previous"]["totals"]["total"], 7);
    assert_eq!(report["current"]["daily"].as_array().unwrap().len(), 366);
    assert_eq!(report["previous"]["daily"].as_array().unwrap().len(), 366);
    assert_eq!(report["previous"]["daily"][0]["date"], "2022-12-31");

    // 367 days stops comparing and returns aggregate data only: no daily
    // series (neither zero-filled nor sparse) and no per-day activity points.
    let long = rt.report("2024-01-01", "2025-01-01").unwrap();
    assert_eq!(long["start"], "2024-01-01");
    assert_eq!(long["compare"], false);
    assert!(long["previous"].is_null());
    assert!(long["previous_start"].is_null());
    assert!(long["previous_end"].is_null());
    assert!(long["current"]["daily"].as_array().unwrap().is_empty());
    assert!(long["current"]["activity"]["daily"]
        .as_array()
        .unwrap()
        .is_empty());
    assert_eq!(long["current"]["totals"]["total"], 8);
    assert_eq!(long["current"]["active_days"], 2);
}

#[test]
fn report_start_is_the_later_of_chosen_start_and_earliest_data_date() {
    let rt = runtime();
    let today = Local::now().date_naive();
    let chosen_start = (today - Duration::days(30)).to_string();
    let data_date = (today - Duration::days(20)).to_string();
    let end = today.to_string();
    rt.db
        .lock()
        .upsert_day_snapshot(
            &data_date,
            &HashMap::from([("a".to_string(), 5u64)]),
            (0, 0),
            &HashMap::new(),
        )
        .unwrap();
    seed(&rt);

    let report = rt.report(&chosen_start, &end).unwrap();
    assert_eq!(report["start"], data_date);
    assert_eq!(report["end"], end);
    let daily = report["current"]["daily"].as_array().unwrap();
    // Effective span is 21 days, so the daily series is zero-filled from the
    // effective start and the previous period uses that same length.
    assert_eq!(daily.len(), 21);
    assert_eq!(daily[0]["date"], data_date);
    assert_eq!(daily[0]["total"], 5);
    assert_eq!(daily[20]["date"], end);
    assert_eq!(daily[20]["total"], 11);
    assert_eq!(report["compare"], true);
    assert_eq!(
        report["previous_end"],
        (today - Duration::days(21)).to_string()
    );

    // An empty range keeps the chosen start and zero-fills the short series.
    let empty_start = (today - Duration::days(40)).to_string();
    let empty_end = (today - Duration::days(31)).to_string();
    let empty = rt.report(&empty_start, &empty_end).unwrap();
    assert_eq!(empty["start"], empty_start);
    assert_eq!(empty["compare"], true);
    let daily = empty["current"]["daily"].as_array().unwrap();
    assert_eq!(daily.len(), 10);
    assert!(daily.iter().all(|day| day["total"] == 0));
    assert_eq!(empty["current"]["totals"]["total"], 0);
}

#[test]
fn report_accepts_calendar_edge_ranges_without_comparison() {
    // No data exists, so effective starts stay at the chosen dates.
    let rt = runtime();
    let single = rt.report("0001-01-01", "0001-01-01").unwrap();
    assert_eq!(single["start"], "0001-01-01");
    assert_eq!(single["compare"], false);
    assert!(single["previous"].is_null());
    assert_eq!(single["current"]["daily"].as_array().unwrap().len(), 1);

    let huge = rt.report("0001-01-01", "9999-12-31").unwrap();
    assert_eq!(huge["start"], "0001-01-01");
    assert_eq!(huge["compare"], false);
    assert!(huge["previous"].is_null());
    // Over one year the daily array contains only days with data (none here).
    assert!(huge["current"]["daily"].as_array().unwrap().is_empty());

    let edge = rt.report("1013-12-31", "2026-12-29").unwrap();
    assert_eq!(edge["compare"], false);
    assert!(edge["previous"].is_null());
}

#[test]
fn single_day_flush_refreshes_only_changed_day_and_matches_cold_report() {
    let today = Local::now().format("%Y-%m-%d").to_string();
    let mid = (Local::now() - Duration::days(2))
        .format("%Y-%m-%d")
        .to_string();
    let prev = (Local::now() - Duration::days(5))
        .format("%Y-%m-%d")
        .to_string();
    let apps_for = |app: &str, date: &str| {
        HashMap::from([(
            date.to_string(),
            HashMap::from([(app.to_string(), (1u64, 1u64))]),
        )])
    };
    let primary =
        crate::database::tests::FakeBackend::new(crate::database::BackendType::MongoDb);
    primary.seed_day(
        &prev,
        HashMap::from([("a".into(), 7u64)]),
        Some((2, 3)),
        apps_for("prev.exe", &prev),
    );
    primary.seed_day(
        &mid,
        HashMap::from([("a".into(), 4u64)]),
        Some((1, 1)),
        apps_for("mid.exe", &mid),
    );
    primary.seed_day(
        &today,
        HashMap::from([("a".into(), 5u64)]),
        Some((1, 2)),
        apps_for("today.exe", &today),
    );
    let fallback =
        crate::database::tests::FakeBackend::new(crate::database::BackendType::Sqlite);
    let db = crate::database::tests::database_with_fake_backends(primary.clone(), fallback);
    let rt = runtime_with_db(db);

    let first = rt.report(&mid, &today).unwrap();
    assert_eq!(first["current"]["totals"]["total"], 9);
    assert_eq!(first["previous"]["totals"]["total"], 7);
    let bases_before = rt.activity.lock().persisted_base_calls_for_test();
    let reads_before = primary.read_calls();

    {
        let mut data = rt.data.write();
        for _ in 0..3 {
            data.record_event(
                "a",
                crate::data::EventKind::Keyboard,
                &Arc::from("live.exe"),
            );
        }
    }
    rt.flush().unwrap();
    let after = rt.report(&mid, &today).unwrap();
    assert_eq!(after["current"]["totals"]["total"], 12);
    assert_eq!(after["current"]["counts"]["a"], 12);
    assert_eq!(after["previous"]["totals"]["total"], 7);
    // Only today changed: the current range calls persisted_base once, the
    // cached previous range is not rebuilt at all.
    assert_eq!(
        rt.activity.lock().persisted_base_calls_for_test(),
        bases_before + 1
    );
    // One dates read (effective-start invalidation) plus three single-day
    // wide-table reads for today: the previous range is not re-read.
    assert_eq!(
        primary.read_calls() - reads_before,
        4,
        "flush must query only the changed day and persisted dates"
    );

    // A cold rebuild from the same database/store must match, including
    // activity and the day-level subtraction that avoids double counting.
    rt.release_ui_memory();
    let cold = rt.report(&mid, &today).unwrap();
    assert_eq!(after["current"]["totals"], cold["current"]["totals"]);
    assert_eq!(after["current"]["counts"], cold["current"]["counts"]);
    assert_eq!(after["current"]["daily"], cold["current"]["daily"]);
    assert_eq!(after["current"]["apps"], cold["current"]["apps"]);
    assert_eq!(after["current"]["activity"], cold["current"]["activity"]);
    assert_eq!(after["previous"]["totals"], cold["previous"]["totals"]);
    assert_eq!(after["previous"]["counts"], cold["previous"]["counts"]);
    assert_eq!(after["previous"]["daily"], cold["previous"]["daily"]);
    assert_eq!(after["previous"]["apps"], cold["previous"]["apps"]);
    assert_eq!(after["previous"]["peak_kps"], cold["previous"]["peak_kps"]);
    assert_eq!(after["previous"]["peak_cps"], cold["previous"]["peak_cps"]);
}

#[test]
fn persisted_period_releases_db_lock_while_activity_scans() {
    use std::sync::atomic::AtomicBool;
    use std::sync::{Barrier, Mutex};
    use std::time::Duration as StdDuration;

    let rt = Arc::new(runtime());
    seed(&rt);
    let today = Local::now().format("%Y-%m-%d").to_string();
    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let first = Arc::new(AtomicBool::new(true));
    {
        let entered = Arc::clone(&entered);
        let release = Arc::clone(&release);
        let first = Arc::clone(&first);
        rt.activity
            .lock()
            .set_persisted_base_hook_for_test(Some(Arc::new(move || {
                if first.swap(false, Ordering::SeqCst) {
                    let _ = entered.wait();
                    let _ = release.wait();
                }
            })));
    }
    let report_rt = Arc::clone(&rt);
    let report_day = today.clone();
    let handle = std::thread::spawn(move || report_rt.report(&report_day, &report_day));
    let entered_ok = {
        // The hook is entered from the report thread; wait outside the activity lock.
        let _ = entered.wait();
        true
    };
    assert!(entered_ok);
    let db_available = rt.db.try_lock().is_some();
    let _ = release.wait();
    let result = handle.join().unwrap();
    rt.activity
        .lock()
        .set_persisted_base_hook_for_test(None);
    assert!(
        db_available,
        "report must release the database lock before scanning activity"
    );
    assert!(result.is_ok(), "{result:?}");
    // Keep the test's unused imports warning-free across feature sets.
    let _ = (Mutex::new(()), StdDuration::from_millis(0));
}

#[test]
fn huge_range_cache_is_aggregate_only_and_keeps_live_overlay() {
    let today_date = Local::now().date_naive();
    let today = today_date.format("%Y-%m-%d").to_string();
    let day1 = (today_date - Duration::days(900))
        .format("%Y-%m-%d")
        .to_string();
    let day2 = (today_date - Duration::days(400))
        .format("%Y-%m-%d")
        .to_string();
    let day3 = (today_date - Duration::days(30))
        .format("%Y-%m-%d")
        .to_string();
    let start = (today_date - Duration::days(1000))
        .format("%Y-%m-%d")
        .to_string();
    let apps_for = |app: &str| HashMap::from([(app.to_string(), (1u64, 1u64))]);
    let mut db = Database::new(":memory:");
    for (date, key, count, app) in [
        (&day1, "a", 5u64, "old.exe"),
        (&day2, "b", 7u64, "mid.exe"),
        (&day3, "c", 3u64, "recent.exe"),
        (&today, "a", 3u64, "today.exe"),
    ] {
        db.upsert_day_snapshot(
            date,
            &HashMap::from([(key.to_string(), count)]),
            (1, 1),
            &apps_for(app),
        )
        .unwrap();
    }
    let rt = runtime_with_db(db);
    for (key, count) in [("b", 2), ("a", 1)] {
        for _ in 0..count {
            rt.data.write().record_event(
                key,
                crate::data::EventKind::Keyboard,
                &Arc::from("live.exe"),
            );
        }
    }
    let first = rt.report(&start, &today).unwrap();
    assert_eq!(first["start"], day1);
    assert_eq!(first["current"]["totals"]["total"], 21);
    assert_eq!(first["current"]["counts"]["a"], 9);
    assert_eq!(first["current"]["counts"]["b"], 9);
    assert_eq!(first["current"]["active_days"], 4);
    assert!(first["current"]["daily"].as_array().unwrap().is_empty());
    assert!(first["current"]["activity"]["daily"]
        .as_array()
        .unwrap()
        .is_empty());
    {
        let cache = rt.history_cache.lock();
        let entry = cache
            .iter()
            .find(|entry| entry.start == day1 && entry.end == today)
            .expect("huge range must be cached");
        assert!(entry.period.aggregate_only);
        assert!(
            entry.period.stats_by_day.keys().all(|date| date == &today),
            "only live overlay dates keep per-day stats: {:?}",
            entry.period.stats_by_day.keys().collect::<Vec<_>>()
        );
        assert!(entry.period.apps_by_day.keys().all(|date| date == &today));
        assert!(entry.period.daily.keys().all(|date| date == &today));
        assert!(entry.period.peaks_by_day.keys().all(|date| date == &today));
        assert_eq!(entry.period.stats_by_day[&today].get("a"), Some(&3));
    }

    rt.data.write().record_event(
        "c",
        crate::data::EventKind::Keyboard,
        &Arc::from("live.exe"),
    );
    let base_calls = rt.activity.lock().persisted_base_calls_for_test();
    let second = rt.report(&start, &today).unwrap();
    assert_eq!(second["current"]["totals"]["total"], 22);
    assert_eq!(second["current"]["active_days"], 4);
    assert_eq!(
        rt.activity.lock().persisted_base_calls_for_test(),
        base_calls,
        "live input must reuse the aggregate-only history cache"
    );
    {
        let cache = rt.history_cache.lock();
        let entry = cache
            .iter()
            .find(|entry| entry.start == day1 && entry.end == today)
            .unwrap();
        assert!(entry.period.stats_by_day.keys().all(|date| date == &today));
        assert!(entry.period.apps_by_day.keys().all(|date| date == &today));
    }

    rt.release_ui_memory();
    assert!(rt.history_cache.lock().is_empty());
    let cold = rt.report(&start, &today).unwrap();
    assert_eq!(second["current"], cold["current"]);
    {
        let cache = rt.history_cache.lock();
        let entry = cache
            .iter()
            .find(|entry| entry.start == day1 && entry.end == today)
            .expect("cold report must cache the aggregate-only range");
        assert!(entry.period.aggregate_only);
        assert!(entry.period.stats_by_day.keys().all(|date| date == &today));
        assert!(entry.period.daily.keys().all(|date| date == &today));
    }
}
