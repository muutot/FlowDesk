//! Shared calendar recurrence rules for todos and meetings.
//!
//! All calculations work on local calendar dates (`NaiveDate`), never on UTC
//! instants, so month ends, leap years and local-midnight/DST boundaries keep
//! the wall-clock day the user chose. The same primitives can be mapped to
//! iCalendar RRULE concepts later (FREQ/INTERVAL/BYDAY/BYMONTHDAY/BYSETPOS/
//! UNTIL/COUNT) without a second date engine.

use chrono::{Datelike, Duration, NaiveDate};
use serde::{Deserialize, Serialize};

pub const MAX_RECURRENCE_INTERVAL: u32 = 99;
pub const MAX_RECURRENCE_COUNT: u32 = 999;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecurrenceFrequency {
    Daily,
    Weekly,
    Monthly,
}

impl RecurrenceFrequency {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "daily" => Some(Self::Daily),
            "weekly" => Some(Self::Weekly),
            "monthly" => Some(Self::Monthly),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Daily => "daily",
            Self::Weekly => "weekly",
            Self::Monthly => "monthly",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecurrenceBasis {
    /// The next date follows the previous scheduled date, whether or not the
    /// task was finished on time.
    Due,
    /// The next date is measured from the local day the task was completed.
    Completion,
}

impl RecurrenceBasis {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "due" => Some(Self::Due),
            "completion" => Some(Self::Completion),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Due => "due",
            Self::Completion => "completion",
        }
    }
}

/// How a due-based series catches up after a late completion. The store never
/// creates more than one next occurrence per completion; this policy only
/// decides which scheduled date that single occurrence lands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CatchUpPolicy {
    /// Advance one step from the previous schedule; a very late completion can
    /// leave the next occurrence overdue.
    KeepAll,
    /// Collapse missed occurrences and keep only the latest one on or before
    /// today (or the next upcoming one when none is due yet).
    LatestOnly,
    /// Skip missed occurrences and wait for the next date on or after today.
    WaitDone,
}

impl CatchUpPolicy {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "keep_all" => Some(Self::KeepAll),
            "latest_only" => Some(Self::LatestOnly),
            "wait_done" => Some(Self::WaitDone),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::KeepAll => "keep_all",
            Self::LatestOnly => "latest_only",
            Self::WaitDone => "wait_done",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MonthlyMode {
    /// The same day of month, clamped to the last day of short months.
    Day,
    /// The Nth weekday of the month (e.g. second Tuesday).
    NthWeekday,
    /// The last calendar day of the month.
    LastDay,
}

impl MonthlyMode {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "day" => Some(Self::Day),
            "nth_weekday" => Some(Self::NthWeekday),
            "last_day" => Some(Self::LastDay),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::NthWeekday => "nth_weekday",
            Self::LastDay => "last_day",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurrenceRule {
    pub frequency: RecurrenceFrequency,
    /// Every N days/weeks/months (1–99).
    pub interval: u32,
    /// Monday=1 … Sunday=7. Empty for weekly rules keeps the anchor weekday.
    pub weekdays: Vec<u8>,
    pub month_mode: MonthlyMode,
    /// Day of month for `MonthlyMode::Day` (1–31), clamped in short months.
    pub anchor_day: Option<u32>,
    /// 1–5; 5 means the last matching weekday when the month has only four.
    pub month_nth: Option<u8>,
    /// Monday=1 … Sunday=7 for `MonthlyMode::NthWeekday`.
    pub month_weekday: Option<u8>,
    pub basis: RecurrenceBasis,
    pub catch_up: CatchUpPolicy,
    /// Inclusive last date (`YYYY-MM-DD`).
    pub until: Option<String>,
    /// Total occurrences including the first (1–999).
    pub count: Option<u32>,
    pub paused: bool,
}

impl RecurrenceRule {
    pub fn new(frequency: RecurrenceFrequency) -> Self {
        Self {
            frequency,
            interval: 1,
            weekdays: Vec::new(),
            month_mode: MonthlyMode::Day,
            anchor_day: None,
            month_nth: None,
            month_weekday: None,
            basis: RecurrenceBasis::Due,
            catch_up: CatchUpPolicy::KeepAll,
            until: None,
            count: None,
            paused: false,
        }
    }

    pub fn effective_interval(&self) -> i64 {
        self.interval.clamp(1, MAX_RECURRENCE_INTERVAL) as i64
    }

    fn sorted_weekdays(&self) -> Vec<u8> {
        let mut days: Vec<u8> = self
            .weekdays
            .iter()
            .copied()
            .filter(|day| (1..=7).contains(day))
            .collect();
        days.sort_unstable();
        days.dedup();
        days
    }

    pub fn parse_until(&self) -> Option<NaiveDate> {
        self.until
            .as_deref()
            .and_then(|value| flowdesk_common_date_parse(value))
    }

    /// Pure calendar occurrence on or after `from`, ignoring basis, catch-up,
    /// pause and end conditions. Used by previews, meeting expansion and
    /// legacy helpers.
    pub fn occurrence_on_or_after(&self, anchor: NaiveDate, from: NaiveDate) -> Option<NaiveDate> {
        let interval = self.effective_interval();
        let lower = if from > anchor { from } else { anchor };
        match self.frequency {
            RecurrenceFrequency::Daily => {
                let delta = (lower - anchor).num_days();
                let k = ceil_div(delta, interval);
                anchor.checked_add_signed(Duration::days(k * interval))
            }
            RecurrenceFrequency::Weekly => {
                let days = self.sorted_weekdays();
                let anchor_monday = monday_of(anchor);
                if days.is_empty() {
                    let delta = (lower - anchor).num_days();
                    let k = ceil_div(delta, 7 * interval);
                    return anchor.checked_add_signed(Duration::days(k * 7 * interval));
                }
                let lower_monday = monday_of(lower);
                let week_diff = (lower_monday - anchor_monday).num_days() / 7;
                let mut k = ceil_div(week_diff, interval).max(0);
                for _ in 0..4 {
                    let monday = anchor_monday
                        .checked_add_signed(Duration::days(k * interval * 7))?;
                    for day in &days {
                        let candidate = monday + Duration::days((*day - 1) as i64);
                        if candidate >= lower {
                            return Some(candidate);
                        }
                    }
                    k += 1;
                }
                None
            }
            RecurrenceFrequency::Monthly => {
                let anchor_index = month_index(anchor);
                let lower_index = month_index(lower);
                let diff = lower_index - anchor_index;
                let mut k = ceil_div(diff, interval).max(0);
                let default_day = self.anchor_day.unwrap_or(anchor.day()).clamp(1, 31);
                for _ in 0..4 {
                    let index = anchor_index + k * interval;
                    if let Some(candidate) = self.month_date(index, default_day) {
                        if candidate >= lower {
                            return Some(candidate);
                        }
                    }
                    k += 1;
                }
                None
            }
        }
    }

    /// Last calendar occurrence on or before `limit`, ignoring end conditions.
    pub fn last_occurrence_on_or_before(
        &self,
        anchor: NaiveDate,
        limit: NaiveDate,
    ) -> Option<NaiveDate> {
        if limit < anchor {
            return None;
        }
        let interval = self.effective_interval();
        match self.frequency {
            RecurrenceFrequency::Daily => {
                let k = (limit - anchor).num_days() / interval;
                anchor.checked_add_signed(Duration::days(k * interval))
            }
            RecurrenceFrequency::Weekly => {
                let days = self.sorted_weekdays();
                let anchor_monday = monday_of(anchor);
                if days.is_empty() {
                    let k = (limit - anchor).num_days() / (7 * interval);
                    return anchor.checked_add_signed(Duration::days(k * 7 * interval));
                }
                let limit_monday = monday_of(limit);
                let week_diff = (limit_monday - anchor_monday).num_days() / 7;
                if week_diff < 0 {
                    return None;
                }
                let mut k = week_diff / interval;
                for _ in 0..4 {
                    if k < 0 {
                        return None;
                    }
                    let monday = anchor_monday
                        .checked_add_signed(Duration::days(k * interval * 7))?;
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
            RecurrenceFrequency::Monthly => {
                let anchor_index = month_index(anchor);
                let limit_index = month_index(limit);
                let diff = limit_index - anchor_index;
                if diff < 0 {
                    return None;
                }
                let mut k = diff / interval;
                let default_day = self.anchor_day.unwrap_or(anchor.day()).clamp(1, 31);
                for _ in 0..4 {
                    if k < 0 {
                        return None;
                    }
                    let index = anchor_index + k * interval;
                    if let Some(candidate) = self.month_date(index, default_day) {
                        if candidate <= limit && candidate >= anchor {
                            return Some(candidate);
                        }
                    }
                    k -= 1;
                }
                None
            }
        }
    }

    /// Next occurrence from a previous scheduled date (due basis calendar
    /// step), without catch-up or end checks.
    fn next_from_previous(&self, anchor: NaiveDate, previous: NaiveDate) -> Option<NaiveDate> {
        let interval = self.effective_interval();
        match self.frequency {
            RecurrenceFrequency::Daily => {
                previous.checked_add_signed(Duration::days(interval))
            }
            RecurrenceFrequency::Weekly => {
                let days = self.sorted_weekdays();
                if days.is_empty() {
                    return previous.checked_add_signed(Duration::days(7 * interval));
                }
                let anchor_monday = monday_of(anchor);
                let block_days = interval * 7;
                let offset = (previous - anchor_monday).num_days();
                let block = offset.div_euclid(block_days);
                let base = anchor_monday.checked_add_signed(Duration::days(block * block_days))?;
                for day in &days {
                    let candidate = base + Duration::days((*day - 1) as i64);
                    if candidate > previous {
                        return Some(candidate);
                    }
                }
                let next = base
                    .checked_add_signed(Duration::days(block_days))?
                    .checked_add_signed(Duration::days((days[0] - 1) as i64))?;
                Some(next)
            }
            RecurrenceFrequency::Monthly => {
                let anchor_index = month_index(anchor);
                let previous_index = month_index(previous);
                let diff = previous_index - anchor_index;
                let mut k = ceil_div(diff, interval).max(0);
                let default_day = self.anchor_day.unwrap_or(anchor.day()).clamp(1, 31);
                for _ in 0..4 {
                    let index = anchor_index + k * interval;
                    if let Some(candidate) = self.month_date(index, default_day) {
                        if candidate > previous {
                            return Some(candidate);
                        }
                    }
                    k += 1;
                }
                None
            }
        }
    }

    /// Next occurrence measured from the local completion day.
    fn next_after_completion(
        &self,
        anchor: NaiveDate,
        completed_on: NaiveDate,
    ) -> Option<NaiveDate> {
        let interval = self.effective_interval();
        match self.frequency {
            RecurrenceFrequency::Daily => {
                completed_on.checked_add_signed(Duration::days(interval))
            }
            RecurrenceFrequency::Weekly => {
                let days = self.sorted_weekdays();
                if days.is_empty() {
                    return completed_on.checked_add_signed(Duration::days(7 * interval));
                }
                let base_monday = monday_of(completed_on);
                for day in &days {
                    let candidate = base_monday + Duration::days((*day - 1) as i64);
                    if candidate > completed_on {
                        return Some(candidate);
                    }
                }
                let next = base_monday
                    .checked_add_signed(Duration::days(7 * interval))?
                    .checked_add_signed(Duration::days((days[0] - 1) as i64))?;
                Some(next)
            }
            RecurrenceFrequency::Monthly => {
                let target_index = month_index(completed_on) + interval;
                let default_day = self
                    .anchor_day
                    .unwrap_or(completed_on.day())
                    .clamp(1, 31);
                let _ = anchor;
                self.month_date(target_index, default_day)
            }
        }
    }

    /// Next scheduled occurrence after `previous` for a series whose current
    /// occurrence has 1-based index `current_index`. `completed_on` is both
    /// the local completion day (for completion basis) and the catch-up clock.
    /// Returns `None` when paused, ended by count/until, or unrepresentable.
    pub fn next_occurrence(
        &self,
        anchor: NaiveDate,
        previous: NaiveDate,
        current_index: u32,
        completed_on: NaiveDate,
    ) -> Option<NaiveDate> {
        if self.paused {
            return None;
        }
        if let Some(count) = self.count {
            if current_index >= count {
                return None;
            }
        }
        let candidate = match self.basis {
            RecurrenceBasis::Completion => self.next_after_completion(anchor, completed_on)?,
            RecurrenceBasis::Due => {
                let raw = self.next_from_previous(anchor, previous)?;
                self.apply_catch_up(anchor, raw, completed_on)?
            }
        };
        if let Some(until) = self.parse_until() {
            if candidate > until {
                return None;
            }
        }
        Some(candidate)
    }

    fn apply_catch_up(
        &self,
        anchor: NaiveDate,
        raw: NaiveDate,
        completed_on: NaiveDate,
    ) -> Option<NaiveDate> {
        match self.catch_up {
            CatchUpPolicy::KeepAll => Some(raw),
            CatchUpPolicy::LatestOnly => {
                if raw >= completed_on {
                    return Some(raw);
                }
                let mut current = raw;
                for _ in 0..100_000 {
                    match self.next_from_previous(anchor, current) {
                        Some(next) if next <= completed_on => current = next,
                        _ => break,
                    }
                }
                Some(current)
            }
            CatchUpPolicy::WaitDone => {
                if raw > completed_on {
                    return Some(raw);
                }
                let mut current = raw;
                for _ in 0..100_000 {
                    match self.next_from_previous(anchor, current) {
                        Some(next) if next <= completed_on => current = next,
                        Some(next) => return Some(next),
                        None => return None,
                    }
                }
                None
            }
        }
    }

    /// Up to `limit` upcoming dates for the editor preview. For due-based
    /// series the list starts with the current scheduled day; for
    /// completion-based series it assumes the current occurrence is completed
    /// today. Paused series and ended series produce fewer dates.
    pub fn preview_occurrences(
        &self,
        anchor: NaiveDate,
        current_due: Option<NaiveDate>,
        current_index: u32,
        today: NaiveDate,
        limit: usize,
    ) -> Vec<NaiveDate> {
        let mut out = Vec::new();
        if self.paused || limit == 0 {
            return out;
        }
        match self.basis {
            RecurrenceBasis::Due => {
                let Some(mut previous) = current_due else {
                    return out;
                };
                out.push(previous);
                let mut index = current_index;
                while out.len() < limit {
                    let Some(next) = self.next_occurrence(anchor, previous, index, today) else {
                        break;
                    };
                    out.push(next);
                    previous = next;
                    index = index.saturating_add(1);
                }
            }
            RecurrenceBasis::Completion => {
                let mut base = today;
                let mut index = current_index;
                while out.len() < limit {
                    let Some(next) = self.next_occurrence(anchor, base, index, base) else {
                        break;
                    };
                    out.push(next);
                    base = next;
                    index = index.saturating_add(1);
                }
            }
        }
        out
    }

    fn month_date(&self, index: i64, default_day: u32) -> Option<NaiveDate> {
        let year = index.div_euclid(12) as i32;
        let month = (index.rem_euclid(12) + 1) as u32;
        if !(1..=9999).contains(&year) {
            return None;
        }
        let dim = days_in_month(year, month);
        let day = match self.month_mode {
            MonthlyMode::Day => default_day.clamp(1, dim),
            MonthlyMode::LastDay => dim,
            MonthlyMode::NthWeekday => {
                let weekday = self.month_weekday.unwrap_or(1).clamp(1, 7);
                let nth = self.month_nth.unwrap_or(1).clamp(1, 5) as u32;
                let first = NaiveDate::from_ymd_opt(year, month, 1)?;
                let offset = (weekday as i64 - weekday_monday(first) as i64).rem_euclid(7) as u32;
                let mut day = 1 + offset + (nth - 1) * 7;
                while day > dim {
                    day = day.saturating_sub(7);
                }
                day
            }
        };
        NaiveDate::from_ymd_opt(year, month, day.max(1))
    }
}

/// Monday=1 … Sunday=7 for a calendar day.
pub fn weekday_monday(date: NaiveDate) -> u8 {
    date.weekday().number_from_monday() as u8
}

pub fn days_in_month(year: i32, month: u32) -> u32 {
    let (next_year, next_month) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    NaiveDate::from_ymd_opt(next_year, next_month, 1)
        .and_then(|next| next.pred_opt())
        .map_or(28, |last| last.day())
}

fn monday_of(date: NaiveDate) -> NaiveDate {
    date - Duration::days((weekday_monday(date) - 1) as i64)
}

fn month_index(date: NaiveDate) -> i64 {
    date.year() as i64 * 12 + date.month() as i64 - 1
}

fn ceil_div(value: i64, divisor: i64) -> i64 {
    if value <= 0 {
        0
    } else {
        (value + divisor - 1) / divisor
    }
}

/// Local wrapper so this module only depends on chrono directly.
fn flowdesk_common_date_parse(value: &str) -> Option<NaiveDate> {
    crate::date::parse_canonical_date(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(value: &str) -> NaiveDate {
        NaiveDate::parse_from_str(value, "%Y-%m-%d").unwrap()
    }

    fn rule(frequency: RecurrenceFrequency) -> RecurrenceRule {
        RecurrenceRule::new(frequency)
    }

    #[test]
    fn monthly_day_anchor_clamps_and_returns_in_leap_years() {
        let mut r = rule(RecurrenceFrequency::Monthly);
        r.anchor_day = Some(31);
        let anchor = date("2026-01-31");
        let next = r.next_occurrence(anchor, anchor, 1, anchor).unwrap();
        assert_eq!(next, date("2026-02-28"));
        let next = r.next_occurrence(anchor, next, 2, anchor).unwrap();
        assert_eq!(next, date("2026-03-31"));

        let leap = date("2024-01-31");
        let next = r.next_occurrence(leap, leap, 1, leap).unwrap();
        assert_eq!(next, date("2024-02-29"));
        let next = r.next_occurrence(leap, next, 2, leap).unwrap();
        assert_eq!(next, date("2024-03-31"));
    }

    #[test]
    fn monthly_layouts_cover_last_day_and_nth_weekday() {
        let mut last = rule(RecurrenceFrequency::Monthly);
        last.month_mode = MonthlyMode::LastDay;
        let anchor = date("2026-01-31");
        let next = last.next_occurrence(anchor, anchor, 1, anchor).unwrap();
        assert_eq!(next, date("2026-02-28"));
        let next = last.next_occurrence(anchor, next, 2, anchor).unwrap();
        assert_eq!(next, date("2026-03-31"));

        let mut nth = rule(RecurrenceFrequency::Monthly);
        nth.month_mode = MonthlyMode::NthWeekday;
        nth.month_nth = Some(2);
        nth.month_weekday = Some(2); // Tuesday
        let anchor = date("2026-01-13");
        assert_eq!(
            nth.occurrence_on_or_after(anchor, anchor),
            Some(date("2026-01-13"))
        );
        let next = nth.next_occurrence(anchor, anchor, 1, anchor).unwrap();
        assert_eq!(next, date("2026-02-10"));
        let next = nth.next_occurrence(anchor, next, 2, anchor).unwrap();
        assert_eq!(next, date("2026-03-10"));

        let mut fifth = rule(RecurrenceFrequency::Monthly);
        fifth.month_mode = MonthlyMode::NthWeekday;
        fifth.month_nth = Some(5);
        fifth.month_weekday = Some(1); // 5th Monday -> last Monday in short months
        let anchor = date("2026-01-26");
        let next = fifth.next_occurrence(anchor, anchor, 1, anchor).unwrap();
        assert_eq!(next, date("2026-02-23"));
    }

    #[test]
    fn weekly_multi_day_respects_interval_and_anchor_week() {
        let mut r = rule(RecurrenceFrequency::Weekly);
        r.interval = 2;
        r.weekdays = vec![5, 1, 3]; // Mon, Wed, Fri
        let anchor = date("2026-01-05"); // Monday
        assert_eq!(r.occurrence_on_or_after(anchor, anchor), Some(date("2026-01-05")));
        let next = r.next_occurrence(anchor, anchor, 1, anchor).unwrap();
        assert_eq!(next, date("2026-01-07"));
        let next = r.next_occurrence(anchor, next, 2, anchor).unwrap();
        assert_eq!(next, date("2026-01-09"));
        let next = r.next_occurrence(anchor, next, 3, anchor).unwrap();
        assert_eq!(next, date("2026-01-19"));
        assert_eq!(
            r.last_occurrence_on_or_before(anchor, date("2026-01-18")),
            Some(date("2026-01-09"))
        );
    }

    #[test]
    fn completion_basis_measures_from_local_completion_day() {
        let mut daily = rule(RecurrenceFrequency::Daily);
        daily.interval = 3;
        daily.basis = RecurrenceBasis::Completion;
        let anchor = date("2026-01-01");
        let completed = date("2026-03-10");
        let next = daily.next_occurrence(anchor, anchor, 1, completed).unwrap();
        assert_eq!(next, date("2026-03-13"));

        let mut monthly = rule(RecurrenceFrequency::Monthly);
        monthly.basis = RecurrenceBasis::Completion;
        monthly.month_mode = MonthlyMode::LastDay;
        let next = monthly.next_occurrence(anchor, anchor, 1, date("2026-01-31")).unwrap();
        assert_eq!(next, date("2026-02-28"));

        let mut weekly = rule(RecurrenceFrequency::Weekly);
        weekly.basis = RecurrenceBasis::Completion;
        weekly.weekdays = vec![1, 3]; // Mon, Wed
        let completed = date("2026-01-07"); // Wednesday
        let next = weekly.next_occurrence(anchor, anchor, 1, completed).unwrap();
        assert_eq!(next, date("2026-01-12"));
    }

    #[test]
    fn catch_up_policies_keep_latest_or_wait_until_done() {
        let anchor = date("2026-01-01");
        let completed = date("2026-03-01");
        let keep = rule(RecurrenceFrequency::Daily);
        assert_eq!(
            keep.next_occurrence(anchor, anchor, 1, completed),
            Some(date("2026-01-02"))
        );

        let mut latest = rule(RecurrenceFrequency::Daily);
        latest.catch_up = CatchUpPolicy::LatestOnly;
        assert_eq!(
            latest.next_occurrence(anchor, anchor, 1, completed),
            Some(completed)
        );

        latest.catch_up = CatchUpPolicy::WaitDone;
        assert_eq!(
            latest.next_occurrence(anchor, anchor, 1, completed),
            Some(date("2026-03-02"))
        );

        // An on-time completion is unaffected by any catch-up policy.
        let on_time = date("2026-01-01");
        assert_eq!(
            latest.next_occurrence(anchor, anchor, 1, on_time),
            Some(date("2026-01-02"))
        );
    }

    #[test]
    fn end_conditions_stop_by_count_and_inclusive_until() {
        let anchor = date("2026-01-01");
        let mut r = rule(RecurrenceFrequency::Daily);
        r.count = Some(3);
        assert_eq!(
            r.next_occurrence(anchor, anchor, 1, anchor),
            Some(date("2026-01-02"))
        );
        assert_eq!(
            r.next_occurrence(anchor, date("2026-01-02"), 2, anchor),
            Some(date("2026-01-03"))
        );
        assert_eq!(r.next_occurrence(anchor, date("2026-01-03"), 3, anchor), None);

        let mut until = rule(RecurrenceFrequency::Daily);
        until.until = Some("2026-01-03".to_string());
        assert_eq!(
            until.next_occurrence(anchor, date("2026-01-02"), 2, anchor),
            Some(date("2026-01-03"))
        );
        assert_eq!(until.next_occurrence(anchor, date("2026-01-03"), 3, anchor), None);
    }

    #[test]
    fn calendar_steps_are_local_date_based_across_dst_boundaries() {
        // Date arithmetic never touches UTC instants, so stepping across a
        // spring-forward or fall-back day keeps the local wall-clock date.
        let spring = date("2026-03-07");
        let daily = rule(RecurrenceFrequency::Daily);
        let next = daily.next_occurrence(spring, spring, 1, spring).unwrap();
        assert_eq!(next, date("2026-03-08"));
        let next = daily.next_occurrence(spring, next, 2, spring).unwrap();
        assert_eq!(next, date("2026-03-09"));

        let mut weekly = rule(RecurrenceFrequency::Weekly);
        weekly.weekdays = vec![7]; // Sunday; 2026-11-01 is the US fall-back day
        let anchor = date("2026-10-25");
        let next = weekly.next_occurrence(anchor, anchor, 1, anchor).unwrap();
        assert_eq!(next, date("2026-11-01"));
        let next = weekly.next_occurrence(anchor, next, 2, anchor).unwrap();
        assert_eq!(next, date("2026-11-08"));

        // Completion basis also measures whole local calendar days.
        let mut completion = rule(RecurrenceFrequency::Daily);
        completion.basis = RecurrenceBasis::Completion;
        completion.interval = 2;
        let next = completion
            .next_occurrence(spring, spring, 1, date("2026-03-08"))
            .unwrap();
        assert_eq!(next, date("2026-03-10"));
    }

    #[test]
    fn paused_rule_and_preview_respect_end_and_pause() {
        let anchor = date("2026-01-01");
        let mut r = rule(RecurrenceFrequency::Daily);
        r.count = Some(3);
        assert_eq!(
            r.preview_occurrences(anchor, Some(anchor), 1, anchor, 3),
            vec![date("2026-01-01"), date("2026-01-02"), date("2026-01-03")]
        );
        r.paused = true;
        assert!(r.preview_occurrences(anchor, Some(anchor), 1, anchor, 3).is_empty());
    }
}
