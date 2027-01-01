//! Weekly and monthly report snapshots plus persisted weekly-review decisions.
//!
//! Snapshots are generated on demand (when the report page is opened or the
//! user explicitly regenerates) and stored in an independent `reports.json`
//! file under the data directory. A snapshot freezes the app names, category
//! names/colors and metric definitions captured at that moment; regenerating
//! appends a new revision and keeps the old snapshots. Weekly review decisions
//! live in the same dedicated report store and never modify `todos.json`.
//!
//! All period math works on local calendar date keys, never UTC timestamps, so
//! week/month boundaries and in-progress comparisons follow the user's local
//! calendar. Nothing in this module starts timers or background work.

use crate::timeline::{DayReportSummary, ReportCategory, TimelineApp};
use chrono::{Datelike, Days, Local, NaiveDate};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const PERIOD_REPORT_SCHEMA_VERSION: u32 = 1;
pub const PERIOD_REPORTS_FILE: &str = "reports.json";
pub const WEEK_MIN_ACTIVE_DAYS: u32 = 3;
pub const MONTH_MIN_ACTIVE_DAYS: u32 = 10;
pub const MAX_SNAPSHOTS_PER_PERIOD: usize = 20;
pub const MAX_SNAPSHOTS_TOTAL: usize = 200;
pub const MAX_WEEKLY_REVIEW_DECISIONS: usize = 500;
pub const MAX_WEEKLY_REVIEW_NOTE_CHARS: usize = 2000;

pub const PERIOD_DEFINITIONS: &[&str] = &[
    "前台时长：应用处于前台的实际时间，不要求输入。",
    "输入活跃：分钟活动掩码累计的活跃秒数，按键/点击/滚轮分别计数。",
    "任务会话：仅统计用户手动计时或确认的任务会话时间。",
    "待办与会议：按本地日历日期统计计划/完成待办数与会议次数。",
    "网络流量：每日上传/下载总字节数，不记录连接内容。",
    "活跃日：当日任一统计口径有数据即计为活跃日。",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PeriodKind {
    Week,
    Month,
}

impl PeriodKind {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value.trim().to_ascii_lowercase().as_str() {
            "week" => Ok(Self::Week),
            "month" => Ok(Self::Month),
            _ => Err("报告周期只能是 week 或 month".into()),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Week => "week",
            Self::Month => "month",
        }
    }

    pub fn threshold(self) -> u32 {
        match self {
            Self::Week => WEEK_MIN_ACTIVE_DAYS,
            Self::Month => MONTH_MIN_ACTIVE_DAYS,
        }
    }

    fn unit(self) -> &'static str {
        match self {
            Self::Week => "周",
            Self::Month => "月",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Week => "周报",
            Self::Month => "月报",
        }
    }
}

/// Resolved current range and comparison range for one period request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeriodWindow {
    pub kind: PeriodKind,
    pub period_key: String,
    pub period_start: NaiveDate,
    pub period_end: NaiveDate,
    pub reporting_date: NaiveDate,
    pub in_progress: bool,
    pub range_start: NaiveDate,
    pub range_end: NaiveDate,
    pub range_days: u32,
    /// Always already ended (`comparison_end < period_start`).
    pub comparison_start: NaiveDate,
    pub comparison_end: NaiveDate,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PeriodSummary {
    pub keys: u64,
    pub clicks: u64,
    pub scrolls: u64,
    pub input_active_seconds: u64,
    pub foreground_seconds: u64,
    pub session_seconds: u64,
    pub planned_todo_count: u32,
    pub completed_todo_count: u32,
    pub meeting_count: u32,
    pub network_up_bytes: u64,
    pub network_down_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeriodComparison {
    pub range_start: String,
    pub range_end: String,
    pub summary: PeriodSummary,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeriodReportSnapshot {
    pub id: String,
    pub kind: PeriodKind,
    pub period_key: String,
    pub period_start: String,
    pub period_end: String,
    pub captured_at: String,
    pub reporting_date: String,
    pub in_progress: bool,
    /// `ready` | `insufficient`.
    pub status: String,
    pub revision: u32,
    pub threshold_active_days: u32,
    pub active_days: u32,
    pub range_start: String,
    pub range_end: String,
    pub range_days: u32,
    pub comparison_start: String,
    pub comparison_end: String,
    pub summary: Option<PeriodSummary>,
    pub days: Vec<DayReportSummary>,
    pub apps: Vec<TimelineApp>,
    pub categories: Vec<ReportCategory>,
    pub comparison: Option<PeriodComparison>,
    pub definitions: Vec<String>,
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeriodReportBundle {
    pub current: PeriodReportSnapshot,
    pub history: Vec<PeriodReportSnapshot>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WeeklyReviewDecisionRecord {
    pub id: String,
    pub at: String,
    pub step: String,
    #[serde(default)]
    pub target_id: Option<String>,
    #[serde(default)]
    pub target_title: Option<String>,
    pub decision: String,
    #[serde(default)]
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WeeklyReviewRecord {
    pub week_start: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub decisions: Vec<WeeklyReviewDecisionRecord>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeriodReportsFile {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub snapshots: Vec<PeriodReportSnapshot>,
    #[serde(default)]
    pub weekly_reviews: Vec<WeeklyReviewRecord>,
}

fn default_schema_version() -> u32 {
    PERIOD_REPORT_SCHEMA_VERSION
}

impl Default for PeriodReportsFile {
    fn default() -> Self {
        Self {
            schema_version: PERIOD_REPORT_SCHEMA_VERSION,
            snapshots: Vec::new(),
            weekly_reviews: Vec::new(),
        }
    }
}

impl PeriodReportsFile {
    pub fn latest_for_period(
        &self,
        kind: PeriodKind,
        period_key: &str,
    ) -> Option<&PeriodReportSnapshot> {
        self.snapshots
            .iter()
            .filter(|snapshot| snapshot.kind == kind && snapshot.period_key == period_key)
            .max_by_key(|snapshot| snapshot.revision)
    }

    /// Snapshots for one period, newest revision first.
    pub fn history_for_period(
        &self,
        kind: PeriodKind,
        period_key: &str,
    ) -> Vec<PeriodReportSnapshot> {
        let mut history: Vec<PeriodReportSnapshot> = self
            .snapshots
            .iter()
            .filter(|snapshot| snapshot.kind == kind && snapshot.period_key == period_key)
            .cloned()
            .collect();
        history.sort_by(|a, b| {
            b.revision
                .cmp(&a.revision)
                .then_with(|| b.captured_at.cmp(&a.captured_at))
        });
        history
    }

    pub fn next_revision(&self, kind: PeriodKind, period_key: &str) -> u32 {
        self.snapshots
            .iter()
            .filter(|snapshot| snapshot.kind == kind && snapshot.period_key == period_key)
            .map(|snapshot| snapshot.revision)
            .max()
            .unwrap_or(0)
            .saturating_add(1)
    }

    pub fn push_snapshot(&mut self, snapshot: PeriodReportSnapshot) {
        self.snapshots.push(snapshot);
        let mut per_period: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
        for (index, item) in self.snapshots.iter().enumerate() {
            per_period
                .entry((item.kind.as_str().to_string(), item.period_key.clone()))
                .or_default()
                .push(index);
        }
        let mut remove = vec![false; self.snapshots.len()];
        for indices in per_period.values() {
            if indices.len() <= MAX_SNAPSHOTS_PER_PERIOD {
                continue;
            }
            let mut by_revision = indices.clone();
            by_revision.sort_by_key(|index| std::cmp::Reverse(self.snapshots[*index].revision));
            for index in by_revision.into_iter().skip(MAX_SNAPSHOTS_PER_PERIOD) {
                remove[index] = true;
            }
        }
        if self.snapshots.len() > MAX_SNAPSHOTS_TOTAL {
            let mut kept = Vec::with_capacity(self.snapshots.len());
            for (index, item) in self.snapshots.drain(..).enumerate() {
                if !remove[index] {
                    kept.push(item);
                }
            }
            let overflow = kept.len().saturating_sub(MAX_SNAPSHOTS_TOTAL);
            kept.drain(..overflow);
            self.snapshots = kept;
        } else {
            self.snapshots = self
                .snapshots
                .drain(..)
                .enumerate()
                .filter_map(|(index, item)| (!remove[index]).then_some(item))
                .collect();
        }
    }

    pub fn weekly_review(&self, week_start: &str) -> PeriodWeeklyReview {
        self.weekly_reviews
            .iter()
            .find(|record| record.week_start == week_start)
            .map(|record| PeriodWeeklyReview {
                week_start: record.week_start.clone(),
                updated_at: record.updated_at.clone(),
                decisions: record.decisions.clone(),
            })
            .unwrap_or_else(|| PeriodWeeklyReview::empty(week_start))
    }

    pub fn upsert_weekly_review(&mut self, record: WeeklyReviewRecord) {
        if let Some(existing) = self
            .weekly_reviews
            .iter_mut()
            .find(|item| item.week_start == record.week_start)
        {
            *existing = record;
        } else {
            self.weekly_reviews.push(record);
        }
        self.weekly_reviews
            .sort_by(|a, b| b.week_start.cmp(&a.week_start));
    }
}

/// Wire shape returned by `get_weekly_review`/`save_weekly_review`.
pub type PeriodWeeklyReview = WeeklyReviewRecord;

impl WeeklyReviewRecord {
    pub fn empty(week_start: &str) -> Self {
        Self {
            week_start: week_start.to_string(),
            updated_at: String::new(),
            decisions: Vec::new(),
        }
    }
}

/// Local calendar date and RFC 3339 timestamp used when a report snapshot is
/// captured on demand. Tests inject the clock instead of calling this.
pub fn local_report_clock() -> (NaiveDate, String) {
    let now = Local::now();
    (now.date_naive(), now.to_rfc3339())
}

/// Local RFC 3339 timestamp for persisted weekly-review updates.
pub fn local_now_rfc3339() -> String {
    Local::now().to_rfc3339()
}

pub fn parse_date(value: &str) -> Result<NaiveDate, String> {
    let parsed = flowdesk_common::date::parse_canonical_date(value)
        .ok_or_else(|| "日期格式应为 YYYY-MM-DD".to_string())?;
    if !(1..=9999).contains(&parsed.year()) {
        return Err("日期超出支持范围".into());
    }
    Ok(parsed)
}

fn format_date(date: NaiveDate) -> String {
    date.format("%Y-%m-%d").to_string()
}

fn days_inclusive(start: NaiveDate, end: NaiveDate) -> u32 {
    if end < start {
        return 0;
    }
    (end.signed_duration_since(start).num_days() + 1).max(0) as u32
}

/// Monday-based week start, matching the rest of FlowDesk's date math.
pub fn week_start(date: NaiveDate) -> Result<NaiveDate, String> {
    let offset = date.weekday().num_days_from_monday() as u64;
    date.checked_sub_days(Days::new(offset))
        .ok_or_else(|| "日期超出支持范围".to_string())
}

fn month_first(date: NaiveDate) -> Result<NaiveDate, String> {
    NaiveDate::from_ymd_opt(date.year(), date.month(), 1)
        .ok_or_else(|| "日期超出支持范围".to_string())
}

fn previous_month_start(month_start: NaiveDate) -> Result<NaiveDate, String> {
    if month_start.month() == 1 {
        let year = month_start
            .year()
            .checked_sub(1)
            .filter(|year| *year >= 1)
            .ok_or_else(|| "日期超出支持范围".to_string())?;
        NaiveDate::from_ymd_opt(year, 12, 1).ok_or_else(|| "日期超出支持范围".to_string())
    } else {
        NaiveDate::from_ymd_opt(month_start.year(), month_start.month() - 1, 1)
            .ok_or_else(|| "日期超出支持范围".to_string())
    }
}

fn next_month_start(month_start: NaiveDate) -> Result<NaiveDate, String> {
    if month_start.month() == 12 {
        let year = month_start
            .year()
            .checked_add(1)
            .filter(|year| *year <= 9999)
            .ok_or_else(|| "日期超出支持范围".to_string())?;
        NaiveDate::from_ymd_opt(year, 1, 1).ok_or_else(|| "日期超出支持范围".to_string())
    } else {
        NaiveDate::from_ymd_opt(month_start.year(), month_start.month() + 1, 1)
            .ok_or_else(|| "日期超出支持范围".to_string())
    }
}

fn month_bounds(date: NaiveDate) -> Result<(NaiveDate, NaiveDate), String> {
    let start = month_first(date)?;
    let next = next_month_start(start)?;
    let end = next
        .pred_opt()
        .ok_or_else(|| "日期超出支持范围".to_string())?;
    Ok((start, end))
}

/// ISO-8601 week key (`YYYY-Www`) or calendar month key (`YYYY-MM`).
pub fn period_key(kind: PeriodKind, period_start: NaiveDate) -> String {
    match kind {
        PeriodKind::Week => {
            let iso = period_start.iso_week();
            format!("{}-W{:02}", iso.year(), iso.week())
        }
        PeriodKind::Month => period_start.format("%Y-%m").to_string(),
    }
}

/// Resolve the reporting range and an already-ended comparison range.
///
/// * Completed week: previous Monday-Sunday (7 days).
/// * Completed month: previous calendar month.
/// * In-progress week: elapsed days vs. the same elapsed prefix of the
///   previous week (ended, equal length).
/// * In-progress month: elapsed days vs. the same prefix of the previous
///   month; when the previous month is shorter than the elapsed prefix, the
///   equal-length span ending the day before the current month begins.
pub fn resolve_window(
    kind: PeriodKind,
    anchor: NaiveDate,
    today: NaiveDate,
) -> Result<PeriodWindow, String> {
    let (period_start, period_end) = match kind {
        PeriodKind::Week => {
            let start = week_start(anchor)?;
            let end = start
                .checked_add_days(Days::new(6))
                .ok_or_else(|| "日期超出支持范围".to_string())?;
            (start, end)
        }
        PeriodKind::Month => month_bounds(anchor)?,
    };
    if today < period_start {
        return Err("尚未开始的周期无法生成报告".into());
    }
    let in_progress = today <= period_end;
    let range_start = period_start;
    let range_end = if in_progress { today } else { period_end };
    let range_days = days_inclusive(range_start, range_end);
    if range_days == 0 {
        return Err("报告周期没有可统计的日期".into());
    }
    let period_before = period_start
        .pred_opt()
        .ok_or_else(|| "日期超出支持范围".to_string())?;
    let (comparison_start, comparison_end) = if in_progress {
        match kind {
            PeriodKind::Week => {
                let start = period_start
                    .checked_sub_days(Days::new(7))
                    .ok_or_else(|| "日期超出支持范围".to_string())?;
                let end = start
                    .checked_add_days(Days::new(u64::from(range_days - 1)))
                    .ok_or_else(|| "日期超出支持范围".to_string())?;
                (start, end)
            }
            PeriodKind::Month => {
                let previous_start = previous_month_start(period_start)?;
                let previous_days = days_inclusive(previous_start, period_before);
                if range_days <= previous_days {
                    let end = previous_start
                        .checked_add_days(Days::new(u64::from(range_days - 1)))
                        .ok_or_else(|| "日期超出支持范围".to_string())?;
                    (previous_start, end)
                } else {
                    let start = period_start
                        .checked_sub_days(Days::new(u64::from(range_days)))
                        .ok_or_else(|| "日期超出支持范围".to_string())?;
                    (start, period_before)
                }
            }
        }
    } else {
        match kind {
            PeriodKind::Week => {
                let start = period_start
                    .checked_sub_days(Days::new(7))
                    .ok_or_else(|| "日期超出支持范围".to_string())?;
                (start, period_before)
            }
            PeriodKind::Month => (previous_month_start(period_start)?, period_before),
        }
    };
    if comparison_end >= period_start || comparison_start > comparison_end {
        return Err("对比日期范围无效".into());
    }
    Ok(PeriodWindow {
        kind,
        period_key: period_key(kind, period_start),
        period_start,
        period_end,
        reporting_date: today,
        in_progress,
        range_start,
        range_end,
        range_days,
        comparison_start,
        comparison_end,
    })
}

pub fn period_definitions(kind: PeriodKind) -> Vec<String> {
    let mut definitions: Vec<String> = PERIOD_DEFINITIONS
        .iter()
        .map(|definition| (*definition).to_string())
        .collect();
    definitions.push(format!(
        "{}门槛：至少 {} 个活跃日；不足时只保留短笺。",
        kind.label(),
        kind.threshold()
    ));
    definitions
}

fn date_span(start: NaiveDate, end: NaiveDate) -> Result<Vec<NaiveDate>, String> {
    if end < start {
        return Ok(Vec::new());
    }
    let mut dates = Vec::new();
    let mut cursor = start;
    loop {
        dates.push(cursor);
        if cursor == end {
            break;
        }
        cursor = cursor
            .succ_opt()
            .ok_or_else(|| "日期超出支持范围".to_string())?;
    }
    Ok(dates)
}

fn zero_summary(date: NaiveDate) -> DayReportSummary {
    DayReportSummary {
        date: format_date(date),
        keys: 0,
        clicks: 0,
        scrolls: 0,
        input_active_seconds: 0,
        foreground_seconds: 0,
        session_seconds: 0,
        planned_todo_count: 0,
        completed_todo_count: 0,
        meeting_count: 0,
        network_up_bytes: 0,
        network_down_bytes: 0,
        has_data: false,
    }
}

fn summarize_days(days: &[DayReportSummary]) -> PeriodSummary {
    let mut summary = PeriodSummary::default();
    for day in days {
        summary.keys = summary.keys.saturating_add(day.keys);
        summary.clicks = summary.clicks.saturating_add(day.clicks);
        summary.scrolls = summary.scrolls.saturating_add(day.scrolls);
        summary.input_active_seconds = summary
            .input_active_seconds
            .saturating_add(day.input_active_seconds);
        summary.foreground_seconds = summary
            .foreground_seconds
            .saturating_add(day.foreground_seconds);
        summary.session_seconds = summary.session_seconds.saturating_add(day.session_seconds);
        summary.planned_todo_count = summary
            .planned_todo_count
            .saturating_add(day.planned_todo_count);
        summary.completed_todo_count = summary
            .completed_todo_count
            .saturating_add(day.completed_todo_count);
        summary.meeting_count = summary.meeting_count.saturating_add(day.meeting_count);
        summary.network_up_bytes = summary
            .network_up_bytes
            .saturating_add(day.network_up_bytes);
        summary.network_down_bytes = summary
            .network_down_bytes
            .saturating_add(day.network_down_bytes);
    }
    summary
}

fn aggregate_apps<'a>(
    facts: impl Iterator<Item = &'a crate::timeline::DayFacts>,
) -> Vec<TimelineApp> {
    let mut apps: BTreeMap<String, TimelineApp> = BTreeMap::new();
    for day in facts {
        for app in &day.apps {
            match apps.get_mut(&app.app) {
                Some(existing) => {
                    existing.foreground_seconds = existing
                        .foreground_seconds
                        .saturating_add(app.foreground_seconds);
                    existing.active_seconds =
                        existing.active_seconds.saturating_add(app.active_seconds);
                    existing.keys = existing.keys.saturating_add(app.keys);
                    existing.clicks = existing.clicks.saturating_add(app.clicks);
                    existing.scrolls = existing.scrolls.saturating_add(app.scrolls);
                }
                None => {
                    apps.insert(app.app.clone(), app.clone());
                }
            }
        }
    }
    let mut out: Vec<TimelineApp> = apps.into_values().collect();
    out.sort_by(|a, b| {
        (
            std::cmp::Reverse(a.foreground_seconds),
            std::cmp::Reverse(a.active_seconds),
            std::cmp::Reverse(a.keys),
            std::cmp::Reverse(a.clicks),
            a.app.as_str(),
        )
            .cmp(&(
                std::cmp::Reverse(b.foreground_seconds),
                std::cmp::Reverse(b.active_seconds),
                std::cmp::Reverse(b.keys),
                std::cmp::Reverse(b.clicks),
                b.app.as_str(),
            ))
    });
    out
}

fn aggregate_categories(apps: &[TimelineApp]) -> Vec<ReportCategory> {
    let mut totals: BTreeMap<String, (String, String, u64)> = BTreeMap::new();
    for app in apps {
        if app.foreground_seconds == 0 {
            continue;
        }
        let entry = totals
            .entry(app.category.clone())
            .or_insert_with(|| (app.category_name.clone(), app.color.clone(), 0));
        entry.2 = entry.2.saturating_add(app.foreground_seconds);
    }
    let mut categories: Vec<ReportCategory> = totals
        .into_iter()
        .map(|(id, (name, color, seconds))| ReportCategory {
            id,
            name,
            color,
            seconds,
        })
        .collect();
    categories.sort_by(|a, b| {
        (std::cmp::Reverse(a.seconds), a.id.as_str()).cmp(&(
            std::cmp::Reverse(b.seconds),
            b.id.as_str(),
        ))
    });
    categories
}

/// Build a frozen snapshot from precomputed per-day facts. Dates missing from
/// `facts_by_date` are treated as days without data.
pub fn build_period_snapshot(
    window: &PeriodWindow,
    captured_at: &str,
    revision: u32,
    facts_by_date: &BTreeMap<String, crate::timeline::DayFacts>,
) -> Result<PeriodReportSnapshot, String> {
    if revision == 0 {
        return Err("报告快照版本必须从 1 开始".into());
    }
    let range_dates = date_span(window.range_start, window.range_end)?;
    let mut days = Vec::with_capacity(range_dates.len());
    for date in &range_dates {
        let key = format_date(*date);
        let facts = facts_by_date.get(&key);
        days.push(
            facts
                .map(|facts| facts.summary.clone())
                .unwrap_or_else(|| zero_summary(*date)),
        );
    }
    let active_days = days.iter().filter(|day| day.has_data).count() as u32;
    let threshold = window.kind.threshold();
    let kind = window.kind;
    let definitions = period_definitions(kind);
    let base = PeriodReportSnapshot {
        id: format!("{}:{}:r{}", kind.as_str(), window.period_key, revision),
        kind,
        period_key: window.period_key.clone(),
        period_start: format_date(window.period_start),
        period_end: format_date(window.period_end),
        captured_at: captured_at.to_string(),
        reporting_date: format_date(window.reporting_date),
        in_progress: window.in_progress,
        status: "insufficient".into(),
        revision,
        threshold_active_days: threshold,
        active_days,
        range_start: format_date(window.range_start),
        range_end: format_date(window.range_end),
        range_days: window.range_days,
        comparison_start: format_date(window.comparison_start),
        comparison_end: format_date(window.comparison_end),
        summary: None,
        days: Vec::new(),
        apps: Vec::new(),
        categories: Vec::new(),
        comparison: None,
        definitions: definitions.clone(),
        note: String::new(),
    };
    if active_days < threshold {
        return Ok(PeriodReportSnapshot {
            note: format!(
                "本{}统计范围内有 {} 个活跃日，少于生成{}所需的 {} 个活跃日；数据不足，仅保留短笺。",
                kind.unit(),
                active_days,
                kind.label(),
                threshold
            ),
            ..base
        });
    }

    let summary = summarize_days(&days);
    let range_facts: Vec<&crate::timeline::DayFacts> = range_dates
        .iter()
        .filter_map(|date| facts_by_date.get(&format_date(*date)))
        .collect();
    let apps = aggregate_apps(range_facts.iter().copied());
    let categories = aggregate_categories(&apps);

    let comparison_dates = date_span(window.comparison_start, window.comparison_end)?;
    let comparison_days: Vec<DayReportSummary> = comparison_dates
        .iter()
        .map(|date| {
            facts_by_date
                .get(&format_date(*date))
                .map(|facts| facts.summary.clone())
                .unwrap_or_else(|| zero_summary(*date))
        })
        .collect();
    let comparison = PeriodComparison {
        range_start: format_date(window.comparison_start),
        range_end: format_date(window.comparison_end),
        summary: summarize_days(&comparison_days),
    };

    Ok(PeriodReportSnapshot {
        status: "ready".into(),
        summary: Some(summary),
        days,
        apps,
        categories,
        comparison: Some(comparison),
        note: String::new(),
        ..base
    })
}

/// Normalize any date in a week to that week's Monday canonical key.
pub fn normalize_week_start(value: &str) -> Result<String, String> {
    let date = parse_date(value)?;
    Ok(format_date(week_start(date)?))
}

fn validate_decision(decision: &WeeklyReviewDecisionRecord) -> Result<(), String> {
    if decision.id.trim().is_empty() || decision.id.chars().count() > 128 {
        return Err("周回顾决定 ID 无效".into());
    }
    if decision.at.trim().is_empty() || decision.at.chars().count() > 64 {
        return Err("周回顾决定时间无效".into());
    }
    if !matches!(
        decision.step.as_str(),
        "inbox" | "overdue" | "stale" | "load" | "next_week"
    ) {
        return Err(format!("未知的周回顾步骤：{}", decision.step));
    }
    if decision.decision.trim().is_empty() || decision.decision.chars().count() > 100 {
        return Err("周回顾决定内容无效".into());
    }
    if decision.note.chars().count() > MAX_WEEKLY_REVIEW_NOTE_CHARS {
        return Err(format!(
            "周回顾备注过长（最多 {MAX_WEEKLY_REVIEW_NOTE_CHARS} 字）"
        ));
    }
    if decision
        .target_id
        .as_deref()
        .is_some_and(|id| id.chars().count() > 128)
    {
        return Err("周回顾决定目标 ID 过长".into());
    }
    if decision
        .target_title
        .as_deref()
        .is_some_and(|title| title.chars().count() > 500)
    {
        return Err("周回顾决定目标标题过长".into());
    }
    Ok(())
}

fn validate_review(record: &WeeklyReviewRecord) -> Result<(), String> {
    if record.updated_at.trim().is_empty() || record.updated_at.chars().count() > 64 {
        return Err("周回顾更新时间无效".into());
    }
    if record.decisions.len() > MAX_WEEKLY_REVIEW_DECISIONS {
        return Err(format!(
            "周回顾决定过多（最多 {MAX_WEEKLY_REVIEW_DECISIONS} 条）"
        ));
    }
    for decision in &record.decisions {
        validate_decision(decision)?;
    }
    Ok(())
}

fn validate_snapshot(snapshot: &PeriodReportSnapshot) -> Result<(), String> {
    if snapshot.id.trim().is_empty() || snapshot.revision == 0 {
        return Err("报告快照标识或版本无效".into());
    }
    if snapshot.captured_at.trim().is_empty() {
        return Err("报告快照生成时间无效".into());
    }
    parse_date(&snapshot.period_start)?;
    parse_date(&snapshot.period_end)?;
    parse_date(&snapshot.reporting_date)?;
    parse_date(&snapshot.range_start)?;
    parse_date(&snapshot.range_end)?;
    parse_date(&snapshot.comparison_start)?;
    parse_date(&snapshot.comparison_end)?;
    if !matches!(snapshot.status.as_str(), "ready" | "insufficient") {
        return Err(format!("未知的报告状态：{}", snapshot.status));
    }
    if snapshot.status == "ready" && snapshot.summary.is_none() {
        return Err("完整报告快照缺少汇总数据".into());
    }
    if snapshot.status == "insufficient" && snapshot.summary.is_some() {
        return Err("数据不足短笺不应包含汇总数据".into());
    }
    Ok(())
}

/// Validate and normalize a parsed report store; used on load and archive
/// restore. Rejects corrupt or newer-version files instead of overwriting.
pub fn normalize_period_reports_file(
    mut file: PeriodReportsFile,
) -> Result<PeriodReportsFile, String> {
    if file.schema_version == 0 {
        file.schema_version = PERIOD_REPORT_SCHEMA_VERSION;
    }
    if file.schema_version > PERIOD_REPORT_SCHEMA_VERSION {
        return Err(format!(
            "报告存储版本为 v{}，高于本程序支持的 v{}",
            file.schema_version, PERIOD_REPORT_SCHEMA_VERSION
        ));
    }
    if file.schema_version != PERIOD_REPORT_SCHEMA_VERSION {
        return Err(format!("不支持的报告存储版本：v{}", file.schema_version));
    }
    for snapshot in &file.snapshots {
        validate_snapshot(snapshot)?;
    }
    let mut seen_weeks = std::collections::BTreeSet::new();
    for review in &mut file.weekly_reviews {
        let normalized = normalize_week_start(&review.week_start)?;
        if !seen_weeks.insert(normalized.clone()) {
            return Err(format!("报告存储包含重复的周回顾：{normalized}"));
        }
        review.week_start = normalized;
        validate_review(review)?;
    }
    file.weekly_reviews
        .sort_by(|a, b| b.week_start.cmp(&a.week_start));
    Ok(file)
}

pub fn parse_period_reports_text(text: &str) -> Result<PeriodReportsFile, String> {
    let file: PeriodReportsFile = serde_json::from_str(text)
        .map_err(|error| format!("报告存储格式无效：{error}"))?;
    normalize_period_reports_file(file)
}

pub fn normalize_period_reports_text(text: &str) -> Result<String, String> {
    let file = parse_period_reports_text(text)?;
    serde_json::to_string_pretty(&file)
        .map_err(|error| format!("序列化报告存储失败：{error}"))
}

pub fn load_period_reports(data_dir: &Path) -> Result<PeriodReportsFile, String> {
    if data_dir.as_os_str().is_empty() {
        return Ok(PeriodReportsFile::default());
    }
    let path = data_dir.join(PERIOD_REPORTS_FILE);
    match std::fs::read_to_string(&path) {
        Ok(text) => parse_period_reports_text(&text)
            .map_err(|error| format!("读取 {} 失败：{error}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Ok(PeriodReportsFile::default())
        }
        Err(error) => Err(format!("读取 {} 失败：{error}", path.display())),
    }
}

fn write_atomic_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("创建目录 {} 失败：{error}", parent.display()))?;
    }
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp);
    let write = || -> std::io::Result<()> {
        use std::io::Write as _;
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    };
    if let Err(error) = write() {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("写入 {} 失败：{error}", path.display()));
    }
    if let Err(error) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("替换 {} 失败：{error}", path.display()));
    }
    Ok(())
}

pub fn save_period_reports(data_dir: &Path, file: &PeriodReportsFile) -> Result<(), String> {
    if data_dir.as_os_str().is_empty() {
        return Err("未配置数据目录，无法保存报告存储".into());
    }
    let normalized = normalize_period_reports_file(file.clone())?;
    let bytes = serde_json::to_vec_pretty(&normalized)
        .map_err(|error| format!("序列化报告存储失败：{error}"))?;
    write_atomic_file(&data_dir.join(PERIOD_REPORTS_FILE), &bytes)
}

#[cfg(test)]
mod tests;
