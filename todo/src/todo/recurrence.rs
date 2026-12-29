use super::*;

pub(super) fn days_in_month(year: i32, month: u32) -> u32 {
    if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)
    }
    .and_then(|next| next.pred_opt())
    .map_or(28, |last| last.day())
}

/// Day-of-month anchor for a monthly series; other rules carry none.
pub(super) fn monthly_anchor(rule: &Option<String>, due_date: Option<&str>) -> Option<u32> {
    if rule.as_deref() != Some("monthly") {
        return None;
    }
    let date = due_date?;
    NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .ok()
        .map(|d| d.day())
}

/// `HH:MM` only makes sense next to a date, so the pair is validated together.
pub(super) fn next_occurrence(date: &str, rule: &str, anchor_day: Option<u32>) -> Option<String> {
    let d = NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?;
    let next = match rule {
        "daily" => d.succ_opt()?,
        "weekly" => d.succ_opt()?.checked_add_signed(chrono::Duration::days(6))?,
        "monthly" => {
            let (y, m) = if d.month() == 12 { (d.year() + 1, 1) } else { (d.year(), d.month() + 1) };
            // Keep the series' original day when the next month has it; only
            // short months fall back to their last day. The stored anchor is
            // what makes 31 Jan -> 28 Feb -> 31 Mar work across cycles.
            let anchor = anchor_day
                .filter(|day| (1..=31).contains(day))
                .unwrap_or_else(|| d.day());
            let day = anchor.min(days_in_month(y, m));
            NaiveDate::from_ymd_opt(y, m, day)?
        }
        _ => return None,
    };
    Some(next.format("%Y-%m-%d").to_string())
}
