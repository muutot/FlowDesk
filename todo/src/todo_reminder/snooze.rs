use super::*;
use crate::meeting::MeetingSeries;

/// Prefix kept on a reminder that fires again after the user snoozed it.
/// Re-snoozing strips and reapplies it once so repeated snoozes never stack
/// the prefix.
const SNOOZE_PREFIX: &str = "稍后提醒：";

/// Snooze durations offered on reminder notifications.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnoozeChoice {
    TenMinutes,
    OneHour,
    TomorrowMorning,
}

impl SnoozeChoice {
    /// The instant a snooze chosen at `now` should fire. `TomorrowMorning` is
    /// the next local calendar day at 09:00 and resolves through the same DST
    /// rules as other reminder wall times.
    pub fn until(self, now: i64) -> i64 {
        match local_date_at(now) {
            Some(today) => self.until_with(now, &Local, today),
            None => self.fixed_or_fallback(now),
        }
    }

    fn fixed_or_fallback(self, now: i64) -> i64 {
        match self {
            Self::TenMinutes => now.saturating_add(10 * 60),
            Self::OneHour => now.saturating_add(60 * 60),
            Self::TomorrowMorning => now.saturating_add(12 * 60 * 60),
        }
    }

    pub(super) fn until_with<W: WallClock + ?Sized>(
        self,
        now: i64,
        wall: &W,
        today: NaiveDate,
    ) -> i64 {
        match self {
            Self::TenMinutes => now.saturating_add(10 * 60),
            Self::OneHour => now.saturating_add(60 * 60),
            Self::TomorrowMorning => tomorrow_morning_with(today, wall)
                .unwrap_or_else(|| now.saturating_add(12 * 60 * 60)),
        }
    }
}

/// Next local calendar day at 09:00, resolved through `wall`.
pub(super) fn tomorrow_morning_with<W: WallClock + ?Sized>(
    today: NaiveDate,
    wall: &W,
) -> Option<i64> {
    let tomorrow = today.checked_add_signed(chrono::Duration::days(1))?;
    resolve_with(tomorrow.and_hms_opt(9, 0, 0)?, wall)
}

/// One persisted snooze. The reminder snapshot carries the title, body and
/// linked todo/meeting ids so a snooze survives a restart even before the
/// source list is re-read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnoozeEntry {
    /// Stable target key: `todo:<id>` or `meeting:<id>:<YYYY-MM-DD>`.
    pub key: String,
    /// Epoch seconds when the snoozed reminder fires again.
    pub until: i64,
    pub reminder: Reminder,
}

/// Stable key for a snoozed reminder target. `None` when the reminder is not
/// linked to a specific todo or meeting occurrence.
pub fn snooze_key(reminder: &Reminder) -> Option<String> {
    if let Some(todo_id) = &reminder.todo_id {
        return Some(format!("todo:{todo_id}"));
    }
    if let (Some(meeting_id), Some(date)) = (&reminder.meeting_id, &reminder.meeting_date) {
        return Some(format!("meeting:{meeting_id}:{date}"));
    }
    None
}

/// Build a snooze entry for `reminder` firing again at `until`.
pub fn make_snooze_entry(reminder: &Reminder, until: i64) -> Option<SnoozeEntry> {
    let key = snooze_key(reminder)?;
    Some(SnoozeEntry {
        key,
        until,
        reminder: Reminder {
            snooze_until: None,
            ..reminder.clone()
        },
    })
}

/// Drop snoozes whose moment is already past the same grace window the
/// scheduler uses, so a stale entry never replays after a restart and old
/// entries do not accumulate in the persisted file forever.
pub fn prune_stale_snoozes(entries: &mut Vec<SnoozeEntry>, now: i64) {
    entries.retain(|entry| now.saturating_sub(entry.until) <= STALE_GRACE_SECS);
}

/// Insert or replace the snooze for the same target, keeping the list ordered
/// by fire time so callers persist a deterministic file.
pub fn upsert_snooze(entries: &mut Vec<SnoozeEntry>, entry: SnoozeEntry) {
    entries.retain(|existing| existing.key != entry.key);
    entries.push(entry);
    entries.sort_by(|a, b| a.until.cmp(&b.until).then_with(|| a.key.cmp(&b.key)));
}

fn snooze_body(original: &str) -> String {
    let rest = original.strip_prefix(SNOOZE_PREFIX).unwrap_or(original);
    format!("{SNOOZE_PREFIX}{rest}")
}

pub(super) fn snooze_reminder(entry: &SnoozeEntry) -> Reminder {
    Reminder {
        title: entry.reminder.title.clone(),
        body: snooze_body(&entry.reminder.body),
        todo_id: entry.reminder.todo_id.clone(),
        meeting_id: entry.reminder.meeting_id.clone(),
        meeting_date: entry.reminder.meeting_date.clone(),
        snooze_until: Some(entry.until),
    }
}

pub(super) fn fired_key(entry: &SnoozeEntry) -> String {
    format!("snooze:{}", entry.key)
}

/// Whether the todo/meeting a snooze points at still exists and can remind.
pub(super) fn snooze_target_active(
    entry: &SnoozeEntry,
    items: &[TodoItem],
    meetings: &[MeetingItem],
) -> bool {
    if let Some(todo_id) = &entry.reminder.todo_id {
        return items.iter().any(|item| item.id == *todo_id && !item.done);
    }
    if let (Some(meeting_id), Some(date)) = (&entry.reminder.meeting_id, &entry.reminder.meeting_date)
    {
        let Some(meeting) = meetings.iter().find(|item| item.id == *meeting_id) else {
            return false;
        };
        let Some(series) = MeetingSeries::from_item(meeting) else {
            return false;
        };
        let Ok(day) = NaiveDate::parse_from_str(date, "%Y-%m-%d") else {
            return false;
        };
        return series.next_on_or_after(day) == Some(day);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> i64 {
        Local
            .with_ymd_and_hms(year, month, day, hour, minute, 0)
            .single()
            .unwrap()
            .timestamp()
    }

    #[test]
    fn snooze_choices_resolve_fixed_and_next_morning_times() {
        let now = at(2026, 12, 10, 18, 30);
        assert_eq!(SnoozeChoice::TenMinutes.until(now), now + 600);
        assert_eq!(SnoozeChoice::OneHour.until(now), now + 3600);
        assert_eq!(
            SnoozeChoice::TomorrowMorning.until(now),
            at(2026, 12, 11, 9, 0)
        );
        // A snooze chosen just after local midnight still lands on the next
        // calendar day's morning, never in the past.
        let late = at(2026, 12, 11, 0, 15);
        assert_eq!(
            SnoozeChoice::TomorrowMorning.until(late),
            at(2026, 12, 12, 9, 0)
        );
    }

    #[test]
    fn tomorrow_morning_uses_wall_clock_dst_rules() {
        struct SpringGap;
        impl WallClock for SpringGap {
            fn resolve(&self, naive: NaiveDateTime) -> LocalResult<DateTime<FixedOffset>> {
                let gap_start = NaiveDate::from_ymd_opt(2026, 3, 8)
                    .unwrap()
                    .and_hms_opt(2, 0, 0)
                    .unwrap();
                let gap_end = NaiveDate::from_ymd_opt(2026, 3, 8)
                    .unwrap()
                    .and_hms_opt(3, 0, 0)
                    .unwrap();
                if naive >= gap_end {
                    let offset = FixedOffset::west_opt(4 * 3600).unwrap();
                    LocalResult::Single(offset.from_local_datetime(&naive).unwrap())
                } else if naive >= gap_start {
                    LocalResult::None
                } else {
                    let offset = FixedOffset::west_opt(5 * 3600).unwrap();
                    LocalResult::Single(offset.from_local_datetime(&naive).unwrap())
                }
            }
        }
        let today = NaiveDate::from_ymd_opt(2026, 3, 7).unwrap();
        // 2026-03-08 09:00 is after the spring-forward gap, in EDT (-04:00).
        let expected = FixedOffset::west_opt(4 * 3600)
            .unwrap()
            .with_ymd_and_hms(2026, 3, 8, 9, 0, 0)
            .unwrap()
            .timestamp();
        assert_eq!(tomorrow_morning_with(today, &SpringGap), Some(expected));
    }

    #[test]
    fn snooze_entries_upsert_by_target_and_keep_order() {
        let mut reminder = Reminder {
            title: "任务".into(),
            body: "已到截止时间（2026-12-10 18:00）".into(),
            todo_id: Some("t1".into()),
            meeting_id: None,
            meeting_date: None,
            snooze_until: None,
        };
        let mut entries = Vec::new();
        upsert_snooze(&mut entries, make_snooze_entry(&reminder, 200).unwrap());
        reminder.todo_id = Some("t2".into());
        upsert_snooze(&mut entries, make_snooze_entry(&reminder, 100).unwrap());
        reminder.todo_id = Some("t1".into());
        let mut updated = make_snooze_entry(&reminder, 50).unwrap();
        updated.reminder.body = snooze_body(&updated.reminder.body);
        upsert_snooze(&mut entries, updated);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].key, "todo:t1");
        assert_eq!(entries[0].until, 50);
        assert_eq!(
            entries[0].reminder.body,
            "稍后提醒：已到截止时间（2026-12-10 18:00）"
        );
        assert_eq!(entries[1].key, "todo:t2");
    }

    #[test]
    fn snooze_reminder_wraps_body_once_and_marks_until() {
        let entry = SnoozeEntry {
            key: "meeting:m1:2026-12-10".into(),
            until: 123,
            reminder: Reminder {
                title: "站会".into(),
                body: "还有 15 分钟开始（2026-12-10 10:00–10:30）".into(),
                todo_id: None,
                meeting_id: Some("m1".into()),
                meeting_date: Some("2026-12-10".into()),
                snooze_until: None,
            },
        };
        let fired = snooze_reminder(&entry);
        assert_eq!(fired.body, "稍后提醒：还有 15 分钟开始（2026-12-10 10:00–10:30）");
        assert_eq!(fired.snooze_until, Some(123));
        let again = Reminder {
            body: fired.body.clone(),
            snooze_until: None,
            ..fired
        };
        let entry_again = SnoozeEntry {
            reminder: again,
            ..entry
        };
        assert_eq!(
            snooze_reminder(&entry_again).body,
            "稍后提醒：还有 15 分钟开始（2026-12-10 10:00–10:30）"
        );
    }
}
