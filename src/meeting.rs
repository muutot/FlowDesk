//! Local meeting schedule stored as one JSON file next to the other data files.
//!
//! A meeting is a single row, optionally with a recurrence series. Repeating
//! meetings are stored once (not expanded into per-date instances): the date is
//! the series anchor, and the frontend derives upcoming occurrences from the
//! repeat settings. Editing a repeating meeting therefore updates the whole
//! series.
//!
//! A meeting may also keep the ids of linked todo items in `todo_ids`; the todo
//! side derives its linked meetings from this single source of truth, so the
//! todo file layout stays untouched.
//!
//! The file uses the same safety rules as `todos.json`: atomic temp-file
//! replacement, quarantine of corrupt content, and a read-only mode when a file
//! cannot be safely read (for example, one written by a newer build).

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use chrono::{Datelike, Duration, Local, NaiveDate};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

/// Schema version this build writes. Version 1 files are still read (they have
/// no `todo_ids` yet) and are upgraded the next time the file is written.
pub const MEETING_SCHEMA_VERSION: u32 = 2;
/// Hard cap on stored meeting series so a full-file rewrite stays bounded.
pub const MAX_MEETINGS: usize = 500;
pub const MAX_TITLE_CHARS: usize = 200;
pub const MAX_LOCATION_CHARS: usize = 200;
pub const MAX_NOTES_CHARS: usize = 2000;
pub const MAX_DURATION_MINUTES: u32 = 1440;
pub const MAX_INTERVAL: u32 = 99;
/// Hard caps on linked todo ids so one meeting row cannot grow without bound.
pub const MAX_LINKED_TODOS: usize = 50;
pub const MAX_TODO_ID_CHARS: usize = 128;

const ERR_EMPTY_TITLE: &str = "会议主题不能为空";
const ERR_TITLE_TOO_LONG: &str = "会议主题最多 200 个字符";
const ERR_FULL: &str = "会议数量已达上限 500 个";
const ERR_MISSING_ID: &str = "会议不存在";
const ERR_BAD_DATE: &str = "会议日期格式应为 YYYY-MM-DD";
const ERR_BAD_TIME: &str = "开始时间格式应为 HH:MM";
const ERR_BAD_DURATION: &str = "会议时长必须是 1 到 1440 分钟的整数";
const ERR_LOCATION_TOO_LONG: &str = "地点最多 200 个字符";
const ERR_NOTES_TOO_LONG: &str = "备注最多 2000 个字符";
const ERR_BAD_REPEAT: &str = "重复规则只能是每天/每周/每月/不重复";
const ERR_BAD_INTERVAL: &str = "重复间隔必须是 1 到 99 的整数";
const ERR_WEEKLY_EMPTY: &str = "每周重复至少选择一天";
const ERR_BAD_WEEKDAY: &str = "每周重复日期必须是周一到周日";
const ERR_BAD_UNTIL: &str = "结束日期格式应为 YYYY-MM-DD";
const ERR_UNTIL_BEFORE_START: &str = "结束日期不能早于会议日期";
const ERR_EMPTY_SERIES: &str = "结束日期前没有符合条件的会议日期";
const ERR_TOO_MANY_TODO_LINKS: &str = "单个会议最多关联 50 条待办";
const ERR_BAD_TODO_ID: &str = "待办 ID 不能为空且最多 128 个字符";
const ERR_READ_ONLY: &str = "会议文件无法安全读取（可能是较新版本或已损坏），已暂停写入以保护原文件；请修复或移走 meetings.json 后重启";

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
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub notes: String,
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
    /// Linked todo ids, trimmed and deduplicated. `#[serde(default)]` also lets
    /// v1 files (which lack the field) load unchanged.
    #[serde(default)]
    pub todo_ids: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
}

fn default_repeat() -> String {
    "none".to_string()
}

fn default_interval() -> u32 {
    1
}

/// Fields accepted when creating or replacing a meeting. `update` takes the
/// complete desired state so a cancelled edit never sends a partial patch.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct MeetingInput {
    pub title: String,
    pub date: String,
    pub start_time: String,
    pub duration_minutes: u32,
    #[serde(default)]
    pub location: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub repeat: Option<String>,
    #[serde(default)]
    pub repeat_interval: Option<u32>,
    #[serde(default)]
    pub repeat_weekdays: Option<Vec<u8>>,
    #[serde(default)]
    pub repeat_until: Option<String>,
    /// Complete desired linked todo ids; omitted means no links.
    #[serde(default)]
    pub todo_ids: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct MeetingFileIn {
    version: u32,
    #[serde(default)]
    items: Vec<MeetingItem>,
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
    location: String,
    notes: String,
    repeat: String,
    repeat_interval: u32,
    repeat_weekdays: Vec<u8>,
    repeat_until: Option<String>,
    todo_ids: Vec<String>,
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
}

impl MeetingStore {
    /// Missing file = empty writable list. Corrupt content is moved aside to
    /// `meetings.json.bad`; if it cannot be preserved, or the file is from a
    /// newer schema or cannot be read, the store stays read-only.
    pub fn load(file: PathBuf) -> Self {
        let (items, read_only) = match fs::read_to_string(&file) {
            Ok(text) => match serde_json::from_str::<MeetingFileIn>(&text) {
                // v1 predates `todo_ids`; serde fills an empty list and the next
                // write promotes the file to the current schema.
                Ok(parsed) if parsed.version == 1 || parsed.version == MEETING_SCHEMA_VERSION => {
                    match normalize_stored_items(&parsed.items) {
                        Ok(normalized) => (normalized, false),
                        Err(error) => {
                            let quarantined = quarantine(&file);
                            crate::twarn!(
                                "meeting",
                                "meetings.json 内容无效（{}），已跳过读取{}",
                                error,
                                if quarantined {
                                    "并把原文件改名保留"
                                } else {
                                    "，原文件无法改名保留，已暂停写入"
                                }
                            );
                            (Vec::new(), !quarantined)
                        }
                    }
                }
                Ok(parsed) => {
                    crate::twarn!(
                        "meeting",
                        "meetings.json 版本 {} 不受支持（本程序支持 {}），已跳过读取且暂停写入",
                        parsed.version,
                        MEETING_SCHEMA_VERSION
                    );
                    (Vec::new(), true)
                }
                Err(_) => {
                    let quarantined = quarantine(&file);
                    (Vec::new(), !quarantined)
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Vec::new(), false),
            Err(_) => (Vec::new(), true),
        };
        Self {
            file,
            items: Mutex::new(items),
            seq: AtomicU64::new(0),
            read_only: AtomicBool::new(read_only),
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
        let clean = clean_input(input)?;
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
            location: clean.location,
            notes: clean.notes,
            repeat: clean.repeat,
            repeat_interval: clean.repeat_interval,
            repeat_weekdays: clean.repeat_weekdays,
            repeat_until: clean.repeat_until,
            todo_ids: clean.todo_ids,
            created_at: stamp.clone(),
            updated_at: stamp,
        };
        let mut next = items.clone();
        next.push(item.clone());
        sort_items(&mut next);
        self.commit(&mut items, next)?;
        Ok(item)
    }

    /// Replace one meeting's editable fields, preserving its id and creation
    /// time. Repeating meetings are series definitions, so this updates the
    /// whole series.
    pub fn update(&self, id: &str, input: MeetingInput) -> Result<MeetingItem, String> {
        self.check_writable()?;
        let clean = clean_input(input)?;
        let mut items = self.items.lock();
        let mut next = items.clone();
        let index = next
            .iter()
            .position(|item| item.id == id)
            .ok_or_else(|| ERR_MISSING_ID.to_string())?;
        let updated = MeetingItem {
            id: next[index].id.clone(),
            title: clean.title,
            date: clean.date,
            start_time: clean.start_time,
            duration_minutes: clean.duration_minutes,
            location: clean.location,
            notes: clean.notes,
            repeat: clean.repeat,
            repeat_interval: clean.repeat_interval,
            repeat_weekdays: clean.repeat_weekdays,
            repeat_until: clean.repeat_until,
            todo_ids: clean.todo_ids,
            created_at: next[index].created_at.clone(),
            updated_at: Local::now().to_rfc3339(),
        };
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

fn clean_input(input: MeetingInput) -> Result<CleanMeeting, String> {
    clean_fields(
        &input.title,
        &input.date,
        &input.start_time,
        input.duration_minutes,
        input.location.as_deref().unwrap_or(""),
        input.notes.as_deref().unwrap_or(""),
        input.repeat.as_deref().unwrap_or("none"),
        input.repeat_interval.unwrap_or(1),
        input.repeat_weekdays.as_deref().unwrap_or(&[]),
        input.repeat_until.as_deref(),
        input.todo_ids.as_deref().unwrap_or(&[]),
    )
}

#[allow(clippy::too_many_arguments)]
fn clean_fields(
    title: &str,
    date: &str,
    start_time: &str,
    duration_minutes: u32,
    location: &str,
    notes: &str,
    repeat: &str,
    repeat_interval: u32,
    repeat_weekdays: &[u8],
    repeat_until: Option<&str>,
    todo_ids: &[String],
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
    let location = clean_text(
        location,
        false,
        MAX_LOCATION_CHARS,
        "",
        ERR_LOCATION_TOO_LONG,
    )?;
    let notes = clean_text(notes, false, MAX_NOTES_CHARS, "", ERR_NOTES_TOO_LONG)?;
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
    let todo_ids = clean_todo_ids(todo_ids)?;

    Ok(CleanMeeting {
        title,
        date,
        start_time,
        duration_minutes,
        location,
        notes,
        repeat: repeat.to_string(),
        repeat_interval,
        repeat_weekdays: weekdays,
        repeat_until: until,
        todo_ids,
    })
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
    parse_date(trimmed).map_err(|_| error.to_string())?;
    Ok(trimmed.to_string())
}

fn parse_date(value: &str) -> Result<NaiveDate, String> {
    NaiveDate::parse_from_str(value, "%Y-%m-%d").map_err(|_| ERR_BAD_DATE.to_string())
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
/// an end date that excludes every selected weekday before any occurrence.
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

/// Validate stored rows and return the normalized in-memory copy so a valid
/// v1 file with legacy/stale repeat fields cannot confuse the frontend.
fn normalize_stored_items(items: &[MeetingItem]) -> Result<Vec<MeetingItem>, String> {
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
        let clean = clean_fields(
            &item.title,
            &item.date,
            &item.start_time,
            item.duration_minutes,
            &item.location,
            &item.notes,
            &item.repeat,
            item.repeat_interval,
            &item.repeat_weekdays,
            item.repeat_until.as_deref(),
            &item.todo_ids,
        )?;
        normalized.push(MeetingItem {
            id: item.id.clone(),
            title: clean.title,
            date: clean.date,
            start_time: clean.start_time,
            duration_minutes: clean.duration_minutes,
            location: clean.location,
            notes: clean.notes,
            repeat: clean.repeat,
            repeat_interval: clean.repeat_interval,
            repeat_weekdays: clean.repeat_weekdays,
            repeat_until: clean.repeat_until,
            todo_ids: clean.todo_ids,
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

/// Move corrupt content aside without clobbering an earlier `.bad` copy. A
/// failed rename leaves the original in place, so load stays read-only and a
/// later save cannot overwrite it.
fn quarantine(file: &Path) -> bool {
    let first = sibling(file, ".bad");
    if !first.exists() {
        return fs::rename(file, &first).is_ok();
    }
    for index in 1..=999u32 {
        let candidate = sibling(file, &format!(".bad.{index}"));
        if !candidate.exists() {
            return fs::rename(file, &candidate).is_ok();
        }
    }
    false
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

    fn weekly_input(title: &str) -> MeetingInput {
        MeetingInput {
            repeat: Some("weekly".to_string()),
            repeat_interval: Some(1),
            repeat_weekdays: Some(vec![3, 1, 3]),
            repeat_until: Some("2027-01-31".to_string()),
            location: Some("  会议室 A  ".to_string()),
            notes: Some("  带上进度  ".to_string()),
            ..input(title)
        }
    }

    #[test]
    fn create_trims_normalizes_and_persists() {
        let dir = TempDir::new("create");
        let s = store(&dir);
        let item = s.create(weekly_input("  项目周会  ")).unwrap();
        assert_eq!(item.title, "项目周会");
        assert_eq!(item.location, "会议室 A");
        assert_eq!(item.notes, "带上进度");
        assert_eq!(item.repeat_weekdays, vec![1, 3]);
        assert_eq!(item.repeat_interval, 1);
        assert!(item.id.starts_with('m'));
        let text = fs::read_to_string(dir.file()).unwrap();
        assert!(text.contains("\"version\": 2"));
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
        bad.location = Some("地".repeat(MAX_LOCATION_CHARS + 1));
        assert_eq!(s.create(bad).unwrap_err(), ERR_LOCATION_TOO_LONG);
        bad = input("会议");
        bad.notes = Some("注".repeat(MAX_NOTES_CHARS + 1));
        assert_eq!(s.create(bad).unwrap_err(), ERR_NOTES_TOO_LONG);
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
        with_links.todo_ids = Some(vec![" t1 ".into(), "t2".into(), "t1".into(), "  ".into()]);
        assert_eq!(s.create(with_links).unwrap_err(), ERR_BAD_TODO_ID);

        let mut with_links = input("带待办");
        with_links.todo_ids = Some(vec![" t1 ".into(), "t2".into(), "t1".into()]);
        let created = s.create(with_links).unwrap();
        assert_eq!(created.todo_ids, vec!["t1", "t2"]);
        let text = fs::read_to_string(dir.file()).unwrap();
        assert!(text.contains("\"todo_ids\""));
        assert_eq!(store(&dir).list(), vec![created.clone()]);

        let mut cleared = input("带待办");
        cleared.todo_ids = Some(Vec::new());
        let updated = s.update(&created.id, cleared).unwrap();
        assert!(updated.todo_ids.is_empty());

        let mut restored = input("带待办");
        restored.todo_ids = Some(vec!["t3".into()]);
        let updated = s.update(&created.id, restored).unwrap();
        assert_eq!(updated.todo_ids, vec!["t3"]);
        assert_eq!(store(&dir).list(), vec![updated]);

        let mut too_many = input("太多");
        too_many.todo_ids = Some((0..=MAX_LINKED_TODOS).map(|i| format!("t{i}")).collect());
        assert_eq!(s.create(too_many).unwrap_err(), ERR_TOO_MANY_TODO_LINKS);

        let mut too_long = input("太长");
        too_long.todo_ids = Some(vec!["t".repeat(MAX_TODO_ID_CHARS + 1)]);
        assert_eq!(s.create(too_long).unwrap_err(), ERR_BAD_TODO_ID);

        // Duplicate ids within the input still count once after deduplication.
        let mut duplicates = input("重复");
        duplicates.todo_ids = Some(
            (0..MAX_LINKED_TODOS)
                .map(|i| format!("t{i}"))
                .chain(std::iter::once("t0".into()))
                .collect(),
        );
        assert!(s.create(duplicates).is_ok());
    }

    #[test]
    fn v1_file_loads_and_is_upgraded_to_v2_on_next_write() {
        let dir = TempDir::new("v1-migrate");
        let original = r#"{"version":1,"items":[{"id":"m1","title":"旧会议","date":"2026-12-17","start_time":"10:00","duration_minutes":60,"created_at":"x","updated_at":"x"}]}"#;
        fs::write(dir.file(), original).unwrap();

        let s = store(&dir);
        let items = s.list();
        assert_eq!(items.len(), 1);
        assert!(items[0].todo_ids.is_empty());
        assert_eq!(fs::read_to_string(dir.file()).unwrap(), original);

        let mut replacement = input("升级后");
        replacement.todo_ids = Some(vec!["t1".into()]);
        let updated = s.update("m1", replacement).unwrap();
        assert_eq!(updated.todo_ids, vec!["t1"]);
        let text = fs::read_to_string(dir.file()).unwrap();
        assert!(text.contains("\"version\": 2"));
        assert_eq!(store(&dir).list(), vec![updated]);
    }

    #[test]
    fn stored_todo_links_are_normalized_on_load() {
        let dir = TempDir::new("normalize-links");
        let raw = serde_json::json!({
            "version": 2,
            "items": [{
                "id": "m1",
                "title": "会议",
                "date": "2026-12-17",
                "start_time": "10:00",
                "duration_minutes": 60,
                "todo_ids": [" t1 ", "t2", "t1"],
                "created_at": "x",
                "updated_at": "x"
            }]
        })
        .to_string();
        fs::write(dir.file(), &raw).unwrap();
        let s = store(&dir);
        assert_eq!(s.list()[0].todo_ids, vec!["t1", "t2"]);
        assert_eq!(fs::read_to_string(dir.file()).unwrap(), raw);
        // An invalid stored link quarantines the file rather than silently
        // dropping the link on load.
        let bad_dir = TempDir::new("normalize-links-bad");
        let bad = serde_json::json!({
            "version": 2,
            "items": [{
                "id": "m1",
                "title": "会议",
                "date": "2026-12-17",
                "start_time": "10:00",
                "duration_minutes": 60,
                "todo_ids": [""],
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
                location: String::new(),
                notes: String::new(),
                repeat: "none".into(),
                repeat_interval: 1,
                repeat_weekdays: Vec::new(),
                repeat_until: None,
                todo_ids: Vec::new(),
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
        assert_eq!(items[0].location, "地点");
        assert_eq!(items[0].notes, "备注");
        assert_eq!(items[0].repeat, "none");
        assert_eq!(items[0].repeat_interval, 1);
        assert!(items[0].repeat_weekdays.is_empty());
        assert_eq!(items[0].repeat_until, None);
        assert!(items[0].todo_ids.is_empty());
        assert_eq!(items[1].repeat_weekdays, vec![1, 5]);
        assert_eq!(items[1].repeat_until, None);
        assert!(items[1].todo_ids.is_empty());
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
}
