//! Desktop reminders for timed to-dos.
//!
//! Scheduling is deadline-driven, not polling: the loop computes the soonest
//! future reminder moment from the current list and settings and sleeps exactly
//! until then (or until the list or the settings change). An idle todo list
//! therefore costs zero wake-ups — which is what the "tray mode stays
//! event-driven" rule in AGENTS.md asks for, and why this does not reuse a
//! fixed-interval timer.
//!
//! Reminder bookkeeping is kept in memory only. A restart never replays past
//! moments: only reminders due within a short grace window around now fire, so
//! a reopened app stays quiet about deadlines that elapsed while it was closed.
//! Persisting "already notified" markers would risk swallowing real reminders
//! if the wall clock moved backwards, so that trade-off is deliberately avoided.

use std::sync::Arc;
use std::time::Duration;

use chrono::{Local, NaiveDate, NaiveTime, TimeZone};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::todo::{TodoItem, TodoStore};

/// How early a due-time reminder fires before the deadline.
pub const DEFAULT_LEAD_MINUTES: u64 = 15;
/// Bounds of the user-facing lead setting. A zero lead would silently mean
/// "no early reminder", which `enabled: false` already expresses.
pub const MIN_LEAD_MINUTES: u64 = 5;
pub const MAX_LEAD_MINUTES: u64 = 120;
/// Guard against a pathological sleep length (and keep the wake-up cheap).
const MAX_SLEEP: Duration = Duration::from_secs(24 * 60 * 60);
/// Minimum sleep so a burst of list changes cannot spin the loop.
const MIN_SLEEP: Duration = Duration::from_millis(250);
/// Only fire moments within this many seconds *before* now. Anything older was
/// missed while the app was closed (or across a restart) and must not replay.
const STALE_GRACE_SECS: i64 = 90;

/// Scheduler settings, persisted by the caller and handed to the loop through
/// a watch channel so a change takes effect on the next wake-up rather than
/// the next restart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReminderSettings {
    /// When false the loop stays asleep and fires nothing, even for moments
    /// that come due while it is disabled.
    pub enabled: bool,
    /// How many minutes before a deadline the early reminder fires.
    pub lead_minutes: u64,
}

impl Default for ReminderSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            lead_minutes: DEFAULT_LEAD_MINUTES,
        }
    }
}

impl ReminderSettings {
    /// The same settings with the lead forced into the supported range.
    pub fn clamped(self) -> Self {
        Self {
            lead_minutes: self
                .lead_minutes
                .clamp(MIN_LEAD_MINUTES, MAX_LEAD_MINUTES),
            ..self
        }
    }

    pub fn lead_seconds(self) -> i64 {
        (self.lead_minutes.min(i64::MAX as u64 / 60) * 60) as i64
    }
}

/// One reminder the user should see.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reminder {
    pub title: String,
    pub body: String,
    /// Set when the reminder refers to a single item, so the click can open it.
    pub todo_id: Option<String>,
}

/// The exact moment a due-date/due-time pair points at, in local time.
/// A date without a time means the end of that day, matching how the UI treats
/// "截止日期算到当天结束".
pub fn due_at(item: &TodoItem) -> Option<i64> {
    let date = item.due_date.as_deref()?;
    let day = NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?;
    let time = match item.due_time.as_deref() {
        Some(raw) => NaiveTime::parse_from_str(raw, "%H:%M:%S")
            .or_else(|_| NaiveTime::parse_from_str(raw, "%H:%M"))
            .ok()?,
        None => NaiveTime::from_hms_opt(23, 59, 0)?,
    };
    let naive = day.and_time(time);
    Local
        .from_local_datetime(&naive)
        .single()
        .map(|at| at.timestamp())
}

/// Text for a single item's reminder. `lead` is how many minutes ahead of the
/// deadline this is firing, which changes both the wording and the urgency.
pub fn item_reminder(item: &TodoItem, lead_minutes: u64) -> Reminder {
    let due = format_due(item);
    let body = if lead_minutes == 0 {
        format!("已到截止时间（{due}）")
    } else {
        format!("还有 {lead_minutes} 分钟到截止时间（{due}）")
    };
    let title = if item.priority >= 3 {
        format!("高优先级 · {}", item.title)
    } else {
        item.title.clone()
    };
    Reminder {
        title,
        body,
        todo_id: Some(item.id.clone()),
    }
}

fn lead_seconds_for(item: &TodoItem, global_seconds: i64) -> i64 {
    item.reminder_lead_seconds
        .map(|s| s as i64)
        .unwrap_or(global_seconds)
}

/// The next moment this loop must wake for, given what has already fired.
/// `None` means "nothing scheduled" — the loop then waits for a list change
/// only, which is the zero-wake-up idle case.
pub fn next_wake(
    items: &[TodoItem],
    now: i64,
    lead_seconds: i64,
    fired: &FiredSet,
) -> Option<i64> {
    let mut soonest: Option<i64> = None;
    for item in items.iter().filter(|item| !item.done) {
        let Some(at) = due_at(item) else { continue };
        let lead = lead_seconds_for(item, lead_seconds);
        for moment in [at - lead, at] {
            // A moment already in the past is not schedulable: it either fired
            // already or was skipped (e.g. the app was closed), and waking for
            // it would spin.
            if moment <= now || fired.contains(&item.id, moment) {
                continue;
            }
            soonest = Some(match soonest {
                Some(current) => current.min(moment),
                None => moment,
            });
        }
    }
    soonest
}

/// Reminders that are due exactly at `now` and have not fired yet.
pub fn due_reminders(
    items: &[TodoItem],
    now: i64,
    lead_seconds: i64,
    fired: &mut FiredSet,
) -> Vec<Reminder> {
    let mut out = Vec::new();
    for item in items.iter().filter(|item| !item.done) {
        let Some(at) = due_at(item) else { continue };
        let lead = lead_seconds_for(item, lead_seconds);
        for (moment, lead_minutes) in [(at - lead, (lead / 60) as u64), (at, 0)] {
            // A moment older than the grace window already elapsed while the
            // app was closed or across a restart — never replay it.
            if moment > now || now - moment > STALE_GRACE_SECS || fired.contains(&item.id, moment) {
                continue;
            }
            fired.insert(&item.id, moment);
            out.push(item_reminder(item, lead_minutes));
        }
    }
    out
}

/// Which (todo, moment) pairs have already fired in this process.
#[derive(Default)]
pub struct FiredSet {
    seen: std::collections::HashSet<(String, i64)>,
}

impl FiredSet {
    fn contains(&self, id: &str, moment: i64) -> bool {
        self.seen.contains(&(id.to_string(), moment))
    }
    fn insert(&mut self, id: &str, moment: i64) {
        self.seen.insert((id.to_string(), moment));
    }
    /// Spend every moment at or before `now` without showing it.
    fn skip_past(&mut self, items: &[TodoItem], now: i64, lead_seconds: i64) {
        for item in items.iter().filter(|item| !item.done) {
            let Some(at) = due_at(item) else { continue };
            let lead = lead_seconds_for(item, lead_seconds);
            for moment in [at - lead, at] {
                if moment <= now {
                    self.insert(&item.id, moment);
                }
            }
        }
    }
    /// Drop entries whose moment is far in the past so the set cannot grow
    /// without bound over a long session.
    pub fn prune(&mut self, now: i64) {
        let horizon = now - 7 * 24 * 60 * 60;
        self.seen.retain(|(_, moment)| *moment >= horizon);
    }
}

fn format_due(item: &TodoItem) -> String {
    match (item.due_date.as_deref(), item.due_time.as_deref()) {
        (Some(date), Some(time)) => format!("{date} {time}"),
        (Some(date), None) => date.to_string(),
        _ => "无截止日期".to_string(),
    }
}

/// One scheduler pass at `now`: the reminders to show, given what already
/// fired. A moment that comes due while reminders are disabled is spent here
/// instead of shown, so turning reminders back on replays nothing;
/// `was_enabled` carries that state from the previous pass.
fn pass(
    items: &[TodoItem],
    settings: ReminderSettings,
    now: i64,
    was_enabled: &mut bool,
    fired: &mut FiredSet,
) -> Vec<Reminder> {
    if !settings.enabled {
        *was_enabled = false;
        return Vec::new();
    }
    if !*was_enabled {
        fired.skip_past(items, now, settings.lead_seconds());
    }
    *was_enabled = true;
    due_reminders(items, now, settings.lead_seconds(), fired)
}

/// The reminder loop body. Kept separate from spawning so this crate stays free
/// of any framework dependency (it is a plain library), and so a caller that
/// has no reactor in scope can decide how to start it: `tokio::spawn` panics
/// outside a runtime context, which is exactly Tauri's synchronous `setup`.
///
/// The loop re-reads the list and the settings on every wake-up, and a wake-up
/// happens only for three reasons: the next due moment arrived, the list
/// changed, or the settings changed. Nothing polls, and a disabled scheduler
/// wakes for neither of the first two.
pub async fn run<F>(store: Arc<TodoStore>, settings: watch::Receiver<ReminderSettings>, notify: F)
where
    F: Fn(Reminder),
{
    run_with_list(store.subscribe(), settings, || store.list(), notify).await;
}

async fn run_with_list<F, G>(
    mut list: watch::Receiver<u64>,
    mut settings: watch::Receiver<ReminderSettings>,
    read_items: G,
    notify: F,
) where
    F: Fn(Reminder),
    G: Fn() -> Vec<TodoItem>,
{
    let mut fired = FiredSet::default();
    // Start as if enabled, so the first pass keeps the startup grace rule
    // instead of treating moments it finds already past as "spent while off".
    let mut was_enabled = true;
    // No startup replay: deadlines that elapsed while the app was closed
    // stay silent. Only moments arriving from now on produce a reminder.
    loop {
        let current = *settings.borrow_and_update();
        if !current.enabled {
            // A disabled scheduler neither clones task notes/progress nor
            // wakes for task edits. Re-enable reloads the latest list below.
            was_enabled = false;
            if settings.changed().await.is_err() {
                return;
            }
            continue;
        }
        let _ = list.borrow_and_update();
        let items = read_items();
        let now = Local::now().timestamp();
        fired.prune(now);
        for reminder in pass(&items, current, now, &mut was_enabled, &mut fired) {
            notify(reminder);
        }
        let sleep = match next_wake(
            &items,
            Local::now().timestamp(),
            current.lead_seconds(),
            &fired,
        ) {
            Some(at) => {
                let delta = at - Local::now().timestamp();
                Duration::from_secs(delta.max(0) as u64).clamp(MIN_SLEEP, MAX_SLEEP)
            }
            // Nothing scheduled: sleep only until the list or the settings
            // change. The long cap keeps this branch from ever being a busy
            // loop even if a change notification is lost.
            None => MAX_SLEEP,
        };
        tokio::select! {
            _ = tokio::time::sleep(sleep) => {}
            // Both senders live as long as the application, so a closed
            // channel means the app is tearing down: stop quietly.
            changed = list.changed() => if changed.is_err() { return },
            changed = settings.changed() => if changed.is_err() { return },
        }
    }
}

#[cfg(test)]
mod tests {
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
    fn high_priority_reminder_is_labelled() {
        let mut high = item("a", Some("2026-12-10"), Some("18:00"));
        high.priority = 3;
        assert!(item_reminder(&high, 15).title.starts_with("高优先级"));
        assert!(!item_reminder(&item("b", Some("2026-12-10"), None), 15)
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

    #[tokio::test]
    async fn list_and_settings_changes_wake_the_loop() {
        use crate::todo::TodoInput;
        use tokio::sync::mpsc;

        let dir = std::env::temp_dir().join(format!(
            "flowdesk-reminder-{}-wake",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = Arc::new(TodoStore::load(dir.join("todos.json")));
        let (tx, rx) = watch::channel(ReminderSettings::default());
        let (seen_tx, mut seen) = mpsc::unbounded_channel();
        let loop_task = tokio::spawn(run(store.clone(), rx, move |reminder| {
            let _ = seen_tx.send(reminder.todo_id.unwrap_or_default());
        }));
        let due_in = |secs: i64| {
            let at = Local::now() + chrono::Duration::seconds(secs);
            TodoInput {
                title: format!("{secs}s"),
                due_date: Some(at.format("%Y-%m-%d").to_string()),
                due_time: Some(at.format("%H:%M:%S").to_string()),
                // At the deadline only, so the test does not depend on the lead.
                reminder_lead_seconds: Some(0),
                ..Default::default()
            }
        };
        let wait = Duration::from_secs(10);

        // 1. A new item due one second from now must fire without waiting for
        //    the 24-hour cap the loop sleeps under when nothing is scheduled.
        let first = store.create(due_in(1)).unwrap();
        let got = tokio::time::timeout(wait, seen.recv()).await;
        assert_eq!(got.expect("列表变化必须唤醒循环").as_deref(), Some(&*first.id));

        // 2. Off: an item that comes due while disabled fires nothing.
        tx.send_replace(settings(false, DEFAULT_LEAD_MINUTES));
        let hidden = store.create(due_in(0)).unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(1200), seen.recv())
                .await
                .is_err(),
            "关闭提醒后不应再弹通知"
        );

        // 3. Turning reminders back on must re-arm the loop at once, and the
        //    hidden item must not come back with it.
        let visible = store.create(due_in(2)).unwrap();
        tx.send_replace(settings(true, DEFAULT_LEAD_MINUTES));
        let got = tokio::time::timeout(wait, seen.recv()).await;
        assert_eq!(
            got.expect("设置变化必须唤醒循环").as_deref(),
            Some(&*visible.id),
            "重新开启后只应提醒开启之后到期的条目"
        );
        assert_ne!(hidden.id, visible.id);

        loop_task.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
