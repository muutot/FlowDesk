use std::sync::atomic::{AtomicBool, Ordering};
use super::*;

#[test]
fn no_app_seals_open_and_starts_nothing() {
    let s = session("chrome.exe", 100);
    assert_eq!(decide(Some(&s), None, 105, 0), Decision::SealOnly);
}

#[test]
fn focus_change_starts_new() {
    let s = session("code.exe", 100);
    assert_eq!(
        decide(Some(&s), Some("chrome.exe"), 105, 0),
        Decision::StartNew
    );
}

#[test]
fn thirty_seconds_rolls_same_app() {
    let s = session("code.exe", 100);
    assert_eq!(
        decide(Some(&s), Some("code.exe"), 130, 0),
        Decision::StartNew
    );
    assert_eq!(
        decide(Some(&s), Some("code.exe"), 129, 0),
        Decision::Continue
    );
}

#[test]
fn idle_seals_without_opening_new() {
    let s = session("code.exe", 100);
    assert_eq!(
        decide(Some(&s), Some("code.exe"), 105, IDLE_AFTER_SECS),
        Decision::SealOnly
    );
    assert_eq!(decide(None, Some("code.exe"), 105, IDLE_AFTER_SECS), Decision::Continue);
}

#[test]
fn probe_same_app_focus_after_sleep_must_not_count_sleep_gap() {
    let s = test_sampler();
    // Session opens at t=100 on code.exe.
    s.on_focus_change(Arc::from("code.exe"), 0, 100).unwrap();
    // Tick at t=110 establishes prev_tick=110 (no sleep yet).
    s.tick(Some("code.exe"), 0, 110).unwrap();
    // Simulate wake at t=1000 (>15s gap) with SAME app focus event.
    s.on_focus_change(Arc::from("code.exe"), 0, 1000).unwrap();
    s.finish_at(1000).unwrap();
    let rows = s.report("0001-01-01", "9999-12-31").unwrap();
    let code = rows.iter().find(|r| r.app == "code.exe").unwrap();
    // Expected: 100..110 = 10s (sealed at prev tick); sleep gap 110..1000 NOT counted.
    // Buggy: 100..1000 = 900s.
    assert!(
        code.seconds <= 20,
        "sleep gap must not be counted; got {}s",
        code.seconds
    );
}

#[test]
fn probe_idle_then_recovery_reopens_and_counts() {
    let s = test_sampler();
    s.on_focus_change(Arc::from("code.exe"), 0, 100).unwrap();
    // Idle hits threshold: seal at last_active (100), no reopen.
    s.tick(Some("code.exe"), IDLE_AFTER_SECS, 290).unwrap();
    // Input recovers: idle low again, same app -> should reopen a new session.
    s.on_focus_change(Arc::from("code.exe"), 0, 300).unwrap();
    let mut now = 305;
    while now <= 320 {
        s.tick(Some("code.exe"), 0, now).unwrap();
        now += 5;
    }
    s.finish_at(320).unwrap();
    let rows = s.report("0001-01-01", "9999-12-31").unwrap();
    let code = rows.iter().find(|r| r.app == "code.exe").unwrap();
    // 100..100 -> 0s (dropped) + 300..320 -> 20s
    assert_eq!(code.seconds, 20, "idle gap must not be counted, only recovery segment");
}

#[test]
fn long_idle_between_five_second_ticks_is_not_counted() {
    let s = test_sampler();
    s.on_focus_change(Arc::from("code.exe"), 0, 100).unwrap();
    let mut now = 105;
    while now <= 280 {
        s.tick(Some("code.exe"), now - 100, now).unwrap();
        now += 5;
    }
    s.finish_at(280).unwrap();
    let rows = s.report("0001-01-01", "9999-12-31").unwrap();
    let code: u64 = rows
        .iter()
        .filter(|r| r.app == "code.exe")
        .map(|r| r.seconds)
        .sum();
    assert_eq!(code, 0, "3 minutes of pure idle must not count as usage");
}

#[test]
fn idle_grace_tail_is_discarded_at_idle_threshold() {
    let s = test_sampler();
    s.on_focus_change(Arc::from("code.exe"), 0, 100).unwrap();
    s.tick(Some("code.exe"), 0, 105).unwrap();
    s.tick(Some("code.exe"), 0, 110).unwrap();
    let mut now = 115;
    while now <= 290 {
        s.tick(Some("code.exe"), now - 110, now).unwrap();
        now += 5;
    }
    s.finish_at(290).unwrap();
    let rows = s.report("0001-01-01", "9999-12-31").unwrap();
    let code: u64 = rows
        .iter()
        .filter(|r| r.app == "code.exe")
        .map(|r| r.seconds)
        .sum();
    assert_eq!(
        code, 10,
        "only active 100..110 counts; idle 110..290 is dropped"
    );
}

#[test]
fn idle_resume_before_threshold_commits_pending_tail() {
    let s = test_sampler();
    s.on_focus_change(Arc::from("code.exe"), 0, 100).unwrap();
    s.tick(Some("code.exe"), 0, 105).unwrap();
    s.tick(Some("code.exe"), 0, 110).unwrap();
    // Idle 110..280 (170s, still below the 180s threshold).
    let mut now = 115;
    while now <= 280 {
        s.tick(Some("code.exe"), now - 110, now).unwrap();
        now += 5;
    }
    // Input resumes: the uncommitted tail is now real usage.
    s.tick(Some("code.exe"), 0, 280).unwrap();
    s.tick(Some("code.exe"), 0, 290).unwrap();
    s.finish_at(290).unwrap();
    let rows = s.report("0001-01-01", "9999-12-31").unwrap();
    let code: u64 = rows
        .iter()
        .filter(|r| r.app == "code.exe")
        .map(|r| r.seconds)
        .sum();
    assert_eq!(code, 10 + 170 + 10);
}

#[test]
fn same_app_focus_uses_real_last_input_time() {
    let s = test_sampler();
    s.on_focus_change(Arc::from("code.exe"), 0, 100).unwrap();
    s.tick(Some("code.exe"), 0, 105).unwrap();
    s.tick(Some("code.exe"), 0, 110).unwrap();
    // 10s idle at t=120: the last real input was at 110, not 120.
    s.on_focus_change(Arc::from("code.exe"), 10, 120).unwrap();
    let mut now = 125;
    while now <= 290 {
        s.tick(Some("code.exe"), now - 110, now).unwrap();
        now += 5;
    }
    s.finish_at(290).unwrap();
    let rows = s.report("0001-01-01", "9999-12-31").unwrap();
    let code: u64 = rows
        .iter()
        .filter(|r| r.app == "code.exe")
        .map(|r| r.seconds)
        .sum();
    assert_eq!(
        code, 10,
        "focus event must not push last_active past the last input"
    );
}

#[test]
fn idle_gap_crossed_between_ticks_is_dropped_on_resume() {
    let s = test_sampler();
    s.on_focus_change(Arc::from("code.exe"), 0, 100).unwrap();
    s.tick(Some("code.exe"), 0, 105).unwrap();
    s.tick(Some("code.exe"), 0, 110).unwrap();
    // Keep the 5s cadence so the long gap is not mistaken for a sleep: idle is
    // still below the threshold at the last tick before input recovers.
    let mut now = 115;
    while now < 285 {
        s.tick(Some("code.exe"), now - 110, now).unwrap();
        now += 5;
    }
    s.tick(Some("code.exe"), 177, 287).unwrap();
    // Input resumes at 291; idle is only 1s at the next tick, but 181s passed
    // since the last real input recorded in `last_active`.
    s.tick(Some("code.exe"), 1, 292).unwrap();
    let mut now = 297;
    while now <= 320 {
        s.tick(Some("code.exe"), 0, now).unwrap();
        now += 5;
    }
    s.finish_at(320).unwrap();
    let rows = s.report("0001-01-01", "9999-12-31").unwrap();
    let code = rows.iter().find(|r| r.app == "code.exe").unwrap();
    assert_eq!(code.seconds, 10 + 29, "idle tail 110..291 must be dropped");
}

#[test]
fn idle_gap_crossed_between_ticks_is_dropped_on_focus_change() {
    let s = test_sampler();
    s.on_focus_change(Arc::from("code.exe"), 0, 100).unwrap();
    s.tick(Some("code.exe"), 0, 105).unwrap();
    s.tick(Some("code.exe"), 0, 110).unwrap();
    let mut now = 115;
    while now < 285 {
        s.tick(Some("code.exe"), now - 110, now).unwrap();
        now += 5;
    }
    s.tick(Some("code.exe"), 177, 287).unwrap();
    s.on_focus_change(Arc::from("chrome.exe"), 0, 291).unwrap();
    s.tick(Some("chrome.exe"), 0, 296).unwrap();
    s.tick(Some("chrome.exe"), 0, 301).unwrap();
    s.finish_at(301).unwrap();
    let rows = s.report("0001-01-01", "9999-12-31").unwrap();
    let code = rows.iter().find(|r| r.app == "code.exe").unwrap();
    let chrome = rows.iter().find(|r| r.app == "chrome.exe").unwrap();
    assert_eq!(code.seconds, 10);
    assert_eq!(chrome.seconds, 10);
}

#[test]
fn same_app_focus_after_missed_idle_gap_reseals_old_session() {
    let s = test_sampler();
    s.on_focus_change(Arc::from("code.exe"), 0, 100).unwrap();
    s.tick(Some("code.exe"), 0, 105).unwrap();
    s.tick(Some("code.exe"), 0, 110).unwrap();
    let mut now = 115;
    while now < 285 {
        s.tick(Some("code.exe"), now - 110, now).unwrap();
        now += 5;
    }
    s.tick(Some("code.exe"), 177, 287).unwrap();
    s.on_focus_change(Arc::from("code.exe"), 0, 291).unwrap();
    let mut now = 296;
    while now <= 320 {
        s.tick(Some("code.exe"), 0, now).unwrap();
        now += 5;
    }
    s.finish_at(320).unwrap();
    let rows = s.report("0001-01-01", "9999-12-31").unwrap();
    let code = rows.iter().find(|r| r.app == "code.exe").unwrap();
    assert_eq!(code.seconds, 10 + 29);
}

#[test]
fn first_tick_with_no_open_session_starts_now_instead_of_backdating() {
    let s = test_sampler();
    // Startup seed does not notify subscribers, so the first tick sees an
    // empty open session with idle_secs > 0.
    s.tick(Some("code.exe"), 60, 1000).unwrap();
    assert_eq!(
        s.open_session_for_test(),
        Some(("code.exe".to_string(), 1000))
    );
    s.finish_at(1005).unwrap();
    let rows = s.report("0001-01-01", "9999-12-31").unwrap();
    let code = rows.iter().find(|r| r.app == "code.exe").unwrap();
    assert_eq!(code.seconds, 5, "pre-observation idle time must not count");
}

#[test]
fn first_tick_after_import_starts_now_instead_of_backdating() {
    let s = test_sampler();
    let base = Local
        .with_ymd_and_hms(2026, 1, 15, 10, 0, 0)
        .single()
        .unwrap()
        .timestamp();
    s.on_focus_change(Arc::from("code.exe"), 0, base).unwrap();
    s.tick(Some("code.exe"), 0, base + 10).unwrap();
    s.tick(Some("code.exe"), 0, base + 20).unwrap();
    let backup = vec![UsageBackupRow {
        date: date_of(base),
        app: "backup.exe".into(),
        seconds: 5,
    }];
    s.import_at(&backup, crate::database::ImportMode::Merge, base + 30)
        .unwrap();
    // idle_secs=60: the last input predates the import, but the sampler was
    // reset by the import and must not backfill pre-import time.
    s.tick(Some("chrome.exe"), 60, base + 35).unwrap();
    assert_eq!(
        s.open_session_for_test(),
        Some(("chrome.exe".to_string(), base + 35))
    );
    s.tick(Some("chrome.exe"), 60, base + 45).unwrap();
    s.tick(Some("chrome.exe"), 60, base + 55).unwrap();
    s.finish_at(base + 65).unwrap();
    let rows = s.report(&date_of(base), &date_of(base)).unwrap();
    let chrome = rows.iter().find(|r| r.app == "chrome.exe").unwrap();
    let backup = rows.iter().find(|r| r.app == "backup.exe").unwrap();
    assert_eq!(chrome.seconds, 30, "chrome only counts from its first tick");
    assert_eq!(backup.seconds, 5);
}

#[test]
fn finish_at_cuts_a_sleep_gap_at_the_previous_tick() {
    let s = test_sampler();
    s.on_focus_change(Arc::from("code.exe"), 0, 100).unwrap();
    s.tick(Some("code.exe"), 0, 110).unwrap();
    // Wake at 1000 and exit before the first tick: the sleep gap 110..1000
    // must not be counted.
    s.finish_at(1000).unwrap();
    let rows = s.report("0001-01-01", "9999-12-31").unwrap();
    let code = rows.iter().find(|r| r.app == "code.exe").unwrap();
    assert_eq!(code.seconds, 10);
    assert!(s.open_session_for_test().is_none());
}

#[test]
fn import_at_cuts_a_sleep_gap_at_the_previous_tick() {
    let s = test_sampler();
    s.on_focus_change(Arc::from("code.exe"), 0, 100).unwrap();
    s.tick(Some("code.exe"), 0, 110).unwrap();
    let backup = vec![UsageBackupRow {
        date: date_of(100),
        app: "chrome.exe".into(),
        seconds: 90,
    }];
    s.import_at(&backup, crate::database::ImportMode::Merge, 1000)
        .unwrap();
    let rows = s.report("0001-01-01", "9999-12-31").unwrap();
    let code = rows.iter().find(|r| r.app == "code.exe").unwrap();
    let chrome = rows.iter().find(|r| r.app == "chrome.exe").unwrap();
    assert_eq!(code.seconds, 10);
    assert_eq!(chrome.seconds, 90);
}

#[test]
fn finish_at_without_previous_tick_seals_at_now() {
    let s = test_sampler();
    *s.open.lock() = session("code.exe", 100);
    s.finish_at(160).unwrap();
    let rows = s.report("0001-01-01", "9999-12-31").unwrap();
    let code = rows.iter().find(|r| r.app == "code.exe").unwrap();
    assert_eq!(code.seconds, 60);
}

#[test]
fn focus_change_seals_old_and_opens_new_immediately() {
    let s = test_sampler();
    s.on_focus_change(Arc::from("code.exe"), 0, 100).unwrap();
    // A tick 10s later with the same app (idle low) must not re-seal.
    s.tick(Some("code.exe"), 0, 110).unwrap();
    s.on_focus_change(Arc::from("chrome.exe"), 0, 120).unwrap();
    s.tick(Some("chrome.exe"), 0, 130).unwrap();
    s.finish_at(130).unwrap();
    let rows = s.report("0001-01-01", "9999-12-31").unwrap();
    assert_eq!(rows.len(), 2);
    let code = rows.iter().find(|r| r.app == "code.exe").unwrap();
    let chrome = rows.iter().find(|r| r.app == "chrome.exe").unwrap();
    assert_eq!(code.seconds, 20); // 100..120
    assert_eq!(chrome.seconds, 10); // 120..130
}

#[test]
fn sealed_session_is_split_at_local_hour_boundaries() {
    // Use the local timezone so the helper's boundary math matches the
    // application's date/hour attribution exactly.
    let naive = chrono::NaiveDate::from_ymd_opt(2026, 1, 15)
        .unwrap()
        .and_hms_opt(23, 55, 0)
        .unwrap();
    let start = Local
        .from_local_datetime(&naive)
        .single()
        .expect("unambiguous local test time")
        .timestamp();
    let seal = start + 600; // crosses midnight into the next day
    let segments = split_session_segments(start, seal);
    assert_eq!(segments.len(), 2);
    assert_eq!(segments.iter().map(|(_, s)| *s).sum::<i64>(), 600);
    assert_ne!(date_of(segments[0].0), date_of(segments[1].0));
    assert_eq!(date_of(segments[1].0), "2026-01-16");
}

#[test]
fn clock_rollback_does_not_drop_an_accumulated_session() {
    let s = test_sampler();
    // Use a fixed, unambiguous local time near noon so the test never
    // straddles an hour or day boundary.
    let now = Local::now().timestamp();
    s.on_focus_change(Arc::from("code.exe"), 0, now).unwrap();
    s.on_focus_change(Arc::from("code.exe2"), 0, now + 10).unwrap();
    // Backward jump after a forward-sealed segment; the earlier row stays.
    s.on_focus_change(Arc::from("chrome.exe"), 0, now).unwrap();
    let rows = s
        .store()
        .report("0001-01-01", "9999-12-31")
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].app, "code.exe");
    assert_eq!(rows[0].seconds, 10);
    s.finish_at(now).unwrap();
}

#[test]
fn unknown_focus_does_not_create_a_row() {
    let s = test_sampler();
    s.on_focus_change(Arc::from("unknown"), 0, 100).unwrap();
    s.tick(Some("unknown"), 0, 110).unwrap();
    s.finish().unwrap();
    assert!(s.report("0001-01-01", "9999-12-31").unwrap().is_empty());
}

#[test]
fn app_monitor_subscription_seals_on_focus_event() {
    // Simulate the OS hook by calling set_current_at_with_idle directly; a
    // subscribed sampler must seal/open sessions immediately, using the event
    // time. Pass idle=0 so the test does not depend on the machine's real idle.
    let monitor = Arc::new(crate::app_monitor::AppMonitor::new());
    let sampler = Sampler::new(Path::new(":memory:"), monitor.clone()).unwrap();
    // Wire the same subscription spawn() uses, but without the timer thread.
    let s = sampler.clone();
    monitor.subscribe(Arc::new(move |app: Arc<str>, at: i64, idle: i64| {
        let _ = s.on_focus_change(app, idle, at);
    }));
    monitor.set_current_at_with_idle(Arc::from("code.exe"), 100, 0);
    monitor.set_current_at_with_idle(Arc::from("chrome.exe"), 110, 0);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while sampler.open_session_for_test() != Some(("chrome.exe".to_string(), 110)) {
        assert!(
            std::time::Instant::now() < deadline,
            "async focus subscriber did not process both events"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    sampler.finish_at(120).unwrap();
    let rows = sampler.report("0001-01-01", "9999-12-31").unwrap();
    // code.exe: 100..110 -> 10s; chrome.exe: 110..120 -> 10s.
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|r| r.seconds == 10));
}

#[test]
fn blocked_import_does_not_hold_state_locks_or_block_focus_enqueue() {
    let monitor = Arc::new(crate::app_monitor::AppMonitor::new());
    let sampler = Sampler::new(Path::new(":memory:"), monitor.clone()).unwrap();
    let base = Local
        .with_ymd_and_hms(2026, 1, 15, 10, 0, 0)
        .single()
        .unwrap()
        .timestamp();
    let date = date_of(base);
    sampler
        .on_focus_change(Arc::from("code.exe"), 0, base)
        .unwrap();
    sampler.tick(Some("code.exe"), 0, base + 10).unwrap();
    sampler.tick(Some("code.exe"), 0, base + 20).unwrap();
    let focus_sampler = sampler.clone();
    monitor.subscribe(Arc::new(move |app: Arc<str>, at: i64, idle: i64| {
        let _ = focus_sampler.on_focus_change(app, idle, at);
    }));
    let (seen_tx, seen_rx) = std::sync::mpsc::channel();
    monitor.subscribe(Arc::new(move |app: Arc<str>, at: i64, _idle: i64| {
        let _ = seen_tx.send((app.to_string(), at));
    }));
    // Hold the store connection so import_at stalls inside its first write.
    let conn_guard = sampler.store.conn.lock();
    let import_sampler = sampler.clone();
    let import_date = date.clone();
    let import_thread = std::thread::spawn(move || {
        let backup = vec![UsageBackupRow {
            date: import_date,
            app: "chrome.exe".into(),
            seconds: 30,
        }];
        import_sampler.import_at(&backup, crate::database::ImportMode::Merge, base + 30)
    });
    // Wait until import_at has transitioned the in-memory state and is
    // blocked on the store write.
    let mut spins = 0;
    while sampler.open_session_for_test().is_some() {
        std::thread::yield_now();
        spins += 1;
        assert!(spins < 100_000_000, "import never reached the store write");
    }
    // The state locks are not held across database I/O: reading the open
    // session must work while the import is blocked.
    assert!(sampler.open_session_for_test().is_none());
    let (resolved_tx, resolved_rx) = std::sync::mpsc::channel();
    monitor.install_event_queue_for_test(Arc::new(move |hwnd| {
        let _ = resolved_tx.send(hwnd);
        format!("app{hwnd}.exe")
    }));
    // Hook-thread enqueue must return immediately even though the import
    // holds the write lock and the worker is about to block on it.
    let enqueue_start = std::time::Instant::now();
    for hwnd in 1..=8usize {
        monitor.submit_focus_event_with_idle(hwnd, base + 40 + hwnd as i64, 0);
    }
    assert!(enqueue_start.elapsed() < std::time::Duration::from_secs(1));
    resolved_rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("worker did not pick up the first queued event");
    drop(conn_guard);
    import_thread.join().unwrap().unwrap();
    let mut events = Vec::new();
    for _ in 0..8 {
        events.push(
            seen_rx
                .recv_timeout(std::time::Duration::from_secs(5))
                .expect("worker dropped queued focus events"),
        );
    }
    let expected: Vec<(String, i64)> = (1..=8usize)
        .map(|hwnd| (format!("app{hwnd}.exe"), base + 40 + hwnd as i64))
        .collect();
    assert_eq!(events, expected);
    sampler.finish_at(base + 60).unwrap();
    let rows = sampler.report(&date, &date).unwrap();
    let seconds = |app: &str| {
        rows.iter()
            .find(|row| row.app == app)
            .map(|row| row.seconds)
            .unwrap_or(0)
    };
    assert_eq!(seconds("code.exe"), 30);
    assert_eq!(seconds("chrome.exe"), 30);
    assert_eq!(seconds("app1.exe"), 1);
    assert_eq!(seconds("app8.exe"), 12);
}

#[test]
fn blocked_store_does_not_stall_current_app_or_drop_focus_events() {
    let monitor = Arc::new(crate::app_monitor::AppMonitor::new());
    let sampler = Sampler::new(Path::new(":memory:"), monitor.clone()).unwrap();
    let base = Local
        .with_ymd_and_hms(2026, 1, 15, 10, 0, 0)
        .single()
        .unwrap()
        .timestamp();
    let date = date_of(base);
    let focus_sampler = sampler.clone();
    monitor.subscribe(Arc::new(move |app: Arc<str>, at: i64, idle: i64| {
        let _ = focus_sampler.on_focus_change(app, idle, at);
    }));
    let (seen_tx, seen_rx) = std::sync::mpsc::channel();
    monitor.subscribe(Arc::new(move |app: Arc<str>, at: i64, _idle: i64| {
        let _ = seen_tx.send((app.to_string(), at));
    }));
    monitor.install_event_queue_for_test(Arc::new(|hwnd| format!("app{hwnd}.exe")));
    // Simulate a long import/DB write holding the sampler write lock.
    let write_guard = sampler.write_lock.lock();
    let count = 80usize;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    for hwnd in 1..=count {
        monitor.submit_focus_event_with_idle(hwnd, base + hwnd as i64, 0);
        // Wait for the resolver to publish each current app so the bounded
        // hook queue never overflows; the subscriber queue still accumulates
        // all 80 events behind the held write lock.
        let expected = format!("app{hwnd}.exe");
        while monitor.current_app().as_ref() != expected.as_str() {
            assert!(
                std::time::Instant::now() < deadline,
                "current app did not advance while the sampler write lock was held"
            );
            std::thread::yield_now();
        }
    }
    let expected_current = format!("app{count}.exe");
    drop(write_guard);
    let mut events = Vec::new();
    for _ in 0..count {
        events.push(
            seen_rx
                .recv_timeout(std::time::Duration::from_secs(5))
                .expect("focus event dropped while the sampler was blocked"),
        );
    }
    assert_eq!(events.first().unwrap().0, "app1.exe");
    assert_eq!(events.last().unwrap().0, expected_current);
    sampler.finish_at(base + count as i64 + 5).unwrap();
    let rows = sampler.report(&date, &date).unwrap();
    for hwnd in 1..count {
        let app = format!("app{hwnd}.exe");
        let row = rows
            .iter()
            .find(|row| row.app == app)
            .unwrap_or_else(|| panic!("missing {app}"));
        assert_eq!(row.seconds, 1, "{app}");
    }
    let last = rows
        .iter()
        .find(|row| row.app == expected_current)
        .expect("missing last app");
    assert_eq!(last.seconds, 5);
}

/// Hardware-cost benchmark on a throwaway temp DB (never the user's data).
/// Run: cargo test -p flowdesk --lib hw_cost -- --ignored --nocapture
#[test]
#[ignore]
fn hw_cost() {
    use std::time::Instant;
    let temp = TempDir::new("hw-audit");
    let dir = temp.path().to_path_buf();
    let path = dir.join("foreground.sqlite");
    let monitor = Arc::new(crate::app_monitor::AppMonitor::new());
    let sampler = Sampler::new(&path, monitor).unwrap();

    // 1) focus switch: seal old + insert new (the heaviest per-event path)
    let n = 2000;
    let t = Instant::now();
    for i in 0..n {
        sampler
            .on_focus_change(Arc::from(if i % 2 == 0 { "code.exe" } else { "chrome.exe" }), 0, 1_700_000_000 + i as i64 * 30)
            .unwrap();
    }
    let focus_us = t.elapsed().as_secs_f64() * 1e6 / n as f64;
    sampler.finish().unwrap();

    // 2) pure tick (Continue path: no DB write) — 30 days of 5s ticks
    let t = Instant::now();
    for i in 0..(30 * 24 * 720 / 5) {
        sampler.tick(Some("code.exe"), 0, 1_700_000_000 + i as i64 * 5).unwrap();
    }
    let tick_us = t.elapsed().as_secs_f64() * 1e6 / (30 * 24 * 720 / 5) as f64;

    // 3) report query over the accumulated rows
    let t = Instant::now();
    let _ = sampler.report("0001-01-01", "9999-12-31").unwrap();
    let report_ms = t.elapsed().as_secs_f64() * 1e3;

    drop(sampler);
    let wal = dir.join("foreground.sqlite-wal");
    let main = dir.join("foreground.sqlite");
    let size = |p: &std::path::Path| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    println!(
        "HW_COST focus_switch={:.1}us/op tick_continue={:.3}us/op report={:.2}ms rows={} db={}B wal={}B",
        focus_us, tick_us, report_ms, n, size(&main), size(&wal)
    );
}

fn paused_sampler() -> (Arc<Sampler>, Arc<AtomicBool>) {
    let paused = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&paused);
    let sampler = Sampler::new_with_pause(
        Path::new(":memory:"),
        Arc::new(crate::app_monitor::AppMonitor::new()),
        Arc::new(move || flag.load(Ordering::Relaxed)),
    )
    .unwrap();
    (sampler, paused)
}

fn seconds_for(sampler: &Sampler, app: &str) -> u64 {
    sampler
        .report("0001-01-01", "9999-12-31")
        .unwrap()
        .into_iter()
        .filter(|row| row.app == app)
        .map(|row| row.seconds)
        .sum()
}

#[test]
fn pause_seals_session_at_pause_instant_and_ignores_paused_focus() {
    let (s, paused) = paused_sampler();
    s.on_focus_change(Arc::from("code.exe"), 0, 100).unwrap();
    s.tick(Some("code.exe"), 0, 105).unwrap();

    // Pausing at t=110 seals code.exe at the pause instant, not later.
    paused.store(true, Ordering::Relaxed);
    s.sync_pause_at(110).unwrap();
    assert!(s.open_session_for_test().is_none());
    assert_eq!(seconds_for(&s, "code.exe"), 10);

    // Focus and timer events while paused must neither record the privacy app
    // nor reopen a session.
    s.on_focus_change(Arc::from("private.exe"), 0, 115).unwrap();
    s.tick(Some("private.exe"), 0, 120).unwrap();
    assert!(s.open_session_for_test().is_none());
    assert_eq!(seconds_for(&s, "private.exe"), 0);
    assert_eq!(seconds_for(&s, "code.exe"), 10);

    // Resuming at t=130 starts the next session at the resume instant; the
    // paused 110..130 interval is never backfilled.
    paused.store(false, Ordering::Relaxed);
    s.sync_pause_at(130).unwrap();
    s.on_focus_change(Arc::from("private.exe"), 0, 130).unwrap();
    s.tick(Some("private.exe"), 0, 135).unwrap();
    s.finish_at(140).unwrap();
    assert_eq!(seconds_for(&s, "code.exe"), 10);
    assert_eq!(seconds_for(&s, "private.exe"), 10);
}

#[test]
fn resume_tick_starts_same_app_at_resume_instant_without_backfill() {
    let (s, paused) = paused_sampler();
    s.on_focus_change(Arc::from("code.exe"), 0, 100).unwrap();
    s.tick(Some("code.exe"), 0, 105).unwrap();
    paused.store(true, Ordering::Relaxed);
    s.sync_pause_at(110).unwrap();
    s.tick(Some("code.exe"), 0, 120).unwrap();
    paused.store(false, Ordering::Relaxed);
    s.sync_pause_at(130).unwrap();
    s.tick(Some("code.exe"), 0, 130).unwrap();
    s.finish_at(140).unwrap();
    // 100..110 (10s) plus 130..140 (10s); the paused 110..130 is excluded.
    assert_eq!(seconds_for(&s, "code.exe"), 20);
}

#[test]
fn paused_event_without_explicit_sync_seals_previous_session_and_opens_nothing() {
    let (s, paused) = paused_sampler();
    s.on_focus_change(Arc::from("code.exe"), 0, 100).unwrap();
    paused.store(true, Ordering::Relaxed);
    s.tick(Some("code.exe"), 0, 110).unwrap();
    assert!(s.open_session_for_test().is_none());
    s.on_focus_change(Arc::from("private.exe"), 0, 115).unwrap();
    s.tick(Some("private.exe"), 0, 120).unwrap();
    assert!(s.open_session_for_test().is_none());
    s.finish_at(130).unwrap();
    assert_eq!(seconds_for(&s, "code.exe"), 10);
    assert_eq!(seconds_for(&s, "private.exe"), 0);
}

fn policy_sampler() -> (Arc<Sampler>, Arc<crate::app_monitor::AppMonitor>, Arc<AtomicBool>) {
    let monitor = Arc::new(crate::app_monitor::AppMonitor::new());
    let ignored = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&ignored);
    let sampler = Sampler::new_with_policy(
        Path::new(":memory:"),
        monitor.clone(),
        Arc::new(|| false),
        Arc::new(move |app| flag.load(Ordering::Relaxed) && app.eq_ignore_ascii_case("secret.exe")),
    )
    .unwrap();
    (sampler, monitor, ignored)
}

#[test]
fn ignoring_an_open_app_seals_it_and_resumes_after_unignore() {
    let (s, monitor, ignored) = policy_sampler();
    monitor.set_current_at(Arc::from("secret.exe"), 0);
    s.on_focus_change(Arc::from("secret.exe"), 0, 100).unwrap();
    s.tick(Some("secret.exe"), 0, 105).unwrap();

    ignored.store(true, Ordering::Relaxed);
    s.sync_pause_at(110).unwrap();
    assert!(s.open_session_for_test().is_none());
    assert_eq!(seconds_for(&s, "secret.exe"), 10);

    s.on_focus_change(Arc::from("secret.exe"), 0, 115).unwrap();
    s.tick(Some("secret.exe"), 0, 120).unwrap();
    assert!(s.open_session_for_test().is_none());
    s.finish_at(125).unwrap();
    assert_eq!(seconds_for(&s, "secret.exe"), 10);

    ignored.store(false, Ordering::Relaxed);
    s.on_focus_change(Arc::from("secret.exe"), 0, 140).unwrap();
    s.tick(Some("secret.exe"), 0, 145).unwrap();
    s.finish_at(150).unwrap();
    assert_eq!(seconds_for(&s, "secret.exe"), 20);
}

#[test]
fn switching_to_an_ignored_app_seals_previous_and_never_counts_it() {
    let (s, monitor, ignored) = policy_sampler();
    ignored.store(true, Ordering::Relaxed);
    monitor.set_current_at(Arc::from("secret.exe"), 0);
    s.on_focus_change(Arc::from("code.exe"), 0, 100).unwrap();
    s.tick(Some("code.exe"), 0, 105).unwrap();
    s.on_focus_change(Arc::from("secret.exe"), 0, 110).unwrap();
    s.tick(Some("secret.exe"), 0, 115).unwrap();
    s.on_focus_change(Arc::from("chrome.exe"), 0, 120).unwrap();
    s.tick(Some("chrome.exe"), 0, 125).unwrap();
    s.finish_at(130).unwrap();
    assert_eq!(seconds_for(&s, "code.exe"), 10);
    assert_eq!(seconds_for(&s, "secret.exe"), 0);
    assert_eq!(seconds_for(&s, "chrome.exe"), 10);
}

#[test]
fn observed_apps_lists_distinct_stored_basenames_sorted() {
    let s = test_sampler();
    s.on_focus_change(Arc::from("zeta.exe"), 0, 100).unwrap();
    s.on_focus_change(Arc::from("Alpha.exe"), 0, 110).unwrap();
    s.on_focus_change(Arc::from("alpha.exe"), 0, 120).unwrap();
    s.finish_at(130).unwrap();
    let observed = s.observed_apps().unwrap();
    assert!(observed.contains(&"zeta.exe".to_string()));
    assert!(observed.contains(&"Alpha.exe".to_string()));
    assert_eq!(
        observed
            .iter()
            .filter(|app| app.eq_ignore_ascii_case("alpha.exe"))
            .count(),
        1
    );
    assert!(observed.iter().all(|app| app != "unknown"));
}
