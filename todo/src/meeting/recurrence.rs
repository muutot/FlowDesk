use super::*;

/// First date the recurrence can produce on or after its anchor. Used to catch
/// an end date that excludes every selected weekday before any occurrence, and
/// to place legacy series-level content and newly recurring content.
pub(super) fn first_occurrence(
    anchor: NaiveDate,
    repeat: &str,
    interval: u32,
    weekdays: &[u8],
) -> Option<NaiveDate> {
    match repeat {
        "none" | "daily" | "monthly" => Some(anchor),
        "weekly" => {
            let monday = anchor - Duration::days(anchor.weekday().num_days_from_monday() as i64);
            for day in weekdays {
                let candidate = monday + Duration::days((*day - 1) as i64);
                if candidate >= anchor {
                    return Some(candidate);
                }
            }
            weekdays.first().and_then(|day| {
                monday.checked_add_signed(Duration::days((interval as i64) * 7 + (*day as i64 - 1)))
            })
        }
        _ => None,
    }
}

pub(super) fn first_occurrence_date(clean: &CleanMeeting) -> Result<String, String> {
    let anchor = parse_date(&clean.date)?;
    let first = first_occurrence(
        anchor,
        &clean.repeat,
        clean.repeat_interval,
        &clean.repeat_weekdays,
    )
    .ok_or_else(|| ERR_EMPTY_SERIES.to_string())?;
    clean_date(&format_date(first), ERR_EMPTY_SERIES)
}

/// Shared rule model for meeting recurrence: weekly weekday masks and monthly
/// day anchors use the same engine as todo recurrence and future ICS export.
fn shared_rule(clean: &CleanMeeting) -> Option<flowdesk_common::recurrence::RecurrenceRule> {
    use flowdesk_common::recurrence::{RecurrenceFrequency, RecurrenceRule};
    let frequency = RecurrenceFrequency::parse(&clean.repeat)?;
    let anchor = parse_date(&clean.date).ok()?;
    let mut rule = RecurrenceRule::new(frequency);
    rule.interval = clean.repeat_interval;
    rule.weekdays = clean.repeat_weekdays.clone();
    rule.anchor_day = Some(anchor.day());
    rule.until = clean.repeat_until.clone();
    Some(rule)
}

/// First occurrence of the series on or after `from`, ignoring `repeat_until`.
pub(super) fn first_occurrence_on_or_after(clean: &CleanMeeting, from: NaiveDate) -> Option<NaiveDate> {
    let anchor = parse_date(&clean.date).ok()?;
    if clean.repeat == "none" {
        return Some(anchor);
    }
    if clean.repeat == "weekly" && clean.repeat_weekdays.is_empty() {
        return None;
    }
    shared_rule(clean)?.occurrence_on_or_after(anchor, from)
}

/// Validated schedule view of a stored meeting used by the desktop reminder
/// scheduler. Keeping it separate from the occurrence content lets reminders
/// expand recurring dates with the same rules as the calendar and validation.
pub(crate) struct MeetingSeries {
    clean: CleanMeeting,
}

impl MeetingSeries {
    pub(crate) fn from_item(item: &MeetingItem) -> Option<Self> {
        let clean = clean_series(
            &item.title,
            &item.date,
            &item.start_time,
            item.duration_minutes,
            item.reminder_lead_seconds,
            &item.repeat,
            item.repeat_interval,
            &item.repeat_weekdays,
            item.repeat_until.as_deref(),
        )
        .ok()?;
        Some(Self { clean })
    }

    /// First occurrence date on or after `from`, respecting `repeat_until`.
    pub(crate) fn next_on_or_after(&self, from: NaiveDate) -> Option<NaiveDate> {
        if self.clean.repeat == "none" {
            let anchor = parse_date(&self.clean.date).ok()?;
            return (anchor >= from).then_some(anchor);
        }
        let candidate = first_occurrence_on_or_after(&self.clean, from)?;
        match self
            .clean
            .repeat_until
            .as_deref()
            .and_then(|raw| parse_date(raw).ok())
        {
            Some(until) if candidate > until => None,
            _ => Some(candidate),
        }
    }

    /// Occurrence dates in the inclusive range `[from, to]`, capped at `limit`.
    pub(crate) fn dates_between(
        &self,
        from: NaiveDate,
        to: NaiveDate,
        limit: usize,
    ) -> Vec<NaiveDate> {
        let mut dates = Vec::new();
        if limit == 0 || from > to {
            return dates;
        }
        let mut cursor = from;
        while dates.len() < limit {
            let Some(date) = self.next_on_or_after(cursor) else {
                break;
            };
            if date > to {
                break;
            }
            dates.push(date);
            let Some(next) = date.succ_opt() else {
                break;
            };
            cursor = next;
        }
        dates
    }
}

/// Last occurrence of the series on or before `limit`, ignoring `repeat_until`.
pub(super) fn last_occurrence_on_or_before(clean: &CleanMeeting, limit: NaiveDate) -> Option<NaiveDate> {
    let anchor = parse_date(&clean.date).ok()?;
    if limit < anchor {
        return None;
    }
    if clean.repeat == "none" {
        return Some(anchor);
    }
    if clean.repeat == "weekly" && clean.repeat_weekdays.is_empty() {
        return None;
    }
    shared_rule(clean)?.last_occurrence_on_or_before(anchor, limit)
}

/// Whether `date` is one of the dates the series produces (respecting
/// `repeat_until`). One-off meetings produce only their own date.
pub(super) fn is_occurrence_date(clean: &CleanMeeting, date: &str) -> bool {
    let Ok(target) = parse_date(date) else {
        return false;
    };
    if clean.repeat == "none" {
        return clean.date == date;
    }
    if first_occurrence_on_or_after(clean, target) != Some(target) {
        return false;
    }
    match clean
        .repeat_until
        .as_deref()
        .and_then(|raw| parse_date(raw).ok())
    {
        Some(until) => target <= until,
        None => true,
    }
}

/// Occurrence that inherits legacy series-level content: the next occurrence
/// on or after `today`, or the last occurrence when the series has ended.
pub(super) fn migration_occurrence_date(clean: &CleanMeeting, today: NaiveDate) -> Result<String, String> {
    let anchor = parse_date(&clean.date)?;
    if clean.repeat == "none" {
        return clean_date(&format_date(anchor), ERR_BAD_OCCURRENCE_DATE);
    }
    let end = match clean.repeat_until.as_deref() {
        Some(raw) => Some(parse_date(raw)?),
        None => None,
    };
    if let Some(target) = first_occurrence_on_or_after(clean, today) {
        if end.map_or(true, |end| target <= end) {
            return clean_date(&format_date(target), ERR_BAD_OCCURRENCE_DATE);
        }
    }
    let limit = end.unwrap_or(today);
    if let Some(target) = last_occurrence_on_or_before(clean, limit) {
        return clean_date(&format_date(target), ERR_BAD_OCCURRENCE_DATE);
    }
    first_occurrence_date(clean)
}
