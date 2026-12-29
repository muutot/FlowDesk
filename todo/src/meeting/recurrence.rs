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

pub(super) fn days_in_month(year: i32, month: u32) -> u32 {
    let (next_year, next_month) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    match NaiveDate::from_ymd_opt(next_year, next_month, 1) {
        Some(first_next) => (first_next - Duration::days(1)).day(),
        None => 31,
    }
}

pub(super) fn ceil_div(value: i64, divisor: i64) -> i64 {
    if value <= 0 {
        0
    } else {
        (value + divisor - 1) / divisor
    }
}

/// First occurrence of the series on or after `from`, ignoring `repeat_until`.
pub(super) fn first_occurrence_on_or_after(clean: &CleanMeeting, from: NaiveDate) -> Option<NaiveDate> {
    let anchor = parse_date(&clean.date).ok()?;
    let interval = clean.repeat_interval as i64;
    match clean.repeat.as_str() {
        "none" => Some(anchor),
        "daily" => {
            let lower = if from > anchor { from } else { anchor };
            let k = ceil_div((lower - anchor).num_days(), interval);
            anchor.checked_add_signed(Duration::days(k * interval))
        }
        "weekly" => {
            let days = &clean.repeat_weekdays;
            if days.is_empty() {
                return None;
            }
            let lower = if from > anchor { from } else { anchor };
            let anchor_monday =
                anchor - Duration::days(anchor.weekday().num_days_from_monday() as i64);
            let lower_monday =
                lower - Duration::days(lower.weekday().num_days_from_monday() as i64);
            let week_diff = (lower_monday - anchor_monday).num_days() / 7;
            let mut k = ceil_div(week_diff, interval);
            for _ in 0..3 {
                let monday = anchor_monday.checked_add_signed(Duration::days(k * interval * 7))?;
                for day in days {
                    let candidate = monday + Duration::days((*day - 1) as i64);
                    if candidate >= lower {
                        return Some(candidate);
                    }
                }
                k += 1;
            }
            None
        }
        "monthly" => {
            let anchor_index = anchor.year() as i64 * 12 + anchor.month() as i64 - 1;
            let lower = if from > anchor { from } else { anchor };
            let lower_index = lower.year() as i64 * 12 + lower.month() as i64 - 1;
            let mut k = ceil_div(lower_index - anchor_index, interval);
            let anchor_day = anchor.day();
            for _ in 0..3 {
                let index = anchor_index + k * interval;
                let year = index.div_euclid(12) as i32;
                let month = (index.rem_euclid(12) + 1) as u32;
                let day = anchor_day.min(days_in_month(year, month));
                if let Some(candidate) = NaiveDate::from_ymd_opt(year, month, day) {
                    if candidate >= lower {
                        return Some(candidate);
                    }
                }
                k += 1;
            }
            None
        }
        _ => None,
    }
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
    let interval = clean.repeat_interval as i64;
    match clean.repeat.as_str() {
        "none" => Some(anchor),
        "daily" => {
            let k = (limit - anchor).num_days() / interval;
            anchor.checked_add_signed(Duration::days(k * interval))
        }
        "weekly" => {
            let days = &clean.repeat_weekdays;
            if days.is_empty() {
                return None;
            }
            let anchor_monday =
                anchor - Duration::days(anchor.weekday().num_days_from_monday() as i64);
            let limit_monday =
                limit - Duration::days(limit.weekday().num_days_from_monday() as i64);
            let week_diff = (limit_monday - anchor_monday).num_days() / 7;
            if week_diff < 0 {
                return None;
            }
            let mut k = week_diff / interval;
            for _ in 0..3 {
                if k < 0 {
                    return None;
                }
                let monday = anchor_monday.checked_add_signed(Duration::days(k * interval * 7))?;
                for day in days.iter().rev() {
                    let candidate = monday + Duration::days((*day - 1) as i64);
                    if candidate <= limit && candidate >= anchor {
                        return Some(candidate);
                    }
                }
                k -= 1;
            }
            None
        }
        "monthly" => {
            let anchor_index = anchor.year() as i64 * 12 + anchor.month() as i64 - 1;
            let limit_index = limit.year() as i64 * 12 + limit.month() as i64 - 1;
            let diff = limit_index - anchor_index;
            if diff < 0 {
                return None;
            }
            let mut k = diff / interval;
            let anchor_day = anchor.day();
            for _ in 0..3 {
                if k < 0 {
                    return None;
                }
                let index = anchor_index + k * interval;
                let year = index.div_euclid(12) as i32;
                let month = (index.rem_euclid(12) + 1) as u32;
                let day = anchor_day.min(days_in_month(year, month));
                if let Some(candidate) = NaiveDate::from_ymd_opt(year, month, day) {
                    if candidate <= limit && candidate >= anchor {
                        return Some(candidate);
                    }
                }
                k -= 1;
            }
            None
        }
        _ => None,
    }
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
