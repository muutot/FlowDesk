use super::*;
use chrono::TimeZone;
use std::sync::Mutex;

const T0: i64 = 1_800_000_000_000 / 60_000 * 60_000;

fn full_minute_masks(minute_secs: impl IntoIterator<Item = i64>) -> BTreeMap<i64, u64> {
    minute_secs.into_iter().map(|minute| (minute, u64::MAX >> 4)).collect()
}

fn minute_of(ms: i64) -> i64 {
    ms.div_euclid(60_000) * 60
}

fn active_minutes(start_sec: i64, end_sec_exclusive: i64) -> BTreeMap<i64, u64> {
    let mut masks = BTreeMap::new();
    for sec in start_sec..end_sec_exclusive {
        let minute = sec.div_euclid(60) * 60;
        let bit = sec.rem_euclid(60) as u32;
        *masks.entry(minute).or_insert(0) |= 1u64 << bit;
    }
    masks
}

fn start_input(todo: &str) -> StartTaskSessionInput {
    StartTaskSessionInput {
        todo_id: todo.into(),
        note: None,
        idle_threshold_seconds: None,
        replace_active: false,
    }
}

#[test]
fn idle_gap_detection_uses_threshold_and_unions_masks() {
    let t0_sec = T0 / 1000;
    let mut masks = active_minutes(t0_sec, t0_sec + 300);
    for (minute, mask) in active_minutes(t0_sec + 900, t0_sec + 1200) {
        *masks.entry(minute).or_insert(0) |= mask;
    }
    let segments = [(T0, T0 + 20 * 60 * 1000)];
    let gaps = detect_idle_gaps(&segments, &masks, 300, true);
    assert_eq!(gaps.len(), 1);
    assert_eq!(gaps[0].start_ms, T0 + 300_000);
    assert_eq!(gaps[0].end_ms, T0 + 900_000);
    assert_eq!(gaps[0].seconds, 600);

    assert!(detect_idle_gaps(&segments, &masks, 601, true).is_empty());
    assert!(detect_idle_gaps(&segments, &masks, 300, false).is_empty());
    assert!(detect_idle_gaps(&segments, &BTreeMap::new(), 300, false).is_empty());
    // No captured rows but observations were present (e.g. only ignored apps
    // or no input): the whole segment is proposed for confirmation, never
    // auto-deducted.
    let all_idle = detect_idle_gaps(&segments, &BTreeMap::new(), 300, true);
    assert_eq!(all_idle.len(), 1);
    assert_eq!(all_idle[0].seconds, 1200);
}

#[test]
fn session_crud_pause_resume_and_separate_input_observation() {
    let mut store = SessionStore::open_in_memory().unwrap();
    let t0_sec = T0 / 1000;
    let masks = active_minutes(t0_sec, t0_sec + 1200);
    let started = store
        .start_session(&start_input("todo-1"), T0, &masks, true)
        .unwrap();
    assert_eq!(started.status, "running");
    assert_eq!(started.raw_seconds, 0);
    assert_eq!(started.input_active_seconds, 0);

    let paused = store
        .pause_session(&started.id, T0 + 600_000, &masks)
        .unwrap();
    assert_eq!(paused.status, "paused");
    assert_eq!(paused.raw_seconds, 600);
    assert_eq!(paused.confirmed_seconds, 600);
    assert_eq!(paused.input_active_seconds, 600);
    assert_eq!(paused.pending_idle_seconds, 0);

    let resumed = store
        .resume_session(&started.id, T0 + 900_000, &masks)
        .unwrap();
    assert_eq!(resumed.status, "running");
    assert_eq!(resumed.segment_started_at_ms, Some(T0 + 900_000));

    let stopped = store
        .stop_session(&started.id, T0 + 1_200_000, &masks, true)
        .unwrap();
    assert_eq!(stopped.status, "completed");
    assert_eq!(stopped.raw_seconds, 900);
    assert_eq!(stopped.confirmed_seconds, 900);
    // Paused time is not part of the session segments even though input was
    // active during the pause.
    assert_eq!(stopped.input_active_seconds, 900);
    assert_eq!(stopped.idle_threshold_seconds, DEFAULT_IDLE_THRESHOLD_SECONDS);

    let listed = store
        .list_sessions(Some("todo-1"), T0 + 1_300_000, &masks)
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert!(store
        .list_sessions(Some("other"), T0 + 1_300_000, &masks)
        .unwrap()
        .is_empty());

    // Stop is idempotent, update note works, delete removes it.
    let again = store
        .stop_session(&started.id, T0 + 1_400_000, &masks, true)
        .unwrap();
    assert_eq!(again.raw_seconds, stopped.raw_seconds);
    let noted = store
        .update_session(
            &started.id,
            &UpdateTaskSessionInput {
                note: Some("  补充备注  ".into()),
                ..Default::default()
            },
            T0 + 1_500_000,
            &masks,
            true,
        )
        .unwrap();
    assert_eq!(noted.note, "补充备注");
    store.delete_session(&started.id).unwrap();
    assert!(store.list_sessions(None, T0 + 1_600_000, &masks).unwrap().is_empty());
    assert!(store.delete_session(&started.id).is_err());
}

#[test]
fn single_active_session_and_switch_finishes_current() {
    let mut store = SessionStore::open_in_memory().unwrap();
    let masks = BTreeMap::new();
    let first = store
        .start_session(&start_input("a"), T0, &masks, false)
        .unwrap();
    let err = store
        .start_session(&start_input("b"), T0 + 60_000, &masks, false)
        .unwrap_err();
    assert_eq!(err, ACTIVE_SESSION_ERROR);

    let err_same = store
        .start_session(
            &StartTaskSessionInput {
                todo_id: "a".into(),
                replace_active: true,
                ..Default::default()
            },
            T0 + 60_000,
            &masks,
            false,
        )
        .unwrap_err();
    assert!(err_same.contains("已有活动会话"));

    let switched = store
        .start_session(
            &StartTaskSessionInput {
                todo_id: "b".into(),
                replace_active: true,
                ..Default::default()
            },
            T0 + 120_000,
            &masks,
            false,
        )
        .unwrap();
    assert_eq!(switched.todo_id, "b");
    assert_eq!(switched.status, "running");
    let all = store.list_sessions(None, T0 + 120_000, &masks).unwrap();
    assert_eq!(all.len(), 2);
    let first_after = all.iter().find(|s| s.id == first.id).unwrap();
    assert_eq!(first_after.status, "completed");
    assert_eq!(first_after.raw_seconds, 120);
    let active_count = all
        .iter()
        .filter(|s| matches!(s.status.as_str(), "running" | "paused" | "interrupted"))
        .count();
    assert_eq!(active_count, 1);

    // A paused session still occupies the single active slot and resuming it
    // is only possible while it is the active one.
    store.pause_session(&switched.id, T0 + 180_000, &masks).unwrap();
    let err_paused = store
        .start_session(&start_input("a"), T0 + 240_000, &masks, false)
        .unwrap_err();
    assert_eq!(err_paused, ACTIVE_SESSION_ERROR);
    store.resume_session(&switched.id, T0 + 300_000, &masks).unwrap();
    store.stop_session(&switched.id, T0 + 360_000, &masks, false).unwrap();
    let fresh = store
        .start_session(&start_input("a"), T0 + 420_000, &masks, false)
        .unwrap();
    assert_eq!(fresh.status, "running");
}

#[test]
fn resume_rejects_running_and_completed_states() {
    let mut store = SessionStore::open_in_memory().unwrap();
    let session = store
        .start_session(&start_input("a"), T0, &BTreeMap::new(), false)
        .unwrap();
    assert!(store
        .resume_session(&session.id, T0 + 1000, &BTreeMap::new())
        .is_err());
    store
        .stop_session(&session.id, T0 + 10_000, &BTreeMap::new(), false)
        .unwrap();
    assert!(store
        .resume_session(&session.id, T0 + 20_000, &BTreeMap::new())
        .is_err());
    assert!(store
        .pause_session(&session.id, T0 + 20_000, &BTreeMap::new())
        .is_err());
}

#[test]
fn crash_recovery_never_counts_shutdown_gap() {
    let dir = std::env::temp_dir().join(format!(
        "flowdesk-sessions-crash-{}-{}",
        std::process::id(),
        Local::now().timestamp_nanos_opt().unwrap_or(0)
    ));
    let path = dir.join("sessions.sqlite");
    let id;
    {
        let mut store = SessionStore::open(&path).unwrap();
        let started = store
            .start_session(&start_input("a"), T0, &BTreeMap::new(), false)
            .unwrap();
        id = started.id;
    }
    // Reopen as if the process crashed while the timer was running.
    let mut store = SessionStore::open(&path).unwrap();
    let recovered = store
        .list_sessions(None, T0 + 3_600_000, &BTreeMap::new())
        .unwrap();
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].status, "interrupted");
    assert_eq!(recovered[0].raw_seconds, 0);
    assert_eq!(recovered[0].confirmed_seconds, 0);
    assert_eq!(recovered[0].segment_started_at_ms, Some(T0));
    assert!(store
        .resume_session(&id, T0 + 3_700_000, &BTreeMap::new())
        .is_err());

    // Ending without correction closes the open segment with zero elapsed.
    let ended = store
        .resolve_recovered_session(&id, "stop", None, T0 + 3_800_000, &BTreeMap::new(), false)
        .unwrap();
    assert_eq!(ended.status, "completed");
    assert_eq!(ended.raw_seconds, 0);
    assert!(ended.ended_at_ms.unwrap() >= ended.started_at_ms);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn crash_recovery_continue_and_corrected_stop() {
    let dir = std::env::temp_dir().join(format!(
        "flowdesk-sessions-continue-{}-{}",
        std::process::id(),
        Local::now().timestamp_nanos_opt().unwrap_or(0)
    ));
    let path = dir.join("sessions.sqlite");
    let id;
    {
        let mut store = SessionStore::open(&path).unwrap();
        id = store
            .start_session(&start_input("a"), T0, &BTreeMap::new(), false)
            .unwrap()
            .id;
    }
    let mut store = SessionStore::open(&path).unwrap();
    // Continue: the unverified shutdown span is discarded, a new segment
    // starts now, and earlier confirmed time remains.
    let now = T0 + 3_600_000;
    let continued = store
        .resolve_recovered_session(&id, "continue", None, now, &BTreeMap::new(), false)
        .unwrap();
    assert_eq!(continued.status, "running");
    assert_eq!(continued.raw_seconds, 0);
    assert_eq!(continued.segment_started_at_ms, Some(now));
    assert!(store
        .resolve_recovered_session(&id, "continue", None, now, &BTreeMap::new(), false)
        .is_err());
    let stopped = store
        .stop_session(&id, now + 120_000, &BTreeMap::new(), false)
        .unwrap();
    assert_eq!(stopped.raw_seconds, 120);

    // Second session: crash then stop with a corrected end time.
    let second = store
        .start_session(&start_input("b"), T0, &BTreeMap::new(), false)
        .unwrap();
    drop(store);
    let mut store = SessionStore::open(&path).unwrap();
    let now2 = T0 + 7_200_000;
    let corrected_end = T0 + 600_000;
    let ended = store
        .resolve_recovered_session(
            &second.id,
            "stop",
            Some(corrected_end),
            now2,
            &BTreeMap::new(),
            false,
        )
        .unwrap();
    assert_eq!(ended.status, "completed");
    assert_eq!(ended.raw_seconds, 600);
    assert_eq!(ended.ended_at_ms, Some(corrected_end));
    assert!(store
        .resolve_recovered_session(&second.id, "stop", None, now2, &BTreeMap::new(), false)
        .is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn idle_segments_are_pending_until_user_resolves_them() {
    let mut store = SessionStore::open_in_memory().unwrap();
    let t0_sec = T0 / 1000;
    // Active first 5 minutes, then idle 10 minutes, active last 5 minutes.
    let masks = active_minutes(t0_sec, t0_sec + 300);
    let mut masks = masks;
    for (minute, mask) in active_minutes(t0_sec + 900, t0_sec + 1200) {
        *masks.entry(minute).or_insert(0) |= mask;
    }
    let started = store
        .start_session(&start_input("a"), T0, &masks, true)
        .unwrap();
    let stopped = store
        .stop_session(&started.id, T0 + 1_200_000, &masks, true)
        .unwrap();
    assert_eq!(stopped.raw_seconds, 1200);
    assert_eq!(stopped.pending_idle_seconds, 600);
    // Unhandled idle is excluded from confirmed actual, never auto-deducted
    // from raw time.
    assert_eq!(stopped.confirmed_seconds, 600);
    assert_eq!(stopped.idle_segments.len(), 1);
    assert_eq!(stopped.idle_segments[0].status, "pending");
    assert_eq!(stopped.idle_segments[0].seconds, 600);

    let segment_id = stopped.idle_segments[0].id.clone();
    let counted = store
        .resolve_idle_segment(&started.id, &segment_id, "counted", T0 + 1_300_000, &masks)
        .unwrap();
    assert_eq!(counted.pending_idle_seconds, 0);
    assert_eq!(counted.confirmed_seconds, 1200);
    assert_eq!(counted.raw_seconds, 1200);

    let rest = store
        .resolve_idle_segment(&started.id, &segment_id, "rest", T0 + 1_400_000, &masks)
        .unwrap();
    assert_eq!(rest.confirmed_seconds, 600);
    assert_eq!(rest.idle_segments[0].status, "rest");
    assert!(rest.idle_segments[0].resolved_at_ms.is_some());

    let deducted = store
        .resolve_idle_segment(&started.id, &segment_id, "deducted", T0 + 1_500_000, &masks)
        .unwrap();
    assert_eq!(deducted.confirmed_seconds, 600);
    assert_eq!(deducted.idle_segments[0].status, "deducted");
    assert!(store
        .resolve_idle_segment(&started.id, "missing", "counted", T0 + 1_600_000, &masks)
        .is_err());
    assert!(store
        .resolve_idle_segment(&started.id, &segment_id, "invalid", T0 + 1_600_000, &masks)
        .is_err());
}

#[test]
fn idle_threshold_is_configurable_with_safe_default() {
    let mut store = SessionStore::open_in_memory().unwrap();
    assert_eq!(
        store.get_settings().unwrap().idle_threshold_seconds,
        DEFAULT_IDLE_THRESHOLD_SECONDS
    );
    assert_eq!(store.set_settings(600).unwrap().idle_threshold_seconds, 600);
    assert!(store.set_settings(1).is_err());
    assert!(store.set_settings(99_999).is_err());

    let t0_sec = T0 / 1000;
    let masks = active_minutes(t0_sec, t0_sec + 300);
    let mut masks = masks;
    for (minute, mask) in active_minutes(t0_sec + 900, t0_sec + 1200) {
        *masks.entry(minute).or_insert(0) |= mask;
    }
    let started = store
        .start_session(&start_input("a"), T0, &masks, true)
        .unwrap();
    assert_eq!(started.idle_threshold_seconds, 600);
    let stopped = store
        .stop_session(&started.id, T0 + 1_200_000, &masks, true)
        .unwrap();
    // The 10-minute gap is below the configured 10-minute? It is exactly
    // 600 seconds, so it is flagged; bump threshold above it.
    assert_eq!(stopped.idle_segments.len(), 1);
    store.set_settings(601).unwrap();
    let second = store
        .start_session(&start_input("b"), T0, &masks, true)
        .unwrap();
    assert_eq!(second.idle_threshold_seconds, 601);
    let stopped2 = store
        .stop_session(&second.id, T0 + 1_200_000, &masks, true)
        .unwrap();
    assert!(stopped2.idle_segments.is_empty());
    assert_eq!(stopped2.confirmed_seconds, 1200);
}

#[test]
fn manual_sessions_skip_idle_and_keep_input_active_separate() {
    let mut store = SessionStore::open_in_memory().unwrap();
    let t0_sec = T0 / 1000;
    let masks = active_minutes(t0_sec, t0_sec + 300);
    let session = store
        .add_manual_session(
            &ManualTaskSessionInput {
                todo_id: "manual".into(),
                started_at_ms: T0,
                ended_at_ms: T0 + 1_800_000,
                note: Some("补录".into()),
            },
            T0 + 2_000_000,
            &masks,
        )
        .unwrap();
    assert_eq!(session.source, "manual");
    assert_eq!(session.status, "completed");
    assert_eq!(session.raw_seconds, 1800);
    assert_eq!(session.confirmed_seconds, 1800);
    assert_eq!(session.pending_idle_seconds, 0);
    assert_eq!(session.input_active_seconds, 300);
    assert_eq!(session.note, "补录");

    // Manual time validation.
    assert!(store
        .add_manual_session(
            &ManualTaskSessionInput {
                todo_id: "manual".into(),
                started_at_ms: T0 + 1000,
                ended_at_ms: T0,
                note: None,
            },
            T0 + 2000,
            &masks,
        )
        .is_err());
    assert!(store
        .add_manual_session(
            &ManualTaskSessionInput {
                todo_id: "manual".into(),
                started_at_ms: T0,
                ended_at_ms: T0 + MAX_MANUAL_SESSION_MS + 1000,
                note: None,
            },
            T0 + MAX_MANUAL_SESSION_MS + 2000,
            &masks,
        )
        .is_err());
    assert!(store
        .add_manual_session(
            &ManualTaskSessionInput {
                todo_id: "manual".into(),
                started_at_ms: T0,
                ended_at_ms: T0 + 60_000,
                note: None,
            },
            T0,
            &masks,
        )
        .is_err());
}

#[test]
fn manual_and_timer_time_edits_and_active_edit_rules() {
    let mut store = SessionStore::open_in_memory().unwrap();
    let manual = store
        .add_manual_session(
            &ManualTaskSessionInput {
                todo_id: "m".into(),
                started_at_ms: T0,
                ended_at_ms: T0 + 600_000,
                note: None,
            },
            T0 + 700_000,
            &BTreeMap::new(),
        )
        .unwrap();
    let edited = store
        .update_session(
            &manual.id,
            &UpdateTaskSessionInput {
                started_at_ms: Some(T0 + 60_000),
                ended_at_ms: Some(T0 + 960_000),
                note: Some("edited".into()),
            },
            T0 + 1_000_000,
            &BTreeMap::new(),
            false,
        )
        .unwrap();
    assert_eq!(edited.raw_seconds, 900);
    assert_eq!(edited.confirmed_seconds, 900);
    assert_eq!(edited.note, "edited");

    let timer = store
        .start_session(&start_input("t"), T0 + 2_000_000, &BTreeMap::new(), false)
        .unwrap();
    assert!(store
        .update_session(
            &timer.id,
            &UpdateTaskSessionInput {
                ended_at_ms: Some(T0 + 2_100_000),
                ..Default::default()
            },
            T0 + 2_200_000,
            &BTreeMap::new(),
            false,
        )
        .is_err());
    let timer_stopped = store
        .stop_session(&timer.id, T0 + 2_600_000, &BTreeMap::new(), false)
        .unwrap();
    assert_eq!(timer_stopped.raw_seconds, 600);
    let shortened = store
        .update_session(
            &timer.id,
            &UpdateTaskSessionInput {
                started_at_ms: Some(T0 + 2_100_000),
                ended_at_ms: Some(T0 + 2_500_000),
                ..Default::default()
            },
            T0 + 3_000_000,
            &BTreeMap::new(),
            false,
        )
        .unwrap();
    assert_eq!(shortened.raw_seconds, 400);
    assert_eq!(shortened.started_at_ms, T0 + 2_100_000);
    assert_eq!(shortened.ended_at_ms, Some(T0 + 2_500_000));
}

#[test]
fn cross_day_and_sleep_gaps_use_existing_minute_masks() {
    let mut store = SessionStore::open_in_memory().unwrap();
    // 23:40 -> 00:20 local crosses midnight; idle 23:45 -> 00:10.
    let start = Local
        .with_ymd_and_hms(2026, 12, 1, 23, 40, 0)
        .single()
        .unwrap()
        .timestamp_millis();
    let end = start + 40 * 60 * 1000;
    let start_sec = start / 1000;
    let mut masks = active_minutes(start_sec, start_sec + 5 * 60);
    for (minute, mask) in active_minutes(start_sec + 30 * 60, start_sec + 40 * 60) {
        *masks.entry(minute).or_insert(0) |= mask;
    }
    let started = store
        .start_session(&start_input("cross-day"), start, &masks, true)
        .unwrap();
    let stopped = store
        .stop_session(&started.id, end, &masks, true)
        .unwrap();
    assert_eq!(stopped.raw_seconds, 2400);
    assert_eq!(stopped.idle_segments.len(), 1);
    assert_eq!(stopped.idle_segments[0].seconds, 1500);
    assert_eq!(stopped.confirmed_seconds, 900);
    assert_eq!(local_date(start).as_deref(), Some("2026-12-01"));
    assert_eq!(local_date(end).as_deref(), Some("2026-12-02"));

    // Sleep/shutdown: a long gap without minute rows inside a running
    // segment becomes a single pending idle segment; nothing is auto-removed.
    let sleep_start = start + 2 * 24 * 60 * 60 * 1000;
    let sleep_end = sleep_start + 8 * 60 * 60 * 1000;
    let active = active_minutes(sleep_start / 1000, sleep_start / 1000 + 120);
    let s2 = store
        .start_session(&start_input("sleep"), sleep_start, &active, true)
        .unwrap();
    let stopped2 = store
        .stop_session(&s2.id, sleep_end, &active, true)
        .unwrap();
    assert_eq!(stopped2.raw_seconds, 8 * 3600);
    assert_eq!(stopped2.pending_idle_seconds, 8 * 3600 - 120);
    assert_eq!(stopped2.confirmed_seconds, 120);
}

#[test]
fn clock_rollback_never_produces_negative_time() {
    let mut store = SessionStore::open_in_memory().unwrap();
    let started = store
        .start_session(&start_input("rollback"), T0, &BTreeMap::new(), false)
        .unwrap();
    let paused = store
        .pause_session(&started.id, T0 + 600_000, &BTreeMap::new())
        .unwrap();
    assert_eq!(paused.raw_seconds, 600);
    // System clock rolls back before the pause timestamp: the resumed segment
    // starts after the last closed segment so time is neither negative nor
    // double-counted.
    let resumed = store
        .resume_session(&started.id, T0 + 300_000, &BTreeMap::new())
        .unwrap();
    assert_eq!(resumed.raw_seconds, 600);
    assert_eq!(resumed.segment_started_at_ms, Some(T0 + 600_000));
    let stopped = store
        .stop_session(&started.id, T0 + 400_000, &BTreeMap::new(), false)
        .unwrap();
    assert_eq!(stopped.raw_seconds, 600);
    assert!(stopped.ended_at_ms.unwrap() >= stopped.started_at_ms);
    assert!(stopped.confirmed_seconds >= 0);

    // Stop immediately in the past of the open segment start: zero added.
    let second = store
        .start_session(&start_input("rollback-2"), T0 + 1_000_000, &BTreeMap::new(), false)
        .unwrap();
    let stopped2 = store
        .stop_session(&second.id, T0 + 500_000, &BTreeMap::new(), false)
        .unwrap();
    assert_eq!(stopped2.raw_seconds, 0);
    assert_eq!(stopped2.ended_at_ms, Some(T0 + 1_000_000));
}

#[test]
fn concurrent_store_access_keeps_one_active_session() {
    let store = std::sync::Arc::new(Mutex::new(SessionStore::open_in_memory().unwrap()));
    let handles: Vec<_> = (0..8)
        .map(|index| {
            let store = std::sync::Arc::clone(&store);
            std::thread::spawn(move || {
                let mut guard = store.lock().unwrap();
                let _ = guard.start_session(
                    &StartTaskSessionInput {
                        todo_id: format!("todo-{index}"),
                        replace_active: true,
                        ..Default::default()
                    },
                    T0 + index * 1000,
                    &BTreeMap::new(),
                    false,
                );
            })
        })
        .collect();
    for handle in handles {
        handle.join().unwrap();
    }
    let store = store.lock().unwrap();
    let all = store.list_sessions(None, T0 + 100_000, &BTreeMap::new()).unwrap();
    assert_eq!(all.len(), 8);
    assert_eq!(
        all.iter()
            .filter(|s| matches!(s.status.as_str(), "running" | "paused" | "interrupted"))
            .count(),
        1
    );
    assert_eq!(all.iter().filter(|s| s.status == "completed").count(), 7);
}

#[test]
fn archive_roundtrip_and_validation() {
    let mut store = SessionStore::open_in_memory().unwrap();
    store.set_settings(420).unwrap();
    let manual = store
        .add_manual_session(
            &ManualTaskSessionInput {
                todo_id: "archived".into(),
                started_at_ms: T0,
                ended_at_ms: T0 + 600_000,
                note: Some("归档".into()),
            },
            T0 + 700_000,
            &BTreeMap::new(),
        )
        .unwrap();
    let exported = store.export_archive().unwrap();
    assert_eq!(exported.version, SESSIONS_ARCHIVE_VERSION);
    assert_eq!(exported.sessions.len(), 1);
    assert_eq!(exported.settings.idle_threshold_seconds, 420);

    let mut restored = SessionStore::open_in_memory().unwrap();
    let count = restored.replace_from_archive(&exported, T0 + 800_000).unwrap();
    assert_eq!(count, 1);
    assert_eq!(restored.get_settings().unwrap().idle_threshold_seconds, 420);
    let sessions = restored.list_sessions(None, T0 + 900_000, &BTreeMap::new()).unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].id, manual.id);
    assert_eq!(sessions[0].confirmed_seconds, 600);
    assert_eq!(sessions[0].note, "归档");

    let mut invalid = exported.clone();
    invalid.sessions[0].ended_at_ms = Some(T0);
    assert!(SessionStore::validate_archive(&invalid).is_err());
    let mut newer = exported.clone();
    newer.version = SESSIONS_ARCHIVE_VERSION + 1;
    assert!(SessionStore::validate_archive(&newer).is_err());
    let mut too_many_active = exported.clone();
    let mut active1 = too_many_active.sessions[0].clone();
    active1.id = "active-1".into();
    active1.status = "interrupted".into();
    active1.ended_at_ms = None;
    active1.segments = vec![SessionArchiveSegment {
        start_ms: T0,
        end_ms: None,
    }];
    let mut active2 = active1.clone();
    active2.id = "active-2".into();
    too_many_active.sessions.push(active1);
    too_many_active.sessions.push(active2);
    assert!(SessionStore::validate_archive(&too_many_active).is_err());

    // Restoring an archive with an active session turns it interrupted so it
    // cannot silently keep running after restore.
    let mut with_active = exported;
    with_active.sessions.push(SessionArchiveRecord {
        id: "active".into(),
        todo_id: "todo".into(),
        status: "running".into(),
        source: "timer".into(),
        started_at_ms: T0,
        ended_at_ms: None,
        note: String::new(),
        idle_threshold_seconds: 300,
        created_at_ms: T0,
        updated_at_ms: T0,
        segments: vec![SessionArchiveSegment {
            start_ms: T0,
            end_ms: None,
        }],
        idle_segments: Vec::new(),
    });
    restored.replace_from_archive(&with_active, T0 + 1000).unwrap();
    let sessions = restored.list_sessions(None, T0 + 10_000, &BTreeMap::new()).unwrap();
    let active = sessions.iter().find(|s| s.id == "active").unwrap();
    assert_eq!(active.status, "interrupted");
    assert_eq!(active.raw_seconds, 0);
}

#[test]
fn full_minute_masks_helper_counts_60_seconds() {
    let masks = full_minute_masks([minute_of(T0)]);
    assert_eq!(count_active_seconds(&[(T0, T0 + 60_000)], &masks), 60);
}
