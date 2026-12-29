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

pub fn validate_range(start: &str, end: &str) -> Result<(NaiveDate, NaiveDate), String> {
    let a =
        NaiveDate::parse_from_str(start, "%Y-%m-%d").map_err(|_| "开始日期格式应为 YYYY-MM-DD")?;
    let b =
        NaiveDate::parse_from_str(end, "%Y-%m-%d").map_err(|_| "结束日期格式应为 YYYY-MM-DD")?;
    if a > b {
        return Err("开始日期不能晚于结束日期".into());
    }
    if (b - a).num_days() > 365 {
        return Err("单次查询最多支持 366 天".into());
    }
    Ok((a, b))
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
