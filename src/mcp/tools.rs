use super::snapshot::Snapshot;
use super::{McpError, MAX_RANGE_DAYS, MAX_TOP_N};
use crate::analytics::{self, Bucket};
use crate::categories::CategoryDef;
use crate::foreground_time::UsageBackupRow;
use crate::meeting::MeetingItem;
use crate::timeline::{self, DaySources, OverviewInputs, TimelineApp};
use crate::todo::{TodoItem, TODO_SCHEMA_VERSION};
use crate::meeting::MEETING_SCHEMA_VERSION;
use chrono::{Datelike, Days, Local, NaiveDate};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const DEFAULT_TOP_N: usize = 5;
const DEFAULT_TIMELINE_TOP_N: usize = 10;
const PRIVACY_NOTE: &str = "FlowDesk 自身不联网，但 MCP 客户端可能把工具结果发给模型提供方。";

#[derive(Clone, Copy, Debug)]
pub struct ToolClock {
    pub today: NaiveDate,
    pub now_ms: i64,
}

impl ToolClock {
    pub fn from_now() -> Self {
        let now = Local::now();
        Self {
            today: now.date_naive(),
            now_ms: now.timestamp_millis(),
        }
    }
}

pub fn definitions() -> Vec<Value> {
    let top_n_property = json!({
        "type": "integer",
        "minimum": 1,
        "maximum": MAX_TOP_N,
        "description": "排名前 N 的应用与分类数量（1–20）。"
    });
    let date_property = json!({
        "type": "string",
        "description": "本地日期 YYYY-MM-DD，省略时使用今天。"
    });
    let annotations = |title: &str| {
        json!({
            "title": title,
            "readOnlyHint": true,
            "destructiveHint": false,
            "idempotentHint": true,
            "openWorldHint": false
        })
    };
    vec![
        json!({
            "name": "get_day_summary",
            "title": "单日聚合摘要",
            "description": "读取指定本地日期的输入总量、前台应用与分类、网络流量、待办与会议计数。缺失的采集域返回 no_data 与 unknown_seconds，不把 0 当作结论；不返回标题或窗口标题。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "date": date_property,
                    "top_n": top_n_property
                },
                "additionalProperties": false
            },
            "annotations": annotations("单日聚合摘要")
        }),
        json!({
            "name": "get_range_summary",
            "title": "日期范围聚合与上一周期对比",
            "description": "读取起止日期（含端点，最多 92 天）的聚合统计与覆盖缺口，并与上一等长周期对比；任一周期覆盖不完整时不给出对比结论。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "start": {
                        "type": "string",
                        "description": "开始本地日期 YYYY-MM-DD。"
                    },
                    "end": {
                        "type": "string",
                        "description": "结束本地日期 YYYY-MM-DD（含端点）。"
                    },
                    "top_n": top_n_property
                },
                "required": ["start", "end"],
                "additionalProperties": false
            },
            "annotations": annotations("日期范围聚合与上一周期对比")
        }),
        json!({
            "name": "get_timeline_summary",
            "title": "单日时间线聚合",
            "description": "读取指定本地日期按小时与应用聚合的前台、活跃输入和分类数据。仅返回聚合计时与计数，不返回窗口标题；缺失的采集域使用 null 与 no_data。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "date": date_property,
                    "top_n": json!({
                        "type": "integer",
                        "minimum": 1,
                        "maximum": MAX_TOP_N,
                        "description": "返回的应用数量（1–20），默认 10。"
                    })
                },
                "additionalProperties": false
            },
            "annotations": annotations("单日时间线聚合")
        }),
        json!({
            "name": "get_todo_review_context",
            "title": "待办周回顾上下文",
            "description": "读取对应自然周所需的完成、逾期、计划、未动（stale）、收件箱与下周重点统计，以及按天汇总的预估/实际任务时长。不返回待办标题、备注、进展文本或标签。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "date": date_property
                },
                "additionalProperties": false
            },
            "annotations": annotations("待办周回顾上下文")
        }),
        json!({
            "name": "get_data_inventory",
            "title": "本地数据清单与缺口",
            "description": "列出可用日期范围、各数据模块的结构版本、缺失日期与聚合降级原因、归档和被忽略应用数量（仅计数）以及数据新鲜度。",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            },
            "annotations": annotations("本地数据清单与缺口")
        }),
    ]
}

fn invalid(message: impl Into<String>) -> McpError {
    McpError::invalid_params(message)
}

fn args_map<'a>(
    args: &'a Value,
    allowed: &[&str],
) -> Result<&'a Map<String, Value>, McpError> {
    let map = args
        .as_object()
        .ok_or_else(|| invalid("工具参数必须是 JSON 对象"))?;
    for key in map.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(invalid(format!("未知参数：{key}")));
        }
    }
    Ok(map)
}

fn parse_date_value(value: &str) -> Option<NaiveDate> {
    flowdesk_common::date::parse_canonical_date(value)
}

fn format_date(date: NaiveDate) -> String {
    date.format("%Y-%m-%d").to_string()
}

fn optional_date_arg(map: &Map<String, Value>, key: &str) -> Result<Option<NaiveDate>, McpError> {
    let Some(value) = map.get(key) else {
        return Ok(None);
    };
    let text = value
        .as_str()
        .ok_or_else(|| invalid(format!("{key} 必须是 YYYY-MM-DD 日期字符串")))?;
    parse_date_value(text)
        .map(Some)
        .ok_or_else(|| invalid(format!("{key} 必须是有效的 YYYY-MM-DD 日期")))
}

fn required_date_arg(map: &Map<String, Value>, key: &str) -> Result<NaiveDate, McpError> {
    optional_date_arg(map, key)?
        .ok_or_else(|| invalid(format!("缺少必填参数 {key}")))
}

fn top_n_arg(map: &Map<String, Value>, default: usize) -> Result<usize, McpError> {
    let Some(value) = map.get("top_n") else {
        return Ok(default);
    };
    let raw = value
        .as_u64()
        .ok_or_else(|| invalid(format!("top_n 必须是 1–{MAX_TOP_N} 的整数")))?;
    if raw == 0 || raw > MAX_TOP_N as u64 {
        return Err(invalid(format!("top_n 必须是 1–{MAX_TOP_N} 的整数")));
    }
    Ok(raw as usize)
}

fn optional_number(ok: bool, value: u64) -> Value {
    if ok {
        json!(value)
    } else {
        Value::Null
    }
}

fn day_span_secs(date: &str) -> u64 {
    timeline::day_bounds_secs(date)
        .map(|(start, end)| (end - start).max(0) as u64)
        .unwrap_or(86_400)
}

fn date_range_days(start: NaiveDate, end: NaiveDate) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = start;
    while current <= end {
        out.push(format_date(current));
        current = match current.succ_opt() {
            Some(next) => next,
            None => break,
        };
    }
    out
}

fn compress_date_ranges(dates: &BTreeSet<String>) -> Vec<Value> {
    let mut out = Vec::new();
    let mut iter = dates
        .iter()
        .filter_map(|raw| parse_date_value(raw).map(|date| (raw.clone(), date)));
    let Some((mut first_raw, mut last_date)) = iter.next() else {
        return out;
    };
    let mut last_raw = first_raw.clone();
    for (raw, date) in iter {
        if last_date.succ_opt() == Some(date) {
            last_date = date;
            last_raw = raw;
        } else {
            out.push(json!({"start": first_raw, "end": last_raw}));
            first_raw = raw.clone();
            last_raw = raw;
            last_date = date;
        }
    }
    out.push(json!({"start": first_raw, "end": last_raw}));
    out
}

fn complement_date_ranges(
    covered: &BTreeSet<String>,
    span_start: NaiveDate,
    span_end: NaiveDate,
) -> Vec<Value> {
    let mut out = Vec::new();
    let mut cursor = Some(span_start);
    for raw in covered {
        let Some(date) = parse_date_value(raw) else {
            continue;
        };
        if date < span_start || date > span_end {
            continue;
        }
        if let Some(start) = cursor {
            if date > start {
                if let Some(end) = date.pred_opt() {
                    out.push(json!({
                        "start": format_date(start),
                        "end": format_date(end)
                    }));
                }
            }
        }
        cursor = date.succ_opt();
        if cursor.is_none() {
            break;
        }
    }
    if let Some(start) = cursor {
        if start <= span_end {
            out.push(json!({
                "start": format_date(start),
                "end": format_date(span_end)
            }));
        }
    }
    out
}

#[derive(Clone, Copy, Default)]
struct AppInput {
    keys: u64,
    clicks: u64,
    scrolls: u64,
    active_seconds: u64,
}

#[derive(Default, Clone)]
struct InputAgg {
    keys: u64,
    clicks: u64,
    scrolls: u64,
    active_seconds: u64,
    per_app: BTreeMap<String, AppInput>,
    covered_dates: BTreeSet<String>,
}

fn aggregate_input(buckets: &[Bucket]) -> InputAgg {
    let mut agg = InputAgg::default();
    let mut minute_masks: BTreeMap<i64, u64> = BTreeMap::new();
    for bucket in buckets {
        if bucket.keys == 0
            && bucket.clicks == 0
            && bucket.scrolls == 0
            && bucket.active_mask == 0
        {
            continue;
        }
        agg.covered_dates.insert(bucket.date.clone());
        *minute_masks.entry(bucket.minute).or_insert(0) |= bucket.active_mask;
        agg.keys = agg.keys.saturating_add(bucket.keys);
        agg.clicks = agg.clicks.saturating_add(bucket.clicks);
        agg.scrolls = agg.scrolls.saturating_add(bucket.scrolls);
        let app = agg.per_app.entry(bucket.app.clone()).or_default();
        app.keys = app.keys.saturating_add(bucket.keys);
        app.clicks = app.clicks.saturating_add(bucket.clicks);
        app.scrolls = app.scrolls.saturating_add(bucket.scrolls);
        app.active_seconds = app
            .active_seconds
            .saturating_add(u64::from(bucket.active_mask.count_ones()));
    }
    for mask in minute_masks.values() {
        agg.active_seconds = agg
            .active_seconds
            .saturating_add(u64::from(mask.count_ones()));
    }
    agg
}

#[derive(Default, Clone)]
struct ForegroundAgg {
    seconds: u64,
    by_app: BTreeMap<String, u64>,
    covered_dates: BTreeSet<String>,
}

fn aggregate_foreground(rows: &[UsageBackupRow]) -> ForegroundAgg {
    let mut agg = ForegroundAgg::default();
    for row in rows {
        if row.seconds == 0 {
            continue;
        }
        agg.seconds = agg.seconds.saturating_add(row.seconds);
        let entry = agg.by_app.entry(row.app.clone()).or_insert(0);
        *entry = entry.saturating_add(row.seconds);
        agg.covered_dates.insert(row.date.clone());
    }
    agg
}

fn category_name(categories: &[CategoryDef], id: &str) -> String {
    if let Some(def) = categories.iter().find(|def| def.id == id) {
        return def.name.clone();
    }
    if let Some(def) = categories.iter().find(|def| def.id == "other") {
        return def.name.clone();
    }
    "其它".to_string()
}

struct AppRanking {
    apps: Vec<Value>,
    total_count: usize,
    truncated: bool,
}

fn rank_foreground_apps(
    snapshot: &Snapshot,
    categories: &[CategoryDef],
    by_app: &BTreeMap<String, u64>,
    top_n: usize,
) -> AppRanking {
    let mut rows: Vec<(&String, &u64)> = by_app
        .iter()
        .filter(|(_, seconds)| **seconds > 0)
        .collect();
    rows.sort_by(|(left_app, left_seconds), (right_app, right_seconds)| {
        right_seconds
            .cmp(left_seconds)
            .then_with(|| left_app.as_str().cmp(right_app.as_str()))
    });
    let total_count = rows.len();
    let apps = rows
        .into_iter()
        .take(top_n)
        .map(|(app, seconds)| {
            let category = snapshot.category_of(app);
            let name = category_name(categories, &category);
            json!({
                "app": app,
                "category": category,
                "category_name": name,
                "seconds": seconds,
            })
        })
        .collect();
    AppRanking {
        apps,
        total_count,
        truncated: total_count > top_n,
    }
}

fn rank_categories(
    snapshot: &Snapshot,
    categories: &[CategoryDef],
    by_app: &BTreeMap<String, u64>,
) -> Vec<Value> {
    let mut totals: BTreeMap<String, u64> = BTreeMap::new();
    for (app, seconds) in by_app {
        if *seconds == 0 {
            continue;
        }
        let category = snapshot.category_of(app);
        let entry = totals.entry(category).or_insert(0);
        *entry = entry.saturating_add(*seconds);
    }
    let mut rows: Vec<(String, u64)> = totals.into_iter().collect();
    rows.sort_by(|(left_id, left_seconds), (right_id, right_seconds)| {
        right_seconds
            .cmp(left_seconds)
            .then_with(|| left_id.cmp(right_id))
    });
    rows.into_iter()
        .map(|(id, seconds)| {
            let name = category_name(categories, &id);
            json!({"id": id, "name": name, "seconds": seconds})
        })
        .collect()
}

fn timeline_app_json(app: &TimelineApp, input_ok: bool, foreground_ok: bool) -> Value {
    json!({
        "app": app.app,
        "category": app.category,
        "category_name": app.category_name,
        "foreground_seconds": optional_number(foreground_ok, app.foreground_seconds),
        "active_seconds": optional_number(input_ok, app.active_seconds),
        "keys": optional_number(input_ok, app.keys),
        "clicks": optional_number(input_ok, app.clicks),
        "scrolls": optional_number(input_ok, app.scrolls),
    })
}

fn done_local_date(item: &TodoItem) -> Option<String> {
    let raw = item.done_at.as_deref()?;
    let prefix: String = raw.chars().take(10).collect();
    if parse_date_value(&prefix).is_some() {
        return Some(prefix);
    }
    chrono::DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|parsed| {
            parsed
                .with_timezone(&Local)
                .date_naive()
                .format("%Y-%m-%d")
                .to_string()
        })
}

fn day_planned_todo_count(items: &[TodoItem], date: &str) -> usize {
    items
        .iter()
        .filter(|item| !item.archived && item.planned_date.as_deref() == Some(date))
        .count()
}

fn day_completed_todo_count(items: &[TodoItem], date: &str) -> usize {
    items
        .iter()
        .filter(|item| !item.archived && item.done)
        .filter(|item| done_local_date(item).as_deref() == Some(date))
        .count()
}

fn day_meeting_count(meetings: &[MeetingItem], date: &str) -> usize {
    meetings.iter().filter(|meeting| meeting.occurs_on(date)).count()
}

fn day_overall_status(input_ok: bool, foreground_ok: bool, network_ok: bool) -> &'static str {
    if input_ok && foreground_ok {
        "ok"
    } else if input_ok || foreground_ok || network_ok {
        "partial"
    } else {
        "no_data"
    }
}

pub fn get_day_summary(
    args: &Value,
    data_root: &Path,
    clock: ToolClock,
) -> Result<Value, McpError> {
    let map = args_map(args, &["date", "top_n"])?;
    let date = optional_date_arg(map, "date")?.unwrap_or(clock.today);
    let date_text = format_date(date);
    let top_n = top_n_arg(map, DEFAULT_TOP_N)?;
    let snapshot = Snapshot::load(data_root, clock.today)?;
    let categories = snapshot.categories()?;

    let buckets = snapshot.activity_buckets_filtered(&date_text, &date_text)?;
    let input = aggregate_input(&buckets);
    let input_ok = input.covered_dates.contains(&date_text);
    let expected_seconds = day_span_secs(&date_text);
    let foreground_rows = snapshot.foreground_rows_filtered(&date_text, &date_text)?;
    let foreground = aggregate_foreground(&foreground_rows);
    let foreground_ok = foreground.covered_dates.contains(&date_text);
    let network_row = snapshot.network_day(&date_text)?;
    let network_ok = network_row.is_some();

    let (todo_planned, todo_completed) = match &snapshot.todos {
        Some(module) => {
            let items = &module.data.items;
            (
                json!(day_planned_todo_count(items, &date_text)),
                json!(day_completed_todo_count(items, &date_text)),
            )
        }
        None => (Value::Null, Value::Null),
    };
    let meeting_count = match &snapshot.meetings {
        Some(module) => json!(day_meeting_count(&module.data.items, &date_text)),
        None => Value::Null,
    };

    let ranking = if foreground_ok {
        rank_foreground_apps(&snapshot, &categories, &foreground.by_app, top_n)
    } else {
        AppRanking {
            apps: Vec::new(),
            total_count: 0,
            truncated: false,
        }
    };
    let category_rows = if foreground_ok {
        rank_categories(&snapshot, &categories, &foreground.by_app)
    } else {
        Vec::new()
    };
    let status = day_overall_status(input_ok, foreground_ok, network_ok);
    let no_data = status == "no_data";

    Ok(json!({
        "date": date_text,
        "status": status,
        "no_data": no_data,
        "unknown_seconds": if input_ok { 0 } else { expected_seconds },
        "input": {
            "status": if input_ok { "ok" } else { "no_data" },
            "keys": optional_number(input_ok, input.keys),
            "clicks": optional_number(input_ok, input.clicks),
            "scrolls": optional_number(input_ok, input.scrolls),
            "active_seconds": optional_number(input_ok, input.active_seconds),
            "unknown_seconds": if input_ok { 0 } else { expected_seconds },
        },
        "foreground": {
            "status": if foreground_ok { "ok" } else { "no_data" },
            "seconds": optional_number(foreground_ok, foreground.seconds),
            "unknown_seconds": if foreground_ok { 0 } else { expected_seconds },
            "top_n": top_n,
            "app_total_count": ranking.total_count,
            "apps_truncated": ranking.truncated,
            "apps": ranking.apps,
            "categories": category_rows,
        },
        "network": {
            "status": if network_ok { "ok" } else { "no_data" },
            "up_bytes": network_row.as_ref().map(|row| row.up_bytes),
            "down_bytes": network_row.as_ref().map(|row| row.down_bytes),
            "unknown_seconds": if network_ok { 0 } else { expected_seconds },
        },
        "todos": {
            "status": if snapshot.todos.is_some() { "ok" } else { "no_data" },
            "planned_count": todo_planned,
            "completed_count": todo_completed,
        },
        "meetings": {
            "status": if snapshot.meetings.is_some() { "ok" } else { "no_data" },
            "count": meeting_count,
        },
    }))
}

struct PeriodMetrics {
    dates: Vec<String>,
    input: InputAgg,
    input_covered: usize,
    input_unknown: u64,
    input_status: &'static str,
    foreground: ForegroundAgg,
    foreground_covered: usize,
    foreground_unknown: u64,
    foreground_status: &'static str,
    network_up: u64,
    network_down: u64,
    network_covered: usize,
    network_unknown: u64,
    network_status: &'static str,
    core_status: &'static str,
}

fn period_coverage(
    covered: &BTreeSet<String>,
    dates: &[String],
) -> (usize, u64, &'static str) {
    let covered_days = dates.iter().filter(|date| covered.contains(*date)).count();
    let unknown: u64 = dates
        .iter()
        .filter(|date| !covered.contains(*date))
        .map(|date| day_span_secs(date))
        .fold(0u64, u64::saturating_add);
    let status = if covered_days == 0 {
        "no_data"
    } else if covered_days == dates.len() {
        "ok"
    } else {
        "partial"
    };
    (covered_days, unknown, status)
}

fn period_core_status(input: &str, foreground: &str, network: &str) -> &'static str {
    if input == "ok" && foreground == "ok" {
        "ok"
    } else if input != "no_data" || foreground != "no_data" || network != "no_data" {
        "partial"
    } else {
        "no_data"
    }
}

fn build_period(
    snapshot: &Snapshot,
    start: NaiveDate,
    end: NaiveDate,
) -> Result<PeriodMetrics, McpError> {
    let start_text = format_date(start);
    let end_text = format_date(end);
    let dates = date_range_days(start, end);
    let buckets = snapshot.activity_buckets_filtered(&start_text, &end_text)?;
    let input = aggregate_input(&buckets);
    let (input_covered, input_unknown, input_status) =
        period_coverage(&input.covered_dates, &dates);

    let foreground_rows = snapshot.foreground_rows_filtered(&start_text, &end_text)?;
    let foreground = aggregate_foreground(&foreground_rows);
    let (foreground_covered, foreground_unknown, foreground_status) =
        period_coverage(&foreground.covered_dates, &dates);

    let network_map: BTreeMap<String, crate::network_monitor::DailyTraffic> = snapshot
        .network_days()?
        .into_iter()
        .filter(|row| row.date.as_str() >= start_text.as_str() && row.date.as_str() <= end_text.as_str())
        .map(|row| (row.date.clone(), row))
        .collect();
    let network_covered_dates: BTreeSet<String> = network_map.keys().cloned().collect();
    let (network_covered, network_unknown, network_status) =
        period_coverage(&network_covered_dates, &dates);
    let mut network_up = 0u64;
    let mut network_down = 0u64;
    for row in network_map.values() {
        network_up = network_up.saturating_add(row.up_bytes);
        network_down = network_down.saturating_add(row.down_bytes);
    }
    let core_status = period_core_status(input_status, foreground_status, network_status);
    Ok(PeriodMetrics {
        dates,
        input,
        input_covered,
        input_unknown,
        input_status,
        foreground,
        foreground_covered,
        foreground_unknown,
        foreground_status,
        network_up,
        network_down,
        network_covered,
        network_unknown,
        network_status,
        core_status,
    })
}

fn delta_u64(current: u64, previous: u64) -> i64 {
    let diff = current as i128 - previous as i128;
    diff.clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

fn missing_ranges(dates: &[String], covered: &BTreeSet<String>) -> Vec<Value> {
    let missing: BTreeSet<String> = dates
        .iter()
        .filter(|date| !covered.contains(*date))
        .cloned()
        .collect();
    compress_date_ranges(&missing)
}

pub fn get_range_summary(
    args: &Value,
    data_root: &Path,
    clock: ToolClock,
) -> Result<Value, McpError> {
    let map = args_map(args, &["start", "end", "top_n"])?;
    let start = required_date_arg(map, "start")?;
    let end = required_date_arg(map, "end")?;
    if start > end {
        return Err(invalid("开始日期不能晚于结束日期"));
    }
    let days = (end - start).num_days() + 1;
    if days > MAX_RANGE_DAYS {
        return Err(invalid(format!("日期范围最多 {MAX_RANGE_DAYS} 天")));
    }
    let top_n = top_n_arg(map, DEFAULT_TOP_N)?;
    let snapshot = Snapshot::load(data_root, clock.today)?;
    let categories = snapshot.categories()?;
    let current = build_period(&snapshot, start, end)?;
    let expected_seconds: u64 = current
        .dates
        .iter()
        .map(|date| day_span_secs(date))
        .fold(0u64, u64::saturating_add);

    let input_has_data = current.input_status != "no_data";
    let foreground_has_data = current.foreground_status != "no_data";
    let network_has_data = current.network_status != "no_data";
    let ranking = if foreground_has_data {
        rank_foreground_apps(
            &snapshot,
            &categories,
            &current.foreground.by_app,
            top_n,
        )
    } else {
        AppRanking {
            apps: Vec::new(),
            total_count: 0,
            truncated: false,
        }
    };
    let category_rows = if foreground_has_data {
        rank_categories(&snapshot, &categories, &current.foreground.by_app)
    } else {
        Vec::new()
    };

    let mut comparison = json!({
        "available": false,
        "reason": "no_previous_period",
        "previous_start": Value::Null,
        "previous_end": Value::Null,
        "previous": Value::Null,
        "input": Value::Null,
        "foreground": Value::Null,
        "network": Value::Null,
    });
    if let Some((previous_start, previous_end)) = analytics::previous_period(start, end) {
        let previous = build_period(&snapshot, previous_start, previous_end)?;
        let previous_input = previous.input_status != "no_data";
        let previous_foreground = previous.foreground_status != "no_data";
        let previous_network = previous.network_status != "no_data";
        let available = current.core_status == "ok" && previous.core_status == "ok";
        let reason = if available {
            Value::Null
        } else if current.core_status == "no_data" || previous.core_status == "no_data" {
            json!("no_data")
        } else {
            json!("partial_coverage")
        };
        let (input_delta, foreground_delta, network_delta) = if available {
            (
                json!({
                    "keys_delta": delta_u64(current.input.keys, previous.input.keys),
                    "clicks_delta": delta_u64(current.input.clicks, previous.input.clicks),
                    "scrolls_delta": delta_u64(current.input.scrolls, previous.input.scrolls),
                    "active_seconds_delta": delta_u64(current.input.active_seconds, previous.input.active_seconds),
                }),
                json!({
                    "seconds_delta": delta_u64(current.foreground.seconds, previous.foreground.seconds),
                }),
                if current.network_status == "ok" && previous.network_status == "ok" {
                    json!({
                        "up_bytes_delta": delta_u64(current.network_up, previous.network_up),
                        "down_bytes_delta": delta_u64(current.network_down, previous.network_down),
                    })
                } else {
                    Value::Null
                },
            )
        } else {
            (Value::Null, Value::Null, Value::Null)
        };
        comparison = json!({
            "available": available,
            "reason": reason,
            "previous_start": format_date(previous_start),
            "previous_end": format_date(previous_end),
            "previous": {
                "status": previous.core_status,
                "keys": optional_number(previous_input, previous.input.keys),
                "clicks": optional_number(previous_input, previous.input.clicks),
                "scrolls": optional_number(previous_input, previous.input.scrolls),
                "active_seconds": optional_number(previous_input, previous.input.active_seconds),
                "foreground_seconds": optional_number(previous_foreground, previous.foreground.seconds),
                "network_up_bytes": optional_number(previous_network, previous.network_up),
                "network_down_bytes": optional_number(previous_network, previous.network_down),
            },
            "input": input_delta,
            "foreground": foreground_delta,
            "network": network_delta,
        });
    }

    let status = current.core_status;
    Ok(json!({
        "start": format_date(start),
        "end": format_date(end),
        "days": current.dates.len(),
        "status": status,
        "no_data": status == "no_data",
        "unknown_seconds": current.input_unknown,
        "coverage": {
            "expected_seconds": expected_seconds,
            "activity": {
                "status": current.input_status,
                "covered_days": current.input_covered,
                "unknown_seconds": current.input_unknown,
                "missing_dates": missing_ranges(&current.dates, &current.input.covered_dates),
            },
            "foreground": {
                "status": current.foreground_status,
                "covered_days": current.foreground_covered,
                "unknown_seconds": current.foreground_unknown,
                "missing_dates": missing_ranges(&current.dates, &current.foreground.covered_dates),
            },
            "network": {
                "status": current.network_status,
                "covered_days": current.network_covered,
                "unknown_seconds": current.network_unknown,
                "missing_dates": missing_ranges(&current.dates, &snapshot.network_dates_in(&current.dates)?),
            },
        },
        "input": {
            "status": current.input_status,
            "keys": optional_number(input_has_data, current.input.keys),
            "clicks": optional_number(input_has_data, current.input.clicks),
            "scrolls": optional_number(input_has_data, current.input.scrolls),
            "active_seconds": optional_number(input_has_data, current.input.active_seconds),
            "unknown_seconds": current.input_unknown,
        },
        "foreground": {
            "status": current.foreground_status,
            "seconds": optional_number(foreground_has_data, current.foreground.seconds),
            "top_n": top_n,
            "app_total_count": ranking.total_count,
            "apps_truncated": ranking.truncated,
            "apps": ranking.apps,
            "categories": category_rows,
            "covered_days": current.foreground_covered,
            "unknown_seconds": current.foreground_unknown,
        },
        "network": {
            "status": current.network_status,
            "up_bytes": optional_number(network_has_data, current.network_up),
            "down_bytes": optional_number(network_has_data, current.network_down),
            "covered_days": current.network_covered,
            "unknown_seconds": current.network_unknown,
        },
        "comparison": comparison,
    }))
}

impl Snapshot {
    fn network_dates_in(&self, dates: &[String]) -> Result<BTreeSet<String>, McpError> {
        let wanted: BTreeSet<&str> = dates.iter().map(String::as_str).collect();
        Ok(self
            .network_days()?
            .into_iter()
            .filter(|row| wanted.contains(row.date.as_str()))
            .map(|row| row.date)
            .collect())
    }
}

pub fn get_timeline_summary(
    args: &Value,
    data_root: &Path,
    clock: ToolClock,
) -> Result<Value, McpError> {
    let map = args_map(args, &["date", "top_n"])?;
    let date = optional_date_arg(map, "date")?.unwrap_or(clock.today);
    let date_text = format_date(date);
    let top_n = top_n_arg(map, DEFAULT_TIMELINE_TOP_N)?;
    let snapshot = Snapshot::load(data_root, clock.today)?;
    let categories = snapshot.categories()?;
    let buckets = snapshot.activity_buckets_filtered(&date_text, &date_text)?;
    let input = aggregate_input(&buckets);
    let input_ok = input.covered_dates.contains(&date_text);
    let hourly = snapshot.hourly_for_day_filtered(&date_text)?;
    let segments = snapshot.segments_for_day_filtered(&date_text)?;
    let network_row = snapshot.network_day(&date_text)?;
    let network_ok = network_row.is_some();
    let sources = DaySources {
        hourly,
        segments,
        buckets,
        network: network_row,
    };
    let previous: Vec<(String, DaySources)> = Vec::new();
    let resolver = |app: &str| snapshot.category_of(app);
    let inputs = OverviewInputs {
        date: &date_text,
        today: &sources,
        previous_seven_days: &previous,
        todos: &[],
        meetings: &[],
        sessions: &[],
        categories: &categories,
        category_of: &resolver,
    };
    let overview = timeline::build_day_overview(&inputs)
        .map_err(|_| McpError::new("internal_error", "生成时间线失败"))?;
    let line = overview.timeline;
    let foreground_ok = line.granularity != timeline::GRANULARITY_NONE;
    let expected_seconds = day_span_secs(&date_text);

    let mut foreground_hours = [0u64; 24];
    if foreground_ok {
        if !line.hourly.is_empty() {
            for row in &line.hourly {
                let hour = row.hour as usize;
                if hour < 24 {
                    foreground_hours[hour] =
                        foreground_hours[hour].saturating_add(row.seconds);
                }
            }
        } else {
            let day_start = line.day_start_secs;
            let day_end = line.day_end_secs;
            for segment in &line.segments {
                let mut start = segment.start_secs.max(day_start).min(day_end);
                let end = segment.end_secs.max(day_start).min(day_end);
                while start < end {
                    let hour = (((start - day_start) / 3600).clamp(0, 23)) as usize;
                    let bucket_end = (day_start + (hour as i64 + 1) * 3600).min(day_end);
                    let step_end = end.min(bucket_end);
                    if step_end <= start {
                        break;
                    }
                    foreground_hours[hour] =
                        foreground_hours[hour].saturating_add((step_end - start) as u64);
                    start = step_end;
                }
            }
        }
    }

    #[derive(Default, Clone, Copy)]
    struct HourInput {
        active_seconds: u64,
        keys: u64,
        clicks: u64,
        scrolls: u64,
    }
    let mut input_hours = [HourInput::default(); 24];
    for minute in &line.minutes {
        let hour = (minute.minute_of_day / 60).min(23) as usize;
        let entry = &mut input_hours[hour];
        entry.active_seconds = entry.active_seconds.saturating_add(minute.active_seconds);
        entry.keys = entry.keys.saturating_add(minute.keys);
        entry.clicks = entry.clicks.saturating_add(minute.clicks);
        entry.scrolls = entry.scrolls.saturating_add(minute.scrolls);
    }
    let hours: Vec<Value> = (0..24)
        .map(|hour| {
            json!({
                "hour": hour,
                "foreground_seconds": optional_number(foreground_ok, foreground_hours[hour]),
                "input_active_seconds": optional_number(input_ok, input_hours[hour].active_seconds),
                "keys": optional_number(input_ok, input_hours[hour].keys),
                "clicks": optional_number(input_ok, input_hours[hour].clicks),
                "scrolls": optional_number(input_ok, input_hours[hour].scrolls),
            })
        })
        .collect();

    let total_apps = line.apps.len();
    let apps: Vec<Value> = line
        .apps
        .iter()
        .take(top_n)
        .map(|app| timeline_app_json(app, input_ok, foreground_ok))
        .collect();
    let category_rows: Vec<Value> = if foreground_ok {
        overview
            .report
            .categories
            .iter()
            .map(|category| {
                json!({
                    "id": category.id,
                    "name": category.name,
                    "seconds": category.seconds,
                })
            })
            .collect()
    } else {
        Vec::new()
    };

    let status = day_overall_status(input_ok, foreground_ok, network_ok);
    Ok(json!({
        "date": date_text,
        "status": status,
        "no_data": status == "no_data",
        "unknown_seconds": if input_ok { 0 } else { expected_seconds },
        "granularity": line.granularity,
        "aggregate_only": line.aggregate_only,
        "window_titles_included": false,
        "input": {
            "status": if input_ok { "ok" } else { "no_data" },
            "keys": optional_number(input_ok, input.keys),
            "clicks": optional_number(input_ok, input.clicks),
            "scrolls": optional_number(input_ok, input.scrolls),
            "active_seconds": optional_number(input_ok, input.active_seconds),
            "unknown_seconds": if input_ok { 0 } else { expected_seconds },
        },
        "foreground": {
            "status": if foreground_ok { "ok" } else { "no_data" },
            "seconds": optional_number(foreground_ok, line.foreground_seconds),
            "unknown_seconds": if foreground_ok { 0 } else { expected_seconds },
            "top_n": top_n,
            "app_total_count": total_apps,
            "apps_truncated": total_apps > top_n,
            "apps": apps,
            "categories": category_rows,
        },
        "hours": hours,
    }))
}

struct LoadDay {
    date: String,
    minutes: u64,
    count: u64,
    actual_minutes: Option<u64>,
    estimate_minutes: Option<u64>,
}

fn load_day_json(day: &LoadDay) -> Value {
    json!({
        "date": day.date,
        "minutes": day.minutes,
        "count": day.count,
        "actual_minutes": day.actual_minutes,
        "estimate_minutes": day.estimate_minutes,
    })
}

fn empty_todo_review(
    reference: &str,
    week_start: &str,
    week_end: &str,
) -> Value {
    json!({
        "reference_date": reference,
        "week_start": week_start,
        "week_end": week_end,
        "status": "no_data",
        "no_data": true,
        "todos": {
            "status": "no_data",
            "total_count": Value::Null,
            "active_count": Value::Null,
            "archived_count": Value::Null,
            "completed_count": Value::Null,
            "overdue_count": Value::Null,
            "inbox_count": Value::Null,
            "stale_count": Value::Null,
            "next_week_count": Value::Null,
            "planned_count": Value::Null,
        },
        "load": {
            "status": "no_data",
            "actual_available": false,
            "sessions_status": "no_data",
            "total_minutes": Value::Null,
            "task_count": Value::Null,
            "by_day": [],
        },
        "titles_included": false,
        "notes_included": false,
    })
}

pub fn get_todo_review_context(
    args: &Value,
    data_root: &Path,
    clock: ToolClock,
) -> Result<Value, McpError> {
    let map = args_map(args, &["date"])?;
    let reference = optional_date_arg(map, "date")?.unwrap_or(clock.today);
    let reference_text = format_date(reference);
    let monday_offset = reference.weekday().num_days_from_monday() as u64;
    let week_start = reference
        .checked_sub_days(Days::new(monday_offset))
        .ok_or_else(|| invalid("日期超出支持范围"))?;
    let week_end = week_start
        .checked_add_days(Days::new(6))
        .ok_or_else(|| invalid("日期超出支持范围"))?;
    let start_text = format_date(week_start);
    let end_text = format_date(week_end);
    let snapshot = Snapshot::load(data_root, clock.today)?;
    let Some(todo_module) = &snapshot.todos else {
        return Ok(empty_todo_review(&reference_text, &start_text, &end_text));
    };
    let items = &todo_module.data.items;
    let parents: BTreeSet<&str> = items
        .iter()
        .filter_map(|item| item.parent_id.as_deref())
        .collect();
    let active: Vec<&TodoItem> = items.iter().filter(|item| !item.done).collect();
    let stale_cutoff = reference
        .checked_sub_days(Days::new(14))
        .map(format_date)
        .unwrap_or_else(|| "0001-01-01".to_string());
    let completed_count = items
        .iter()
        .filter(|item| item.done)
        .filter(|item| {
            done_local_date(item).is_some_and(|date| {
                date.as_str() >= start_text.as_str() && date.as_str() <= end_text.as_str()
            })
        })
        .count();
    let overdue_count = active
        .iter()
        .filter(|item| {
            item.due_date
                .as_deref()
                .is_some_and(|due| due < reference_text.as_str())
        })
        .count();
    let inbox_count = active
        .iter()
        .filter(|item| item.parent_id.is_none() && item.due_date.is_none())
        .count();
    let stale_count = active
        .iter()
        .filter(|item| !parents.contains(item.id.as_str()) && !item.progress.is_empty())
        .filter(|item| {
            let last = item
                .progress
                .iter()
                .map(|entry| entry.at.as_str())
                .max()
                .unwrap_or("");
            let prefix: String = last.chars().take(10).collect();
            prefix.as_str() < stale_cutoff.as_str()
        })
        .count();
    let next_week_count = active
        .iter()
        .filter(|item| item.parent_id.is_none() && item.priority >= 3)
        .count();
    let planned_count = items
        .iter()
        .filter(|item| !item.archived)
        .filter(|item| {
            item.planned_date.as_deref().is_some_and(|date| {
                date >= start_text.as_str() && date <= end_text.as_str()
            })
        })
        .count();
    let archived_count = items.iter().filter(|item| item.archived).count();
    let active_count = items
        .iter()
        .filter(|item| !item.archived && !item.done)
        .count();

    let sessions_present = snapshot.sessions.is_some();
    let sessions = snapshot.sessions_for_clock(clock.now_ms)?;
    let with_sources = !sessions.is_empty();
    let days = date_range_days(week_start, week_end);
    let date_index: BTreeMap<&str, usize> = days
        .iter()
        .enumerate()
        .map(|(index, date)| (date.as_str(), index))
        .collect();
    let mut by_day: Vec<LoadDay> = days
        .iter()
        .map(|date| LoadDay {
            date: date.clone(),
            minutes: 0,
            count: 0,
            actual_minutes: with_sources.then_some(0),
            estimate_minutes: with_sources.then_some(0),
        })
        .collect();
    let mut actual_by_todo: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
    if with_sources {
        for session in &sessions {
            if session.confirmed_seconds <= 0 {
                continue;
            }
            let Some(day_key) = crate::sessions::local_date(session.started_at_ms) else {
                continue;
            };
            if !date_index.contains_key(day_key.as_str()) {
                continue;
            }
            let seconds = session.confirmed_seconds as u64;
            let entry = actual_by_todo
                .entry(session.todo_id.clone())
                .or_default()
                .entry(day_key)
                .or_insert(0);
            *entry = entry.saturating_add(seconds);
        }
        for todo_days in actual_by_todo.values() {
            for (date, seconds) in todo_days {
                let Some(index) = date_index.get(date.as_str()) else {
                    continue;
                };
                let minutes = seconds.saturating_add(30) / 60;
                let day = &mut by_day[*index];
                day.minutes = day.minutes.saturating_add(minutes);
                day.actual_minutes = Some(day.actual_minutes.unwrap_or(0).saturating_add(minutes));
                day.count = day.count.saturating_add(1);
            }
        }
    }
    let mut task_count = actual_by_todo.len() as u64;
    for item in items {
        let Some(due_date) = item.due_date.as_deref() else {
            continue;
        };
        let Some(duration) = item.duration_minutes.filter(|minutes| *minutes > 0) else {
            continue;
        };
        if with_sources && actual_by_todo.contains_key(&item.id) {
            continue;
        }
        let Some(index) = date_index.get(due_date) else {
            continue;
        };
        let day = &mut by_day[*index];
        day.minutes = day.minutes.saturating_add(u64::from(duration));
        if with_sources {
            day.estimate_minutes = Some(
                day.estimate_minutes
                    .unwrap_or(0)
                    .saturating_add(u64::from(duration)),
            );
        }
        day.count = day.count.saturating_add(1);
        task_count = task_count.saturating_add(1);
    }
    let total_minutes = by_day
        .iter()
        .map(|day| day.minutes)
        .fold(0u64, u64::saturating_add);
    let load_status = if sessions_present { "ok" } else { "partial" };
    let status = if sessions_present { "ok" } else { "partial" };

    Ok(json!({
        "reference_date": reference_text,
        "week_start": start_text,
        "week_end": end_text,
        "status": status,
        "no_data": false,
        "todos": {
            "status": "ok",
            "total_count": items.len(),
            "active_count": active_count,
            "archived_count": archived_count,
            "completed_count": completed_count,
            "overdue_count": overdue_count,
            "inbox_count": inbox_count,
            "stale_count": stale_count,
            "next_week_count": next_week_count,
            "planned_count": planned_count,
        },
        "load": {
            "status": load_status,
            "actual_available": with_sources,
            "sessions_status": if sessions_present { "ok" } else { "no_data" },
            "total_minutes": total_minutes,
            "task_count": task_count,
            "by_day": by_day.iter().map(load_day_json).collect::<Vec<_>>(),
        },
        "titles_included": false,
        "notes_included": false,
    }))
}

fn sqlite_schema_json<T>(module: Option<&super::snapshot::SqliteModule<T>>) -> Value {
    match module {
        Some(module) => json!({
            "status": "ok",
            "user_version": module.user_version,
        }),
        None => json!({
            "status": "missing",
            "user_version": Value::Null,
        }),
    }
}

fn module_dates_json(present: bool, dates: &BTreeSet<String>) -> Value {
    json!({
        "status": if present { "ok" } else { "missing" },
        "day_count": if present { json!(dates.len()) } else { Value::Null },
        "first_date": dates.first(),
        "last_date": dates.last(),
    })
}

pub fn get_data_inventory(
    args: &Value,
    data_root: &Path,
    clock: ToolClock,
) -> Result<Value, McpError> {
    let _ = args_map(args, &[])?;
    let snapshot = Snapshot::load(data_root, clock.today)?;

    let activity_present = snapshot.activity.is_some();
    let activity_dates: BTreeSet<String> = if activity_present {
        let buckets = snapshot.activity_buckets_filtered("0001-01-01", "9999-12-31")?;
        aggregate_input(&buckets).covered_dates
    } else {
        BTreeSet::new()
    };
    let foreground_present = snapshot.foreground.is_some();
    let foreground_dates: BTreeSet<String> = if foreground_present {
        let rows = snapshot.foreground_rows_filtered("0001-01-01", "9999-12-31")?;
        aggregate_foreground(&rows).covered_dates
    } else {
        BTreeSet::new()
    };
    let segment_dates: BTreeSet<String> = snapshot
        .foreground_segment_dates()?
        .into_iter()
        .filter(|date| parse_date_value(date).is_some())
        .collect();
    let network_present = snapshot.network.is_some();
    let network_dates: BTreeSet<String> = if network_present {
        snapshot
            .network_days()?
            .into_iter()
            .map(|row| row.date)
            .filter(|date| parse_date_value(date).is_some())
            .collect()
    } else {
        BTreeSet::new()
    };

    let mut union_dates: BTreeSet<String> = BTreeSet::new();
    union_dates.extend(activity_dates.iter().cloned());
    union_dates.extend(foreground_dates.iter().cloned());
    union_dates.extend(network_dates.iter().cloned());
    let available_dates = compress_date_ranges(&union_dates);

    let span = match (union_dates.first(), union_dates.last()) {
        (Some(first), Some(last)) => {
            match (parse_date_value(first), parse_date_value(last)) {
                (Some(first_date), Some(last_date)) => Some((first_date, last_date)),
                _ => None,
            }
        }
        _ => None,
    };
    let (missing_activity, missing_foreground, missing_network) = match span {
        Some((start, end)) => (
            complement_date_ranges(&activity_dates, start, end),
            complement_date_ranges(&foreground_dates, start, end),
            complement_date_ranges(&network_dates, start, end),
        ),
        None => (Vec::new(), Vec::new(), Vec::new()),
    };
    let aggregate_only_dates: BTreeSet<String> = foreground_dates
        .difference(&segment_dates)
        .cloned()
        .collect();
    let archive = snapshot.activity_archive_summary()?.unwrap_or_default();

    let todos_present = snapshot.todos.is_some();
    let meetings_present = snapshot.meetings.is_some();
    let sessions_present = snapshot.sessions.is_some();
    let session_count = if sessions_present {
        Some(snapshot.sessions_for_clock(clock.now_ms)?.len())
    } else {
        None
    };
    let (todo_items, todo_active, todo_archived) = match &snapshot.todos {
        Some(module) => {
            let items = &module.data.items;
            (
                Some(items.len()),
                Some(items.iter().filter(|item| !item.done && !item.archived).count()),
                Some(items.iter().filter(|item| item.archived).count()),
            )
        }
        None => (None, None, None),
    };
    let meeting_count = snapshot
        .meetings
        .as_ref()
        .map(|module| module.data.items.len());
    let todo_file_version = snapshot.todos.as_ref().map(|module| module.file_version);
    let meeting_file_version = snapshot.meetings.as_ref().map(|module| module.file_version);

    let latest = union_dates.last().cloned();
    let stale_days = latest
        .as_deref()
        .and_then(parse_date_value)
        .map(|date| (clock.today - date).num_days().max(0));
    let stale = stale_days.map_or(true, |days| days > 0);
    let today_text = format_date(clock.today);

    Ok(json!({
        "today": today_text,
        "status": if union_dates.is_empty() { "no_data" } else { "ok" },
        "no_data": union_dates.is_empty(),
        "stale": stale,
        "stale_days": stale_days,
        "latest_data_date": latest,
        "available_dates": available_dates,
        "modules": {
            "activity": module_dates_json(activity_present, &activity_dates),
            "foreground": module_dates_json(foreground_present, &foreground_dates),
            "network": module_dates_json(network_present, &network_dates),
            "sessions": {
                "status": if sessions_present { "ok" } else { "missing" },
                "session_count": session_count,
            },
            "todos": {
                "status": if todos_present { "ok" } else { "missing" },
                "item_count": todo_items,
                "active_count": todo_active,
                "archived_count": todo_archived,
                "file_version": todo_file_version,
                "supported_version": TODO_SCHEMA_VERSION,
            },
            "meetings": {
                "status": if meetings_present { "ok" } else { "missing" },
                "item_count": meeting_count,
                "file_version": meeting_file_version,
                "supported_version": MEETING_SCHEMA_VERSION,
            },
        },
        "schemas": {
            "sqlite_max_user_version": super::snapshot::SQLITE_SCHEMA_MAX_USER_VERSION,
            "activity": sqlite_schema_json(snapshot.activity.as_ref()),
            "foreground": sqlite_schema_json(snapshot.foreground.as_ref()),
            "network": sqlite_schema_json(snapshot.network.as_ref()),
            "sessions": sqlite_schema_json(snapshot.sessions.as_ref()),
            "todos": {
                "status": if todos_present { "ok" } else { "missing" },
                "format": "json",
                "file_version": todo_file_version,
                "supported_version": TODO_SCHEMA_VERSION,
            },
            "meetings": {
                "status": if meetings_present { "ok" } else { "missing" },
                "format": "json",
                "file_version": meeting_file_version,
                "supported_version": MEETING_SCHEMA_VERSION,
            },
        },
        "gaps": {
            "span": span.map(|(start, end)| json!({
                "start": format_date(start),
                "end": format_date(end),
                "days": (end - start).num_days() + 1,
            })),
            "missing_dates": {
                "activity": missing_activity,
                "foreground": missing_foreground,
                "network": missing_network,
            },
            "aggregate_only_dates": compress_date_ranges(&aggregate_only_dates),
            "causes": {
                "pause": "not_recorded_separately",
                "ignored_apps_count": snapshot.ignored_apps_count(),
                "activity_archive": {
                    "archived_days": archive.archived_days,
                    "min_date": archive.min_date,
                    "max_date": archive.max_date,
                },
                "foreground_segments": {
                    "days_with_segments": segment_dates.len(),
                    "aggregate_only_days": aggregate_only_dates.len(),
                },
                "notes": [
                    "暂停或关机时段不会被单独记录；缺少采集记录的日期以缺失区间和 unknown_seconds 表示。",
                    "被忽略应用的记录已从所有工具输出和统计中排除。",
                    "活动归档中的 UTC 日期与原始分钟记录一起参与统计。"
                ],
            },
        },
        "privacy": {
            "read_only": true,
            "listens_on_ports": false,
            "uses_webview": false,
            "accesses_network": false,
            "flowdesk_network_access": false,
            "mcp_client_may_share_with_model_provider": true,
            "titles_included": false,
            "ignored_apps_count": snapshot.ignored_apps_count(),
            "privacy_note": PRIVACY_NOTE,
        },
    }))
}

/// Dispatch a validated tool call. Unknown tools are a protocol error so the
/// client gets a clear -32602 instead of a silent empty result.
pub fn call_tool(
    name: &str,
    args: &Value,
    data_root: &Path,
    clock: ToolClock,
) -> Result<Value, McpError> {
    match name {
        "get_day_summary" => get_day_summary(args, data_root, clock),
        "get_range_summary" => get_range_summary(args, data_root, clock),
        "get_timeline_summary" => get_timeline_summary(args, data_root, clock),
        "get_todo_review_context" => get_todo_review_context(args, data_root, clock),
        "get_data_inventory" => get_data_inventory(args, data_root, clock),
        other => Err(McpError::invalid_params(format!("未知工具：{other}"))),
    }
}

pub fn tool_exists(name: &str) -> bool {
    matches!(
        name,
        "get_day_summary"
            | "get_range_summary"
            | "get_timeline_summary"
            | "get_todo_review_context"
            | "get_data_inventory"
    )
}

#[cfg(test)]
mod helper_tests {
    use super::*;

    #[test]
    fn result_status_is_fail_closed_without_activity_or_foreground() {
        assert_eq!(day_overall_status(false, false, false), "no_data");
        assert_eq!(day_overall_status(false, false, true), "partial");
        assert_eq!(day_overall_status(true, false, true), "partial");
        assert_eq!(day_overall_status(true, true, false), "ok");
    }

    #[test]
    fn date_range_compression_merges_consecutive_days_only() {
        let dates: BTreeSet<String> = ["2027-01-01", "2027-01-02", "2027-01-04"]
            .into_iter()
            .map(String::from)
            .collect();
        assert_eq!(
            compress_date_ranges(&dates),
            vec![
                json!({"start": "2027-01-01", "end": "2027-01-02"}),
                json!({"start": "2027-01-04", "end": "2027-01-04"}),
            ]
        );
        let missing = compress_date_ranges(&["2027-01-03"].into_iter().map(String::from).collect());
        assert_eq!(missing, vec![json!({"start": "2027-01-03", "end": "2027-01-03"})]);
    }

    #[test]
    fn rounded_session_minutes_match_math_round() {
        assert_eq!((0u64 + 30) / 60, 0);
        assert_eq!((30u64 + 30) / 60, 1);
        assert_eq!((89u64 + 30) / 60, 1);
        assert_eq!((90u64 + 30) / 60, 2);
    }

}
