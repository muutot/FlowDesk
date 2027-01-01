use super::*;
use crate::meeting::MeetingOccurrenceData;

#[tokio::test]
async fn disabled_scheduler_does_not_read_list_until_re_enabled() {
    let (list_tx, list_rx) = watch::channel(0_u64);
    let (meetings_tx, meetings_rx) = watch::channel(0_u64);
    let (settings_tx, settings_rx) = watch::channel(settings(false, 15));
    let (_snoozes_tx, snoozes_rx) = watch::channel(Vec::<SnoozeEntry>::new());
    let (reads_tx, mut reads) = tokio::sync::mpsc::unbounded_channel();
    let (meeting_reads_tx, mut meeting_reads) = tokio::sync::mpsc::unbounded_channel();
    let task = tokio::spawn(run_with_list(
        list_rx,
        meetings_rx,
        settings_rx,
        snoozes_rx,
        move || {
            let _ = reads_tx.send(());
            Vec::new()
        },
        move || {
            let _ = meeting_reads_tx.send(());
            Vec::new()
        },
        |_| {},
        || 0,
    ));
    for revision in 1..=5 {
        list_tx.send_replace(revision);
        meetings_tx.send_replace(revision);
        tokio::task::yield_now().await;
    }
    assert!(
        tokio::time::timeout(Duration::from_millis(50), reads.recv())
            .await
            .is_err()
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(50), meeting_reads.recv())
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
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(1), meeting_reads.recv())
            .await
            .unwrap(),
        Some(())
    );
    settings_tx.send_replace(settings(false, 15));
    tokio::task::yield_now().await;
    list_tx.send_replace(6);
    meetings_tx.send_replace(6);
    assert!(
        tokio::time::timeout(Duration::from_millis(50), reads.recv())
            .await
            .is_err()
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(50), meeting_reads.recv())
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
        repeat_interval: 1,
        repeat_weekdays: Vec::new(),
        repeat_month_mode: None,
        repeat_month_nth: None,
        repeat_month_weekday: None,
        repeat_basis: None,
        repeat_catch_up: None,
        repeat_until: None,
        repeat_count: None,
        repeat_paused: false,
        recurrence_series_id: None,
        recurrence_index: None,
        recurrence_cursor_date: None,
        recurrence_template: None,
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

fn meeting(id: &str, date: &str, start: &str, repeat: &str) -> MeetingItem {
    MeetingItem {
        id: id.to_string(),
        title: format!("会议 {id}"),
        date: date.to_string(),
        start_time: start.to_string(),
        duration_minutes: 60,
        reminder_lead_seconds: None,
        repeat: repeat.to_string(),
        repeat_interval: 1,
        repeat_weekdays: Vec::new(),
        repeat_until: None,
        occurrences: Default::default(),
        created_at: "2026-12-09T09:00:00+08:00".to_string(),
        updated_at: "2026-12-09T09:00:00+08:00".to_string(),
    }
}

fn date(year: i32, month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, month, day).expect("valid date")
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
        // Every other wall-clock time is unambiguous; on the gap day times
        // before 03:00 use the pre-gap -05:00 offset and times from 03:00 on
        // use the post-gap -04:00 offset, mirroring the real transition.
        let gap_switch = NaiveDate::from_ymd_opt(2026, 3, 8)
            .unwrap()
            .and_hms_opt(3, 0, 0)
            .unwrap();
        let offset = if naive >= gap_switch {
            FixedOffset::west_opt(4 * 3600).expect("valid offset")
        } else {
            FixedOffset::west_opt(5 * 3600).expect("valid offset")
        };
        LocalResult::Single(offset.from_local_datetime(&naive).unwrap())
    }
}

#[derive(Default)]
struct CountingWall {
    resolves: std::cell::RefCell<std::collections::HashMap<NaiveDateTime, usize>>,
    calls: std::cell::Cell<usize>,
}

impl WallClock for CountingWall {
    fn resolve(&self, naive: NaiveDateTime) -> LocalResult<DateTime<FixedOffset>> {
        *self.resolves.borrow_mut().entry(naive).or_default() += 1;
        self.calls.set(self.calls.get() + 1);
        FakeWall.resolve(naive)
    }
}

#[test]
fn prepared_schedule_resolves_each_item_and_meeting_start_once_per_pass() {
    let wall = CountingWall::default();
    let todo = item("t", Some("2026-03-08"), Some("10:00"));
    let meet = meeting("m", "2026-03-08", "02:30", "daily");
    let day = date(2026, 3, 8);
    let now = FakeWall::instant(2026, 3, 8, 3, 30, -4).timestamp();
    let mut fired = FiredSet::default();
    let todos = [todo];
    let meetings = [meet];
    let mut schedule = PreparedSchedule::new(&todos, &meetings, 900, &wall, Some(day));
    let due = schedule.due(now, &mut fired, &wall);
    assert_eq!(due.len(), 1, "顺延后的会议应在到点触发");
    let _ = schedule.next_wake(now, &fired, &wall);
    assert!(wall.calls.get() > 0);
    assert!(
        wall.resolves.borrow().values().all(|&count| count == 1),
        "pass 与 next_wake 必须复用同一解析结果: {:?}",
        wall.resolves.borrow()
    );
    assert_eq!(
        wall.resolves
            .borrow()
            .get(&day.and_hms_opt(10, 0, 0).unwrap()),
        Some(&1),
        "待办截止时间只解析一次"
    );
    assert_eq!(
        wall.resolves
            .borrow()
            .get(&day.and_hms_opt(2, 30, 0).unwrap()),
        Some(&1),
        "会议开始时间只解析一次"
    );
}

#[test]
fn fired_set_contains_is_read_only_and_prune_keeps_active_ids() {
    let mut fired = FiredSet::default();
    assert!(!fired.contains("todo", 10));
    assert!(fired.seen.is_empty(), "查询不应插入条目");
    fired.insert("todo", 10);
    fired.insert("todo", 20);
    assert!(fired.contains("todo", 10));
    assert!(!fired.contains("todo", 30));
    assert!(!fired.contains("other", 10));
    fired.prune(20 + 7 * 86400);
    assert!(!fired.contains("todo", 10));
    assert!(fired.contains("todo", 20));
    assert_eq!(fired.seen.len(), 1);
}

#[test]
fn prepared_pass_scales_to_thousands_of_due_items() {
    let base = due_at(&item("base", Some("2026-12-10"), Some("12:00:00"))).unwrap();
    let items: Vec<TodoItem> = (0..2000)
        .map(|index| {
            let mut task = item(
                &format!("bulk-{index}"),
                Some("2026-12-10"),
                Some("12:00:00"),
            );
            task.reminder_lead_seconds = Some(index % 600);
            task
        })
        .collect();
    let now = base - 3600;
    let today = local_date_at(now);
    let mut fired = FiredSet::default();
    let started = std::time::Instant::now();
    let mut schedule = PreparedSchedule::new(&items, &[], 900, &Local, today);
    assert!(schedule.due(now, &mut fired, &Local).is_empty());
    assert_eq!(schedule.next_wake(now, &fired, &Local), Some(base - 599));
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(2),
        "2000 条待办的单次解析与唤醒计算耗时过长: {elapsed:?}"
    );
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
    let reminders = due_reminders_with(&[gap_item], &[], at, 0, &mut fired, &wall, None);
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
        next_wake(&[late, soon], &[], now, 0, &FiredSet::default()),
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
        next_wake(&[target.clone()], &[], now, 900, &FiredSet::default()),
        Some(at - 900),
        "有预告窗口时先唤醒在预告时刻"
    );
    assert_eq!(
        next_wake(&[target], &[], at - 600, 900, &FiredSet::default()),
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
        next_wake(&[target.clone()], &[], at - 7200, 900, &FiredSet::default()),
        Some(at - 3600),
        "任务级提前量应覆盖全局设置"
    );
    // A second task without an override still uses the global lead.
    let plain = item("b", Some("2026-12-12"), Some("18:00"));
    let at_b = due_at(&plain).unwrap();
    assert_eq!(
        next_wake(&[plain], &[], at_b - 1800, 900, &FiredSet::default()),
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
        next_wake(&[done, past], &[], now, 0, &FiredSet::default()),
        None,
        "已完成与已过去的时刻都不该唤醒"
    );
}

#[test]
fn next_wake_is_none_for_an_empty_list() {
    assert_eq!(
        next_wake(&[], &[], Local::now().timestamp(), 900, &FiredSet::default()),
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
    let reminders = due_reminders(&[old.clone(), just_now.clone()], &[], now.timestamp(), 0, &mut fired);
    assert_eq!(reminders.len(), 1, "只发刚到点的，过期很久的不补发");
    assert_eq!(reminders[0].todo_id.as_deref(), Some("just"));
}

#[test]
fn fired_moments_are_not_replayed() {
    let target = item("a", Some("2026-12-10"), Some("18:00"));
    let at = due_at(&target).unwrap();
    let mut fired = FiredSet::default();
    // Pretend the deadline has just arrived.
    let first = due_reminders(&[target.clone()], &[], at, 0, &mut fired);
    assert_eq!(first.len(), 1, "到点应提醒一次");
    let second = due_reminders(&[target], &[], at, 0, &mut fired);
    assert!(second.is_empty(), "同一个时刻不应重复提醒");
}

#[test]
fn lead_reminder_and_deadline_reminder_are_separate() {
    let target = item("a", Some("2026-12-10"), Some("18:00"));
    let at = due_at(&target).unwrap();
    let mut fired = FiredSet::default();
    let early = due_reminders(&[target.clone()], &[], at - 900, 900, &mut fired);
    assert_eq!(early.len(), 1);
    assert!(early[0].body.contains("15 分钟"));
    let on_time = due_reminders(&[target], &[], at, 900, &mut fired);
    assert_eq!(on_time.len(), 1, "预告与到点是两个独立提醒");
    assert!(on_time[0].body.contains("已到截止时间"));
}

#[test]
fn short_lead_seconds_produce_distinct_reminders() {
    let mut target = item("a", Some("2026-12-10"), Some("18:00:00"));
    target.reminder_lead_seconds = Some(30);
    let at = due_at(&target).unwrap();

    let mut fired = FiredSet::default();
    let early = due_reminders(&[target.clone()], &[], at - 30, 900, &mut fired);
    assert_eq!(early.len(), 1);
    assert!(
        early[0].body.contains("30 秒"),
        "1-59 秒的预告应保留秒级文案：{}",
        early[0].body
    );

    let on_time = due_reminders(&[target.clone()], &[], at, 900, &mut fired);
    assert_eq!(on_time.len(), 1);
    assert!(on_time[0].body.contains("已到截止时间"));

    // Both moments inside the grace window in one pass (late wake-up):
    // keep only the latest reminder but spend both moments.
    let mut late_fired = FiredSet::default();
    let late = due_reminders(&[target.clone()], &[], at + 5, 900, &mut late_fired);
    assert_eq!(late.len(), 1, "同一 pass 只应产生一条提醒");
    assert!(
        late[0].body.contains("已到截止时间"),
        "应保留最晚的到点文案：{}",
        late[0].body
    );
    assert!(late_fired.contains("a", at - 30));
    assert!(late_fired.contains("a", at));
    assert!(due_reminders(&[target], &[], at + 5, 900, &mut late_fired).is_empty());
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
fn meeting_reminders_fire_before_and_at_start() {
    let day = date(2026, 12, 10);
    let mut item = meeting("m", "2026-12-10", "10:00", "none");
    item.occurrences.insert(
        "2026-12-10".to_string(),
        MeetingOccurrenceData {
            location: "3F 会议室".to_string(),
            ..Default::default()
        },
    );
    let start = meeting_start_at(&item, day).expect("meeting start");
    let mut fired = FiredSet::default();

    let early = due_meeting_reminders_with(
        &[item.clone()],
        start - 900,
        900,
        &mut fired,
        &Local,
        day,
    );
    assert_eq!(early.len(), 1);
    assert_eq!(early[0].title, "会议 m");
    assert_eq!(
        early[0].body,
        "还有 15 分钟开始（2026-12-10 10:00–11:00 · 3F 会议室）"
    );
    assert!(early[0].todo_id.is_none());
    assert_eq!(early[0].meeting_id.as_deref(), Some("m"));
    assert_eq!(early[0].meeting_date.as_deref(), Some("2026-12-10"));

    let on_time = due_meeting_reminders_with(
        &[item.clone()],
        start,
        900,
        &mut fired,
        &Local,
        day,
    );
    assert_eq!(on_time.len(), 1, "预告与开始是两个独立提醒");
    assert_eq!(
        on_time[0].body,
        "会议已开始（2026-12-10 10:00–11:00 · 3F 会议室）"
    );

    assert!(
        due_meeting_reminders_with(&[item], start, 900, &mut fired, &Local, day).is_empty(),
        "同一时刻不应重复提醒"
    );
}

#[test]
fn per_meeting_lead_overrides_global_window() {
    let day = date(2026, 12, 10);
    let mut target = meeting("m", "2026-12-10", "10:00", "none");
    target.reminder_lead_seconds = Some(3600);
    let start = meeting_start_at(&target, day).unwrap();

    // Global 900s (15min) yields to the meeting's own 3600s (60min).
    assert_eq!(
        next_wake(
            &[],
            std::slice::from_ref(&target),
            start - 7200,
            900,
            &FiredSet::default(),
        ),
        Some(start - 3600),
        "会议级提前量应覆盖全局设置"
    );
    let mut fired = FiredSet::default();
    assert!(
        due_meeting_reminders_with(
            std::slice::from_ref(&target),
            start - 900,
            900,
            &mut fired,
            &Local,
            day,
        )
        .is_empty(),
        "覆盖后不应再在全局提前时刻提醒"
    );
    let early = due_meeting_reminders_with(
        std::slice::from_ref(&target),
        start - 3600,
        900,
        &mut fired,
        &Local,
        day,
    );
    assert_eq!(early.len(), 1);
    assert_eq!(
        early[0].body,
        "还有 1 小时开始（2026-12-10 10:00–11:00）"
    );
    let on_time = due_meeting_reminders_with(
        std::slice::from_ref(&target),
        start,
        900,
        &mut fired,
        &Local,
        day,
    );
    assert_eq!(on_time.len(), 1);
    assert!(on_time[0].body.starts_with("会议已开始"));

    // A meeting without an override still follows the global lead.
    let plain = meeting("plain", "2026-12-10", "12:00", "none");
    let plain_start = meeting_start_at(&plain, day).unwrap();
    assert_eq!(
        next_wake(
            &[],
            std::slice::from_ref(&plain),
            plain_start - 7200,
            900,
            &FiredSet::default(),
        ),
        Some(plain_start - 900),
        "未设提前量的会议沿用全局设置"
    );

    // An explicit 0 reminder means "at the start only".
    let mut zero = meeting("zero", "2026-12-10", "14:00", "none");
    zero.reminder_lead_seconds = Some(0);
    let zero_start = meeting_start_at(&zero, day).unwrap();
    assert_eq!(
        next_wake(
            &[],
            std::slice::from_ref(&zero),
            zero_start - 3600,
            900,
            &FiredSet::default(),
        ),
        Some(zero_start),
        "0 秒覆盖只安排开始时提醒"
    );
    let mut zero_fired = FiredSet::default();
    assert!(due_meeting_reminders_with(
        std::slice::from_ref(&zero),
        zero_start - 900,
        900,
        &mut zero_fired,
        &Local,
        day,
    )
    .is_empty());
    let at_start = due_meeting_reminders_with(
        std::slice::from_ref(&zero),
        zero_start,
        900,
        &mut zero_fired,
        &Local,
        day,
    );
    assert_eq!(at_start.len(), 1);
    assert!(at_start[0].body.starts_with("会议已开始"));
}

#[test]
fn per_meeting_lead_is_used_when_skipping_past_moments_on_re_enable() {
    let day = date(2026, 12, 10);
    let mut target = meeting("m", "2026-12-10", "10:00", "none");
    target.reminder_lead_seconds = Some(3600);
    let start = meeting_start_at(&target, day).unwrap();
    let mut fired = FiredSet::default();
    let mut was_enabled = true;

    // Disabled when the early moment arrives.
    assert!(pass(
        &[],
        std::slice::from_ref(&target),
        settings(false, 15),
        start - 3600,
        &mut was_enabled,
        &mut fired,
    )
    .is_empty());
    // Re-enabled one second later: skip-past must spend the meeting's 3600s
    // early moment (not only the global 900s one), so it stays silent.
    assert!(pass(
        &[],
        std::slice::from_ref(&target),
        settings(true, 15),
        start - 3599,
        &mut was_enabled,
        &mut fired,
    )
    .is_empty());
    assert!(fired.contains(&meeting_key(&target.id, day), start - 3600));
    // The start moment is still in the future and fires normally.
    let on_time = pass(
        &[],
        std::slice::from_ref(&target),
        settings(true, 15),
        start,
        &mut was_enabled,
        &mut fired,
    );
    assert_eq!(on_time.len(), 1);
    assert!(on_time[0].body.starts_with("会议已开始"));
}

#[test]
fn meeting_reminder_wording_covers_seconds_minutes_hours() {
    assert_eq!(meeting_lead_wording(0), "会议已开始");
    assert_eq!(meeting_lead_wording(30), "还有 30 秒开始");
    assert_eq!(meeting_lead_wording(90), "还有 1 分钟 30 秒开始");
    assert_eq!(meeting_lead_wording(900), "还有 15 分钟开始");
    assert_eq!(meeting_lead_wording(3600), "还有 1 小时开始");
}

#[test]
fn cross_midnight_meeting_reminder_fires_on_previous_day() {
    let day = date(2026, 12, 11);
    let mut item = meeting("late", "2026-12-11", "00:05", "none");
    item.duration_minutes = 90;
    let start = meeting_start_at(&item, day).unwrap();
    let early_at = start - 900;
    assert_eq!(local_date_at(early_at), Some(date(2026, 12, 10)));
    let mut fired = FiredSet::default();
    let out = due_meeting_reminders_with(
        &[item.clone()],
        early_at,
        900,
        &mut fired,
        &Local,
        date(2026, 12, 10),
    );
    assert_eq!(out.len(), 1);
    assert_eq!(
        out[0].body,
        "还有 15 分钟开始（2026-12-11 00:05–01:35）"
    );
    assert_eq!(
        next_wake(&[], &[item], early_at, 900, &fired),
        Some(start),
        "预告已发后下一次唤醒是会议开始"
    );

    let mut overnight = meeting("overnight", "2026-12-11", "23:30", "none");
    overnight.duration_minutes = 90;
    let overnight_start = meeting_start_at(&overnight, day).unwrap();
    let out = due_meeting_reminders_with(
        &[overnight],
        overnight_start,
        0,
        &mut FiredSet::default(),
        &Local,
        day,
    );
    assert_eq!(
        out[0].body,
        "会议已开始（2026-12-11 23:30–次日 01:00）"
    );
}

#[test]
fn recurring_meeting_reminds_each_occurrence_and_stops_at_repeat_until() {
    let mut item = meeting("weekly", "2026-12-17", "10:00", "weekly");
    item.repeat_weekdays = vec![1, 4];
    item.repeat_until = Some("2026-12-31".to_string());

    let monday = date(2026, 12, 21);
    let monday_start = meeting_start_at(&item, monday).unwrap();
    let mut fired = FiredSet::default();

    let early = due_meeting_reminders_with(
        &[item.clone()],
        monday_start - 900,
        900,
        &mut fired,
        &Local,
        monday,
    );
    assert_eq!(early.len(), 1);
    assert_eq!(early[0].meeting_date.as_deref(), Some("2026-12-21"));

    let on_time = due_meeting_reminders_with(
        &[item.clone()],
        monday_start,
        900,
        &mut fired,
        &Local,
        monday,
    );
    assert_eq!(on_time.len(), 1);
    assert!(on_time[0].body.starts_with("会议已开始"));

    let thursday = date(2026, 12, 24);
    let thursday_start = meeting_start_at(&item, thursday).unwrap();
    assert_eq!(
        next_wake(&[], &[item.clone()], monday_start, 900, &fired),
        Some(thursday_start - 900),
        "已发完的实例应推进到下一次周期"
    );

    let after_until = date(2027, 1, 4);
    let after_start = meeting_start_at(&item, after_until).unwrap();
    assert!(
        due_meeting_reminders_with(
            &[item],
            after_start,
            900,
            &mut FiredSet::default(),
            &Local,
            after_until,
        )
        .is_empty(),
        "超过结束日期后不应再提醒"
    );
}

#[test]
fn recurring_meeting_expands_daily_and_monthly_rules() {
    let mut daily = meeting("daily", "2026-12-01", "09:00", "daily");
    daily.repeat_interval = 2;
    let occurrence_day = date(2026, 12, 9);
    let occurrence_start = meeting_start_at(&daily, occurrence_day).unwrap();
    let mut fired = FiredSet::default();
    let out = due_meeting_reminders_with(
        &[daily.clone()],
        occurrence_start,
        900,
        &mut fired,
        &Local,
        occurrence_day,
    );
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].meeting_date.as_deref(), Some("2026-12-09"));
    let off_day = date(2026, 12, 10);
    let off_start = meeting_start_at(&daily, off_day).unwrap();
    assert!(
        due_meeting_reminders_with(
            &[daily],
            off_start,
            900,
            &mut FiredSet::default(),
            &Local,
            off_day,
        )
        .is_empty(),
        "间隔为 2 的每天重复不应在非周期日提醒"
    );

    let monthly = meeting("monthly", "2026-01-31", "10:00", "monthly");
    let february = date(2026, 2, 28);
    let february_start = meeting_start_at(&monthly, february).unwrap();
    let mut monthly_fired = FiredSet::default();
    let out = due_meeting_reminders_with(
        &[monthly.clone()],
        february_start - 900,
        900,
        &mut monthly_fired,
        &Local,
        february,
    );
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].meeting_date.as_deref(), Some("2026-02-28"));
    let out = due_meeting_reminders_with(
        &[monthly.clone()],
        february_start,
        900,
        &mut monthly_fired,
        &Local,
        february,
    );
    assert_eq!(out.len(), 1);
    let march = date(2026, 3, 31);
    let march_start = meeting_start_at(&monthly, march).unwrap();
    assert_eq!(
        next_wake(&[], &[monthly], february_start, 900, &monthly_fired),
        Some(march_start - 900),
        "短月落到月末后应回到每月 31 日的锚点"
    );
}

#[test]
fn meeting_reminders_keep_startup_grace_and_skip_stale_moments() {
    let day = date(2026, 12, 10);
    let item = meeting("m", "2026-12-10", "10:00", "none");
    let start = meeting_start_at(&item, day).unwrap();

    // Ten seconds after the start is inside the grace window: the on-time
    // reminder is still shown even though the early one is already stale.
    let mut fired = FiredSet::default();
    let mut was_enabled = true;
    let out = pass(
        &[],
        std::slice::from_ref(&item),
        settings(true, 15),
        start + 10,
        &mut was_enabled,
        &mut fired,
    );
    assert_eq!(out.len(), 1);
    assert!(out[0].body.starts_with("会议已开始"));

    // A fresh process later must not replay the same past meeting.
    assert!(due_meeting_reminders_with(
        &[item.clone()],
        start + 120,
        900,
        &mut FiredSet::default(),
        &Local,
        day,
    )
    .is_empty());

    // With a 30-second lead both moments fall inside the grace window in one
    // pass: keep only the latest wording but spend both moments.
    let mut short_fired = FiredSet::default();
    let late = due_meeting_reminders_with(
        &[item.clone()],
        start + 5,
        30,
        &mut short_fired,
        &Local,
        day,
    );
    assert_eq!(late.len(), 1);
    assert!(late[0].body.starts_with("会议已开始"));
    assert!(short_fired.contains(&meeting_key(&item.id, day), start - 30));
    assert!(short_fired.contains(&meeting_key(&item.id, day), start));
    assert!(due_meeting_reminders_with(
        &[item],
        start + 5,
        30,
        &mut short_fired,
        &Local,
        day,
    )
    .is_empty());
}

#[test]
fn disabled_reminders_spend_past_meeting_moments() {
    let day = date(2026, 12, 10);
    let target = meeting("m", "2026-12-10", "10:00", "none");
    let at = meeting_start_at(&target, day).unwrap();
    let mut fired = FiredSet::default();
    let mut was_enabled = true;
    assert!(pass(
        &[],
        std::slice::from_ref(&target),
        settings(false, 15),
        at,
        &mut was_enabled,
        &mut fired,
    )
    .is_empty());
    assert!(!was_enabled);

    // Re-enabled one second later: the moment came due while disabled, so
    // skip-past spends it and it stays silent.
    assert!(pass(
        &[],
        std::slice::from_ref(&target),
        settings(true, 15),
        at + 1,
        &mut was_enabled,
        &mut fired,
    )
    .is_empty());
    assert!(was_enabled);

    // A later meeting still fires normally.
    let later = meeting("later", "2026-12-10", "10:30", "none");
    let later_at = meeting_start_at(&later, day).unwrap();
    let out = pass(
        &[],
        &[target, later],
        settings(true, 15),
        later_at,
        &mut was_enabled,
        &mut fired,
    );
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].meeting_id.as_deref(), Some("later"));
}

#[test]
fn next_wake_picks_soonest_across_todos_and_meetings() {
    let todo = item("todo", Some("2026-12-12"), Some("18:00"));
    let meet = meeting("meet", "2026-12-10", "09:00", "none");
    let meet_start = meeting_start_at(&meet, date(2026, 12, 10)).unwrap();
    let now = meet_start - 3600;
    assert_eq!(
        next_wake(&[todo], &[meet], now, 900, &FiredSet::default()),
        Some(meet_start - 900),
        "应选待办与会议中更近的预告时刻"
    );
    let past = meeting("past", "2020-01-01", "09:00", "none");
    assert_eq!(
        next_wake(
            &[],
            &[past],
            Local::now().timestamp(),
            900,
            &FiredSet::default()
        ),
        None,
        "已过去的单次会议不再唤醒"
    );
}

#[test]
fn meeting_start_uses_wall_clock_dst_rules() {
    let wall = FakeWall;
    let fold_day = date(2026, 11, 1);
    let fold_item = meeting("fold", "2026-11-01", "01:30", "none");
    let earlier = FakeWall::instant(2026, 11, 1, 1, 30, -4).timestamp();
    assert_eq!(
        meeting_start_at_with(&fold_item, fold_day, &wall),
        Some(earlier)
    );
    let mut fired = FiredSet::default();
    let out = due_meeting_reminders_with(&[fold_item], earlier, 0, &mut fired, &wall, fold_day);
    assert_eq!(out.len(), 1, "回拨重复时刻应在更早实例提醒");
    assert!(
        out[0].body.contains("2026-11-01 01:30–02:30"),
        "回拨日应显示实际存在的 01:30–02:30：{}",
        out[0].body
    );

    let gap_day = date(2026, 3, 8);
    let gap_item = meeting("gap", "2026-03-08", "02:30", "none");
    let shifted = FakeWall::instant(2026, 3, 8, 3, 30, -4).timestamp();
    assert_eq!(
        meeting_start_at_with(&gap_item, gap_day, &wall),
        Some(shifted)
    );
    let mut gap_fired = FiredSet::default();
    let out = due_meeting_reminders_with(&[gap_item], shifted, 0, &mut gap_fired, &wall, gap_day);
    assert_eq!(out.len(), 1, "空洞时刻顺延后应正常提醒");
    assert!(
        out[0].body.contains("2026-03-08 03:30–04:30"),
        "空洞时刻应按顺延后的实际时间显示 03:30–04:30：{}",
        out[0].body
    );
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
        &[],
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
        &[],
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
        &[],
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
    let out = pass(&[target], &[], settings(true, 15), at + 10, &mut was_enabled, &mut fired);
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

fn meeting_at(id: &str, at: i64) -> MeetingItem {
    let local = TimeZone::timestamp_opt(&Local, at, 0)
        .single()
        .expect("unambiguous local timestamp");
    let date = local.format("%Y-%m-%d").to_string();
    let time = local.format("%H:%M").to_string();
    let meeting = meeting(id, &date, &time, "none");
    assert_eq!(meeting_start_at(&meeting, local.date_naive()), Some(at));
    meeting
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
    let (_meetings_tx, meetings_rx) = watch::channel(0_u64);
    let (settings_tx, settings_rx) = watch::channel(settings(true, 15));
    let (_snoozes_tx, snoozes_rx) = watch::channel(Vec::<SnoozeEntry>::new());
    let (seen_tx, mut seen) = mpsc::unbounded_channel();
    let clock_calls = Arc::new(AtomicUsize::new(0));
    let calls_for_clock = clock_calls.clone();
    let clock = move || {
        calls_for_clock.fetch_add(1, Ordering::SeqCst);
        anchor + clock_started.elapsed().as_secs() as i64
    };
    let loop_task = tokio::spawn(run_with_list(
        list_rx,
        meetings_rx,
        settings_rx,
        snoozes_rx,
        move || items_for_read.lock().unwrap().clone(),
        Vec::<MeetingItem>::new,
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
async fn meeting_list_changes_wake_the_loop() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::sync::mpsc;

    let anchor = due_at(&item("anchor", Some("2026-12-10"), Some("12:00:00"))).unwrap();
    let clock_started = tokio::time::Instant::now();
    let meetings = Arc::new(std::sync::Mutex::new(Vec::<MeetingItem>::new()));
    let meetings_for_read = meetings.clone();
    let (_list_tx, list_rx) = watch::channel(0_u64);
    let (meetings_tx, meetings_rx) = watch::channel(0_u64);
    let (settings_tx, settings_rx) = watch::channel(settings(true, 15));
    let (_snoozes_tx, snoozes_rx) = watch::channel(Vec::<SnoozeEntry>::new());
    let (seen_tx, mut seen) = mpsc::unbounded_channel();
    let clock_calls = Arc::new(AtomicUsize::new(0));
    let calls_for_clock = clock_calls.clone();
    let clock = move || {
        calls_for_clock.fetch_add(1, Ordering::SeqCst);
        anchor + clock_started.elapsed().as_secs() as i64
    };
    let loop_task = tokio::spawn(run_with_list(
        list_rx,
        meetings_rx,
        settings_rx,
        snoozes_rx,
        Vec::<TodoItem>::new,
        move || meetings_for_read.lock().unwrap().clone(),
        move |reminder| {
            let _ = seen_tx.send((
                reminder.meeting_id.unwrap_or_default(),
                reminder.meeting_date.unwrap_or_default(),
            ));
        },
        clock,
    ));

    // Empty schedule at T=0: the loop settles into its idle sleep.
    wait_for_clock_calls(&clock_calls, 2).await;

    let scheduled = meeting_at("m", anchor + 60);
    let expected_date = scheduled.date.clone();
    meetings.lock().unwrap().push(scheduled);
    meetings_tx.send_replace(1);
    wait_for_clock_calls(&clock_calls, 4).await;
    tokio::time::advance(Duration::from_secs(60)).await;
    wait_for_clock_calls(&clock_calls, 6).await;
    assert_eq!(seen.try_recv().ok(), Some(("m".to_string(), expected_date)));
    assert!(seen.try_recv().is_err());

    loop_task.abort();
    drop(settings_tx);
    drop(_list_tx);
    drop(meetings_tx);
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
        next_wake(std::slice::from_ref(&second), &[], t, 0, &FiredSet::default()),
        Some(t + 1),
        "按 pass 快照 T 计算时，T+1 的提醒仍是未来时刻"
    );
    // After the clock has crossed into T+1, the remaining sleep clamps to
    // the short minimum instead of skipping the moment for 24 hours.
    assert_eq!(
        next_sleep(
            std::slice::from_ref(&second),
            &[],
            t,
            0,
            &FiredSet::default(),
            t + 1
        ),
        MIN_SLEEP,
        "跨过 T+1 的剩余时间应取下限 250ms"
    );

    let (list_tx, list_rx) = watch::channel(0_u64);
    let (_meetings_tx, meetings_rx) = watch::channel(0_u64);
    let (settings_tx, settings_rx) = watch::channel(settings(true, 15));
    let (_snoozes_tx, snoozes_rx) = watch::channel(Vec::<SnoozeEntry>::new());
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
        meetings_rx,
        settings_rx,
        snoozes_rx,
        move || items.clone(),
        Vec::<MeetingItem>::new,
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

fn snoozed_reminder_for(item: &TodoItem, until: i64) -> SnoozeEntry {
    let reminder = item_reminder(item, 0);
    make_snooze_entry(&reminder, until).expect("linked reminder")
}

#[test]
fn snooze_fires_once_at_until_and_is_scheduled_as_next_wake() {
    let target = item_due_at("a", due_at(&item("a", Some("2026-12-10"), Some("18:00:00"))).unwrap());
    let due = due_at(&target).unwrap();
    let until = due + 600;
    let entry = snoozed_reminder_for(&target, until);
    let day = local_date_at(until);
    let mut fired = FiredSet::default();

    // Before the snooze moment: nothing fires, and the next wake is `until`.
    let mut early = PreparedSchedule::new_with_snoozes(
        std::slice::from_ref(&target),
        &[],
        std::slice::from_ref(&entry),
        0,
        &Local,
        day,
    );
    assert!(early.due(until - 1, &mut fired, &Local).is_empty());
    assert_eq!(early.next_wake(until - 1, &fired, &Local), Some(until));

    // At the snooze moment exactly one second delivery fires and is marked spent.
    let mut ready = PreparedSchedule::new_with_snoozes(
        std::slice::from_ref(&target),
        &[],
        std::slice::from_ref(&entry),
        0,
        &Local,
        day,
    );
    let fired_now = ready.due(until, &mut fired, &Local);
    assert_eq!(fired_now.len(), 1);
    assert_eq!(fired_now[0].todo_id.as_deref(), Some("a"));
    assert_eq!(fired_now[0].snooze_until, Some(until));
    assert!(fired_now[0].body.starts_with("稍后提醒："));
    assert!(ready.next_wake(until, &fired, &Local).is_none());
    assert!(ready.due(until, &mut fired, &Local).is_empty());
}

#[test]
fn snooze_is_suppressed_for_completed_or_deleted_targets() {
    let mut target = item_due_at("a", due_at(&item("a", Some("2026-12-10"), Some("18:00:00"))).unwrap());
    let until = due_at(&target).unwrap() + 600;
    let entry = snoozed_reminder_for(&target, until);
    let day = local_date_at(until);
    let mut fired = FiredSet::default();
    target.done = true;
    let mut schedule = PreparedSchedule::new_with_snoozes(
        std::slice::from_ref(&target),
        &[],
        std::slice::from_ref(&entry),
        0,
        &Local,
        day,
    );
    assert!(schedule.due(until, &mut fired, &Local).is_empty());
    assert_eq!(schedule.next_wake(until - 1, &fired, &Local), None);
}

#[test]
fn snooze_for_meeting_requires_existing_occurrence() {
    let at = Local
        .with_ymd_and_hms(2026, 12, 10, 9, 0, 0)
        .single()
        .unwrap()
        .timestamp();
    let meeting = meeting_at("m", at);
    let date = meeting.date.clone();
    let reminder = Reminder {
        title: meeting.title.clone(),
        body: "还有 15 分钟开始".into(),
        todo_id: None,
        meeting_id: Some("m".into()),
        meeting_date: Some(date),
        snooze_until: None,
    };
    let entry = make_snooze_entry(&reminder, at + 600).unwrap();
    let today = local_date_at(at + 600);
    let mut fired = FiredSet::default();
    let mut schedule = PreparedSchedule::new_with_snoozes(
        &[],
        std::slice::from_ref(&meeting),
        std::slice::from_ref(&entry),
        0,
        &Local,
        today,
    );
    let out = schedule.due(at + 600, &mut fired, &Local);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].meeting_id.as_deref(), Some("m"));
    // A different occurrence date than the series produces is ignored.
    let stale = SnoozeEntry {
        reminder: Reminder {
            meeting_date: Some("2030-01-01".into()),
            ..entry.reminder.clone()
        },
        key: "meeting:m:2030-01-01".into(),
        ..entry
    };
    let meetings = [meeting];
    let stale_entries = [stale];
    let mut schedule = PreparedSchedule::new_with_snoozes(
        &[],
        &meetings,
        &stale_entries,
        0,
        &Local,
        today,
    );
    assert!(schedule.due(at + 600, &mut fired, &Local).is_empty());
}

#[tokio::test(start_paused = true)]
async fn stored_snooze_arms_the_loop_and_fires_once() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::sync::mpsc;

    let anchor = due_at(&item("anchor", Some("2026-12-10"), Some("12:00:00"))).unwrap();
    let target = item_due_at("snoozed", anchor + 3600);
    let entry = snoozed_reminder_for(&target, anchor + 30);
    let clock_started = tokio::time::Instant::now();
    let items = vec![target];
    let (list_tx, list_rx) = watch::channel(0_u64);
    let (_meetings_tx, meetings_rx) = watch::channel(0_u64);
    let (settings_tx, settings_rx) = watch::channel(settings(true, 15));
    let (snoozes_tx, snoozes_rx) = watch::channel(Vec::<SnoozeEntry>::new());
    let (seen_tx, mut seen) = mpsc::unbounded_channel();
    let clock_calls = Arc::new(AtomicUsize::new(0));
    let calls_for_clock = clock_calls.clone();
    let clock = move || {
        calls_for_clock.fetch_add(1, Ordering::SeqCst);
        anchor + clock_started.elapsed().as_secs() as i64
    };
    let loop_task = tokio::spawn(run_with_list(
        list_rx,
        meetings_rx,
        settings_rx,
        snoozes_rx,
        move || items.clone(),
        Vec::<MeetingItem>::new,
        move |reminder| {
            let _ = seen_tx.send((reminder.todo_id, reminder.snooze_until));
        },
        clock,
    ));
    wait_for_clock_calls(&clock_calls, 2).await;
    assert!(seen.try_recv().is_err());

    // Publishing a snooze wakes the loop without polling and schedules a
    // one-shot wake at the snooze instant.
    snoozes_tx.send_replace(vec![entry]);
    wait_for_clock_calls(&clock_calls, 4).await;
    tokio::time::advance(Duration::from_secs(29)).await;
    tokio::task::yield_now().await;
    assert!(seen.try_recv().is_err(), "in the original due warning window? no normal stale replay");
    tokio::time::advance(Duration::from_secs(1)).await;
    wait_for_clock_calls(&clock_calls, 6).await;
    assert_eq!(
        seen.try_recv().ok(),
        Some((Some("snoozed".to_string()), Some(anchor + 30)))
    );
    tokio::time::advance(Duration::from_secs(60)).await;
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
    assert!(seen.try_recv().is_err(), "snooze fires only once");
    loop_task.abort();
    drop(list_tx);
    drop(settings_tx);
    drop(snoozes_tx);
}
