use super::*;

/// Hard cap on stored meeting series so a full-file rewrite stays bounded.
pub const MAX_MEETINGS: usize = 500;

pub const MAX_TITLE_CHARS: usize = 200;

pub const MAX_LOCATION_CHARS: usize = 200;

pub const MAX_NOTES_CHARS: usize = 2000;

pub const MAX_SUMMARY_CHARS: usize = 10000;

/// Hard cap on per-occurrence content records for one meeting.
pub const MAX_OCCURRENCE_RECORDS: usize = 1000;

pub const MAX_DURATION_MINUTES: u32 = 1440;

pub const MAX_INTERVAL: u32 = 99;

/// Largest per-meeting early reminder, in seconds (one day).
pub const MAX_REMINDER_LEAD_SECONDS: u32 = 86_400;

/// Hard caps on linked todo ids so one occurrence cannot grow without bound.
pub const MAX_LINKED_TODOS: usize = 50;

pub const MAX_TODO_ID_CHARS: usize = 128;

pub(super) const ERR_EMPTY_TITLE: &str = "会议主题不能为空";

pub(super) const ERR_TITLE_TOO_LONG: &str = "会议主题最多 200 个字符";

pub(super) const ERR_FULL: &str = "会议数量已达上限 500 个";

pub(super) const ERR_MISSING_ID: &str = "会议不存在";

pub(super) const ERR_BAD_DATE: &str = "会议日期格式应为 YYYY-MM-DD";

pub(super) const ERR_BAD_OCCURRENCE_DATE: &str = "会议周期日期格式应为 YYYY-MM-DD";

pub(super) const ERR_BAD_TIME: &str = "开始时间格式应为 HH:MM";

pub(super) const ERR_BAD_DURATION: &str = "会议时长必须是 1 到 1440 分钟的整数";

pub(super) const ERR_REMINDER_LEAD_TOO_LONG: &str = "提前提醒不能超过 1 天";

pub(super) const ERR_LOCATION_TOO_LONG: &str = "地点最多 200 个字符";

pub(super) const ERR_NOTES_TOO_LONG: &str = "备注最多 2000 个字符";

pub(super) const ERR_SUMMARY_TOO_LONG: &str = "会议总结最多 10000 个字符";

pub(super) const ERR_TOO_MANY_OCCURRENCES: &str = "单个会议最多保存 1000 个周期的内容";

pub(super) const ERR_OCCURRENCE_OUT_OF_SERIES: &str = "会议周期日期不在该会议的日程内";

pub(super) const ERR_BAD_REPEAT: &str = "重复规则只能是每天/每周/每月/不重复";

pub(super) const ERR_BAD_INTERVAL: &str = "重复间隔必须是 1 到 99 的整数";

pub(super) const ERR_WEEKLY_EMPTY: &str = "每周重复至少选择一天";

pub(super) const ERR_BAD_WEEKDAY: &str = "每周重复日期必须是周一到周日";

pub(super) const ERR_BAD_UNTIL: &str = "结束日期格式应为 YYYY-MM-DD";

pub(super) const ERR_UNTIL_BEFORE_START: &str = "结束日期不能早于会议日期";

pub(super) const ERR_EMPTY_SERIES: &str = "结束日期前没有符合条件的会议日期";

pub(super) const ERR_TOO_MANY_TODO_LINKS: &str = "单次会议最多关联 50 条待办";

pub(super) const ERR_BAD_TODO_ID: &str = "待办 ID 不能为空且最多 128 个字符";

pub(super) const ERR_READ_ONLY: &str = "会议文件无法安全读取（可能是较新版本或已损坏），已暂停写入以保护原文件；请修复或移走 meetings.json 后重启";

#[derive(Debug, PartialEq, Eq)]
pub(super) struct CleanMeeting {
    pub(super) title: String,
    pub(super) date: String,
    pub(super) start_time: String,
    pub(super) duration_minutes: u32,
    pub(super) reminder_lead_seconds: Option<u32>,
    pub(super) repeat: String,
    pub(super) repeat_interval: u32,
    pub(super) repeat_weekdays: Vec<u8>,
    pub(super) repeat_until: Option<String>,
}

pub(super) fn clean_series_input(input: &MeetingInput) -> Result<CleanMeeting, String> {
    clean_series(
        &input.title,
        &input.date,
        &input.start_time,
        input.duration_minutes,
        input.reminder_lead_seconds,
        input.repeat.as_deref().unwrap_or("none"),
        input.repeat_interval.unwrap_or(1),
        input.repeat_weekdays.as_deref().unwrap_or(&[]),
        input.repeat_until.as_deref(),
    )
}

pub(super) fn clean_reminder_lead(value: Option<u32>) -> Result<Option<u32>, String> {
    match value {
        Some(seconds) if seconds > MAX_REMINDER_LEAD_SECONDS => {
            Err(ERR_REMINDER_LEAD_TOO_LONG.to_string())
        }
        other => Ok(other),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn clean_series(
    title: &str,
    date: &str,
    start_time: &str,
    duration_minutes: u32,
    reminder_lead_seconds: Option<u32>,
    repeat: &str,
    repeat_interval: u32,
    repeat_weekdays: &[u8],
    repeat_until: Option<&str>,
) -> Result<CleanMeeting, String> {
    let title = clean_text(
        title,
        true,
        MAX_TITLE_CHARS,
        ERR_EMPTY_TITLE,
        ERR_TITLE_TOO_LONG,
    )?;
    let date = clean_date(date, ERR_BAD_DATE)?;
    let start_time = clean_start_time(start_time)?;
    check_duration(duration_minutes)?;
    let reminder_lead_seconds = clean_reminder_lead(reminder_lead_seconds)?;
    let repeat = match repeat.trim() {
        "" | "none" => "none",
        "daily" => "daily",
        "weekly" => "weekly",
        "monthly" => "monthly",
        _ => return Err(ERR_BAD_REPEAT.to_string()),
    };
    let mut repeat_interval = repeat_interval;
    let mut weekdays = Vec::new();
    let mut until = None;

    if repeat == "none" {
        // Non-repeating meetings ignore repeat-only fields rather than storing
        // stale values that would surface if the UI later re-enabled them.
        repeat_interval = 1;
    } else {
        if !(1..=MAX_INTERVAL).contains(&repeat_interval) {
            return Err(ERR_BAD_INTERVAL.to_string());
        }
        if repeat == "weekly" {
            if repeat_weekdays.is_empty() {
                return Err(ERR_WEEKLY_EMPTY.to_string());
            }
            if repeat_weekdays.iter().any(|day| !(1..=7).contains(day)) {
                return Err(ERR_BAD_WEEKDAY.to_string());
            }
            weekdays = repeat_weekdays.to_vec();
            weekdays.sort_unstable();
            weekdays.dedup();
        }
        if let Some(raw) = repeat_until
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            let end = clean_date(raw, ERR_BAD_UNTIL)?;
            if end < date {
                return Err(ERR_UNTIL_BEFORE_START.to_string());
            }
            let anchor = parse_date(&date)?;
            let end_date = parse_date(&end)?;
            let first = first_occurrence(anchor, repeat, repeat_interval, &weekdays);
            match first {
                Some(first) if first <= end_date => {}
                _ => return Err(ERR_EMPTY_SERIES.to_string()),
            }
            until = Some(end);
        }
    }

    Ok(CleanMeeting {
        title,
        date,
        start_time,
        duration_minutes,
        reminder_lead_seconds,
        repeat: repeat.to_string(),
        repeat_interval,
        repeat_weekdays: weekdays,
        repeat_until: until,
    })
}

pub(super) fn clean_occurrence_value(
    value: Option<&str>,
    existing: &str,
    max_chars: usize,
    too_long_error: &str,
) -> Result<String, String> {
    match value {
        Some(raw) => clean_text(raw, false, max_chars, "", too_long_error),
        None => Ok(existing.to_string()),
    }
}

/// Merge a partial occurrence payload onto the stored record: omitted fields
/// keep their stored value, empty strings / lists clear them.
pub(super) fn apply_occurrence(
    existing: Option<&MeetingOccurrenceData>,
    input: &MeetingOccurrenceInput,
) -> Result<MeetingOccurrenceData, String> {
    let location = clean_occurrence_value(
        input.location.as_deref(),
        existing.map(|entry| entry.location.as_str()).unwrap_or(""),
        MAX_LOCATION_CHARS,
        ERR_LOCATION_TOO_LONG,
    )?;
    let notes = clean_occurrence_value(
        input.notes.as_deref(),
        existing.map(|entry| entry.notes.as_str()).unwrap_or(""),
        MAX_NOTES_CHARS,
        ERR_NOTES_TOO_LONG,
    )?;
    let summary = clean_occurrence_value(
        input.summary.as_deref(),
        existing.map(|entry| entry.summary.as_str()).unwrap_or(""),
        MAX_SUMMARY_CHARS,
        ERR_SUMMARY_TOO_LONG,
    )?;
    let todo_ids = match input.todo_ids.as_ref() {
        Some(ids) => clean_todo_ids(ids)?,
        None => existing
            .map(|entry| entry.todo_ids.clone())
            .unwrap_or_default(),
    };
    Ok(MeetingOccurrenceData {
        location,
        notes,
        summary,
        todo_ids,
    })
}

pub(super) fn clean_occurrence(
    location: &str,
    notes: &str,
    summary: &str,
    todo_ids: &[String],
) -> Result<MeetingOccurrenceData, String> {
    let location = clean_text(
        location,
        false,
        MAX_LOCATION_CHARS,
        "",
        ERR_LOCATION_TOO_LONG,
    )?;
    let notes = clean_text(notes, false, MAX_NOTES_CHARS, "", ERR_NOTES_TOO_LONG)?;
    let summary = clean_text(summary, false, MAX_SUMMARY_CHARS, "", ERR_SUMMARY_TOO_LONG)?;
    let todo_ids = clean_todo_ids(todo_ids)?;
    Ok(MeetingOccurrenceData {
        location,
        notes,
        summary,
        todo_ids,
    })
}

pub(super) fn clean_occurrence_date(value: Option<&str>) -> Result<Option<String>, String> {
    match value.map(str::trim).filter(|value| !value.is_empty()) {
        Some(raw) => clean_date(raw, ERR_BAD_OCCURRENCE_DATE).map(Some),
        None => Ok(None),
    }
}

/// Trim, validate and deduplicate linked todo ids while preserving order.
pub(super) fn clean_todo_ids(ids: &[String]) -> Result<Vec<String>, String> {
    let mut seen = HashSet::new();
    let mut cleaned = Vec::new();
    for raw in ids {
        let id = raw.trim();
        if id.is_empty() || id.chars().count() > MAX_TODO_ID_CHARS {
            return Err(ERR_BAD_TODO_ID.to_string());
        }
        if seen.insert(id.to_string()) {
            cleaned.push(id.to_string());
        }
    }
    if cleaned.len() > MAX_LINKED_TODOS {
        return Err(ERR_TOO_MANY_TODO_LINKS.to_string());
    }
    Ok(cleaned)
}

pub(super) fn clean_text(
    value: &str,
    required: bool,
    max_chars: usize,
    empty_error: &str,
    too_long_error: &str,
) -> Result<String, String> {
    let trimmed = value.trim();
    if required && trimmed.is_empty() {
        return Err(empty_error.to_string());
    }
    if trimmed.chars().count() > max_chars {
        return Err(too_long_error.to_string());
    }
    Ok(trimmed.to_string())
}

pub(super) fn clean_date(value: &str, error: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if !is_strict_date(trimmed) {
        return Err(error.to_string());
    }
    let parsed = parse_date(trimmed).map_err(|_| error.to_string())?;
    if !(1..=9999).contains(&parsed.year()) {
        return Err(error.to_string());
    }
    Ok(trimmed.to_string())
}

pub(super) fn parse_date(value: &str) -> Result<NaiveDate, String> {
    NaiveDate::parse_from_str(value, "%Y-%m-%d").map_err(|_| ERR_BAD_DATE.to_string())
}

pub(super) fn format_date(date: NaiveDate) -> String {
    format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day())
}

pub(super) fn is_strict_date(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| index == 4 || index == 7 || byte.is_ascii_digit())
}

pub(super) fn clean_start_time(value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    let bytes = trimmed.as_bytes();
    let digits = bytes.len() == 5
        && bytes[2] == b':'
        && bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| index == 2 || byte.is_ascii_digit());
    if !digits {
        return Err(ERR_BAD_TIME.to_string());
    }
    let hour = (bytes[0] - b'0') * 10 + (bytes[1] - b'0');
    let minute = (bytes[3] - b'0') * 10 + (bytes[4] - b'0');
    if hour > 23 || minute > 59 {
        return Err(ERR_BAD_TIME.to_string());
    }
    Ok(trimmed.to_string())
}

pub(super) fn check_duration(minutes: u32) -> Result<(), String> {
    if (1..=MAX_DURATION_MINUTES).contains(&minutes) {
        Ok(())
    } else {
        Err(ERR_BAD_DURATION.to_string())
    }
}

/// Validate stored rows and return the normalized in-memory copy so a valid
/// legacy file with stale repeat fields cannot confuse the frontend. Version
/// 1/2 rows keep their series-level location/notes/todo ids on the next
/// occurrence (or the last one for an ended series); version 3+ rows normalize
/// `occurrences` and drop records whose content is entirely empty. Version 4
/// adds the optional per-meeting `reminder_lead_seconds`.
pub(super) fn normalize_stored_items(
    items: &[MeetingItemIn],
    version: u32,
    today: NaiveDate,
) -> Result<Vec<MeetingItem>, String> {
    if items.len() > MAX_MEETINGS {
        return Err(ERR_FULL.to_string());
    }
    let mut ids = HashSet::new();
    let mut normalized = Vec::with_capacity(items.len());
    for item in items {
        if item.id.trim().is_empty() {
            return Err("会议 ID 不能为空".to_string());
        }
        if !ids.insert(item.id.as_str()) {
            return Err("会议文件包含重复 ID".to_string());
        }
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
        )?;
        let mut occurrences = BTreeMap::new();
        let has_legacy_content = !item.location.trim().is_empty()
            || !item.notes.trim().is_empty()
            || !item.todo_ids.is_empty();
        if version < 3 || (item.occurrences.is_empty() && has_legacy_content) {
            let content = clean_occurrence(&item.location, &item.notes, "", &item.todo_ids)?;
            if !content.is_empty() {
                let target = migration_occurrence_date(&clean, today)?;
                occurrences.insert(target, content);
            }
        } else {
            for (raw_date, data) in &item.occurrences {
                let date = clean_date(raw_date, ERR_BAD_OCCURRENCE_DATE)?;
                let content =
                    clean_occurrence(&data.location, &data.notes, &data.summary, &data.todo_ids)?;
                if content.is_empty() {
                    continue;
                }
                if occurrences.insert(date, content).is_some() {
                    return Err("会议文件包含重复的周期日期".to_string());
                }
            }
            if occurrences.len() > MAX_OCCURRENCE_RECORDS {
                return Err(ERR_TOO_MANY_OCCURRENCES.to_string());
            }
        }
        normalized.push(MeetingItem {
            id: item.id.clone(),
            title: clean.title,
            date: clean.date,
            start_time: clean.start_time,
            duration_minutes: clean.duration_minutes,
            reminder_lead_seconds: clean.reminder_lead_seconds,
            repeat: clean.repeat,
            repeat_interval: clean.repeat_interval,
            repeat_weekdays: clean.repeat_weekdays,
            repeat_until: clean.repeat_until,
            occurrences,
            created_at: item.created_at.clone(),
            updated_at: item.updated_at.clone(),
        });
    }
    Ok(normalized)
}
