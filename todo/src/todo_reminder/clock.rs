use super::*;

/// Resolver from a local wall-clock time to a real instant. Abstracted from
/// `chrono::Local` so the DST fold/gap rules can be tested with a synthetic
/// resolver: on Windows `Local` reads the OS timezone and ignores `TZ`, so the
/// edge cases cannot be produced through the environment.
pub(super) trait WallClock {
    fn resolve(&self, naive: NaiveDateTime) -> LocalResult<DateTime<FixedOffset>>;
}

impl WallClock for Local {
    fn resolve(&self, naive: NaiveDateTime) -> LocalResult<DateTime<FixedOffset>> {
        self.from_local_datetime(&naive).map(|at| at.fixed_offset())
    }
}

/// Map a local wall-clock time to epoch seconds with explicit DST rules:
/// - `Single`: the unique instant.
/// - `Ambiguous` (fall-back fold): always take the earlier instant, so a
///   repeated wall-clock reminder fires at its first occurrence.
/// - `None` (spring-forward gap): the wall-clock time does not exist; interpret
///   it with the offset in effect just before the gap, which shifts it forward
///   over the jump to the matching real instant.
pub(super) fn resolve_with<W: WallClock + ?Sized>(naive: NaiveDateTime, wall: &W) -> Option<i64> {
    match wall.resolve(naive) {
        LocalResult::Single(at) => Some(at.timestamp()),
        LocalResult::Ambiguous(earlier, _) => Some(earlier.timestamp()),
        LocalResult::None => {
            let offset = pre_gap_offset(naive, wall)?;
            Some(naive.and_utc().timestamp() - i64::from(offset.local_minus_utc()))
        }
    }
}

/// Offset in effect shortly before `naive`, used only when `naive` falls into
/// a spring-forward gap. Real-world gaps are at most a couple of hours, so
/// probing earlier wall-clock times finds an unambiguous pre-gap instant.
pub(super) fn pre_gap_offset<W: WallClock + ?Sized>(naive: NaiveDateTime, wall: &W) -> Option<FixedOffset> {
    for hours in 1..=4 {
        let probe = naive - chrono::Duration::hours(hours);
        match wall.resolve(probe) {
            LocalResult::Single(at) | LocalResult::Ambiguous(at, _) => return Some(*at.offset()),
            LocalResult::None => {}
        }
    }
    None
}

pub(super) fn due_naive(item: &TodoItem) -> Option<NaiveDateTime> {
    let date = item.due_date.as_deref()?;
    let day = NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?;
    let time = match item.due_time.as_deref() {
        Some(raw) => NaiveTime::parse_from_str(raw, "%H:%M:%S")
            .or_else(|_| NaiveTime::parse_from_str(raw, "%H:%M"))
            .ok()?,
        None => NaiveTime::from_hms_opt(23, 59, 0)?,
    };
    Some(day.and_time(time))
}

pub(super) fn due_at_with<W: WallClock + ?Sized>(item: &TodoItem, wall: &W) -> Option<i64> {
    resolve_with(due_naive(item)?, wall)
}

/// The exact moment a due-date/due-time pair points at, in local time.
/// A date without a time means the end of that day, matching how the UI treats
/// "截止日期算到当天结束".
pub fn due_at(item: &TodoItem) -> Option<i64> {
    due_at_with(item, &Local)
}

/// Human wording for a reminder firing `lead_seconds` ahead of the deadline.
/// Zero seconds means the deadline itself; sub-minute leads keep second
/// precision so a task-level 30-second lead reads differently from the
/// deadline reminder.
pub(super) fn lead_wording(lead_seconds: i64) -> String {
    if lead_seconds <= 0 {
        "已到截止时间".to_string()
    } else if lead_seconds < 60 {
        format!("还有 {lead_seconds} 秒到截止时间")
    } else if lead_seconds % 3600 == 0 {
        format!("还有 {} 小时到截止时间", lead_seconds / 3600)
    } else if lead_seconds % 60 == 0 {
        format!("还有 {} 分钟到截止时间", lead_seconds / 60)
    } else {
        format!(
            "还有 {} 分钟 {} 秒到截止时间",
            lead_seconds / 60,
            lead_seconds % 60
        )
    }
}

/// Text for a single item's reminder. `lead_seconds` is how many seconds ahead
/// of the deadline this is firing (0 at the deadline), which changes both the
/// wording and the urgency.
pub fn item_reminder(item: &TodoItem, lead_seconds: i64) -> Reminder {
    let body = format!("{}（{}）", lead_wording(lead_seconds), format_due(item));
    let title = if item.priority >= 3 {
        format!("高优先级 · {}", item.title)
    } else {
        item.title.clone()
    };
    Reminder {
        title,
        body,
        todo_id: Some(item.id.clone()),
        meeting_id: None,
        meeting_date: None,
    }
}

/// Local calendar date for an epoch timestamp. `None` only for timestamps
/// outside the platform's representable range; callers then skip meeting
/// scanning rather than guessing a date.
pub(super) fn local_date_at(timestamp: i64) -> Option<NaiveDate> {
    Local
        .timestamp_opt(timestamp, 0)
        .single()
        .map(|at| at.date_naive())
}

pub(super) fn lead_seconds_for(item: &TodoItem, global_seconds: i64) -> i64 {
    item.reminder_lead_seconds
        .map(|s| s as i64)
        .unwrap_or(global_seconds)
}

pub(super) fn format_due(item: &TodoItem) -> String {
    match (item.due_date.as_deref(), item.due_time.as_deref()) {
        (Some(date), Some(time)) => format!("{date} {time}"),
        (Some(date), None) => date.to_string(),
        _ => "无截止日期".to_string(),
    }
}
