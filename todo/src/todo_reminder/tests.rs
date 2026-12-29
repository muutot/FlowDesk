use super::*;

#[tokio::test]
async fn disabled_scheduler_does_not_read_list_until_re_enabled() {
    let (list_tx, list_rx) = watch::channel(0_u64);
    let (settings_tx, settings_rx) = watch::channel(settings(false, 15));
    let (reads_tx, mut reads) = tokio::sync::mpsc::unbounded_channel();
    let task = tokio::spawn(run_with_list(
        list_rx,
        settings_rx,
        move || {
            let _ = reads_tx.send(());
            Vec::new()
        },
        |_| {},
        || 0,
    ));
    for revision in 1..=5 {
        list_tx.send_replace(revision);
        tokio::task::yield_now().await;
    }
    assert!(
        tokio::time::timeout(Duration::from_millis(50), reads.recv())
            .await
            .is_err()
    );
    settings_tx.send_replace(settings(true, 15));
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(1), reads.recv())
            .await
            .unwrap(),
        Some(())
    );
    settings_tx.send_replace(settings(false, 15));
    tokio::task::yield_now().await;
    list_tx.send_replace(6);
    assert!(
        tokio::time::timeout(Duration::from_millis(50), reads.recv())
            .await
            .is_err()
    );
    drop(settings_tx);
    tokio::time::timeout(Duration::from_secs(1), task)
        .await
        .unwrap()
        .unwrap();
}

fn item(id: &str, date: Option<&str>, time: Option<&str>) -> TodoItem {
    TodoItem {
        id: id.to_string(),
        title: format!("任务 {id}"),
        notes: String::new(),
        done: false,
        archived: false,
        created_at: "2026-12-09T09:00:00+08:00".to_string(),
        done_at: None,
        due_date: date.map(str::to_string),
        due_time: time.map(str::to_string),
        planned_date: None,
        repeat_rule: None,
        recurrence_anchor_day: None,
        duration_minutes: None,
        reminder_lead_seconds: None,
        priority: 0,
        tags: Vec::new(),
        parent_id: None,
        sort_order: None,
        manual_complete: false,
        progress: Vec::new(),
    }
}

#[test]
fn due_at_uses_end_of_day_without_a_time() {
    let with_time = item("a", Some("2026-12-10"), Some("18:00"));
    let date_only = item("b", Some("2026-12-10"), None);
    let a = due_at(&with_time).unwrap();
    let b = due_at(&date_only).unwrap();
    assert!(b > a, "没有截止时间的条目按当天结束算");
    assert_eq!(b - a, (5 * 60 + 59) * 60, "23:59 减 18:00");
}

#[test]
fn due_at_is_none_without_a_date_or_with_garbage() {
    assert!(due_at(&item("a", None, None)).is_none());
    assert!(due_at(&item("b", Some("2026-02-30"), None)).is_none());
    assert!(due_at(&item("c", Some("2026-12-10"), Some("25:00"))).is_none());
}

/// Synthetic DST resolver mirroring America/New_York's 2026 transitions:
/// the fall-back fold on 2026-11-01 01:30 and the spring-forward gap on
/// 2026-03-08 02:30.
struct FakeWall;

impl FakeWall {
    fn instant(
        year: i32,
        month: u32,
        day: u32,
        hour: u32,
        minute: u32,
        offset_hours: i32,
    ) -> DateTime<FixedOffset> {
        FixedOffset::east_opt(offset_hours * 3600)
            .expect("valid offset")
            .with_ymd_and_hms(year, month, day, hour, minute, 0)
            .unwrap()
    }
}

impl WallClock for FakeWall {
    fn resolve(&self, naive: NaiveDateTime) -> LocalResult<DateTime<FixedOffset>> {
        let fold = NaiveDate::from_ymd_opt(2026, 11, 1)
            .unwrap()
            .and_hms_opt(1, 30, 0)
            .unwrap();
        if naive == fold {
            return LocalResult::Ambiguous(
                Self::instant(2026, 11, 1, 1, 30, -4),
                Self::instant(2026, 11, 1, 1, 30, -5),
            );
        }
        let gap = NaiveDate::from_ymd_opt(2026, 3, 8)
            .unwrap()
            .and_hms_opt(2, 30, 0)
            .unwrap();
        if naive == gap {
            return LocalResult::None;
        }
        // Every other wall-clock time is unambiguous; in particular 01:30
        // on the gap day resolves with the pre-gap -05:00 offset.
        let pre_gap = FixedOffset::west_opt(5 * 3600).expect("valid offset");
        LocalResult::Single(pre_gap.from_local_datetime(&naive).unwrap())
    }
}

#[test]
fn dst_fold_takes_earlier_and_gap_shifts_forward() {
    let wall = FakeWall;

    let fold_item = item("fold", Some("2026-11-01"), Some("01:30:00"));
    let earlier = FakeWall::instant(2026, 11, 1, 1, 30, -4).timestamp();
    let later = FakeWall::instant(2026, 11, 1, 1, 30, -5).timestamp();
    assert!(earlier < later);
    assert_eq!(
        due_at_with(&fold_item, &wall),
        Some(earlier),
        "回拨重复小时固定取更早实例"
    );

    let gap_item = item("gap", Some("2026-03-08"), Some("02:30:00"));
    // 02:30 does not exist; the pre-gap -05:00 offset shifts it forward to
    // 03:30 EDT, which is 07:30 UTC.
    let shifted = FakeWall::instant(2026, 3, 8, 3, 30, -4).timestamp();
    let at = due_at_with(&gap_item, &wall).expect("空洞时刻应按空洞前偏移顺延");
    assert_eq!(at, shifted, "02:30 顺延为 03:30（-04:00，即 07:30 UTC）");

    let mut fired = FiredSet::default();
    let reminders = due_reminders_with(&[gap_item], at, 0, &mut fired, &wall);
    assert_eq!(reminders.len(), 1, "顺延后的时刻应正常触发到点提醒");
    assert_eq!(reminders[0].todo_id.as_deref(), Some("gap"));
    assert!(reminders[0].body.contains("已到截止时间"));
}

#[test]
fn next_wake_picks_the_soonest_future_moment() {
    let late = item("late", Some("2026-12-20"), Some("09:00"));
    let soon = item("soon", Some("2026-12-10"), Some("18:00"));
    // Anchor "now" ten days before the soon item so both moments are still
    // in the future and the choice between them is meaningful.
    let soon_at = due_at(&soon).unwrap();
    let now = soon_at - 10 * 86400;
    assert_eq!(
        next_wake(&[late, soon], now, 0, &FiredSet::default()),
        Some(soon_at),
        "应选最近的那个将来时刻"
    );
}

#[test]
fn next_wake_accounts_for_the_lead_window() {
    let target = item("a", Some("2026-12-10"), Some("18:00"));
    let at = due_at(&target).unwrap();
    let now = at - 3600;
    assert_eq!(
        next_wake(&[target.clone()], now, 900, &FiredSet::default()),
        Some(at - 900),
        "有预告窗口时先唤醒在预告时刻"
    );
    assert_eq!(
        next_wake(&[target], at - 600, 900, &FiredSet::default()),
        Some(at),
        "预告已过则应直接排到截止时刻"
    );
}

#[test]
fn per_task_lead_overrides_global_window() {
    let mut target = item("a", Some("2026-12-10"), Some("18:00"));
    target.reminder_lead_seconds = Some(3600);
    let at = due_at(&target).unwrap();
    // Global 900s (15min) must yield to the task's own 3600s (60min).
    // Anchor now 2h before due so both lead moments are still in the future.
    assert_eq!(
        next_wake(&[target.clone()], at - 7200, 900, &FiredSet::default()),
        Some(at - 3600),
        "任务级提前量应覆盖全局设置"
    );
    // A second task without an override still uses the global lead.
    let plain = item("b", Some("2026-12-12"), Some("18:00"));
    let at_b = due_at(&plain).unwrap();
    assert_eq!(
        next_wake(&[plain], at_b - 1800, 900, &FiredSet::default()),
        Some(at_b - 900),
        "未设提前量的任务沿用全局设置"
    );
}

#[test]
fn next_wake_skips_done_and_past_items() {
    let mut done = item("done", Some("2026-12-10"), Some("18:00"));
    done.done = true;
    let past = item("past", Some("2020-01-01"), Some("09:00"));
    let now = Local::now().timestamp();
    assert_eq!(
        next_wake(&[done, past], now, 0, &FiredSet::default()),
        None,
        "已完成与已过去的时刻都不该唤醒"
    );
}

#[test]
fn next_wake_is_none_for_an_empty_list() {
    assert_eq!(
        next_wake(&[], Local::now().timestamp(), 900, &FiredSet::default()),
        None
    );
}

#[test]
fn stale_past_moments_are_not_replayed() {
    let now = Local::now();
    let recent = (now - chrono::Duration::seconds(10)).format("%Y-%m-%d").to_string();
    let recent_t = (now - chrono::Duration::seconds(10)).format("%H:%M").to_string();
    let just_now = item("just", Some(&recent), Some(&recent_t));
    let old = item("old", Some("2020-01-01"), Some("09:00"));
    let mut fired = FiredSet::default();
    let reminders = due_reminders(&[old.clone(), just_now.clone()], now.timestamp(), 0, &mut fired);
    assert_eq!(reminders.len(), 1, "只发刚到点的，过期很久的不补发");
    assert_eq!(reminders[0].todo_id.as_deref(), Some("just"));
}

#[test]
fn fired_moments_are_not_replayed() {
    let target = item("a", Some("2026-12-10"), Some("18:00"));
    let at = due_at(&target).unwrap();
    let mut fired = FiredSet::default();
    // Pretend the deadline has just arrived.
    let first = due_reminders(&[target.clone()], at, 0, &mut fired);
    assert_eq!(first.len(), 1, "到点应提醒一次");
    let second = due_reminders(&[target], at, 0, &mut fired);
    assert!(second.is_empty(), "同一个时刻不应重复提醒");
}

#[test]
fn lead_reminder_and_deadline_reminder_are_separate() {
    let target = item("a", Some("2026-12-10"), Some("18:00"));
    let at = due_at(&target).unwrap();
    let mut fired = FiredSet::default();
    let early = due_reminders(&[target.clone()], at - 900, 900, &mut fired);
    assert_eq!(early.len(), 1);
    assert!(early[0].body.contains("15 分钟"));
    let on_time = due_reminders(&[target], at, 900, &mut fired);
    assert_eq!(on_time.len(), 1, "预告与到点是两个独立提醒");
    assert!(on_time[0].body.contains("已到截止时间"));
}

#[test]
fn short_lead_seconds_produce_distinct_reminders() {
    let mut target = item("a", Some("2026-12-10"), Some("18:00:00"));
    target.reminder_lead_seconds = Some(30);
    let at = due_at(&target).unwrap();

    let mut fired = FiredSet::default();
    let early = due_reminders(&[target.clone()], at - 30, 900, &mut fired);
    assert_eq!(early.len(), 1);
    assert!(
        early[0].body.contains("30 秒"),
        "1-59 秒的预告应保留秒级文案：{}",
        early[0].body
    );

    let on_time = due_reminders(&[target.clone()], at, 900, &mut fired);
    assert_eq!(on_time.len(), 1);
    assert!(on_time[0].body.contains("已到截止时间"));

    // Both moments inside the grace window in one pass (late wake-up):
    // keep only the latest reminder but spend both moments.
    let mut late_fired = FiredSet::default();
    let late = due_reminders(&[target.clone()], at + 5, 900, &mut late_fired);
    assert_eq!(late.len(), 1, "同一 pass 只应产生一条提醒");
    assert!(
        late[0].body.contains("已到截止时间"),
        "应保留最晚的到点文案：{}",
        late[0].body
    );
    assert!(late_fired.contains("a", at - 30));
    assert!(late_fired.contains("a", at));
    assert!(due_reminders(&[target], at + 5, 900, &mut late_fired).is_empty());
}

#[test]
fn reminder_wording_covers_seconds_minutes_and_hours() {
    let target = item("a", Some("2026-12-10"), Some("18:00:00"));
    assert!(item_reminder(&target, 0).body.starts_with("已到截止时间"));
    assert!(item_reminder(&target, 30).body.starts_with("还有 30 秒到截止时间"));
    assert!(item_reminder(&target, 90).body.starts_with("还有 1 分钟 30 秒到截止时间"));
    assert!(item_reminder(&target, 900).body.starts_with("还有 15 分钟到截止时间"));
    assert!(item_reminder(&target, 3600).body.starts_with("还有 1 小时到截止时间"));
}

#[test]
fn high_priority_reminder_is_labelled() {
    let mut high = item("a", Some("2026-12-10"), Some("18:00"));
    high.priority = 3;
    assert!(item_reminder(&high, 900).title.starts_with("高优先级"));
    assert!(!item_reminder(&item("b", Some("2026-12-10"), None), 900)
        .title
        .starts_with("高优先级"));
}

#[test]
fn prune_drops_long_past_moments() {
    let now = Local::now().timestamp();
    let mut fired = FiredSet::default();
    fired.insert("old", now - 30 * 86400);
    fired.insert("recent", now - 60);
    fired.prune(now);
    assert!(!fired.contains("old", now - 30 * 86400));
    assert!(fired.contains("recent", now - 60));
}

fn settings(enabled: bool, lead_minutes: u64) -> ReminderSettings {
    ReminderSettings {
        enabled,
        lead_minutes,
    }
}

#[test]
fn settings_are_clamped_to_the_supported_range() {
    assert_eq!(settings(true, 0).clamped().lead_minutes, MIN_LEAD_MINUTES);
    assert_eq!(settings(true, 240).clamped().lead_minutes, MAX_LEAD_MINUTES);
    assert_eq!(settings(true, 30).clamped().lead_minutes, 30);
    assert!(!settings(false, 30).clamped().enabled);
    assert_eq!(settings(true, 30).lead_seconds(), 1800);
    // A missing field in reminders.json falls back to the default.
    let parsed: ReminderSettings = serde_json::from_str(r#"{"enabled":false}"#).unwrap();
    assert_eq!(parsed, settings(false, DEFAULT_LEAD_MINUTES));
}

#[test]
fn disabled_reminders_fire_nothing_and_replay_nothing_when_re_enabled() {
    let target = item("a", Some("2026-12-10"), Some("18:00"));
    let at = due_at(&target).unwrap();
    let mut fired = FiredSet::default();
    let mut was_enabled = true;
    // Off: the deadline arrives and produces nothing.
    assert!(pass(
        std::slice::from_ref(&target),
        settings(false, 15),
        at,
        &mut was_enabled,
        &mut fired
    )
    .is_empty());
    assert!(!was_enabled);
    // Back on, one second later: the moment is inside the grace window,
    // but it came due while reminders were off, so it stays silent.
    assert!(pass(
        std::slice::from_ref(&target),
        settings(true, 15),
        at + 1,
        &mut was_enabled,
        &mut fired
    )
    .is_empty());
    assert!(was_enabled);
    // A moment that arrives while reminders are on still fires.
    let later = item("b", Some("2026-12-10"), Some("18:30"));
    let later_at = due_at(&later).unwrap();
    let out = pass(
        &[target, later],
        settings(true, 15),
        later_at,
        &mut was_enabled,
        &mut fired,
    );
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].todo_id.as_deref(), Some("b"));
}

#[test]
fn startup_keeps_the_grace_window_even_though_it_starts_as_enabled() {
    let target = item("a", Some("2026-12-10"), Some("18:00"));
    let at = due_at(&target).unwrap();
    let mut fired = FiredSet::default();
    let mut was_enabled = true;
    // The app was closed when the deadline passed ten seconds ago: this is
    // inside the grace window, so it is shown rather than skipped.
    let out = pass(&[target], settings(true, 15), at + 10, &mut was_enabled, &mut fired);
    assert_eq!(out.len(), 1);
}

async fn wait_for_clock_calls(counter: &std::sync::atomic::AtomicUsize, target: usize) {
    for _ in 0..1000 {
        if counter.load(std::sync::atomic::Ordering::SeqCst) >= target {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("reminder loop did not reach {target} clock calls");
}

fn item_due_at(id: &str, at: i64) -> TodoItem {
    let local = TimeZone::timestamp_opt(&Local, at, 0)
        .single()
        .expect("unambiguous local timestamp");
    let date = local.format("%Y-%m-%d").to_string();
    let time = local.format("%H:%M:%S").to_string();
    let mut task = item(id, Some(&date), Some(&time));
    task.reminder_lead_seconds = Some(0);
    assert_eq!(due_at(&task), Some(at));
    task
}

#[tokio::test(start_paused = true)]
async fn list_and_settings_changes_wake_the_loop() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::sync::mpsc;

    let anchor = due_at(&item("anchor", Some("2026-12-10"), Some("12:00:00"))).unwrap();
    let started = tokio::time::Instant::now();
    let clock_started = tokio::time::Instant::now();
    let items = Arc::new(std::sync::Mutex::new(Vec::<TodoItem>::new()));
    let items_for_read = items.clone();
    let (list_tx, list_rx) = watch::channel(0_u64);
    let (settings_tx, settings_rx) = watch::channel(settings(true, 15));
    let (seen_tx, mut seen) = mpsc::unbounded_channel();
    let clock_calls = Arc::new(AtomicUsize::new(0));
    let calls_for_clock = clock_calls.clone();
    let clock = move || {
        calls_for_clock.fetch_add(1, Ordering::SeqCst);
        anchor + clock_started.elapsed().as_secs() as i64
    };
    let loop_task = tokio::spawn(run_with_list(
        list_rx,
        settings_rx,
        move || items_for_read.lock().unwrap().clone(),
        move |reminder| {
            let _ = seen_tx.send(reminder.todo_id.unwrap_or_default());
        },
        clock,
    ));

    // Empty list at T=0: the loop settles into its idle sleep.
    wait_for_clock_calls(&clock_calls, 2).await;

    // 1. A list change arms an item due one second later; the loop must
    //    sleep until then instead of the 24-hour idle cap.
    items
        .lock()
        .unwrap()
        .push(item_due_at("first", anchor + 1));
    list_tx.send_replace(1);
    wait_for_clock_calls(&clock_calls, 4).await;
    tokio::time::advance(Duration::from_secs(1)).await;
    wait_for_clock_calls(&clock_calls, 6).await;
    assert_eq!(seen.try_recv().ok().as_deref(), Some("first"));
    assert!(seen.try_recv().is_err());

    // 2. Off: an item that comes due while disabled fires nothing and does
    //    not even read the list.
    settings_tx.send_replace(settings(false, DEFAULT_LEAD_MINUTES));
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
    items
        .lock()
        .unwrap()
        .push(item_due_at("hidden", anchor + 2));
    list_tx.send_replace(2);
    tokio::time::advance(Duration::from_secs(1)).await;
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
    assert!(seen.try_recv().is_err(), "关闭提醒后不应再弹通知");
    assert_eq!(clock_calls.load(Ordering::SeqCst), 6);

    // 3. Turning reminders back on must re-arm the loop at once, and the
    //    hidden item must not come back with it.
    items
        .lock()
        .unwrap()
        .push(item_due_at("visible", anchor + 4));
    list_tx.send_replace(3);
    settings_tx.send_replace(settings(true, DEFAULT_LEAD_MINUTES));
    wait_for_clock_calls(&clock_calls, 8).await;
    assert!(seen.try_recv().is_err());
    tokio::time::advance(Duration::from_secs(2)).await;
    wait_for_clock_calls(&clock_calls, 10).await;
    assert_eq!(seen.try_recv().ok().as_deref(), Some("visible"));
    assert!(seen.try_recv().is_err());

    assert_eq!(started.elapsed(), Duration::from_secs(4));
    assert!(!loop_task.is_finished());
    loop_task.abort();
}

#[tokio::test(start_paused = true)]
async fn clock_tick_between_pass_and_next_wake_does_not_drop_reminder() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use tokio::sync::mpsc;

    let mut first = item("first", Some("2026-12-10"), Some("18:00:00"));
    first.reminder_lead_seconds = Some(0);
    let mut second = item("second", Some("2026-12-10"), Some("18:00:01"));
    second.reminder_lead_seconds = Some(0);
    let t = due_at(&first).unwrap();
    assert_eq!(due_at(&second), Some(t + 1));

    // The pass snapshot sees T, so the T+1 reminder is still schedulable.
    assert_eq!(
        next_wake(std::slice::from_ref(&second), t, 0, &FiredSet::default()),
        Some(t + 1),
        "按 pass 快照 T 计算时，T+1 的提醒仍是未来时刻"
    );
    // After the clock has crossed into T+1, the remaining sleep clamps to
    // the short minimum instead of skipping the moment for 24 hours.
    assert_eq!(
        next_sleep(
            std::slice::from_ref(&second),
            t,
            0,
            &FiredSet::default(),
            t + 1
        ),
        MIN_SLEEP,
        "跨过 T+1 的剩余时间应取下限 250ms"
    );

    let (list_tx, list_rx) = watch::channel(0_u64);
    let (settings_tx, settings_rx) = watch::channel(settings(true, 15));
    let (seen_tx, mut seen) = mpsc::unbounded_channel();
    let first_read = Arc::new(AtomicBool::new(true));
    let first_read_clock = first_read.clone();
    let clock_calls = Arc::new(AtomicUsize::new(0));
    let calls_for_clock = clock_calls.clone();
    let clock = move || {
        calls_for_clock.fetch_add(1, Ordering::SeqCst);
        if first_read_clock.swap(false, Ordering::SeqCst) {
            t
        } else {
            t + 1
        }
    };
    let items = vec![first.clone(), second.clone()];
    let loop_task = tokio::spawn(run_with_list(
        list_rx,
        settings_rx,
        move || items.clone(),
        move |reminder| {
            let _ = seen_tx.send(reminder.todo_id.unwrap_or_default());
        },
        clock,
    ));

    wait_for_clock_calls(&clock_calls, 2).await;
    assert_eq!(seen.try_recv().ok().as_deref(), Some("first"));
    assert!(seen.try_recv().is_err());

    // The first pass saw T while the clock had already crossed into T+1,
    // so the remaining sleep is clamped to MIN_SLEEP.
    tokio::time::advance(MIN_SLEEP).await;
    wait_for_clock_calls(&clock_calls, 4).await;
    assert_eq!(seen.try_recv().ok().as_deref(), Some("second"));
    assert!(seen.try_recv().is_err());

    // Once both moments fired, the loop waits for a change; no replay.
    tokio::time::advance(Duration::from_secs(1)).await;
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
    assert!(seen.try_recv().is_err());
    assert_eq!(clock_calls.load(Ordering::SeqCst), 4);

    loop_task.abort();
    drop(list_tx);
    drop(settings_tx);
}

#[test]
fn reminder_items_skip_completed_and_archived_rows() {
    use crate::todo::TodoInput;

    let dir = std::env::temp_dir().join(format!(
        "flowdesk-reminder-items-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let store = Arc::new(TodoStore::load(dir.join("todos.json")));
    let active = store
        .create(TodoInput {
            title: "active".into(),
            ..Default::default()
        })
        .unwrap();
    let completed = store
        .create(TodoInput {
            title: "completed".into(),
            ..Default::default()
        })
        .unwrap();
    store.set_done(&completed.id, true).unwrap();
    let archived = store
        .create(TodoInput {
            title: "archived".into(),
            ..Default::default()
        })
        .unwrap();
    store.set_done(&archived.id, true).unwrap();
    store.set_archived(&archived.id, true).unwrap();

    let items = reminder_items(&store);
    assert_eq!(
        items.iter().map(|item| item.id.as_str()).collect::<Vec<_>>(),
        vec![active.id.as_str()]
    );
    drop(store);
    let _ = std::fs::remove_dir_all(&dir);
}
