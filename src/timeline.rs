//! One-day timeline and deterministic local daily report data.
//!
//! This module is pure aggregation: it never touches SQLite, the clock or the
//! network. Runtime code in `runtime::timeline_api` gathers persisted/pending
//! minute activity, foreground hourly aggregates, precise foreground segments,
//! network daily totals and todo/meeting/session metadata, then calls the
//! builders here. Keeping the builders pure makes the report and timeline
//! deterministic and easy to unit test.
//!
//! The timeline keeps three distinct measurements and never merges them into
//! a single score:
//! * foreground (including idle/inactive time) from hourly aggregates or
//!   precise foreground segments;
//! * input-active time from `minute_activity` masks plus key/click/scroll
//!   counts;
//! * task sessions, which are explicitly declared by the user.

use crate::analytics::Bucket;
use crate::categories::{CategoryDef, BUILTIN_CATEGORIES};
use crate::foreground_time::{ForegroundSegment, HourlyBackupRow};
use crate::meeting::MeetingItem;
use crate::network_monitor::DailyTraffic;
use crate::sessions::TaskSession;
use crate::todo::TodoItem;
use chrono::{DateTime, Datelike, Days, Local, NaiveDate, TimeZone, Timelike};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

pub const GRANULARITY_SEGMENTS: &str = "segments";
pub const GRANULARITY_HOURLY: &str = "hourly";
pub const GRANULARITY_NONE: &str = "none";

/// Builtin category definitions so pure callers/tests can resolve names and
/// colors without opening a category store. Runtime also appends custom ones.
pub fn builtin_categories() -> Vec<CategoryDef> {
    BUILTIN_CATEGORIES
        .iter()
        .enumerate()
        .map(|(index, (id, name, color))| CategoryDef {
            id: (*id).to_string(),
            name: (*name).to_string(),
            color: (*color).to_string(),
            sort_order: index as i64,
            builtin: true,
        })
        .collect()
}

/// Plain data for one local day. Runtime groups range queries into these
/// buckets; tests can construct them directly.
#[derive(Clone, Debug, Default)]
pub struct DaySources {
    pub hourly: Vec<HourlyBackupRow>,
    pub segments: Vec<ForegroundSegment>,
    pub buckets: Vec<Bucket>,
    pub network: Option<DailyTraffic>,
}

pub struct OverviewInputs<'a> {
    pub date: &'a str,
    pub today: &'a DaySources,
    /// Previous seven local dates in chronological order (date-7 .. date-1).
    /// Missing entries are treated as days without data.
    pub previous_seven_days: &'a [(String, DaySources)],
    pub todos: &'a [TodoItem],
    pub meetings: &'a [MeetingItem],
    pub sessions: &'a [TaskSession],
    pub categories: &'a [CategoryDef],
    pub category_of: &'a dyn Fn(&str) -> String,
}

/// One day's summary plus the frozen app/category snapshot used by week and
/// month reports. Period aggregation sums these day facts without touching a
/// store itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DayFacts {
    pub summary: DayReportSummary,
    pub apps: Vec<TimelineApp>,
    pub categories: Vec<ReportCategory>,
}

pub struct DayFactsInputs<'a> {
    pub date: &'a str,
    pub sources: &'a DaySources,
    pub todos: &'a [TodoItem],
    pub meetings: &'a [MeetingItem],
    pub sessions: &'a [TaskSession],
    pub categories: &'a [CategoryDef],
    pub category_of: &'a dyn Fn(&str) -> String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineHourly {
    pub hour: u8,
    pub app: String,
    pub seconds: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineSegment {
    pub start_secs: i64,
    pub end_secs: i64,
    pub app: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineApp {
    pub app: String,
    pub category: String,
    pub category_name: String,
    pub color: String,
    /// 前台（含无操作） (foreground wall time, including no input).
    pub foreground_seconds: u64,
    /// 输入活跃 seconds from minute activity masks.
    pub active_seconds: u64,
    pub keys: u64,
    pub clicks: u64,
    pub scrolls: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineMinute {
    pub minute_of_day: u16,
    pub keys: u64,
    pub clicks: u64,
    pub scrolls: u64,
    pub active_seconds: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DayMeeting {
    pub id: String,
    pub title: String,
    /// Local wall-clock `HH:MM`.
    pub start_time: String,
    pub duration_minutes: u32,
    pub start_minute: u16,
    pub end_minute: u16,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineTodoMarker {
    pub id: String,
    pub title: String,
    /// `planned` (all-day marker) | `due` | `done`.
    pub kind: String,
    /// Minute of day when the item has a clock time; None for all-day marks.
    pub minute_of_day: Option<u16>,
    pub done: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DaySessionSpan {
    pub id: String,
    pub todo_id: String,
    pub title: Option<String>,
    pub status: String,
    pub source: String,
    /// Clipped to the local day, unix seconds.
    pub start_secs: i64,
    pub end_secs: i64,
    pub start_minute: u16,
    pub end_minute: u16,
    /// Clipped wall-clock span in seconds (declared session time, not input
    /// active time).
    pub seconds: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DayTimeline {
    pub date: String,
    /// `segments` | `hourly` | `none`.
    pub granularity: String,
    /// True when only hourly aggregates exist: old/imported/restored days
    /// never pretend to have precise foreground sessions.
    pub aggregate_only: bool,
    pub day_start_secs: i64,
    pub day_end_secs: i64,
    pub foreground_seconds: u64,
    pub input_active_seconds: u64,
    pub hourly: Vec<TimelineHourly>,
    /// Only populated when `granularity == "segments"` and totals match.
    pub segments: Vec<TimelineSegment>,
    pub apps: Vec<TimelineApp>,
    pub minutes: Vec<TimelineMinute>,
    pub meetings: Vec<DayMeeting>,
    pub todos: Vec<TimelineTodoMarker>,
    pub sessions: Vec<DaySessionSpan>,
    pub has_data: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportNetwork {
    pub date: String,
    pub up_bytes: u64,
    pub down_bytes: u64,
    pub has_data: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportCategory {
    pub id: String,
    pub name: String,
    pub color: String,
    pub seconds: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportTodo {
    pub id: String,
    pub title: String,
    pub done: bool,
    pub due_time: Option<String>,
    pub done_time: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DayReportSummary {
    pub date: String,
    pub keys: u64,
    pub clicks: u64,
    pub scrolls: u64,
    pub input_active_seconds: u64,
    pub foreground_seconds: u64,
    /// Clipped wall-clock time of declared task sessions.
    pub session_seconds: u64,
    pub planned_todo_count: u32,
    pub completed_todo_count: u32,
    pub meeting_count: u32,
    pub network_up_bytes: u64,
    pub network_down_bytes: u64,
    pub has_data: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DailyReportData {
    pub date: String,
    pub summary: DayReportSummary,
    /// Seven previous days, oldest first.
    pub previous_seven_days: Vec<DayReportSummary>,
    /// Same weekday last week (date-7) only when that day has data.
    pub last_week_same_day: Option<DayReportSummary>,
    pub apps: Vec<TimelineApp>,
    pub categories: Vec<ReportCategory>,
    pub planned_todos: Vec<ReportTodo>,
    pub completed_todos: Vec<ReportTodo>,
    pub meetings: Vec<DayMeeting>,
    pub sessions: Vec<DaySessionSpan>,
    pub network: ReportNetwork,
    pub has_any_data: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DayOverview {
    pub timeline: DayTimeline,
    pub report: DailyReportData,
}

fn parse_date(date: &str) -> Result<NaiveDate, String> {
    flowdesk_common::date::parse_canonical_date(date)
        .ok_or_else(|| "日期格式应为 YYYY-MM-DD".to_string())
}

fn local_midnight_secs(date: NaiveDate) -> Option<i64> {
    let naive = date.and_hms_opt(0, 0, 0)?;
    Local
        .from_local_datetime(&naive)
        .earliest()
        .or_else(|| Local.from_local_datetime(&naive).latest())
        .map(|value| value.timestamp())
}

/// Local `[start, end)` unix-second bounds for one canonical date.
pub fn day_bounds_secs(date: &str) -> Result<(i64, i64), String> {
    let parsed = parse_date(date)?;
    let next = parsed
        .succ_opt()
        .ok_or_else(|| "日期超出支持范围".to_string())?;
    let start = local_midnight_secs(parsed).ok_or_else(|| "无法解析本地日期".to_string())?;
    let end = local_midnight_secs(next).ok_or_else(|| "无法解析本地日期".to_string())?;
    if end <= start {
        return Err("本地日期范围无效".into());
    }
    Ok((start, end))
}

/// The seven previous local dates (oldest first) used for the daily report
/// baseline and last-week comparison.
pub fn report_dates(date: &str) -> Result<Vec<String>, String> {
    let parsed = parse_date(date)?;
    let mut dates = Vec::with_capacity(7);
    for offset in (1..=7).rev() {
        let day = parsed
            .checked_sub_days(Days::new(offset))
            .ok_or_else(|| "日期超出支持范围".to_string())?;
        if !(1..=9999).contains(&day.year()) {
            return Err("日期超出支持范围".into());
        }
        dates.push(day.format("%Y-%m-%d").to_string());
    }
    Ok(dates)
}

fn parse_hhmm(value: &str) -> Option<u16> {
    let value = value.trim();
    let bytes = value.as_bytes();
    if bytes.len() != 5 || bytes[2] != b':' || !bytes[0..2].iter().all(u8::is_ascii_digit)
        || !bytes[3..5].iter().all(u8::is_ascii_digit)
    {
        return None;
    }
    let hour = value[0..2].parse::<u16>().ok()?;
    let minute = value[3..5].parse::<u16>().ok()?;
    (hour < 24 && minute < 60).then_some(hour * 60 + minute)
}

fn format_minute(minute: u16) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

/// Parse an RFC3339 `done_at` into the local calendar date and minute of day.
fn done_at_local(value: &str) -> Option<(String, u16)> {
    let parsed = DateTime::parse_from_rfc3339(value).ok()?;
    let local = parsed.with_timezone(&Local);
    Some((
        local.date_naive().format("%Y-%m-%d").to_string(),
        (local.hour() as u16) * 60 + local.minute() as u16,
    ))
}

struct CategoryInfo {
    id: String,
    name: String,
    color: String,
}

fn category_info(categories: &[CategoryDef], id: &str) -> CategoryInfo {
    if let Some(def) = categories.iter().find(|def| def.id == id) {
        return CategoryInfo {
            id: def.id.clone(),
            name: def.name.clone(),
            color: def.color.clone(),
        };
    }
    if let Some(def) = categories.iter().find(|def| def.id == "other") {
        return CategoryInfo {
            id: def.id.clone(),
            name: def.name.clone(),
            color: def.color.clone(),
        };
    }
    CategoryInfo {
        id: "other".into(),
        name: "其它".into(),
        color: "#94a3b8".into(),
    }
}

fn clipped_segments(
    bounds: (i64, i64),
    segments: &[ForegroundSegment],
) -> Vec<TimelineSegment> {
    let (day_start, day_end) = bounds;
    let mut out: Vec<TimelineSegment> = segments
        .iter()
        .filter_map(|segment| {
            let start = segment.start_secs.max(day_start);
            let end = segment.end_secs.min(day_end);
            (end > start && !segment.app.trim().is_empty()).then(|| TimelineSegment {
                start_secs: start,
                end_secs: end,
                app: segment.app.clone(),
            })
        })
        .collect();
    out.sort_by(|a, b| {
        (a.start_secs, a.end_secs, a.app.as_str()).cmp(&(b.start_secs, b.end_secs, b.app.as_str()))
    });
    out
}

struct ActivityStats {
    keys: u64,
    clicks: u64,
    scrolls: u64,
    active_seconds: u64,
    per_app: HashMap<String, (u64, u64, u64, u64)>,
    minutes: Vec<TimelineMinute>,
}

fn collect_activity(date: &str, bounds: (i64, i64), buckets: &[Bucket]) -> ActivityStats {
    let (day_start, day_end) = bounds;
    let mut per_minute: BTreeMap<i64, (u64, u64, u64, u64)> = BTreeMap::new();
    let mut per_app: HashMap<String, (u64, u64, u64, u64)> = HashMap::new();
    for bucket in buckets {
        if bucket.date != date {
            continue;
        }
        if bucket.keys == 0
            && bucket.clicks == 0
            && bucket.scrolls == 0
            && bucket.active_mask == 0
        {
            continue;
        }
        let entry = per_minute.entry(bucket.minute).or_insert((0, 0, 0, 0));
        entry.0 = entry.0.saturating_add(bucket.keys);
        entry.1 = entry.1.saturating_add(bucket.clicks);
        entry.2 = entry.2.saturating_add(bucket.scrolls);
        entry.3 |= bucket.active_mask;
        let app_entry = per_app.entry(bucket.app.clone()).or_insert((0, 0, 0, 0));
        app_entry.0 = app_entry.0.saturating_add(bucket.keys);
        app_entry.1 = app_entry.1.saturating_add(bucket.clicks);
        app_entry.2 = app_entry.2.saturating_add(bucket.scrolls);
        app_entry.3 = app_entry
            .3
            .saturating_add(bucket.active_mask.count_ones() as u64);
    }
    let mut keys = 0u64;
    let mut clicks = 0u64;
    let mut scrolls = 0u64;
    let mut active_seconds = 0u64;
    let mut minutes = Vec::with_capacity(per_minute.len());
    for (minute, (k, c, s, mask)) in per_minute {
        let active = mask.count_ones() as u64;
        keys = keys.saturating_add(k);
        clicks = clicks.saturating_add(c);
        scrolls = scrolls.saturating_add(s);
        active_seconds = active_seconds.saturating_add(active);
        // `Bucket.minute` is the epoch-second start of the minute.
        let secs = minute;
        if secs < day_start || secs >= day_end {
            continue;
        }
        let minute_of_day = ((secs - day_start) / 60).clamp(0, 1439) as u16;
        minutes.push(TimelineMinute {
            minute_of_day,
            keys: k,
            clicks: c,
            scrolls: s,
            active_seconds: active,
        });
    }
    minutes.sort_by_key(|minute| minute.minute_of_day);
    ActivityStats {
        keys,
        clicks,
        scrolls,
        active_seconds,
        per_app,
        minutes,
    }
}

fn meeting_occurrences(meetings: &[MeetingItem], date: &str) -> Vec<DayMeeting> {
    let mut out: Vec<DayMeeting> = meetings
        .iter()
        .filter(|meeting| meeting.occurs_on(date))
        .filter_map(|meeting| {
            let start_minute = parse_hhmm(&meeting.start_time)?;
            let end_minute = (start_minute as u32 + meeting.duration_minutes.max(1)).min(1440) as u16;
            Some(DayMeeting {
                id: meeting.id.clone(),
                title: meeting.title.clone(),
                start_time: format_minute(start_minute),
                duration_minutes: meeting.duration_minutes,
                start_minute,
                end_minute,
            })
        })
        .collect();
    out.sort_by(|a, b| {
        (a.start_minute, a.end_minute, a.title.as_str(), a.id.as_str()).cmp(&(
            b.start_minute,
            b.end_minute,
            b.title.as_str(),
            b.id.as_str(),
        ))
    });
    out
}

fn todo_markers(todos: &[TodoItem], date: &str) -> Vec<TimelineTodoMarker> {
    let mut out = Vec::new();
    for item in todos.iter().filter(|item| !item.archived) {
        if item.planned_date.as_deref() == Some(date) {
            out.push(TimelineTodoMarker {
                id: item.id.clone(),
                title: item.title.clone(),
                kind: "planned".into(),
                minute_of_day: None,
                done: item.done,
            });
        }
        if item.due_date.as_deref() == Some(date) {
            out.push(TimelineTodoMarker {
                id: item.id.clone(),
                title: item.title.clone(),
                kind: "due".into(),
                minute_of_day: item.due_time.as_deref().and_then(parse_hhmm),
                done: item.done,
            });
        }
        if item.done {
            if let Some(done_at) = item.done_at.as_deref() {
                if let Some((done_date, minute)) = done_at_local(done_at) {
                    if done_date == date {
                        out.push(TimelineTodoMarker {
                            id: item.id.clone(),
                            title: item.title.clone(),
                            kind: "done".into(),
                            minute_of_day: Some(minute),
                            done: true,
                        });
                    }
                }
            }
        }
    }
    let kind_rank = |kind: &str| match kind {
        "planned" => 0u8,
        "due" => 1,
        _ => 2,
    };
    out.sort_by(|a, b| {
        (
            a.minute_of_day.unwrap_or(1441),
            kind_rank(&a.kind),
            a.title.as_str(),
            a.id.as_str(),
        )
            .cmp(&(
                b.minute_of_day.unwrap_or(1441),
                kind_rank(&b.kind),
                b.title.as_str(),
                b.id.as_str(),
            ))
    });
    out
}

fn planned_todos(todos: &[TodoItem], date: &str) -> Vec<ReportTodo> {
    let mut out: Vec<ReportTodo> = todos
        .iter()
        .filter(|item| !item.archived && item.planned_date.as_deref() == Some(date))
        .map(|item| {
            let done_time = if item.done {
                item.done_at
                    .as_deref()
                    .and_then(done_at_local)
                    .filter(|(done_date, _)| done_date == date)
                    .map(|(_, minute)| format_minute(minute))
            } else {
                None
            };
            ReportTodo {
                id: item.id.clone(),
                title: item.title.clone(),
                done: item.done,
                due_time: if item.due_date.as_deref() == Some(date) {
                    item.due_time.clone()
                } else {
                    None
                },
                done_time,
            }
        })
        .collect();
    out.sort_by(|a, b| (a.done, a.title.as_str(), a.id.as_str()).cmp(&(b.done, b.title.as_str(), b.id.as_str())));
    out
}

fn completed_todos(todos: &[TodoItem], date: &str) -> Vec<ReportTodo> {
    let mut out: Vec<ReportTodo> = todos
        .iter()
        .filter(|item| !item.archived && item.done)
        .filter_map(|item| {
            let (done_date, minute) = item.done_at.as_deref().and_then(done_at_local)?;
            (done_date == date).then(|| ReportTodo {
                id: item.id.clone(),
                title: item.title.clone(),
                done: true,
                due_time: if item.due_date.as_deref() == Some(date) {
                    item.due_time.clone()
                } else {
                    None
                },
                done_time: Some(format_minute(minute)),
            })
        })
        .collect();
    out.sort_by(|a, b| {
        (
            a.done_time.as_deref().unwrap_or(""),
            a.title.as_str(),
            a.id.as_str(),
        )
            .cmp(&(
                b.done_time.as_deref().unwrap_or(""),
                b.title.as_str(),
                b.id.as_str(),
            ))
    });
    out
}

fn clip_sessions(
    bounds: (i64, i64),
    sessions: &[TaskSession],
    todos: &[TodoItem],
) -> Vec<DaySessionSpan> {
    let (day_start, day_end) = bounds;
    let titles: HashMap<&str, &str> = todos
        .iter()
        .map(|item| (item.id.as_str(), item.title.as_str()))
        .collect();
    let mut out = Vec::new();
    for session in sessions {
        let raw_start = session.started_at_ms.div_euclid(1000);
        let raw_end = session
            .ended_at_ms
            .unwrap_or(session.computed_at_ms)
            .div_euclid(1000)
            .max(raw_start);
        let start = raw_start.max(day_start);
        let end = raw_end.min(day_end);
        if end <= start {
            continue;
        }
        let start_minute = ((start - day_start) / 60).clamp(0, 1439) as u16;
        let end_minute = (((end - day_start) + 59) / 60).clamp(0, 1440) as u16;
        out.push(DaySessionSpan {
            id: session.id.clone(),
            todo_id: session.todo_id.clone(),
            title: titles.get(session.todo_id.as_str()).map(|title| (*title).to_string()),
            status: session.status.clone(),
            source: session.source.clone(),
            start_secs: start,
            end_secs: end,
            start_minute,
            end_minute,
            seconds: end - start,
        });
    }
    out.sort_by(|a, b| {
        (a.start_secs, a.end_secs, a.id.as_str()).cmp(&(b.start_secs, b.end_secs, b.id.as_str()))
    });
    out
}

fn report_network(date: &str, network: Option<&DailyTraffic>) -> ReportNetwork {
    match network {
        Some(row) if row.date == date => ReportNetwork {
            date: date.to_string(),
            up_bytes: row.up_bytes,
            down_bytes: row.down_bytes,
            has_data: row.up_bytes > 0 || row.down_bytes > 0,
        },
        _ => ReportNetwork {
            date: date.to_string(),
            up_bytes: 0,
            down_bytes: 0,
            has_data: false,
        },
    }
}

fn build_timeline(
    date: &str,
    bounds: (i64, i64),
    sources: &DaySources,
    todos: &[TodoItem],
    meetings: &[MeetingItem],
    sessions: &[TaskSession],
    categories: &[CategoryDef],
    category_of: &dyn Fn(&str) -> String,
) -> DayTimeline {
    let mut hourly: Vec<TimelineHourly> = sources
        .hourly
        .iter()
        .filter(|row| row.date == date && row.seconds > 0)
        .map(|row| TimelineHourly {
            hour: row.hour,
            app: row.app.clone(),
            seconds: row.seconds,
        })
        .collect();
    hourly.sort_by(|a, b| (a.hour, a.app.as_str()).cmp(&(b.hour, b.app.as_str())));
    let hourly_total: u64 = hourly.iter().map(|row| row.seconds).fold(0u64, u64::saturating_add);

    let valid_segments = clipped_segments(bounds, &sources.segments);
    let segment_total: u64 = valid_segments
        .iter()
        .map(|segment| (segment.end_secs - segment.start_secs).max(0) as u64)
        .fold(0u64, u64::saturating_add);
    let granularity = if segment_total > 0 && (hourly_total == 0 || segment_total == hourly_total) {
        GRANULARITY_SEGMENTS
    } else if hourly_total > 0 {
        GRANULARITY_HOURLY
    } else {
        GRANULARITY_NONE
    };
    let aggregate_only = granularity == GRANULARITY_HOURLY;
    let foreground_seconds = if hourly_total > 0 {
        hourly_total
    } else {
        segment_total
    };

    let activity = collect_activity(date, bounds, &sources.buckets);

    let mut foreground_by_app: HashMap<String, u64> = HashMap::new();
    if hourly_total > 0 {
        for row in &hourly {
            *foreground_by_app.entry(row.app.clone()).or_insert(0) += row.seconds;
        }
    } else if segment_total > 0 {
        for segment in &valid_segments {
            *foreground_by_app.entry(segment.app.clone()).or_insert(0) +=
                (segment.end_secs - segment.start_secs) as u64;
        }
    }

    let mut app_names: Vec<String> = foreground_by_app
        .keys()
        .chain(activity.per_app.keys())
        .cloned()
        .collect();
    app_names.sort();
    app_names.dedup();
    let mut apps: Vec<TimelineApp> = app_names
        .into_iter()
        .map(|app| {
            let category_id = category_of(&app);
            let info = category_info(categories, &category_id);
            let (keys, clicks, scrolls, active_seconds) = activity
                .per_app
                .get(&app)
                .copied()
                .unwrap_or((0, 0, 0, 0));
            TimelineApp {
                foreground_seconds: foreground_by_app.get(&app).copied().unwrap_or(0),
                app,
                category: info.id,
                category_name: info.name,
                color: info.color,
                active_seconds,
                keys,
                clicks,
                scrolls,
            }
        })
        .collect();
    apps.sort_by(|a, b| {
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

    let meetings_out = meeting_occurrences(meetings, date);
    let markers = todo_markers(todos, date);
    let session_spans = clip_sessions(bounds, sessions, todos);
    let has_data = foreground_seconds > 0
        || activity.keys > 0
        || activity.clicks > 0
        || activity.scrolls > 0
        || activity.active_seconds > 0
        || !activity.minutes.is_empty()
        || !meetings_out.is_empty()
        || !markers.is_empty()
        || !session_spans.is_empty();

    DayTimeline {
        date: date.to_string(),
        granularity: granularity.to_string(),
        aggregate_only,
        day_start_secs: bounds.0,
        day_end_secs: bounds.1,
        foreground_seconds,
        input_active_seconds: activity.active_seconds,
        hourly,
        segments: if granularity == GRANULARITY_SEGMENTS {
            valid_segments
        } else {
            Vec::new()
        },
        apps,
        minutes: activity.minutes,
        meetings: meetings_out,
        todos: markers,
        sessions: session_spans,
        has_data,
    }
}

fn build_summary(
    date: &str,
    sources: &DaySources,
    todos: &[TodoItem],
    meetings: &[MeetingItem],
    sessions: &[TaskSession],
) -> Result<DayReportSummary, String> {
    let bounds = day_bounds_secs(date)?;
    let hourly_total: u64 = sources
        .hourly
        .iter()
        .filter(|row| row.date == date && row.seconds > 0)
        .map(|row| row.seconds)
        .fold(0u64, u64::saturating_add);
    let segment_total: u64 = clipped_segments(bounds, &sources.segments)
        .iter()
        .map(|segment| (segment.end_secs - segment.start_secs).max(0) as u64)
        .fold(0u64, u64::saturating_add);
    let foreground_seconds = if hourly_total > 0 {
        hourly_total
    } else {
        segment_total
    };
    let activity = collect_activity(date, bounds, &sources.buckets);
    let session_seconds: u64 = clip_sessions(bounds, sessions, todos)
        .iter()
        .map(|span| span.seconds.max(0) as u64)
        .fold(0u64, u64::saturating_add);
    let planned_todo_count = todos
        .iter()
        .filter(|item| !item.archived && item.planned_date.as_deref() == Some(date))
        .count() as u32;
    let completed_todo_count = completed_todos(todos, date).len() as u32;
    let meeting_count = meetings
        .iter()
        .filter(|meeting| meeting.occurs_on(date))
        .count() as u32;
    let network = report_network(date, sources.network.as_ref());
    let has_data = foreground_seconds > 0
        || activity.keys > 0
        || activity.clicks > 0
        || activity.scrolls > 0
        || activity.active_seconds > 0
        || session_seconds > 0
        || planned_todo_count > 0
        || completed_todo_count > 0
        || meeting_count > 0
        || network.has_data;
    Ok(DayReportSummary {
        date: date.to_string(),
        keys: activity.keys,
        clicks: activity.clicks,
        scrolls: activity.scrolls,
        input_active_seconds: activity.active_seconds,
        foreground_seconds,
        session_seconds,
        planned_todo_count,
        completed_todo_count,
        meeting_count,
        network_up_bytes: network.up_bytes,
        network_down_bytes: network.down_bytes,
        has_data,
    })
}


fn summarize_categories(apps: &[TimelineApp]) -> Vec<ReportCategory> {
    let mut category_totals: BTreeMap<String, (String, String, u64)> = BTreeMap::new();
    for app in apps {
        if app.foreground_seconds == 0 {
            continue;
        }
        let entry = category_totals
            .entry(app.category.clone())
            .or_insert_with(|| (app.category_name.clone(), app.color.clone(), 0));
        entry.2 = entry.2.saturating_add(app.foreground_seconds);
    }
    let mut categories: Vec<ReportCategory> = category_totals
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

/// Build one day's summary and frozen app/category facts for period reports.
pub fn build_day_facts(inputs: &DayFactsInputs<'_>) -> Result<DayFacts, String> {
    let date = inputs.date;
    let bounds = day_bounds_secs(date)?;
    let timeline = build_timeline(
        date,
        bounds,
        inputs.sources,
        inputs.todos,
        inputs.meetings,
        inputs.sessions,
        inputs.categories,
        inputs.category_of,
    );
    let summary = build_summary(
        date,
        inputs.sources,
        inputs.todos,
        inputs.meetings,
        inputs.sessions,
    )?;
    let categories = summarize_categories(&timeline.apps);
    Ok(DayFacts {
        summary,
        apps: timeline.apps,
        categories,
    })
}

/// Build both the day timeline and the deterministic daily report data.
pub fn build_day_overview(inputs: &OverviewInputs<'_>) -> Result<DayOverview, String> {
    let date = inputs.date;
    let bounds = day_bounds_secs(date)?;
    let previous_dates = report_dates(date)?;
    let timeline = build_timeline(
        date,
        bounds,
        inputs.today,
        inputs.todos,
        inputs.meetings,
        inputs.sessions,
        inputs.categories,
        inputs.category_of,
    );
    let summary = build_summary(
        date,
        inputs.today,
        inputs.todos,
        inputs.meetings,
        inputs.sessions,
    )?;

    let empty = DaySources::default();
    let mut previous_seven_days = Vec::with_capacity(previous_dates.len());
    for previous_date in &previous_dates {
        let sources = inputs
            .previous_seven_days
            .iter()
            .find(|(day, _)| day == previous_date)
            .map(|(_, sources)| sources)
            .unwrap_or(&empty);
        previous_seven_days.push(build_summary(
            previous_date,
            sources,
            inputs.todos,
            inputs.meetings,
            inputs.sessions,
        )?);
    }
    let last_week_same_day = previous_dates
        .first()
        .and_then(|first| previous_seven_days.iter().find(|summary| &summary.date == first))
        .filter(|summary| summary.has_data)
        .cloned();

    let categories = summarize_categories(&timeline.apps);
    let network = report_network(date, inputs.today.network.as_ref());
    let planned = planned_todos(inputs.todos, date);
    let completed = completed_todos(inputs.todos, date);
    let has_any_data = summary.has_data;

    Ok(DayOverview {
        timeline: timeline.clone(),
        report: DailyReportData {
            date: date.to_string(),
            summary,
            previous_seven_days,
            last_week_same_day,
            apps: timeline.apps,
            categories,
            planned_todos: planned,
            completed_todos: completed,
            meetings: timeline.meetings,
            sessions: timeline.sessions,
            network,
            has_any_data,
        },
    })
}

#[cfg(test)]
mod tests;
