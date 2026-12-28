//! Local meeting schedule stored as one JSON file next to the other data files.
//!
//! A meeting is a single row, optionally with a recurrence series. Repeating
//! meetings are stored once (not expanded into per-date rows): the date is the
//! series anchor, and the frontend derives occurrences from the repeat
//! settings. Series fields (title, start time, duration, repeat rule) belong to
//! the whole series, while per-occurrence content (location, notes, summary
//! and linked todo ids) lives in `occurrences`, keyed by `YYYY-MM-DD`. Each
//! occurrence is independent: nothing is shared with or inherited from another
//! date.
//!
//! The todo side derives its linked meetings from `occurrences[*].todo_ids` in
//! this single source of truth, so the todo file layout stays untouched.
//!
//! The file uses the same safety rules as `todos.json`: atomic temp-file
//! replacement, quarantine of corrupt content, and a read-only mode when a file
//! cannot be safely read (for example, one written by a newer build).

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use chrono::{Datelike, Duration, Local, NaiveDate};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::todo::StoreHealth;

/// Schema version this build writes. Version 1/2 files (series-level location,
/// notes and todo ids) are still read: their content is attached in memory to
/// the next occurrence on or after today (or the last occurrence for a series
/// that has already ended; a one-off keeps its own date) and the file is
/// upgraded the next time it is written.
pub const MEETING_SCHEMA_VERSION: u32 = 3;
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
/// Hard caps on linked todo ids so one occurrence cannot grow without bound.
pub const MAX_LINKED_TODOS: usize = 50;
pub const MAX_TODO_ID_CHARS: usize = 128;

const ERR_EMPTY_TITLE: &str = "会议主题不能为空";
const ERR_TITLE_TOO_LONG: &str = "会议主题最多 200 个字符";
const ERR_FULL: &str = "会议数量已达上限 500 个";
const ERR_MISSING_ID: &str = "会议不存在";
const ERR_BAD_DATE: &str = "会议日期格式应为 YYYY-MM-DD";
const ERR_BAD_OCCURRENCE_DATE: &str = "会议周期日期格式应为 YYYY-MM-DD";
const ERR_BAD_TIME: &str = "开始时间格式应为 HH:MM";
const ERR_BAD_DURATION: &str = "会议时长必须是 1 到 1440 分钟的整数";
const ERR_LOCATION_TOO_LONG: &str = "地点最多 200 个字符";
const ERR_NOTES_TOO_LONG: &str = "备注最多 2000 个字符";
const ERR_SUMMARY_TOO_LONG: &str = "会议总结最多 10000 个字符";
const ERR_TOO_MANY_OCCURRENCES: &str = "单个会议最多保存 1000 个周期的内容";
const ERR_OCCURRENCE_OUT_OF_SERIES: &str = "会议周期日期不在该会议的日程内";
const ERR_BAD_REPEAT: &str = "重复规则只能是每天/每周/每月/不重复";
const ERR_BAD_INTERVAL: &str = "重复间隔必须是 1 到 99 的整数";
const ERR_WEEKLY_EMPTY: &str = "每周重复至少选择一天";
const ERR_BAD_WEEKDAY: &str = "每周重复日期必须是周一到周日";
const ERR_BAD_UNTIL: &str = "结束日期格式应为 YYYY-MM-DD";
const ERR_UNTIL_BEFORE_START: &str = "结束日期不能早于会议日期";
const ERR_EMPTY_SERIES: &str = "结束日期前没有符合条件的会议日期";
const ERR_TOO_MANY_TODO_LINKS: &str = "单次会议最多关联 50 条待办";
const ERR_BAD_TODO_ID: &str = "待办 ID 不能为空且最多 128 个字符";
const ERR_READ_ONLY: &str = "会议文件无法安全读取（可能是较新版本或已损坏），已暂停写入以保护原文件；请修复或移走 meetings.json 后重启";

/// Content that belongs to one occurrence date only. Empty fields are omitted
/// when the occurrence has no content at all.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeetingOccurrenceData {
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub summary: String,
    /// Linked todo ids, trimmed and deduplicated.
    #[serde(default)]
    pub todo_ids: Vec<String>,
}

impl MeetingOccurrenceData {
    fn is_empty(&self) -> bool {
        self.location.is_empty()
            && self.notes.is_empty()
            && self.summary.is_empty()
            && self.todo_ids.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeetingItem {
    pub id: String,
    pub title: String,
    /// Start anchor in local wall-clock `YYYY-MM-DD`.
    pub date: String,
    /// Local wall-clock `HH:MM`.
    pub start_time: String,
    /// Planned duration in minutes, 1–1440.
    pub duration_minutes: u32,
    /// `none` | `daily` | `weekly` | `monthly`.
    #[serde(default = "default_repeat")]
    pub repeat: String,
    /// Every N days/weeks/months. Always 1 when `repeat` is `none`.
    #[serde(default = "default_interval")]
    pub repeat_interval: u32,
    /// Monday=1 … Sunday=7. Sorted, deduplicated, non-empty only for weekly.
    #[serde(default)]
    pub repeat_weekdays: Vec<u8>,
    /// Inclusive last possible date for a repeating series.
    #[serde(default)]
    pub repeat_until: Option<String>,
    /// Per-occurrence content keyed by local `YYYY-MM-DD`. Dates that are not
    /// produced by the current repeat rule are kept so schedule edits never
    /// destroy content; they are simply not shown until the date occurs again.
    #[serde(default)]
    pub occurrences: BTreeMap<String, MeetingOccurrenceData>,
    pub created_at: String,
    pub updated_at: String,
}

fn default_repeat() -> String {
    "none".to_string()
}

fn default_interval() -> u32 {
    1
}

/// Content for one occurrence date in a create/update request. Omitted fields
/// keep the stored value for the target occurrence (empty when none); an empty
/// string or list clears that field.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct MeetingOccurrenceInput {
    #[serde(default)]
    pub location: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub todo_ids: Option<Vec<String>>,
}

/// Fields accepted when creating or replacing a meeting. `update` takes the
/// complete desired series state plus optional content for one occurrence so a
/// cancelled edit never sends a partial patch.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct MeetingInput {
    pub title: String,
    pub date: String,
    pub start_time: String,
    pub duration_minutes: u32,
    /// Omitted means `none`.
    #[serde(default)]
    pub repeat: Option<String>,
    #[serde(default)]
    pub repeat_interval: Option<u32>,
    #[serde(default)]
    pub repeat_weekdays: Option<Vec<u8>>,
    #[serde(default)]
    pub repeat_until: Option<String>,
    /// Occurrence whose content is being edited. Defaults to the first
    /// occurrence of the series (or the one-off's `date`).
    #[serde(default)]
    pub occurrence_date: Option<String>,
    /// Content for `occurrence_date`. Omitting it leaves stored occurrence
    /// content untouched, except that a one-off's content follows the meeting
    /// when it changes kind and collapsing a series to a one-off drops the
    /// other dates. Sending every field as empty removes the record.
    #[serde(default)]
    pub occurrence: Option<MeetingOccurrenceInput>,
}

#[derive(Deserialize)]
struct MeetingFileHeader {
    version: u32,
}

#[derive(Deserialize)]
struct MeetingFileIn {
    version: u32,
    #[serde(default)]
    items: Vec<MeetingItemIn>,
}

/// Stored row as read from disk. Legacy versions carry `location`, `notes` and
/// `todo_ids` at the top level; version 3 carries `occurrences` instead.
#[derive(Deserialize)]
struct MeetingItemIn {
    id: String,
    title: String,
    date: String,
    start_time: String,
    duration_minutes: u32,
    #[serde(default)]
    location: String,
    #[serde(default)]
    notes: String,
    #[serde(default = "default_repeat")]
    repeat: String,
    #[serde(default = "default_interval")]
    repeat_interval: u32,
    #[serde(default)]
    repeat_weekdays: Vec<u8>,
    #[serde(default)]
    repeat_until: Option<String>,
    #[serde(default)]
    todo_ids: Vec<String>,
    #[serde(default)]
    occurrences: BTreeMap<String, MeetingOccurrenceData>,
    created_at: String,
    updated_at: String,
}

#[derive(Serialize)]
struct MeetingFileOut<'a> {
    version: u32,
    items: &'a [MeetingItem],
}

impl MeetingFileOut<'_> {
    fn to_json(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self).map_err(|e| e.to_string())
    }
}

#[derive(Debug, PartialEq, Eq)]
struct CleanMeeting {
    title: String,
    date: String,
    start_time: String,
    duration_minutes: u32,
    repeat: String,
    repeat_interval: u32,
    repeat_weekdays: Vec<u8>,
    repeat_until: Option<String>,
}

/// Persisted meeting schedule. All mutations happen under one mutex, and every
/// successful mutation rewrites the file atomically before publishing the new
/// in-memory list.
pub struct MeetingStore {
    file: PathBuf,
    items: Mutex<Vec<MeetingItem>>,
    /// Bumped per create so two meetings made in the same millisecond still get
    /// distinct ids.
    seq: AtomicU64,
    /// Set when load found content it cannot safely write back. Every mutation
    /// is refused while set so a damaged or newer file is never overwritten.
    read_only: AtomicBool,
    /// Why load left the list empty; mirrors `read_only` and the quarantine
    /// path so the UI can explain the empty schedule.
    load_error: Mutex<Option<String>>,
    /// Where corrupt content was moved (`.bad` / `.bad.N`).
    quarantined_to: Mutex<Option<String>>,
}

impl MeetingStore {
    /// Missing file = empty writable list. Corrupt content is moved aside to
    /// `meetings.json.bad`; if it cannot be preserved, or the file is from a
    /// newer schema or cannot be read, the store stays read-only.
    pub fn load(file: PathBuf) -> Self {
        Self::load_at(file, Local::now().date_naive())
    }

    /// `load` with an explicit "today" so legacy migration targets are
    /// deterministic in tests.
    fn load_at(file: PathBuf, today: NaiveDate) -> Self {
        let (items, read_only, load_error, quarantined_to) =
            match fs::read_to_string(&file) {
                Ok(text) => match serde_json::from_str::<MeetingFileHeader>(&text) {
                    Ok(header) if (1..=MEETING_SCHEMA_VERSION).contains(&header.version) => {
                        match serde_json::from_str::<MeetingFileIn>(&text) {
                            Ok(parsed) => {
                                match normalize_stored_items(&parsed.items, parsed.version, today)
                                {
                                    Ok(normalized) => (normalized, false, None, None),
                                    Err(error) => quarantine_failure(&file, &error),
                                }
                            }
                            Err(error) => {
                                quarantine_failure(&file, &error.to_string())
                            }
                        }
                    }
                    Ok(header) => {
                        let message = format!(
                            "meetings.json 版本 {} 不受支持（本程序支持 1–{}）",
                            header.version,
                            MEETING_SCHEMA_VERSION
                        );
                        crate::twarn!(
                            "meeting",
                            "{}（原路径 {}），已跳过读取且暂停写入",
                            message,
                            file.display()
                        );
                        (Vec::new(), true, Some(message), None)
                    }
                    Err(error) => quarantine_failure(&file, &error.to_string()),
                },
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    (Vec::new(), false, None, None)
                }
                Err(error) => {
                    let message = format!(
                        "会议文件无法读取（{}），已暂停写入以保护原文件",
                        error
                    );
                    crate::twarn!(
                        "meeting",
                        "meetings.json 无法读取（{}），原路径 {}，已跳过读取且暂停写入",
                        error,
                        file.display()
                    );
                    (Vec::new(), true, Some(message), None)
                }
            };
        Self {
            file,
            items: Mutex::new(items),
            seq: AtomicU64::new(0),
            read_only: AtomicBool::new(read_only),
            load_error: Mutex::new(load_error),
            quarantined_to: Mutex::new(quarantined_to),
        }
    }

    /// Store health for the UI: read-only lock and load/quarantine diagnostics.
    pub fn health(&self) -> StoreHealth {
        StoreHealth {
            path: self.file.display().to_string(),
            read_only: self.read_only.load(Ordering::SeqCst),
            load_error: self.load_error.lock().clone(),
            quarantined_to: self.quarantined_to.lock().clone(),
        }
    }

    fn check_writable(&self) -> Result<(), String> {
        if self.read_only.load(Ordering::SeqCst) {
            Err(ERR_READ_ONLY.to_string())
        } else {
            Ok(())
        }
    }

    /// Return a deterministic copy sorted by start date, start time, then title.
    pub fn list(&self) -> Vec<MeetingItem> {
        let mut items = self.items.lock().clone();
        sort_items(&mut items);
        items
    }

    pub fn create(&self, input: MeetingInput) -> Result<MeetingItem, String> {
        self.check_writable()?;
        let clean = clean_series_input(&input)?;
        // Validated for wire symmetry, but creation content always belongs to
        // the first real occurrence so no hidden record can be invented on a
        // date the series never produces.
        let _ = clean_occurrence_date(input.occurrence_date.as_deref())?;
        let content = match input.occurrence.as_ref() {
            Some(occurrence) => Some(apply_occurrence(None, occurrence)?),
            None => None,
        };
        let first_date = first_occurrence_date(&clean)?;
        let mut occurrences = BTreeMap::new();
        if let Some(content) = content {
            if !content.is_empty() {
                occurrences.insert(first_date, content);
            }
        }
        let mut items = self.items.lock();
        if items.len() >= MAX_MEETINGS {
            return Err(ERR_FULL.to_string());
        }
        let now = Local::now();
        let seq = self.seq.fetch_add(1, Ordering::Relaxed) + 1;
        let stamp = now.to_rfc3339();
        let item = MeetingItem {
            id: format!("m{}-{}", now.timestamp_millis(), seq),
            title: clean.title,
            date: clean.date,
            start_time: clean.start_time,
            duration_minutes: clean.duration_minutes,
            repeat: clean.repeat,
            repeat_interval: clean.repeat_interval,
            repeat_weekdays: clean.repeat_weekdays,
            repeat_until: clean.repeat_until,
            occurrences,
            created_at: stamp.clone(),
            updated_at: stamp,
        };
        let mut next = items.clone();
        next.push(item.clone());
        sort_items(&mut next);
        self.commit(&mut items, next)?;
        Ok(item)
    }

    /// Replace one meeting's series fields and, when `occurrence` is supplied,
    /// the content of one occurrence, preserving the meeting id and creation
    /// time. Other occurrences keep their own content.
    pub fn update(&self, id: &str, input: MeetingInput) -> Result<MeetingItem, String> {
        self.check_writable()?;
        let clean = clean_series_input(&input)?;
        let requested_date = clean_occurrence_date(input.occurrence_date.as_deref())?;
        let first_date = first_occurrence_date(&clean)?;
        let mut items = self.items.lock();
        let index = items
            .iter()
            .position(|item| item.id == id)
            .ok_or_else(|| ERR_MISSING_ID.to_string())?;
        let old = &items[index];
        let old_repeat = old.repeat.as_str();
        let new_repeat = clean.repeat.as_str();
        // One-off meetings have a single occurrence: collapsing a series to a
        // one-off drops the other dates, and expanding a one-off seeds only the
        // first occurrence of the new series.
        let mut occurrences = if old_repeat == "none" || new_repeat == "none" {
            BTreeMap::new()
        } else {
            old.occurrences.clone()
        };
        let target_date = if new_repeat == "none" {
            clean.date.clone()
        } else if old_repeat == "none" {
            first_date
        } else {
            // Without an explicit occurrence date, recurring content belongs
            // to the first real occurrence, never to an anchor date that the
            // repeat rule does not produce. An explicit date is accepted when
            // it is a real occurrence of the new or old schedule, or already
            // holds a stored record (an orphan the user is editing/clearing);
            // arbitrary hidden records are rejected.
            match requested_date.clone() {
                Some(requested) => {
                    let old_clean = clean_series(
                        &old.title,
                        &old.date,
                        &old.start_time,
                        old.duration_minutes,
                        &old.repeat,
                        old.repeat_interval,
                        &old.repeat_weekdays,
                        old.repeat_until.as_deref(),
                    )
                    .ok();
                    let allowed = is_occurrence_date(&clean, &requested)
                        || old.occurrences.contains_key(&requested)
                        || old_clean
                            .as_ref()
                            .is_some_and(|spec| is_occurrence_date(spec, &requested));
                    if !allowed {
                        return Err(ERR_OCCURRENCE_OUT_OF_SERIES.to_string());
                    }
                    requested
                }
                None => first_date,
            }
        };
        // The stored record the edit applies to: a one-off's content moves
        // with the meeting, a recurring occurrence keeps its own record.
        let existing = if old_repeat == "none" {
            old.occurrences.get(&old.date)
        } else {
            old.occurrences.get(&target_date)
        };
        match input.occurrence.as_ref() {
            Some(occurrence) => {
                let content = apply_occurrence(existing, occurrence)?;
                if content.is_empty() {
                    occurrences.remove(&target_date);
                } else {
                    occurrences.insert(target_date, content);
                }
            }
            None => {
                // No occurrence payload: recurring occurrences stay untouched;
                // a one-off's content follows the meeting when it changes kind.
                if old_repeat == "none" {
                    if let Some(existing) = existing {
                        occurrences.insert(target_date, existing.clone());
                    }
                } else if new_repeat == "none" {
                    if let Some(existing) = old.occurrences.get(&clean.date) {
                        occurrences.insert(clean.date.clone(), existing.clone());
                    }
                }
            }
        }
        if occurrences.len() > MAX_OCCURRENCE_RECORDS {
            return Err(ERR_TOO_MANY_OCCURRENCES.to_string());
        }
        let updated = MeetingItem {
            id: old.id.clone(),
            title: clean.title,
            date: clean.date,
            start_time: clean.start_time,
            duration_minutes: clean.duration_minutes,
            repeat: clean.repeat,
            repeat_interval: clean.repeat_interval,
            repeat_weekdays: clean.repeat_weekdays,
            repeat_until: clean.repeat_until,
            occurrences,
            created_at: old.created_at.clone(),
            updated_at: Local::now().to_rfc3339(),
        };
        let mut next = items.clone();
        next[index] = updated.clone();
        sort_items(&mut next);
        self.commit(&mut items, next)?;
        Ok(updated)
    }

    /// Remove one meeting (its whole series when repeating). Returns 1.
    pub fn delete(&self, id: &str) -> Result<u32, String> {
        self.check_writable()?;
        let mut items = self.items.lock();
        let before = items.len();
        let next: Vec<MeetingItem> = items.iter().filter(|item| item.id != id).cloned().collect();
        if next.len() == before {
            return Err(ERR_MISSING_ID.to_string());
        }
        self.commit(&mut items, next)?;
        Ok(1)
    }

    /// Persist first, then publish: a failed write leaves the previous list and
    /// file intact.
    fn commit(&self, items: &mut Vec<MeetingItem>, next: Vec<MeetingItem>) -> Result<(), String> {
        self.persist(&next)?;
        *items = next;
        Ok(())
    }

    fn persist(&self, items: &[MeetingItem]) -> Result<(), String> {
        if let Some(parent) = self.file.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let text = MeetingFileOut {
            version: MEETING_SCHEMA_VERSION,
            items,
        }
        .to_json()?;
        let tmp = sibling(&self.file, ".tmp");
        fs::write(&tmp, text).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &self.file).map_err(|e| e.to_string())?;
        Ok(())
    }
}

fn clean_series_input(input: &MeetingInput) -> Result<CleanMeeting, String> {
    clean_series(
        &input.title,
        &input.date,
        &input.start_time,
        input.duration_minutes,
        input.repeat.as_deref().unwrap_or("none"),
        input.repeat_interval.unwrap_or(1),
        input.repeat_weekdays.as_deref().unwrap_or(&[]),
        input.repeat_until.as_deref(),
    )
}

#[allow(clippy::too_many_arguments)]
fn clean_series(
    title: &str,
    date: &str,
    start_time: &str,
    duration_minutes: u32,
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
        repeat: repeat.to_string(),
        repeat_interval,
        repeat_weekdays: weekdays,
        repeat_until: until,
    })
}

fn clean_occurrence_value(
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
fn apply_occurrence(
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

fn clean_occurrence(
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

fn clean_occurrence_date(value: Option<&str>) -> Result<Option<String>, String> {
    match value.map(str::trim).filter(|value| !value.is_empty()) {
        Some(raw) => clean_date(raw, ERR_BAD_OCCURRENCE_DATE).map(Some),
        None => Ok(None),
    }
}

/// Trim, validate and deduplicate linked todo ids while preserving order.
fn clean_todo_ids(ids: &[String]) -> Result<Vec<String>, String> {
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

fn clean_text(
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

fn clean_date(value: &str, error: &str) -> Result<String, String> {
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

fn parse_date(value: &str) -> Result<NaiveDate, String> {
    NaiveDate::parse_from_str(value, "%Y-%m-%d").map_err(|_| ERR_BAD_DATE.to_string())
}

fn format_date(date: NaiveDate) -> String {
    format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day())
}

fn is_strict_date(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| index == 4 || index == 7 || byte.is_ascii_digit())
}

fn clean_start_time(value: &str) -> Result<String, String> {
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

fn check_duration(minutes: u32) -> Result<(), String> {
    if (1..=MAX_DURATION_MINUTES).contains(&minutes) {
        Ok(())
    } else {
        Err(ERR_BAD_DURATION.to_string())
    }
}

/// First date the recurrence can produce on or after its anchor. Used to catch
/// an end date that excludes every selected weekday before any occurrence, and
/// to place legacy series-level content and newly recurring content.
fn first_occurrence(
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

fn first_occurrence_date(clean: &CleanMeeting) -> Result<String, String> {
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

fn days_in_month(year: i32, month: u32) -> u32 {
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

fn ceil_div(value: i64, divisor: i64) -> i64 {
    if value <= 0 {
        0
    } else {
        (value + divisor - 1) / divisor
    }
}

/// First occurrence of the series on or after `from`, ignoring `repeat_until`.
fn first_occurrence_on_or_after(clean: &CleanMeeting, from: NaiveDate) -> Option<NaiveDate> {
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

/// Last occurrence of the series on or before `limit`, ignoring `repeat_until`.
fn last_occurrence_on_or_before(clean: &CleanMeeting, limit: NaiveDate) -> Option<NaiveDate> {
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
fn is_occurrence_date(clean: &CleanMeeting, date: &str) -> bool {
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
fn migration_occurrence_date(clean: &CleanMeeting, today: NaiveDate) -> Result<String, String> {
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

/// Validate stored rows and return the normalized in-memory copy so a valid
/// legacy file with stale repeat fields cannot confuse the frontend. Version
/// 1/2 rows keep their series-level location/notes/todo ids on the next
/// occurrence (or the last one for an ended series); version 3 rows normalize
/// `occurrences` and drop records whose content is entirely empty.
fn normalize_stored_items(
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
            &item.repeat,
            item.repeat_interval,
            &item.repeat_weekdays,
            item.repeat_until.as_deref(),
        )?;
        let mut occurrences = BTreeMap::new();
        let has_legacy_content = !item.location.trim().is_empty()
            || !item.notes.trim().is_empty()
            || !item.todo_ids.is_empty();
        if version < MEETING_SCHEMA_VERSION || (item.occurrences.is_empty() && has_legacy_content) {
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

fn sort_items(items: &mut [MeetingItem]) {
    items.sort_by(|a, b| {
        a.date
            .cmp(&b.date)
            .then_with(|| a.start_time.cmp(&b.start_time))
            .then_with(|| a.title.cmp(&b.title))
            .then_with(|| a.created_at.cmp(&b.created_at))
            .then_with(|| a.id.cmp(&b.id))
    });
}

fn sibling(file: &Path, suffix: &str) -> PathBuf {
    let mut raw = file.as_os_str().to_os_string();
    raw.push(suffix);
    PathBuf::from(raw)
}

/// Move corrupt content aside without clobbering an earlier `.bad` copy,
/// returning where the bad bytes were preserved. A failed rename leaves the
/// original in place, so load stays read-only and a later save cannot
/// overwrite it.
fn quarantine(file: &Path) -> Option<PathBuf> {
    let first = sibling(file, ".bad");
    if !first.exists() {
        return fs::rename(file, &first).ok().map(|()| first);
    }
    for index in 1..=999u32 {
        let candidate = sibling(file, &format!(".bad.{index}"));
        if !candidate.exists() {
            return fs::rename(file, &candidate).ok().map(|()| candidate);
        }
    }
    None
}

/// Quarantine a file that failed to parse or normalize, logging the original
/// path and the preserved copy, and report the load outcome for `health()`.
fn quarantine_failure(
    file: &Path,
    reason: &str,
) -> (Vec<MeetingItem>, bool, Option<String>, Option<String>) {
    let quarantined_to = quarantine(file).map(|path| path.display().to_string());
    match &quarantined_to {
        Some(path) => crate::twarn!(
            "meeting",
            "meetings.json 加载失败（{}），原路径 {} 已隔离到 {}",
            reason,
            file.display(),
            path
        ),
        None => crate::twarn!(
            "meeting",
            "meetings.json 加载失败（{}），原路径 {} 无法改名保留，已暂停写入",
            reason,
            file.display()
        ),
    }
    let read_only = quarantined_to.is_none();
    let message = if read_only {
        format!("会议文件内容无效（{reason}），且原文件无法改名保留，已暂停写入")
    } else {
        format!("会议文件内容无效（{reason}），损坏内容已改名保留")
    };
    (Vec::new(), read_only, Some(message), quarantined_to)
}

#[cfg(test)]
mod tests {
    use super::*;

    static TEST_UNIQUE: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "flowdesk-meeting-{}-{}-{}",
                std::process::id(),
                name,
                TEST_UNIQUE.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn file(&self) -> PathBuf {
            self.0.join("meetings.json")
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn store(dir: &TempDir) -> MeetingStore {
        MeetingStore::load(dir.file())
    }

    fn input(title: &str) -> MeetingInput {
        MeetingInput {
            title: title.to_string(),
            date: "2026-12-21".to_string(),
            start_time: "10:00".to_string(),
            duration_minutes: 60,
            ..Default::default()
        }
    }

    fn occurrence(location: &str, notes: &str, summary: &str) -> MeetingOccurrenceInput {
        MeetingOccurrenceInput {
            location: Some(location.to_string()),
            notes: Some(notes.to_string()),
            summary: Some(summary.to_string()),
            todo_ids: None,
        }
    }

    fn cleared_occurrence() -> MeetingOccurrenceInput {
        MeetingOccurrenceInput {
            location: Some(String::new()),
            notes: Some(String::new()),
            summary: Some(String::new()),
            todo_ids: Some(Vec::new()),
        }
    }

    fn clean_series_for_test(
        date: &str,
        repeat: &str,
        interval: u32,
        weekdays: &[u8],
        until: Option<&str>,
    ) -> CleanMeeting {
        clean_series("会议", date, "10:00", 60, repeat, interval, weekdays, until).unwrap()
    }

    fn weekly_input(title: &str) -> MeetingInput {
        MeetingInput {
            repeat: Some("weekly".to_string()),
            repeat_interval: Some(1),
            repeat_weekdays: Some(vec![3, 1, 3]),
            repeat_until: Some("2027-01-31".to_string()),
            occurrence: Some(occurrence("  会议室 A  ", "  带上进度  ", "  本周结论  ")),
            ..input(title)
        }
    }

    fn occurrence_at<'a>(item: &'a MeetingItem, date: &str) -> &'a MeetingOccurrenceData {
        item.occurrences
            .get(date)
            .unwrap_or_else(|| panic!("missing occurrence {date}: {:?}", item.occurrences))
    }

    #[test]
    fn create_trims_normalizes_and_persists() {
        let dir = TempDir::new("create");
        let s = store(&dir);
        let item = s.create(weekly_input("  项目周会  ")).unwrap();
        assert_eq!(item.title, "项目周会");
        assert_eq!(item.repeat_weekdays, vec![1, 3]);
        assert_eq!(item.repeat_interval, 1);
        assert!(item.id.starts_with('m'));
        // Content is stored on the first occurrence of the series only.
        assert_eq!(item.occurrences.len(), 1);
        let data = occurrence_at(&item, "2026-12-21");
        assert_eq!(data.location, "会议室 A");
        assert_eq!(data.notes, "带上进度");
        assert_eq!(data.summary, "本周结论");
        assert!(data.todo_ids.is_empty());
        let text = fs::read_to_string(dir.file()).unwrap();
        assert!(text.contains("\"version\": 3"));
        let written: serde_json::Value = serde_json::from_str(&text).unwrap();
        let row = &written["items"][0];
        assert!(row.get("location").is_none());
        assert!(row.get("notes").is_none());
        assert!(row.get("todo_ids").is_none());
        assert_eq!(row["occurrences"]["2026-12-21"]["location"], "会议室 A");
        assert_eq!(row["occurrences"]["2026-12-21"]["summary"], "本周结论");
        assert_eq!(s.list(), vec![item.clone()]);
        drop(s);
        let reloaded = store(&dir);
        assert_eq!(reloaded.list(), vec![item]);
    }

    #[test]
    fn validation_rejects_bad_fields() {
        let dir = TempDir::new("validation");
        let s = store(&dir);

        let mut bad = input(" ");
        assert_eq!(s.create(bad.clone()).unwrap_err(), ERR_EMPTY_TITLE);
        bad = input(&"会".repeat(MAX_TITLE_CHARS + 1));
        assert_eq!(s.create(bad).unwrap_err(), ERR_TITLE_TOO_LONG);

        let mut bad = input("会议");
        bad.date = "2026-02-30".into();
        assert_eq!(s.create(bad).unwrap_err(), ERR_BAD_DATE);
        bad = input("会议");
        bad.date = "2026-2-3".into();
        assert_eq!(s.create(bad).unwrap_err(), ERR_BAD_DATE);

        bad = input("会议");
        bad.start_time = "24:00".into();
        assert_eq!(s.create(bad).unwrap_err(), ERR_BAD_TIME);
        bad = input("会议");
        bad.start_time = "9:00".into();
        assert_eq!(s.create(bad).unwrap_err(), ERR_BAD_TIME);

        bad = input("会议");
        bad.duration_minutes = 0;
        assert_eq!(s.create(bad).unwrap_err(), ERR_BAD_DURATION);
        bad = input("会议");
        bad.duration_minutes = MAX_DURATION_MINUTES + 1;
        assert_eq!(s.create(bad).unwrap_err(), ERR_BAD_DURATION);

        bad = input("会议");
        bad.occurrence = Some(MeetingOccurrenceInput {
            location: Some("地".repeat(MAX_LOCATION_CHARS + 1)),
            ..Default::default()
        });
        assert_eq!(s.create(bad).unwrap_err(), ERR_LOCATION_TOO_LONG);
        bad = input("会议");
        bad.occurrence = Some(MeetingOccurrenceInput {
            notes: Some("注".repeat(MAX_NOTES_CHARS + 1)),
            ..Default::default()
        });
        assert_eq!(s.create(bad).unwrap_err(), ERR_NOTES_TOO_LONG);
        bad = input("会议");
        bad.occurrence = Some(MeetingOccurrenceInput {
            summary: Some("结".repeat(MAX_SUMMARY_CHARS + 1)),
            ..Default::default()
        });
        assert_eq!(s.create(bad).unwrap_err(), ERR_SUMMARY_TOO_LONG);
        bad = input("会议");
        bad.occurrence_date = Some("2026-13-01".into());
        assert_eq!(s.create(bad).unwrap_err(), ERR_BAD_OCCURRENCE_DATE);
        // A summary at the cap is accepted.
        let mut max_summary = input("会议");
        max_summary.occurrence = Some(MeetingOccurrenceInput {
            summary: Some("结".repeat(MAX_SUMMARY_CHARS)),
            ..Default::default()
        });
        assert_eq!(
            occurrence_at(&s.create(max_summary).unwrap(), "2026-12-21")
                .summary
                .chars()
                .count(),
            MAX_SUMMARY_CHARS
        );
    }

    #[test]
    fn repeat_fields_are_validated_and_normalized() {
        let dir = TempDir::new("repeat");
        let s = store(&dir);

        let mut bad = input("会议");
        bad.repeat = Some("yearly".into());
        assert_eq!(s.create(bad).unwrap_err(), ERR_BAD_REPEAT);

        bad = input("会议");
        bad.repeat = Some("daily".into());
        bad.repeat_interval = Some(0);
        assert_eq!(s.create(bad.clone()).unwrap_err(), ERR_BAD_INTERVAL);
        bad.repeat_interval = Some(MAX_INTERVAL + 1);
        assert_eq!(s.create(bad).unwrap_err(), ERR_BAD_INTERVAL);

        bad = input("会议");
        bad.repeat = Some("weekly".into());
        bad.repeat_weekdays = Some(vec![]);
        assert_eq!(s.create(bad.clone()).unwrap_err(), ERR_WEEKLY_EMPTY);
        bad.repeat_weekdays = Some(vec![0]);
        assert_eq!(s.create(bad.clone()).unwrap_err(), ERR_BAD_WEEKDAY);
        bad.repeat_weekdays = Some(vec![8]);
        assert_eq!(s.create(bad).unwrap_err(), ERR_BAD_WEEKDAY);

        bad = input("会议");
        bad.repeat = Some("daily".into());
        bad.repeat_until = Some("2026-12-20".into());
        assert_eq!(s.create(bad.clone()).unwrap_err(), ERR_UNTIL_BEFORE_START);
        bad.repeat_until = Some("2026/12/31".into());
        assert_eq!(s.create(bad).unwrap_err(), ERR_BAD_UNTIL);

        // A weekly end date that stops before any selected weekday is rejected:
        // start is Thursday 2026-12-17, selected weekday is Monday.
        let mut empty_series = input("会议");
        empty_series.date = "2026-12-17".into();
        empty_series.repeat = Some("weekly".into());
        empty_series.repeat_weekdays = Some(vec![1]);
        empty_series.repeat_until = Some("2026-12-17".into());
        assert_eq!(s.create(empty_series).unwrap_err(), ERR_EMPTY_SERIES);

        // The same series with an end date that reaches Monday is valid.
        let mut one_day = input("会议");
        one_day.date = "2026-12-17".into();
        one_day.repeat = Some("weekly".into());
        one_day.repeat_weekdays = Some(vec![1]);
        one_day.repeat_until = Some("2026-12-21".into());
        let created = s.create(one_day).unwrap();
        assert_eq!(created.repeat_weekdays, vec![1]);

        // Non-repeating meetings normalize repeat-only fields away.
        let mut none = input("单次会议");
        none.repeat = Some("none".into());
        none.repeat_interval = Some(9);
        none.repeat_weekdays = Some(vec![1, 2]);
        none.repeat_until = Some("2027-01-01".into());
        let item = s.create(none).unwrap();
        assert_eq!(item.repeat, "none");
        assert_eq!(item.repeat_interval, 1);
        assert!(item.repeat_weekdays.is_empty());
        assert_eq!(item.repeat_until, None);

        // Daily/monthly ignore weekday lists and store normalized values.
        let mut monthly = input("月会");
        monthly.date = "2026-01-31".into();
        monthly.repeat = Some("monthly".into());
        monthly.repeat_weekdays = Some(vec![7]);
        let item = s.create(monthly).unwrap();
        assert_eq!(item.repeat, "monthly");
        assert!(item.repeat_weekdays.is_empty());
    }

    #[test]
    fn linked_todos_are_cleaned_persisted_and_validated() {
        let dir = TempDir::new("todo-links");
        let s = store(&dir);

        let mut with_links = input("带待办");
        with_links.occurrence = Some(MeetingOccurrenceInput {
            todo_ids: Some(vec![" t1 ".into(), "t2".into(), "t1".into(), "  ".into()]),
            ..Default::default()
        });
        assert_eq!(s.create(with_links).unwrap_err(), ERR_BAD_TODO_ID);

        let mut with_links = input("带待办");
        with_links.occurrence = Some(MeetingOccurrenceInput {
            todo_ids: Some(vec![" t1 ".into(), "t2".into(), "t1".into()]),
            ..Default::default()
        });
        let created = s.create(with_links).unwrap();
        assert_eq!(
            occurrence_at(&created, "2026-12-21").todo_ids,
            vec!["t1", "t2"]
        );
        let text = fs::read_to_string(dir.file()).unwrap();
        assert!(text.contains("\"todo_ids\""));
        assert_eq!(store(&dir).list(), vec![created.clone()]);

        // Clearing every field removes the empty occurrence record.
        let mut cleared = input("带待办");
        cleared.occurrence = Some(cleared_occurrence());
        let updated = s.update(&created.id, cleared).unwrap();
        assert!(updated.occurrences.is_empty());

        let mut restored = input("带待办");
        restored.occurrence = Some(MeetingOccurrenceInput {
            todo_ids: Some(vec!["t3".into()]),
            ..Default::default()
        });
        let updated = s.update(&created.id, restored).unwrap();
        assert_eq!(occurrence_at(&updated, "2026-12-21").todo_ids, vec!["t3"]);
        assert_eq!(store(&dir).list(), vec![updated]);

        let mut too_many = input("太多");
        too_many.occurrence = Some(MeetingOccurrenceInput {
            todo_ids: Some((0..=MAX_LINKED_TODOS).map(|i| format!("t{i}")).collect()),
            ..Default::default()
        });
        assert_eq!(s.create(too_many).unwrap_err(), ERR_TOO_MANY_TODO_LINKS);

        let mut too_long = input("太长");
        too_long.occurrence = Some(MeetingOccurrenceInput {
            todo_ids: Some(vec!["t".repeat(MAX_TODO_ID_CHARS + 1)]),
            ..Default::default()
        });
        assert_eq!(s.create(too_long).unwrap_err(), ERR_BAD_TODO_ID);

        // Duplicate ids within the input still count once after deduplication.
        let mut duplicates = input("重复");
        duplicates.occurrence = Some(MeetingOccurrenceInput {
            todo_ids: Some(
                (0..MAX_LINKED_TODOS)
                    .map(|i| format!("t{i}"))
                    .chain(std::iter::once("t0".into()))
                    .collect(),
            ),
            ..Default::default()
        });
        assert!(s.create(duplicates).is_ok());
    }

    #[test]
    fn occurrence_content_is_independent_per_date() {
        let dir = TempDir::new("per-occurrence");
        let s = store(&dir);
        let mut create = weekly_input("组会");
        create.repeat_until = None;
        create.occurrence = Some(occurrence("会议室 A", "第一周备注", "第一周总结"));
        let created = s.create(create).unwrap();
        assert_eq!(created.occurrences.len(), 1);
        assert_eq!(occurrence_at(&created, "2026-12-21").summary, "第一周总结");

        // Editing a later occurrence leaves the first one untouched.
        let mut second = input("组会");
        second.repeat = Some("weekly".into());
        second.repeat_weekdays = Some(vec![1]);
        second.occurrence_date = Some("2026-12-28".into());
        second.occurrence = Some(occurrence("会议室 B", "第二周备注", "第二周总结"));
        let updated = s.update(&created.id, second).unwrap();
        assert_eq!(occurrence_at(&updated, "2026-12-21").summary, "第一周总结");
        assert_eq!(occurrence_at(&updated, "2026-12-21").location, "会议室 A");
        assert_eq!(occurrence_at(&updated, "2026-12-28").summary, "第二周总结");
        assert_eq!(occurrence_at(&updated, "2026-12-28").location, "会议室 B");
        assert_eq!(occurrence_at(&updated, "2026-12-28").notes, "第二周备注");
        assert_eq!(store(&dir).list(), vec![updated.clone()]);

        // Clearing one occurrence's content removes only that record.
        let mut cleared = input("组会");
        cleared.repeat = Some("weekly".into());
        cleared.repeat_weekdays = Some(vec![1]);
        cleared.occurrence_date = Some("2026-12-28".into());
        cleared.occurrence = Some(cleared_occurrence());
        let updated = s.update(&created.id, cleared).unwrap();
        assert_eq!(updated.occurrences.len(), 1);
        assert_eq!(occurrence_at(&updated, "2026-12-21").summary, "第一周总结");

        // A series-only update (no occurrence content) keeps every record.
        let mut series_only = input("改名组会");
        series_only.repeat = Some("weekly".into());
        series_only.repeat_interval = Some(2);
        series_only.repeat_weekdays = Some(vec![1]);
        let updated = s.update(&created.id, series_only).unwrap();
        assert_eq!(updated.title, "改名组会");
        assert_eq!(updated.repeat_interval, 2);
        assert_eq!(occurrence_at(&updated, "2026-12-21").summary, "第一周总结");
        assert_eq!(store(&dir).list(), vec![updated]);
    }

    #[test]
    fn one_off_and_repeat_transitions_keep_content_rules() {
        let dir = TempDir::new("transitions");
        let s = store(&dir);

        // One-off: content follows the date; moving the date carries it along.
        let mut once = input("单次");
        once.occurrence = Some(occurrence("A", "N", "S"));
        let created = s.create(once).unwrap();
        assert_eq!(occurrence_at(&created, "2026-12-21").summary, "S");
        let mut moved = input("单次");
        moved.date = "2026-12-22".into();
        moved.occurrence = Some(occurrence("A2", "N2", "S2"));
        let updated = s.update(&created.id, moved).unwrap();
        assert_eq!(updated.occurrences.len(), 1);
        assert_eq!(occurrence_at(&updated, "2026-12-22").summary, "S2");

        // One-off -> recurring: content lands on the first occurrence of the
        // new series, even when the anchor itself is not a selected weekday.
        let mut expand = input("单次");
        expand.date = "2026-12-17".into(); // Thursday anchor
        expand.repeat = Some("weekly".into());
        expand.repeat_weekdays = Some(vec![1]);
        expand.occurrence = Some(occurrence("A3", "N3", "S3"));
        let expanded = s.update(&created.id, expand).unwrap();
        assert_eq!(expanded.occurrences.len(), 1);
        assert_eq!(occurrence_at(&expanded, "2026-12-21").summary, "S3");

        // Recurring -> recurring: another occurrence is added alongside.
        let mut another = input("单次");
        another.date = "2026-12-17".into();
        another.repeat = Some("weekly".into());
        another.repeat_weekdays = Some(vec![1]);
        another.occurrence_date = Some("2026-12-28".into());
        another.occurrence = Some(occurrence("B", "N4", "S4"));
        let two = s.update(&created.id, another).unwrap();
        assert_eq!(two.occurrences.len(), 2);
        assert_eq!(occurrence_at(&two, "2026-12-21").summary, "S3");
        assert_eq!(occurrence_at(&two, "2026-12-28").summary, "S4");

        // Recurring -> one-off: other dates are dropped; the target date's
        // content is the one supplied with the update.
        let mut collapse = input("单次");
        collapse.date = "2026-12-28".into();
        collapse.occurrence = Some(occurrence("C", "N5", "S5"));
        let collapsed = s.update(&created.id, collapse).unwrap();
        assert_eq!(collapsed.repeat, "none");
        assert_eq!(collapsed.occurrences.len(), 1);
        assert_eq!(occurrence_at(&collapsed, "2026-12-28").summary, "S5");

        // Collapsing without occurrence content keeps the content stored on
        // the resulting date.
        let mut back = input("单次");
        back.date = "2026-12-17".into();
        back.repeat = Some("weekly".into());
        back.repeat_weekdays = Some(vec![1]);
        back.occurrence = Some(occurrence("D", "N6", "S6"));
        let weekly = s.update(&created.id, back).unwrap();
        assert_eq!(occurrence_at(&weekly, "2026-12-21").summary, "S6");
        let mut collapse_keep = input("单次");
        collapse_keep.date = "2026-12-21".into();
        let kept = s.update(&created.id, collapse_keep).unwrap();
        assert_eq!(kept.occurrences.len(), 1);
        assert_eq!(occurrence_at(&kept, "2026-12-21").summary, "S6");
    }

    #[test]
    fn v1_file_loads_and_is_upgraded_to_v3_on_next_write() {
        let dir = TempDir::new("v1-migrate");
        let original = r#"{"version":1,"items":[{"id":"m1","title":"旧会议","date":"2026-12-17","start_time":"10:00","duration_minutes":60,"created_at":"x","updated_at":"x"}]}"#;
        fs::write(dir.file(), original).unwrap();

        let s = store(&dir);
        let items = s.list();
        assert_eq!(items.len(), 1);
        assert!(items[0].occurrences.is_empty());
        assert_eq!(fs::read_to_string(dir.file()).unwrap(), original);

        let mut replacement = input("升级后");
        replacement.occurrence = Some(MeetingOccurrenceInput {
            todo_ids: Some(vec!["t1".into()]),
            ..Default::default()
        });
        let updated = s.update("m1", replacement).unwrap();
        assert_eq!(occurrence_at(&updated, "2026-12-21").todo_ids, vec!["t1"]);
        let text = fs::read_to_string(dir.file()).unwrap();
        assert!(text.contains("\"version\": 3"));
        assert_eq!(store(&dir).list(), vec![updated]);
    }

    #[test]
    fn v2_file_migrates_series_content_to_next_or_last_occurrence() {
        let dir = TempDir::new("v2-migrate");
        let today = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap(); // Friday
                                                                    // Active Monday series: the next occurrence on/after Friday is 12-21.
        let active_anchor = "2026-10-19"; // Monday
        let ended_anchor = "2026-10-19";
        let ended_until = "2026-12-14"; // Monday
        let ended_last = "2026-12-14";
        let original = serde_json::json!({
            "version": 2,
            "items": [
                {
                    "id": "weekly",
                    "title": "组会",
                    "date": active_anchor,
                    "start_time": "09:30",
                    "duration_minutes": 60,
                    "location": "  会议室 A  ",
                    "notes": "  23213  ",
                    "repeat": "weekly",
                    "repeat_interval": 1,
                    "repeat_weekdays": [1],
                    "todo_ids": ["t1", "t2"],
                    "created_at": "x",
                    "updated_at": "x"
                },
                {
                    "id": "ended",
                    "title": "旧周会",
                    "date": ended_anchor,
                    "start_time": "11:00",
                    "duration_minutes": 30,
                    "location": "线上",
                    "notes": "已结束",
                    "repeat": "weekly",
                    "repeat_interval": 1,
                    "repeat_weekdays": [1],
                    "repeat_until": ended_until,
                    "todo_ids": [],
                    "created_at": "x",
                    "updated_at": "x"
                },
                {
                    "id": "once",
                    "title": "单次",
                    "date": "2026-12-18",
                    "start_time": "14:00",
                    "duration_minutes": 30,
                    "location": "线上",
                    "notes": "",
                    "repeat": "none",
                    "todo_ids": [],
                    "created_at": "x",
                    "updated_at": "x"
                }
            ]
        })
        .to_string();
        fs::write(dir.file(), &original).unwrap();

        let s = MeetingStore::load_at(dir.file(), today);
        let items = s.list();
        assert_eq!(items.len(), 3);
        let weekly = items.iter().find(|item| item.id == "weekly").unwrap();
        assert_eq!(weekly.occurrences.len(), 1);
        let data = occurrence_at(weekly, "2026-12-21");
        assert_eq!(data.location, "会议室 A");
        assert_eq!(data.notes, "23213");
        assert_eq!(data.summary, "");
        assert_eq!(data.todo_ids, vec!["t1", "t2"]);
        let ended = items.iter().find(|item| item.id == "ended").unwrap();
        assert_eq!(ended.occurrences.len(), 1);
        assert_eq!(occurrence_at(ended, ended_last).notes, "已结束");
        let once = items.iter().find(|item| item.id == "once").unwrap();
        assert_eq!(occurrence_at(once, "2026-12-18").location, "线上");
        // Loading migrates in memory only; the file is untouched.
        assert_eq!(fs::read_to_string(dir.file()).unwrap(), original);

        // The next write promotes the file to v3 with per-occurrence content.
        let mut rename = input("组会");
        rename.date = active_anchor.into();
        rename.start_time = "09:30".into();
        rename.repeat = Some("weekly".into());
        rename.repeat_weekdays = Some(vec![1]);
        let updated = s.update("weekly", rename).unwrap();
        assert_eq!(occurrence_at(&updated, "2026-12-21").summary, "");
        let text = fs::read_to_string(dir.file()).unwrap();
        assert!(text.contains("\"version\": 3"));
        let written: serde_json::Value = serde_json::from_str(&text).unwrap();
        let row = written["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == "weekly")
            .unwrap();
        assert!(row.get("location").is_none());
        assert!(row.get("notes").is_none());
        assert!(row.get("todo_ids").is_none());
        assert_eq!(row["occurrences"]["2026-12-21"]["location"], "会议室 A");
        assert_eq!(row["occurrences"]["2026-12-21"]["notes"], "23213");
        assert_eq!(row["occurrences"]["2026-12-21"]["todo_ids"][0], "t1");
        assert_eq!(store(&dir).list().len(), 3);
    }

    #[test]
    fn first_occurrence_date_rejects_year_out_of_supported_range() {
        // 9999-12-31 is a Friday: a Monday-only weekly series would next occur
        // in year 10000 and must be rejected instead of producing a 5-digit key.
        let weekly = clean_series_for_test("9999-12-31", "weekly", 1, &[1], None);
        assert_eq!(
            first_occurrence_date(&weekly).unwrap_err(),
            ERR_EMPTY_SERIES
        );
        let friday = clean_series_for_test("9999-12-31", "weekly", 1, &[5], None);
        assert_eq!(first_occurrence_date(&friday).unwrap(), "9999-12-31");
        let daily = clean_series_for_test("9999-12-31", "daily", 1, &[], None);
        assert_eq!(first_occurrence_date(&daily).unwrap(), "9999-12-31");
        let monthly = clean_series_for_test("9999-12-31", "monthly", 1, &[], None);
        assert_eq!(first_occurrence_date(&monthly).unwrap(), "9999-12-31");

        let dir = TempDir::new("first-out-of-range");
        let s = store(&dir);
        let mut bad = input("越界周会");
        bad.date = "9999-12-31".into();
        bad.repeat = Some("weekly".into());
        bad.repeat_weekdays = Some(vec![1]);
        assert_eq!(s.create(bad).unwrap_err(), ERR_EMPTY_SERIES);
        assert!(s.list().is_empty());

        assert_eq!(
            clean_date("0000-01-01", ERR_BAD_DATE).unwrap_err(),
            ERR_BAD_DATE
        );
        assert_eq!(
            clean_date("10000-01-01", ERR_BAD_DATE).unwrap_err(),
            ERR_BAD_DATE
        );
        assert_eq!(
            clean_date("9999-12-31", ERR_BAD_DATE).unwrap(),
            "9999-12-31"
        );
    }

    #[test]
    fn legacy_migration_rejects_dates_outside_supported_years() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap();
        let weekly = clean_series_for_test("9999-12-31", "weekly", 1, &[1], None);
        assert_eq!(
            migration_occurrence_date(&weekly, today).unwrap_err(),
            ERR_BAD_OCCURRENCE_DATE
        );

        let v1 = serde_json::json!({
            "version": 1,
            "items": [{
                "id": "v1-out",
                "title": "越界周会",
                "date": "9999-12-31",
                "start_time": "10:00",
                "duration_minutes": 60,
                "location": "旧地点",
                "repeat": "weekly",
                "repeat_interval": 1,
                "repeat_weekdays": [1],
                "created_at": "x",
                "updated_at": "x"
            }]
        })
        .to_string();
        let v1_dir = TempDir::new("v1-out-of-range");
        fs::write(v1_dir.file(), &v1).unwrap();
        let v1_store = MeetingStore::load_at(v1_dir.file(), today);
        assert!(v1_store.list().is_empty());
        assert_eq!(
            fs::read_to_string(v1_dir.0.join("meetings.json.bad")).unwrap(),
            v1
        );

        let v2 = serde_json::json!({
            "version": 2,
            "items": [{
                "id": "v2-out",
                "title": "越界周会",
                "date": "9999-12-31",
                "start_time": "10:00",
                "duration_minutes": 60,
                "location": "旧地点",
                "repeat": "weekly",
                "repeat_interval": 1,
                "repeat_weekdays": [1],
                "created_at": "x",
                "updated_at": "x"
            }]
        })
        .to_string();
        let v2_dir = TempDir::new("v2-out-of-range");
        fs::write(v2_dir.file(), &v2).unwrap();
        let v2_store = MeetingStore::load_at(v2_dir.file(), today);
        assert!(v2_store.list().is_empty());
        assert_eq!(
            fs::read_to_string(v2_dir.0.join("meetings.json.bad")).unwrap(),
            v2
        );
    }

    #[test]
    fn v3_file_with_out_of_range_date_key_is_quarantined() {
        let v3 = serde_json::json!({
            "version": 3,
            "items": [{
                "id": "m1",
                "title": "会议",
                "date": "9999-12-31",
                "start_time": "10:00",
                "duration_minutes": 60,
                "occurrences": { "10000-01-01": { "notes": "越界" } },
                "created_at": "x",
                "updated_at": "x"
            }]
        })
        .to_string();
        let dir = TempDir::new("v3-out-of-range-key");
        fs::write(dir.file(), &v3).unwrap();
        let s = store(&dir);
        assert!(s.list().is_empty());
        assert_eq!(
            fs::read_to_string(dir.0.join("meetings.json.bad")).unwrap(),
            v3
        );

        let zero = serde_json::json!({
            "version": 3,
            "items": [{
                "id": "m1",
                "title": "会议",
                "date": "0000-01-01",
                "start_time": "10:00",
                "duration_minutes": 60,
                "occurrences": {},
                "created_at": "x",
                "updated_at": "x"
            }]
        })
        .to_string();
        let zero_dir = TempDir::new("v3-zero-year");
        fs::write(zero_dir.file(), &zero).unwrap();
        let zero_store = store(&zero_dir);
        assert!(zero_store.list().is_empty());
        assert_eq!(
            fs::read_to_string(zero_dir.0.join("meetings.json.bad")).unwrap(),
            zero
        );
    }

    #[test]
    fn migration_target_prefers_next_occurrence_then_last() {
        let friday = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap();
        let weekly = clean_series_for_test("2026-12-17", "weekly", 1, &[1], None);
        assert_eq!(
            migration_occurrence_date(&weekly, friday).unwrap(),
            "2026-12-21"
        );
        // On a meeting day the next occurrence is that day itself.
        let monday = NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
        assert_eq!(
            migration_occurrence_date(&weekly, monday).unwrap(),
            "2026-12-21"
        );
        // Ended series: last occurrence on or before repeat_until.
        let ended = clean_series_for_test("2026-11-02", "weekly", 1, &[1], Some("2026-12-14"));
        assert_eq!(
            migration_occurrence_date(&ended, friday).unwrap(),
            "2026-12-14"
        );
        // Future series: first occurrence.
        let future = clean_series_for_test("2027-01-07", "weekly", 1, &[1], None);
        assert_eq!(
            migration_occurrence_date(&future, friday).unwrap(),
            "2027-01-11"
        );
        // Weekly interval uses the anchor week; the anchor weekday is not selected.
        let biweekly = clean_series_for_test("2026-12-17", "weekly", 2, &[1], None);
        assert_eq!(
            migration_occurrence_date(&biweekly, friday).unwrap(),
            "2026-12-28"
        );
        // Monthly clamps the anchor day to the end of each month.
        let monthly = clean_series_for_test("2026-01-31", "monthly", 1, &[], None);
        assert_eq!(
            migration_occurrence_date(&monthly, NaiveDate::from_ymd_opt(2026, 3, 15).unwrap())
                .unwrap(),
            "2026-03-31"
        );
        let monthly_ended =
            clean_series_for_test("2026-01-31", "monthly", 1, &[], Some("2026-03-15"));
        assert_eq!(
            migration_occurrence_date(&monthly_ended, NaiveDate::from_ymd_opt(2026, 6, 1).unwrap())
                .unwrap(),
            "2026-02-28"
        );
        let daily = clean_series_for_test("2026-12-01", "daily", 3, &[], None);
        assert_eq!(
            migration_occurrence_date(&daily, friday).unwrap(),
            "2026-12-19"
        );
        // One-off meetings keep their own date regardless of today.
        let once = clean_series_for_test("2026-12-18", "none", 1, &[], None);
        assert_eq!(
            migration_occurrence_date(&once, NaiveDate::from_ymd_opt(2027, 6, 1).unwrap()).unwrap(),
            "2026-12-18"
        );
    }

    #[test]
    fn partial_occurrence_payload_keeps_other_fields() {
        let dir = TempDir::new("partial-occurrence");
        let s = store(&dir);
        let mut create = weekly_input("组会");
        create.repeat_until = None;
        let created = s.create(create).unwrap();

        // Only todo_ids supplied: location/notes/summary stay as stored.
        let mut link = input("组会");
        link.repeat = Some("weekly".into());
        link.repeat_weekdays = Some(vec![1, 3]);
        link.occurrence_date = Some("2026-12-21".into());
        link.occurrence = Some(MeetingOccurrenceInput {
            todo_ids: Some(vec!["t9".into()]),
            ..Default::default()
        });
        let updated = s.update(&created.id, link).unwrap();
        let data = occurrence_at(&updated, "2026-12-21");
        assert_eq!(data.todo_ids, vec!["t9"]);
        assert_eq!(data.location, "会议室 A");
        assert_eq!(data.notes, "带上进度");
        assert_eq!(data.summary, "本周结论");

        // An empty payload keeps the record; explicit empty fields clear it.
        let mut noop = input("组会");
        noop.repeat = Some("weekly".into());
        noop.repeat_weekdays = Some(vec![1, 3]);
        noop.occurrence_date = Some("2026-12-21".into());
        noop.occurrence = Some(MeetingOccurrenceInput::default());
        let kept = s.update(&created.id, noop).unwrap();
        assert_eq!(occurrence_at(&kept, "2026-12-21").summary, "本周结论");

        let mut clear = input("组会");
        clear.repeat = Some("weekly".into());
        clear.repeat_weekdays = Some(vec![1, 3]);
        clear.occurrence_date = Some("2026-12-21".into());
        clear.occurrence = Some(cleared_occurrence());
        let cleared = s.update(&created.id, clear).unwrap();
        assert!(cleared.occurrences.is_empty());
    }

    #[test]
    fn recurring_update_without_occurrence_date_uses_first_occurrence() {
        let dir = TempDir::new("update-default-date");
        let s = store(&dir);
        let mut create = input("组会");
        create.date = "2026-12-17".into(); // Thursday anchor
        create.repeat = Some("weekly".into());
        create.repeat_weekdays = Some(vec![1]);
        let created = s.create(create).unwrap();
        assert!(created.occurrences.is_empty());

        let mut update = input("组会");
        update.date = "2026-12-17".into();
        update.repeat = Some("weekly".into());
        update.repeat_weekdays = Some(vec![1]);
        update.occurrence = Some(occurrence("A", "N", "S"));
        let updated = s.update(&created.id, update).unwrap();
        assert_eq!(occurrence_at(&updated, "2026-12-21").summary, "S");
        assert!(!updated.occurrences.contains_key("2026-12-17"));
    }

    #[test]
    fn create_stores_content_on_first_real_occurrence_only() {
        let dir = TempDir::new("create-first");
        let s = store(&dir);
        // One-off: an explicit occurrence_date different from the meeting date
        // is ignored so content never lands on a hidden date.
        let mut once = input("单次");
        once.occurrence_date = Some("2026-12-25".into());
        once.occurrence = Some(occurrence("A", "", "S"));
        let created = s.create(once).unwrap();
        assert_eq!(created.occurrences.len(), 1);
        assert_eq!(occurrence_at(&created, "2026-12-21").summary, "S");
        assert!(!created.occurrences.contains_key("2026-12-25"));

        // Recurring: content always belongs to the first produced occurrence,
        // not the anchor date when the anchor weekday is not selected.
        let mut weekly = input("组会");
        weekly.date = "2026-12-17".into(); // Thursday anchor
        weekly.repeat = Some("weekly".into());
        weekly.repeat_weekdays = Some(vec![1]);
        weekly.occurrence_date = Some("2026-12-17".into());
        weekly.occurrence = Some(occurrence("B", "", "S2"));
        let created = s.create(weekly).unwrap();
        assert_eq!(created.occurrences.len(), 1);
        assert_eq!(occurrence_at(&created, "2026-12-21").summary, "S2");
        assert!(!created.occurrences.contains_key("2026-12-17"));
    }

    #[test]
    fn update_rejects_invented_occurrence_dates_but_keeps_orphans() {
        let dir = TempDir::new("out-of-series");
        let s = store(&dir);
        let mut create = input("组会"); // 2026-12-21 is a Monday
        create.repeat = Some("weekly".into());
        create.repeat_weekdays = Some(vec![1]);
        create.occurrence = Some(occurrence("A", "", "S1"));
        let created = s.create(create).unwrap();
        assert_eq!(occurrence_at(&created, "2026-12-21").summary, "S1");

        let mut invented = input("组会");
        invented.repeat = Some("weekly".into());
        invented.repeat_weekdays = Some(vec![1]);
        invented.occurrence_date = Some("2026-12-23".into()); // Wednesday
        invented.occurrence = Some(occurrence("X", "", "X"));
        assert_eq!(
            s.update(&created.id, invented).unwrap_err(),
            ERR_OCCURRENCE_OUT_OF_SERIES
        );

        // A date that was a real occurrence of the old schedule may become an
        // orphan after the rule change; its content is kept.
        let mut orphan = input("组会");
        orphan.repeat = Some("weekly".into());
        orphan.repeat_weekdays = Some(vec![2]); // Tuesdays
        orphan.occurrence_date = Some("2026-12-28".into()); // Monday, old date
        orphan.occurrence = Some(occurrence("B", "", "S2"));
        let updated = s.update(&created.id, orphan).unwrap();
        assert_eq!(occurrence_at(&updated, "2026-12-21").summary, "S1");
        assert_eq!(occurrence_at(&updated, "2026-12-28").summary, "S2");

        // The stored orphan can still be edited and cleared later.
        let mut edit_orphan = input("组会");
        edit_orphan.repeat = Some("weekly".into());
        edit_orphan.repeat_weekdays = Some(vec![2]);
        edit_orphan.occurrence_date = Some("2026-12-28".into());
        edit_orphan.occurrence = Some(MeetingOccurrenceInput {
            notes: Some("补充".into()),
            ..Default::default()
        });
        let edited = s.update(&created.id, edit_orphan).unwrap();
        assert_eq!(occurrence_at(&edited, "2026-12-28").location, "B");
        assert_eq!(occurrence_at(&edited, "2026-12-28").summary, "S2");
        assert_eq!(occurrence_at(&edited, "2026-12-28").notes, "补充");

        let mut clear_orphan = input("组会");
        clear_orphan.repeat = Some("weekly".into());
        clear_orphan.repeat_weekdays = Some(vec![2]);
        clear_orphan.occurrence_date = Some("2026-12-28".into());
        clear_orphan.occurrence = Some(cleared_occurrence());
        let cleared = s.update(&created.id, clear_orphan).unwrap();
        assert!(!cleared.occurrences.contains_key("2026-12-28"));
        assert_eq!(occurrence_at(&cleared, "2026-12-21").summary, "S1");
    }

    #[test]
    fn v3_file_with_legacy_fields_and_no_occurrences_is_migrated() {
        let dir = TempDir::new("v3-legacy");
        let raw = serde_json::json!({
            "version": 3,
            "items": [{
                "id": "m1",
                "title": "会议",
                "date": "2026-12-17",
                "start_time": "10:00",
                "duration_minutes": 60,
                "location": "旧地点",
                "notes": "旧备注",
                "repeat": "none",
                "todo_ids": ["t1"],
                "created_at": "x",
                "updated_at": "x"
            }]
        })
        .to_string();
        fs::write(dir.file(), &raw).unwrap();
        let s = store(&dir);
        let items = s.list();
        let data = occurrence_at(&items[0], "2026-12-17");
        assert_eq!(data.location, "旧地点");
        assert_eq!(data.notes, "旧备注");
        assert_eq!(data.todo_ids, vec!["t1"]);
    }

    #[test]
    fn stored_todo_links_are_normalized_on_load() {
        let dir = TempDir::new("normalize-links");
        let raw = serde_json::json!({
            "version": 3,
            "items": [{
                "id": "m1",
                "title": "会议",
                "date": "2026-12-17",
                "start_time": "10:00",
                "duration_minutes": 60,
                "occurrences": {
                    "2026-12-17": {
                        "location": "  地点  ",
                        "notes": "  备注  ",
                        "summary": "  总结  ",
                        "todo_ids": [" t1 ", "t2", "t1"]
                    },
                    "2026-12-18": { "location": "", "notes": "", "summary": "", "todo_ids": [] }
                },
                "created_at": "x",
                "updated_at": "x"
            }]
        })
        .to_string();
        fs::write(dir.file(), &raw).unwrap();
        let s = store(&dir);
        let items = s.list();
        assert_eq!(items[0].occurrences.len(), 1);
        let data = occurrence_at(&items[0], "2026-12-17");
        assert_eq!(data.location, "地点");
        assert_eq!(data.notes, "备注");
        assert_eq!(data.summary, "总结");
        assert_eq!(data.todo_ids, vec!["t1", "t2"]);
        assert_eq!(fs::read_to_string(dir.file()).unwrap(), raw);

        // An invalid stored link quarantines the file rather than silently
        // dropping the link on load.
        let bad_dir = TempDir::new("normalize-links-bad");
        let bad = serde_json::json!({
            "version": 3,
            "items": [{
                "id": "m1",
                "title": "会议",
                "date": "2026-12-17",
                "start_time": "10:00",
                "duration_minutes": 60,
                "occurrences": { "2026-12-17": { "todo_ids": [""] } },
                "created_at": "x",
                "updated_at": "x"
            }]
        })
        .to_string();
        fs::write(bad_dir.file(), &bad).unwrap();
        let bad_store = store(&bad_dir);
        assert!(bad_store.list().is_empty());
        assert_eq!(
            fs::read_to_string(bad_dir.0.join("meetings.json.bad")).unwrap(),
            bad
        );

        // An invalid occurrence date key also quarantines the file.
        let bad_date_dir = TempDir::new("normalize-links-bad-date");
        let bad_date = serde_json::json!({
            "version": 3,
            "items": [{
                "id": "m1",
                "title": "会议",
                "date": "2026-12-17",
                "start_time": "10:00",
                "duration_minutes": 60,
                "occurrences": { "2026-13-40": { "notes": "x" } },
                "created_at": "x",
                "updated_at": "x"
            }]
        })
        .to_string();
        fs::write(bad_date_dir.file(), &bad_date).unwrap();
        let bad_date_store = store(&bad_date_dir);
        assert!(bad_date_store.list().is_empty());
        assert_eq!(
            fs::read_to_string(bad_date_dir.0.join("meetings.json.bad")).unwrap(),
            bad_date
        );
    }

    #[test]
    fn stored_occurrence_records_are_capped() {
        let dir = TempDir::new("occurrence-cap");
        let mut occurrences = serde_json::Map::new();
        let start = NaiveDate::from_ymd_opt(2020, 1, 1).unwrap();
        for index in 0..=MAX_OCCURRENCE_RECORDS {
            let date = start + Duration::days(index as i64);
            occurrences.insert(
                format_date(date),
                serde_json::json!({ "notes": format!("n{index}") }),
            );
        }
        let raw = serde_json::json!({
            "version": 3,
            "items": [{
                "id": "m1",
                "title": "会议",
                "date": "2026-12-17",
                "start_time": "10:00",
                "duration_minutes": 60,
                "occurrences": occurrences,
                "created_at": "x",
                "updated_at": "x"
            }]
        })
        .to_string();
        fs::write(dir.file(), &raw).unwrap();
        let s = store(&dir);
        assert!(s.list().is_empty());
        assert_eq!(
            fs::read_to_string(dir.0.join("meetings.json.bad")).unwrap(),
            raw
        );
    }

    #[test]
    fn update_preserves_identity_and_creation_time() {
        let dir = TempDir::new("update");
        let s = store(&dir);
        let created = s.create(input("旧会议")).unwrap();
        let mut replacement = input("新会议");
        replacement.start_time = "14:30".into();
        replacement.duration_minutes = 90;
        replacement.repeat = Some("monthly".into());
        replacement.repeat_interval = Some(2);
        replacement.repeat_weekdays = Some(vec![1]);
        let updated = s.update(&created.id, replacement).unwrap();
        assert_eq!(updated.id, created.id);
        assert_eq!(updated.created_at, created.created_at);
        assert_eq!(updated.title, "新会议");
        assert_eq!(updated.start_time, "14:30");
        assert_eq!(updated.duration_minutes, 90);
        assert_eq!(updated.repeat, "monthly");
        assert_eq!(updated.repeat_interval, 2);
        assert!(updated.repeat_weekdays.is_empty());
        let reloaded = store(&dir).list();
        assert_eq!(reloaded, vec![updated]);
        assert_eq!(s.update("missing", input("x")).unwrap_err(), ERR_MISSING_ID);
    }

    #[test]
    fn delete_removes_one_and_rejects_missing() {
        let dir = TempDir::new("delete");
        let s = store(&dir);
        let first = s.create(input("会议 A")).unwrap();
        let second = s.create(input("会议 B")).unwrap();
        assert_eq!(s.delete(&first.id).unwrap(), 1);
        assert_eq!(s.list(), vec![second.clone()]);
        assert_eq!(s.delete(&first.id).unwrap_err(), ERR_MISSING_ID);
        assert_eq!(store(&dir).list(), vec![second]);
    }

    #[test]
    fn list_sorts_by_date_time_title() {
        let dir = TempDir::new("sort");
        let s = store(&dir);
        let mut later = input("后");
        later.date = "2026-12-22".into();
        let second = s.create(later).unwrap();
        let mut same_day_late = input("同日早");
        same_day_late.start_time = "11:00".into();
        let third = s.create(same_day_late).unwrap();
        let first = s.create(input("同日早于十点")).unwrap();
        let listed = s.list();
        assert_eq!(
            listed
                .iter()
                .map(|item| item.id.clone())
                .collect::<Vec<_>>(),
            vec![first.id.clone(), third.id.clone(), second.id.clone()]
        );
        let text = fs::read_to_string(dir.file()).unwrap();
        assert!(text.find(&first.id).unwrap() < text.find(&second.id).unwrap());
    }

    #[test]
    fn cap_is_enforced() {
        let dir = TempDir::new("cap");
        let items: Vec<MeetingItem> = (0..MAX_MEETINGS)
            .map(|index| MeetingItem {
                id: format!("m-{index}"),
                title: format!("会议 {index}"),
                date: "2026-12-21".into(),
                start_time: "10:00".into(),
                duration_minutes: 60,
                repeat: "none".into(),
                repeat_interval: 1,
                repeat_weekdays: Vec::new(),
                repeat_until: None,
                occurrences: BTreeMap::new(),
                created_at: "2026-12-17T09:00:00+08:00".into(),
                updated_at: "2026-12-17T09:00:00+08:00".into(),
            })
            .collect();
        fs::write(
            dir.file(),
            MeetingFileOut {
                version: MEETING_SCHEMA_VERSION,
                items: &items,
            }
            .to_json()
            .unwrap(),
        )
        .unwrap();
        let s = store(&dir);
        assert_eq!(s.list().len(), MAX_MEETINGS);
        assert_eq!(s.create(input("溢出")).unwrap_err(), ERR_FULL);
        assert_eq!(
            serde_json::from_str::<MeetingFileIn>(&fs::read_to_string(dir.file()).unwrap())
                .unwrap()
                .items
                .len(),
            MAX_MEETINGS
        );
    }

    #[test]
    fn newer_schema_is_read_only_and_untouched() {
        let dir = TempDir::new("newer");
        let original = format!(r#"{{"version":{},"items":[]}}"#, MEETING_SCHEMA_VERSION + 1);
        fs::write(dir.file(), &original).unwrap();
        let s = store(&dir);
        assert!(s.list().is_empty());
        assert_eq!(s.create(input("会议")).unwrap_err(), ERR_READ_ONLY);
        assert_eq!(s.update("m1", input("会议")).unwrap_err(), ERR_READ_ONLY);
        assert_eq!(s.delete("m1").unwrap_err(), ERR_READ_ONLY);
        assert_eq!(fs::read_to_string(dir.file()).unwrap(), original);
    }

    #[test]
    fn newer_schema_is_not_quarantined() {
        let dir = TempDir::new("newer-no-quarantine");
        let original = r#"{"version":4,"items":[{"id":"m1","format":"changed"}]}"#;
        fs::write(dir.file(), original).unwrap();
        let s = store(&dir);
        assert!(s.list().is_empty());
        assert!(!dir.0.join("meetings.json.bad").exists());
        assert_eq!(fs::read_to_string(dir.file()).unwrap(), original);
    }

    #[test]
    fn corrupt_file_is_quarantined_and_recovers() {
        let dir = TempDir::new("corrupt");
        let original = "{not json";
        fs::write(dir.file(), original).unwrap();
        let s = store(&dir);
        assert!(s.list().is_empty());
        assert_eq!(
            fs::read_to_string(dir.0.join("meetings.json.bad")).unwrap(),
            original
        );
        let created = s.create(input("恢复后")).unwrap();
        assert_eq!(store(&dir).list(), vec![created]);
    }

    #[test]
    fn invalid_v1_content_is_quarantined() {
        let dir = TempDir::new("invalid-v1");
        let original = r#"{"version":1,"items":[{"id":"m1","title":"坏","date":"2026-13-99","start_time":"10:00","duration_minutes":60,"created_at":"x","updated_at":"x"}]}"#;
        fs::write(dir.file(), original).unwrap();
        let s = store(&dir);
        assert!(s.list().is_empty());
        assert_eq!(
            fs::read_to_string(dir.0.join("meetings.json.bad")).unwrap(),
            original
        );
        assert!(s.create(input("恢复后")).is_ok());
    }

    #[test]
    fn unreadable_file_path_stays_read_only() {
        let dir = TempDir::new("unreadable");
        fs::create_dir(dir.file()).unwrap();
        let s = store(&dir);
        assert!(s.list().is_empty());
        assert_eq!(s.create(input("会议")).unwrap_err(), ERR_READ_ONLY);
        assert_eq!(s.update("m1", input("会议")).unwrap_err(), ERR_READ_ONLY);
        assert_eq!(s.delete("m1").unwrap_err(), ERR_READ_ONLY);
        assert!(dir.file().is_dir());
    }

    #[test]
    fn stored_items_are_normalized_on_load() {
        let dir = TempDir::new("normalize-load");
        let raw = serde_json::json!({
            "version": 1,
            "items": [
                {
                    "id": "m1",
                    "title": "  会议  ",
                    "date": "2026-12-17",
                    "start_time": "10:00",
                    "duration_minutes": 60,
                    "location": "  地点  ",
                    "notes": "  备注  ",
                    "repeat": "none",
                    "repeat_interval": 5,
                    "repeat_weekdays": [1, 3],
                    "repeat_until": "2020-01-01",
                    "created_at": "x",
                    "updated_at": "x"
                },
                {
                    "id": "m2",
                    "title": "周会",
                    "date": "2026-12-17",
                    "start_time": "11:00",
                    "duration_minutes": 30,
                    "repeat": "weekly",
                    "repeat_interval": 2,
                    "repeat_weekdays": [5, 1, 5],
                    "repeat_until": "",
                    "created_at": "x",
                    "updated_at": "x"
                }
            ]
        })
        .to_string();
        fs::write(dir.file(), &raw).unwrap();
        let s = store(&dir);
        let items = s.list();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].title, "会议");
        assert_eq!(occurrence_at(&items[0], "2026-12-17").location, "地点");
        assert_eq!(occurrence_at(&items[0], "2026-12-17").notes, "备注");
        assert_eq!(items[0].repeat, "none");
        assert_eq!(items[0].repeat_interval, 1);
        assert!(items[0].repeat_weekdays.is_empty());
        assert_eq!(items[0].repeat_until, None);
        assert_eq!(items[1].repeat_weekdays, vec![1, 5]);
        assert_eq!(items[1].repeat_until, None);
        assert!(items[1].occurrences.is_empty());
        // Loading normalizes the in-memory copy only; the file is untouched.
        assert_eq!(fs::read_to_string(dir.file()).unwrap(), raw);
        assert_eq!(s.update("m2", input("改名")).unwrap().id, "m2");
    }

    #[test]
    fn quarantine_preserves_existing_bad_copy() {
        let dir = TempDir::new("bad-exists");
        fs::write(dir.0.join("meetings.json.bad"), "older").unwrap();
        fs::write(dir.file(), "{not json").unwrap();
        let s = store(&dir);
        assert!(s.list().is_empty());
        assert_eq!(
            fs::read_to_string(dir.0.join("meetings.json.bad")).unwrap(),
            "older"
        );
        assert_eq!(
            fs::read_to_string(dir.0.join("meetings.json.bad.1")).unwrap(),
            "{not json"
        );
        assert!(s.create(input("恢复后")).is_ok());
    }

    #[test]
    fn write_failure_leaves_memory_and_file_unchanged() {
        let dir = TempDir::new("write-fail");
        let s = store(&dir);
        let tmp = dir.0.join("meetings.json.tmp");
        fs::create_dir(&tmp).unwrap();
        assert!(s.create(input("失败")).is_err());
        assert!(s.list().is_empty());
        assert!(!dir.file().exists());
        fs::remove_dir(&tmp).unwrap();
        let created = s.create(input("重试成功")).unwrap();
        assert_eq!(s.list(), vec![created]);
    }

    #[test]
    fn first_occurrence_uses_anchor_week_and_interval() {
        let anchor = NaiveDate::from_ymd_opt(2026, 12, 17).unwrap(); // Thursday
        assert_eq!(
            first_occurrence(anchor, "weekly", 1, &[1]),
            NaiveDate::from_ymd_opt(2026, 12, 21)
        );
        assert_eq!(
            first_occurrence(anchor, "weekly", 2, &[1]),
            NaiveDate::from_ymd_opt(2026, 12, 28)
        );
        assert_eq!(first_occurrence(anchor, "weekly", 1, &[4, 5]), Some(anchor));
        assert_eq!(first_occurrence(anchor, "daily", 1, &[]), Some(anchor));
    }

    #[test]
    fn load_health_exposes_read_only_and_quarantine() {
        // A newer schema stays untouched and read-only with its version reason.
        let future = TempDir::new("health-future");
        let original = r#"{"version":4,"items":[{"id":"m1","format":"changed"}]}"#;
        fs::write(future.file(), original).unwrap();
        let s = store(&future);
        let health = s.health();
        assert_eq!(health.path, future.file().display().to_string());
        assert!(health.read_only);
        assert!(health
            .load_error
            .as_deref()
            .is_some_and(|error| error.contains("版本 4") && error.contains("不受支持")));
        assert_eq!(health.quarantined_to, None);
        assert_eq!(fs::read_to_string(future.file()).unwrap(), original);
        assert!(!future.0.join("meetings.json.bad").exists());

        // Corrupt JSON is moved to the first free `.bad` / `.bad.N` name and
        // reported with the actual quarantine path.
        let corrupt = TempDir::new("health-corrupt");
        let bad_bytes = "{not json";
        fs::write(corrupt.file(), bad_bytes).unwrap();
        let health = store(&corrupt).health();
        assert!(!health.read_only);
        assert!(health
            .load_error
            .as_deref()
            .is_some_and(|error| error.contains("内容无效")));
        let bad = corrupt.0.join("meetings.json.bad");
        let expected = bad.display().to_string();
        assert_eq!(health.quarantined_to.as_deref(), Some(expected.as_str()));
        assert_eq!(fs::read_to_string(&bad).unwrap(), bad_bytes);
        assert!(!corrupt.file().exists());
        // A fresh load of the now-missing file is healthy.
        let healthy = store(&corrupt).health();
        assert!(!healthy.read_only);
        assert_eq!(healthy.load_error, None);
        assert_eq!(healthy.quarantined_to, None);

        // An existing `.bad` copy is preserved and the next suffix is reported.
        let second = TempDir::new("health-corrupt-next");
        fs::write(second.0.join("meetings.json.bad"), "older").unwrap();
        fs::write(second.file(), bad_bytes).unwrap();
        let health = store(&second).health();
        let next = second.0.join("meetings.json.bad.1");
        let expected = next.display().to_string();
        assert_eq!(health.quarantined_to.as_deref(), Some(expected.as_str()));
        assert_eq!(fs::read_to_string(&next).unwrap(), bad_bytes);
        assert_eq!(
            fs::read_to_string(second.0.join("meetings.json.bad")).unwrap(),
            "older"
        );

        // An unreadable path (directory at meetings.json) cannot be renamed
        // aside: the store stays read-only without a quarantine target.
        let unreadable = TempDir::new("health-unreadable");
        fs::create_dir(unreadable.file()).unwrap();
        let health = store(&unreadable).health();
        assert!(health.read_only);
        assert!(health
            .load_error
            .as_deref()
            .is_some_and(|error| error.contains("无法读取")));
        assert_eq!(health.quarantined_to, None);
        assert!(unreadable.file().is_dir());

        // Normalize failure also exposes quarantine health.
        let invalid = TempDir::new("health-invalid-v1");
        let invalid_bytes = r#"{"version":1,"items":[{"id":"m1","title":"坏","date":"2026-13-99","start_time":"10:00","duration_minutes":60,"created_at":"x","updated_at":"x"}]}"#;
        fs::write(invalid.file(), invalid_bytes).unwrap();
        let health = store(&invalid).health();
        assert!(!health.read_only);
        assert!(health.load_error.is_some());
        let bad = invalid.0.join("meetings.json.bad");
        let expected = bad.display().to_string();
        assert_eq!(health.quarantined_to.as_deref(), Some(expected.as_str()));
        assert_eq!(fs::read_to_string(&bad).unwrap(), invalid_bytes);
    }
}
