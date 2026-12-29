use super::*;
use chrono::NaiveDate;

/// Parse TrafficMonitor's `history_traffic.dat` into FlowDesk daily rows.
///
/// TrafficMonitor (1.86) keeps one line per local day after an informational
/// `lines: "N"` header:
///
/// ```text
/// lines: "2"
/// 2026/12/29 16642124/16668514
/// 2026/12/28 512
/// ```
///
/// The two values are upload/download in KiB (TrafficMonitor converts them to
/// bytes with `* 1024`); the legacy "mixed" form carries a single download
/// value. Like TrafficMonitor's own loader, malformed and all-zero lines are
/// skipped and duplicate dates are summed. Rows dated after `today` (local
/// `YYYY-MM-DD`) are dropped, matching its cleanup of future-dated records.
pub fn parse_traffic_monitor_history(
    text: &str,
    today: &str,
) -> Result<Vec<DailyTraffic>, String> {
    let text = text.trim_start_matches('\u{feff}');
    let mut by_date: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("lines:") {
            continue;
        }
        let Some((date, up_kib, down_kib)) = parse_traffic_monitor_row(line) else {
            continue;
        };
        if !today.is_empty() && date.as_str() > today {
            continue;
        }
        let up = kib_to_bytes(up_kib);
        let down = kib_to_bytes(down_kib);
        if up == 0 && down == 0 {
            continue;
        }
        let entry = by_date.entry(date).or_insert((0, 0));
        entry.0 = entry.0.saturating_add(up).min(i64::MAX as u64);
        entry.1 = entry.1.saturating_add(down).min(i64::MAX as u64);
    }
    if by_date.is_empty() {
        return Err("文件中没有可导入的 TrafficMonitor 历史流量记录".into());
    }
    let rows: Vec<DailyTraffic> = by_date
        .into_iter()
        .map(|(date, (up_bytes, down_bytes))| DailyTraffic {
            date,
            up_bytes,
            down_bytes,
        })
        .collect();
    validate_backup_rows(&rows)?;
    Ok(rows)
}

/// Format FlowDesk daily rows as TrafficMonitor's `history_traffic.dat`.
///
/// TrafficMonitor saves rows newest-first after a `lines: "N"` header using
/// `YYYY/MM/DD up_kBytes/down_kBytes` values and Windows CRLF line endings.
/// FlowDesk keeps exact byte counts, so export truncates each value to whole
/// KiB (`/ 1024`); days with less than 1 KiB in total are omitted and not
/// counted in the header.
pub fn format_traffic_monitor_history(rows: &[DailyTraffic]) -> String {
    let mut lines: Vec<(String, u64, u64)> = rows
        .iter()
        .filter_map(|row| {
            let date = NaiveDate::parse_from_str(&row.date, "%Y-%m-%d").ok()?;
            let up_kib = row.up_bytes / 1024;
            let down_kib = row.down_bytes / 1024;
            if up_kib == 0 && down_kib == 0 {
                return None;
            }
            Some((date.format("%Y/%m/%d").to_string(), up_kib, down_kib))
        })
        .collect();
    lines.sort_by(|a, b| b.0.cmp(&a.0));
    let mut out = format!("lines: \"{}\"\r\n", lines.len());
    for (date, up_kib, down_kib) in lines {
        out.push_str(&format!("{date} {up_kib}/{down_kib}\r\n"));
    }
    out
}

/// `YYYY/MM/DD up/down` (or `YYYY/MM/DD down` for mixed records) →
/// (`YYYY-MM-DD`, up KiB, down KiB). Returns `None` for malformed lines so
/// the caller can skip them without aborting the whole file.
fn parse_traffic_monitor_row(line: &str) -> Option<(String, u64, u64)> {
    let mut parts = line.split_whitespace();
    let date_part = parts.next()?;
    let values_part = parts.next()?;
    let mut date_fields = date_part.split('/');
    let year = date_fields.next()?.parse::<i32>().ok()?;
    let month = date_fields.next()?.parse::<u32>().ok()?;
    let day = date_fields.next()?.parse::<u32>().ok()?;
    if date_fields.next().is_some() || !(1900..=3000).contains(&year) {
        return None;
    }
    let date = NaiveDate::from_ymd_opt(year, month, day)?;
    let (up_kib, down_kib) = match values_part.split_once('/') {
        Some((up, down)) => (parse_kib(up)?, parse_kib(down)?),
        // Legacy "mixed" records only store download traffic.
        None => (0, parse_kib(values_part)?),
    };
    Some((date.format("%Y-%m-%d").to_string(), up_kib, down_kib))
}

fn parse_kib(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse::<u64>().ok()
}

/// TrafficMonitor's `*_kBytes` fields are binary kilobytes used as
/// `kBytes * 1024` bytes throughout its own code.
fn kib_to_bytes(kib: u64) -> u64 {
    kib.saturating_mul(1024).min(i64::MAX as u64)
}

/// Compact preview/result for the UI: date span, totals and how many of the
/// imported dates already had a stored row that is replaced.
pub fn summarize_traffic_monitor_history(
    rows: &[DailyTraffic],
    existing_days: usize,
) -> TrafficMonitorImportSummary {
    TrafficMonitorImportSummary {
        days: rows.len(),
        first_date: rows.first().map(|row| row.date.clone()).unwrap_or_default(),
        last_date: rows.last().map(|row| row.date.clone()).unwrap_or_default(),
        up_bytes: rows
            .iter()
            .fold(0u64, |sum, row| sum.saturating_add(row.up_bytes)),
        down_bytes: rows
            .iter()
            .fold(0u64, |sum, row| sum.saturating_add(row.down_bytes)),
        existing_days,
    }
}
