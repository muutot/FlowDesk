use std::collections::HashMap;

use chrono::Timelike;

use super::*;
use crate::meeting::MeetingSeries;

/// Upper bound on occurrences inspected for one meeting in a single pass. The
/// scan window stays only a few days around today and the per-meeting lead is
/// capped at one day, so real schedules stay far below this guard.
const MAX_SCAN_OCCURRENCES: usize = 1000;
/// Guard against a pathological loop when advancing to the next future
/// occurrence (for example, a wall clock moved backwards across fired dates).
const MAX_NEXT_OCCURRENCES: usize = 1000;

/// Key used in `FiredSet` for one meeting occurrence. The prefix keeps it
/// distinct from todo ids, and the occurrence date keeps recurring instances
/// independent.
pub(super) fn meeting_key(id: &str, date: NaiveDate) -> String {
    format!("meeting:{id}:{}", date.format("%Y-%m-%d"))
}

/// Effective early reminder for one meeting: a series-level override wins over
/// the global setting, and 0 means remind only at the start.
pub(super) fn meeting_lead_seconds_for(item: &MeetingItem, global_seconds: i64) -> i64 {
    item.reminder_lead_seconds
        .map(|seconds| seconds as i64)
        .unwrap_or(global_seconds)
}

fn parse_start_time(raw: &str) -> Option<NaiveTime> {
    let trimmed = raw.trim();
    NaiveTime::parse_from_str(trimmed, "%H:%M")
        .or_else(|_| NaiveTime::parse_from_str(trimmed, "%H:%M:%S"))
        .ok()
}

pub(super) fn meeting_start_naive(
    item: &MeetingItem,
    date: NaiveDate,
) -> Option<NaiveDateTime> {
    Some(date.and_time(parse_start_time(&item.start_time)?))
}

#[cfg(test)]
pub(super) fn meeting_start_at_with<W: WallClock + ?Sized>(
    item: &MeetingItem,
    date: NaiveDate,
    wall: &W,
) -> Option<i64> {
    meeting_start_wall_with(item, date, wall).map(|resolved| resolved.timestamp)
}

pub(super) fn meeting_start_wall_with<W: WallClock + ?Sized>(
    item: &MeetingItem,
    date: NaiveDate,
    wall: &W,
) -> Option<ResolvedWall> {
    resolve_wall_with(meeting_start_naive(item, date)?, wall)
}

#[cfg(test)]
pub(super) fn meeting_start_at(item: &MeetingItem, date: NaiveDate) -> Option<i64> {
    meeting_start_at_with(item, date, &Local)
}

/// One meeting prepared for a scheduler pass: the validated recurrence series
/// is built once and resolved occurrence starts are cached per date so the
/// firing pass and next-wake calculation share the same work.
pub(super) struct PreparedMeeting<'a> {
    item: &'a MeetingItem,
    series: MeetingSeries,
    lead: i64,
    starts: HashMap<NaiveDate, Option<ResolvedWall>>,
}

impl<'a> PreparedMeeting<'a> {
    pub(super) fn new(item: &'a MeetingItem, lead_seconds: i64) -> Option<Self> {
        let series = MeetingSeries::from_item(item)?;
        Some(Self {
            item,
            series,
            lead: meeting_lead_seconds_for(item, lead_seconds).max(0),
            starts: HashMap::new(),
        })
    }

    fn start_wall_with<W: WallClock + ?Sized>(
        &mut self,
        date: NaiveDate,
        wall: &W,
    ) -> Option<ResolvedWall> {
        if let Some(cached) = self.starts.get(&date) {
            return *cached;
        }
        let resolved = meeting_start_wall_with(self.item, date, wall);
        self.starts.insert(date, resolved);
        resolved
    }
}

/// Wording for a meeting reminder firing `lead_seconds` ahead of the start.
/// Mirrors the to-do lead wording so sub-minute leads keep second precision.
pub(super) fn meeting_lead_wording(lead_seconds: i64) -> String {
    if lead_seconds <= 0 {
        "会议已开始".to_string()
    } else if lead_seconds < 60 {
        format!("还有 {lead_seconds} 秒开始")
    } else if lead_seconds % 3600 == 0 {
        format!("还有 {} 小时开始", lead_seconds / 3600)
    } else if lead_seconds % 60 == 0 {
        format!("还有 {} 分钟开始", lead_seconds / 60)
    } else {
        format!(
            "还有 {} 分钟 {} 秒开始",
            lead_seconds / 60,
            lead_seconds % 60
        )
    }
}

fn meeting_time_range(item: &MeetingItem, start: NaiveTime) -> String {
    let start_minutes = start.hour() * 60 + start.minute();
    let total = start_minutes + item.duration_minutes;
    let end_minutes = total % 1440;
    let end = format!("{:02}:{:02}", end_minutes / 60, end_minutes % 60);
    if total >= 1440 {
        format!("{:02}:{:02}–次日 {end}", start.hour(), start.minute())
    } else {
        format!("{:02}:{:02}–{end}", start.hour(), start.minute())
    }
}

fn meeting_location(item: &MeetingItem, date: NaiveDate) -> Option<&str> {
    let key = date.format("%Y-%m-%d").to_string();
    item.occurrences
        .get(&key)
        .map(|data| data.location.trim())
        .filter(|location| !location.is_empty())
}

fn meeting_detail(item: &MeetingItem, date: NaiveDate, start: NaiveTime) -> String {
    let date_text = date.format("%Y-%m-%d");
    let range = meeting_time_range(item, start);
    match meeting_location(item, date) {
        Some(location) => format!("{date_text} {range} · {location}"),
        None => format!("{date_text} {range}"),
    }
}

pub(super) fn meeting_reminder(
    item: &MeetingItem,
    date: NaiveDate,
    start_time: NaiveTime,
    lead_seconds: i64,
) -> Reminder {
    let body = format!(
        "{}（{}）",
        meeting_lead_wording(lead_seconds),
        meeting_detail(item, date, start_time)
    );
    Reminder {
        title: item.title.clone(),
        body,
        todo_id: None,
        meeting_id: Some(item.id.clone()),
        meeting_date: Some(date.format("%Y-%m-%d").to_string()),
        snooze_until: None,
    }
}

/// Dates worth inspecting for a due check or skip-past pass around `today`.
/// `lead_seconds` can move an early reminder into the previous day (up to one
/// day for a per-meeting override) and a meeting just after midnight into the
/// next one; one extra day covers the stale grace window. The result is clamped
/// at the supported date range.
fn scan_date_range(today: NaiveDate, lead_seconds: i64) -> (NaiveDate, NaiveDate) {
    let offset = lead_seconds.max(0) / 86_400 + 2;
    let from = chrono::Duration::try_days(offset)
        .and_then(|duration| today.checked_sub_signed(duration))
        .unwrap_or(NaiveDate::MIN);
    let to = chrono::Duration::try_days(offset)
        .and_then(|duration| today.checked_add_signed(duration))
        .unwrap_or(NaiveDate::MAX);
    (from, to)
}

#[cfg(test)]
pub(super) fn due_meeting_reminders_with<W: WallClock + ?Sized>(
    meetings: &[MeetingItem],
    now: i64,
    lead_seconds: i64,
    fired: &mut FiredSet,
    wall: &W,
    today: NaiveDate,
) -> Vec<Reminder> {
    let mut prepared: Vec<PreparedMeeting<'_>> = meetings
        .iter()
        .filter_map(|item| PreparedMeeting::new(item, lead_seconds))
        .collect();
    due_meeting_reminders_prepared_with(&mut prepared, now, fired, wall, today)
}

pub(super) fn due_meeting_reminders_prepared_with<W: WallClock + ?Sized>(
    meetings: &mut [PreparedMeeting<'_>],
    now: i64,
    fired: &mut FiredSet,
    wall: &W,
    today: NaiveDate,
) -> Vec<Reminder> {
    let max_lead = meetings
        .iter()
        .map(|meeting| meeting.lead)
        .max()
        .unwrap_or(0);
    let (from_date, to_date) = scan_date_range(today, max_lead);
    let mut out = Vec::new();
    for prepared in meetings.iter_mut() {
        let lead = prepared.lead;
        let dates = prepared
            .series
            .dates_between(from_date, to_date, MAX_SCAN_OCCURRENCES);
        for date in dates {
            let Some(start) = prepared.start_wall_with(date, wall) else {
                continue;
            };
            let at = start.timestamp;
            let start_time = start.local.time();
            let key = meeting_key(&prepared.item.id, date);
            // Each moment is paired with the lead it represents; the start
            // itself (lead 0) is the latest moment. Every matched moment is
            // spent so none can replay, but only the latest one is shown.
            let mut latest: Option<(i64, i64)> = None;
            for (moment, lead_secs) in [(at.saturating_sub(lead), lead), (at, 0)] {
                if moment > now
                    || now.saturating_sub(moment) > STALE_GRACE_SECS
                    || fired.contains(&key, moment)
                {
                    continue;
                }
                fired.insert(&key, moment);
                if latest.is_none_or(|(current, _)| moment >= current) {
                    latest = Some((moment, lead_secs));
                }
            }
            if let Some((_, lead_secs)) = latest {
                out.push(meeting_reminder(
                    prepared.item,
                    date,
                    start_time,
                    lead_secs,
                ));
            }
        }
    }
    out
}

/// Spend past meeting moments when reminders are re-enabled so a moment that
/// came due while disabled stays silent. Only occurrences around `today` can
/// produce moments inside the due window, so this stays bounded.
pub(super) fn skip_past_meetings_prepared_with<W: WallClock + ?Sized>(
    meetings: &mut [PreparedMeeting<'_>],
    now: i64,
    fired: &mut FiredSet,
    wall: &W,
    today: NaiveDate,
) {
    let max_lead = meetings
        .iter()
        .map(|meeting| meeting.lead)
        .max()
        .unwrap_or(0);
    let (from_date, to_date) = scan_date_range(today, max_lead);
    for prepared in meetings.iter_mut() {
        let lead = prepared.lead;
        let dates = prepared
            .series
            .dates_between(from_date, to_date, MAX_SCAN_OCCURRENCES);
        for date in dates {
            let Some(start) = prepared.start_wall_with(date, wall) else {
                continue;
            };
            let at = start.timestamp;
            let key = meeting_key(&prepared.item.id, date);
            for moment in [at.saturating_sub(lead), at] {
                if moment <= now {
                    fired.insert(&key, moment);
                }
            }
        }
    }
}

pub(super) fn next_meeting_wake_prepared_with<W: WallClock + ?Sized>(
    meetings: &mut [PreparedMeeting<'_>],
    now: i64,
    fired: &FiredSet,
    wall: &W,
    today: NaiveDate,
) -> Option<i64> {
    let mut soonest: Option<i64> = None;
    for prepared in meetings.iter_mut() {
        let lead = prepared.lead;
        let mut from = today;
        for _ in 0..MAX_NEXT_OCCURRENCES {
            let Some(date) = prepared.series.next_on_or_after(from) else {
                break;
            };
            let Some(start) = prepared.start_wall_with(date, wall) else {
                break;
            };
            let at = start.timestamp;
            let key = meeting_key(&prepared.item.id, date);
            let mut candidate: Option<i64> = None;
            for moment in [at.saturating_sub(lead), at] {
                if moment > now && !fired.contains(&key, moment) {
                    candidate = Some(candidate.map_or(moment, |current| current.min(moment)));
                }
            }
            if let Some(moment) = candidate {
                soonest = Some(soonest.map_or(moment, |current| current.min(moment)));
                break;
            }
            // Every moment of this occurrence is past or already fired; move
            // on to the next occurrence of the series.
            let Some(next_day) = date.succ_opt() else {
                break;
            };
            if next_day <= from {
                break;
            }
            from = next_day;
        }
    }
    soonest
}
