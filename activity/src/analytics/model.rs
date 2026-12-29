use super::*;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Bucket {
    pub minute: i64,
    pub date: String,
    pub app: String,
    pub keys: u64,
    pub clicks: u64,
    pub scrolls: u64,
    pub active_mask: u64,
}

impl Bucket {
pub(super)     fn merge(&mut self, other: &Self) {
        self.keys += other.keys;
        self.clicks += other.clicks;
        self.scrolls += other.scrolls;
        self.active_mask |= other.active_mask;
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct ActivityPoint {
    pub label: String,
    pub keys: u64,
    pub clicks: u64,
    pub scrolls: u64,
    pub active_seconds: u64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct AppActivity {
    pub app: String,
    pub keys: u64,
    pub clicks: u64,
    pub scrolls: u64,
    pub active_seconds: u64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Session {
    pub start: String,
    pub end: String,
    pub active_seconds: u64,
    pub keys: u64,
    pub clicks: u64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct ActivityReport {
    pub active_seconds: u64,
    pub active_minutes: u64,
    pub keys_per_active_minute: f64,
    pub hourly: Vec<ActivityPoint>,
    pub daily: Vec<ActivityPoint>,
    pub apps: Vec<AppActivity>,
    pub sessions: Vec<Session>,
    pub session_count: usize,
    pub longest_session_seconds: u64,
    pub coverage_start: Option<String>,
}

fn is_date_key(value: &str) -> bool {
    value.len() == 10
        && value.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 => b == b'-',
            _ => b.is_ascii_digit(),
        })
}

/// Parse and validate an inclusive `YYYY-MM-DD` range (years 0001–9999) with
/// `start <= end`. Any span is accepted.
pub fn validate_range(start: &str, end: &str) -> Result<(NaiveDate, NaiveDate), String> {
    if !is_date_key(start) {
        return Err("开始日期格式应为 YYYY-MM-DD".into());
    }
    if !is_date_key(end) {
        return Err("结束日期格式应为 YYYY-MM-DD".into());
    }
    let a =
        NaiveDate::parse_from_str(start, "%Y-%m-%d").map_err(|_| "开始日期格式应为 YYYY-MM-DD")?;
    let b =
        NaiveDate::parse_from_str(end, "%Y-%m-%d").map_err(|_| "结束日期格式应为 YYYY-MM-DD")?;
    if a > b {
        return Err("开始日期不能晚于结束日期".into());
    }
    Ok((a, b))
}

/// Validate a range that is compared with its equal-length previous period:
/// the span is unbounded, but that previous period must not start before
/// `0001-01-01`, the earliest representable `YYYY-MM-DD` date.
pub fn validate_comparable_range(
    start: &str,
    end: &str,
) -> Result<(NaiveDate, NaiveDate), String> {
    let (a, b) = validate_range(start, end)?;
    let days = (b - a).num_days() + 1;
    let earliest = NaiveDate::from_ymd_opt(1, 1, 1).expect("0001-01-01 is a valid date");
    match a.checked_sub_days(chrono::Days::new(days as u64)) {
        Some(previous_start) if previous_start >= earliest => Ok((a, b)),
        _ => Err("查询时段过长，前一时段早于 0001-01-01".into()),
    }
}

pub fn merge_pending(
    rows: Vec<Bucket>,
    pending: &BTreeMap<(i64, Arc<str>), Bucket>,
    start: &str,
    end: &str,
) -> Vec<Bucket> {
    // Retain the name in the value: callers summarize and export the values.
    let mut merged: BTreeMap<(i64, Arc<str>), Bucket> = rows
        .into_iter()
        .map(|r| {
            let app: Arc<str> = Arc::from(r.app.as_str());
            ((r.minute, app), r)
        })
        .collect();
    for (key, b) in pending
        .iter()
        .filter(|(_, b)| b.date.as_str() >= start && b.date.as_str() <= end)
    {
        merged
            .entry(key.clone())
            .and_modify(|r| r.merge(b))
            .or_insert_with(|| b.clone());
    }
    merged.into_values().collect()
}

pub fn summarize(rows: &[Bucket], coverage_start: Option<String>) -> ActivityReport {
    // Compatibility helper for callers with unordered in-memory rows. The
    // production report path streams directly through ActivityStore::report.
    let mut ordered: Vec<_> = rows.iter().collect();
    ordered.sort_by(|a, b| (a.minute, &a.app).cmp(&(b.minute, &b.app)));
    let mut summary = ActivitySummary::new();
    for row in ordered {
        summary.push(row.clone());
    }
    summary.finish(coverage_start)
}

pub struct ActivityBase {
    pub(super) summary: ActivitySummary,
    pub(super) coverage: Option<String>,
}
