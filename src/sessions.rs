//! Task session timing stored in its own small SQLite database
//! (`db/sessions.sqlite`). `todos.json` keeps schema v10; estimates stay on
//! the todo and actual time lives here.
//!
//! Only one active session (running, paused or interrupted) may exist. Open
//! sessions found when the database is opened are marked `interrupted`: the
//! shutdown gap is never counted silently, and the UI asks whether to continue
//! or finish with a corrected end time. Idle confirmation reuses the existing
//! minute activity masks; it adds no capture or background polling.

use chrono::{Local, TimeZone};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(test)]
mod tests;

pub const SESSIONS_ARCHIVE_VERSION: u32 = 1;
pub const DEFAULT_IDLE_THRESHOLD_SECONDS: u32 = 300;
pub const MIN_IDLE_THRESHOLD_SECONDS: u32 = 60;
pub const MAX_IDLE_THRESHOLD_SECONDS: u32 = 7200;
pub const MAX_SESSION_NOTE_CHARS: usize = 500;
pub const MAX_MANUAL_SESSION_MS: i64 = 31 * 24 * 60 * 60 * 1000;
pub const ACTIVE_SESSION_ERROR: &str = "当前已有活动会话，请先结束当前会话或确认切换";

static NEXT_LOCAL_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TaskSessionIdleSegment {
    pub id: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub seconds: i64,
    /// `pending` | `counted` | `rest` | `deducted`
    pub status: String,
    pub resolved_at_ms: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TaskSession {
    pub id: String,
    pub todo_id: String,
    /// `running` | `paused` | `interrupted` | `completed`
    pub status: String,
    /// `timer` | `manual`
    pub source: String,
    pub started_at_ms: i64,
    pub ended_at_ms: Option<i64>,
    pub updated_at_ms: i64,
    pub note: String,
    /// Wall time recorded by the timer / manual entry, including pending idle.
    pub raw_seconds: i64,
    /// Raw time excluding unhandled/paused-out idle segments.
    pub confirmed_seconds: i64,
    pub pending_idle_seconds: i64,
    pub input_active_seconds: i64,
    pub idle_threshold_seconds: u32,
    /// Start of the currently open segment (running live display, or the
    /// interrupted segment whose end time the user may correct).
    pub segment_started_at_ms: Option<i64>,
    /// Clock used to compute `raw_seconds`; the UI adds elapsed time after it.
    pub computed_at_ms: i64,
    pub idle_segments: Vec<TaskSessionIdleSegment>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TaskSessionSettings {
    pub idle_threshold_seconds: u32,
}

impl Default for TaskSessionSettings {
    fn default() -> Self {
        Self {
            idle_threshold_seconds: DEFAULT_IDLE_THRESHOLD_SECONDS,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StartTaskSessionInput {
    pub todo_id: String,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub idle_threshold_seconds: Option<u32>,
    #[serde(default)]
    pub replace_active: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManualTaskSessionInput {
    pub todo_id: String,
    pub started_at_ms: i64,
    pub ended_at_ms: i64,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UpdateTaskSessionInput {
    #[serde(default)]
    pub started_at_ms: Option<i64>,
    #[serde(default)]
    pub ended_at_ms: Option<i64>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionArchiveSegment {
    pub start_ms: i64,
    pub end_ms: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionArchiveIdle {
    pub id: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub seconds: i64,
    pub status: String,
    pub resolved_at_ms: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionArchiveRecord {
    pub id: String,
    pub todo_id: String,
    pub status: String,
    pub source: String,
    pub started_at_ms: i64,
    pub ended_at_ms: Option<i64>,
    pub note: String,
    pub idle_threshold_seconds: u32,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    #[serde(default)]
    pub segments: Vec<SessionArchiveSegment>,
    #[serde(default)]
    pub idle_segments: Vec<SessionArchiveIdle>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionsArchiveFile {
    pub version: u32,
    #[serde(default)]
    pub settings: TaskSessionSettings,
    #[serde(default)]
    pub sessions: Vec<SessionArchiveRecord>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdleGap {
    pub start_ms: i64,
    pub end_ms: i64,
    pub seconds: i64,
}

pub fn local_date(ms: i64) -> Option<String> {
    Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|dt| dt.format("%Y-%m-%d").to_string())
}

fn local_minute(ms: i64) -> i64 {
    ms.div_euclid(60_000) * 60
}

fn validate_threshold(seconds: u32) -> Result<u32, String> {
    if !(MIN_IDLE_THRESHOLD_SECONDS..=MAX_IDLE_THRESHOLD_SECONDS).contains(&seconds) {
        return Err(format!(
            "空闲确认阈值必须在 {MIN_IDLE_THRESHOLD_SECONDS}–{MAX_IDLE_THRESHOLD_SECONDS} 秒之间"
        ));
    }
    Ok(seconds)
}

fn normalize_todo_id(value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 256 {
        return Err("任务 ID 无效".into());
    }
    Ok(trimmed.to_string())
}

fn normalize_note(value: Option<&str>) -> Result<String, String> {
    let trimmed = value.unwrap_or("").trim();
    if trimmed.chars().count() > MAX_SESSION_NOTE_CHARS {
        return Err(format!(
            "会话备注过长（最多 {MAX_SESSION_NOTE_CHARS} 字）"
        ));
    }
    Ok(trimmed.to_string())
}

fn next_id(prefix: &str, now_ms: i64) -> String {
    let seq = NEXT_LOCAL_ID.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}-{now_ms}-{seq}")
}

/// Seconds marked active by at least one application in each second. Masks
/// are keyed by the epoch-second start of each minute (matching
/// `minute_activity.minute`); multiple apps active in the same second count
/// once.
pub fn active_seconds_in_segments(
    segments_ms: &[(i64, i64)],
    masks: &BTreeMap<i64, u64>,
) -> BTreeSet<i64> {
    let mut active = BTreeSet::new();
    if masks.is_empty() {
        return active;
    }
    for &(start_ms, end_ms) in segments_ms {
        if end_ms <= start_ms {
            continue;
        }
        let first_minute = local_minute(start_ms);
        let last_minute = local_minute(end_ms - 1);
        for (&minute, &mask) in masks.range(first_minute..=last_minute) {
            let mut bits = mask;
            while bits != 0 {
                let bit = bits.trailing_zeros() as i64;
                let second = minute + bit;
                let sec_start_ms = second * 1000;
                if sec_start_ms + 1000 > start_ms && sec_start_ms < end_ms {
                    active.insert(second);
                }
                bits &= bits - 1;
            }
        }
    }
    active
}

pub fn count_active_seconds(
    segments_ms: &[(i64, i64)],
    masks: &BTreeMap<i64, u64>,
) -> i64 {
    active_seconds_in_segments(segments_ms, masks).len() as i64
}

/// Offline idle-gap detection inside running segments. Minute activity rows
/// only mark seconds with captured input; a gap of at least `threshold_seconds`
/// without any captured active second becomes a pending idle segment. When no
/// observation rows exist at all, nothing is inferred (capture may have been
/// paused or absent).
pub fn detect_idle_gaps(
    segments_ms: &[(i64, i64)],
    masks: &BTreeMap<i64, u64>,
    threshold_seconds: u32,
    has_observations: bool,
) -> Vec<IdleGap> {
    if !has_observations || threshold_seconds == 0 {
        return Vec::new();
    }
    let threshold_ms = i64::from(threshold_seconds) * 1000;
    let active_secs = active_seconds_in_segments(segments_ms, masks);
    let mut gaps = Vec::new();
    for &(start_ms, end_ms) in segments_ms {
        if end_ms <= start_ms {
            continue;
        }
        let mut cursor = start_ms;
        let first_sec = start_ms.div_euclid(1000);
        let last_sec = (end_ms - 1).div_euclid(1000);
        for &sec in active_secs.range(first_sec..=last_sec) {
            let active_start = sec * 1000;
            if active_start > cursor && active_start - cursor >= threshold_ms {
                push_gap(&mut gaps, cursor, active_start);
            }
            cursor = cursor.max((active_start + 1000).min(end_ms));
        }
        if end_ms > cursor && end_ms - cursor >= threshold_ms {
            push_gap(&mut gaps, cursor, end_ms);
        }
    }
    gaps
}

fn push_gap(gaps: &mut Vec<IdleGap>, start_ms: i64, end_ms: i64) {
    let seconds = (end_ms - start_ms) / 1000;
    if seconds >= 1 {
        gaps.push(IdleGap {
            start_ms,
            end_ms,
            seconds,
        });
    }
}

struct SessionRecord {
    id: String,
    todo_id: String,
    status: String,
    source: String,
    started_at_ms: i64,
    ended_at_ms: Option<i64>,
    note: String,
    idle_threshold_seconds: u32,
    created_at_ms: i64,
    updated_at_ms: i64,
}


pub struct SessionStore {
    conn: Connection,
}

impl SessionStore {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("创建会话数据库目录失败：{error}"))?;
        }
        let conn = Connection::open(path).map_err(|error| error.to_string())?;
        let _ = conn.busy_timeout(std::time::Duration::from_secs(5));
        if path != Path::new(":memory:") {
            let _ = conn.pragma_update(None, "journal_mode", "WAL");
        }
        Self::from_connection(conn)
    }

    /// Open an already-copied snapshot without mutating open sessions. The
    /// desktop runtime turns `running`/`paused` rows into `interrupted`, which
    /// would fabricate a stop at snapshot time; read-only MCP analysis instead
    /// keeps the live session so elapsed time is computed against `now_ms`.
    /// Never pass a live user database here: the caller must supply a temp copy.
    pub fn open_snapshot(path: &Path) -> Result<Self, String> {
        let conn = Connection::open(path).map_err(|error| error.to_string())?;
        let _ = conn.busy_timeout(std::time::Duration::from_secs(5));
        let _ = conn.pragma_update(None, "journal_mode", "WAL");
        conn.execute_batch("PRAGMA foreign_keys=ON;")
            .map_err(|error| error.to_string())?;
        init_schema(&conn)?;
        Ok(Self { conn })
    }

    pub fn open_in_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory().map_err(|error| error.to_string())?;
        Self::from_connection(conn)
    }

    fn from_connection(mut conn: Connection) -> Result<Self, String> {
        conn.execute_batch("PRAGMA foreign_keys=ON;")
            .map_err(|error| error.to_string())?;
        init_schema(&conn)?;
        recover_interrupted(&mut conn)?;
        Ok(Self { conn })
    }

    pub fn get_settings(&self) -> Result<TaskSessionSettings, String> {
        let value: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM task_session_settings WHERE key='idle_threshold_seconds'",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| error.to_string())?;
        let seconds = value
            .and_then(|text| text.parse::<u32>().ok())
            .unwrap_or(DEFAULT_IDLE_THRESHOLD_SECONDS);
        Ok(TaskSessionSettings {
            idle_threshold_seconds: seconds.clamp(
                MIN_IDLE_THRESHOLD_SECONDS,
                MAX_IDLE_THRESHOLD_SECONDS,
            ),
        })
    }

    pub fn set_settings(
        &mut self,
        idle_threshold_seconds: u32,
    ) -> Result<TaskSessionSettings, String> {
        let seconds = validate_threshold(idle_threshold_seconds)?;
        self.conn
            .execute(
                "INSERT INTO task_session_settings(key, value) VALUES('idle_threshold_seconds', ?1)
                 ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                params![seconds.to_string()],
            )
            .map_err(|error| error.to_string())?;
        Ok(TaskSessionSettings {
            idle_threshold_seconds: seconds,
        })
    }

    /// Inclusive timestamp bounds of all sessions for gathering activity
    /// masks; `None` when no sessions exist.
    pub fn bounds_ms(&self, now_ms: i64) -> Result<Option<(i64, i64)>, String> {
        self.bounds_for(None, now_ms)
    }

    pub fn session_bounds_ms(
        &self,
        id: &str,
        now_ms: i64,
    ) -> Result<Option<(i64, i64)>, String> {
        let Some(record) = self.record(id)? else {
            return Ok(None);
        };
        Ok(self.bounds_for_record(&record, now_ms)?)
    }

    pub fn active_bounds_ms(&self, now_ms: i64) -> Result<Option<(i64, i64)>, String> {
        let Some(record) = self.active_record()? else {
            return Ok(None);
        };
        Ok(self.bounds_for_record(&record, now_ms)?)
    }

    fn bounds_for(
        &self,
        todo_id: Option<&str>,
        now_ms: i64,
    ) -> Result<Option<(i64, i64)>, String> {
        let records = self.records(todo_id)?;
        let mut bounds: Option<(i64, i64)> = None;
        for record in &records {
            if let Some((start, end)) = self.bounds_for_record(record, now_ms)? {
                bounds = Some(match bounds {
                    Some((s, e)) => (s.min(start), e.max(end)),
                    None => (start, end),
                });
            }
        }
        Ok(bounds)
    }

    fn bounds_for_record(
        &self,
        record: &SessionRecord,
        now_ms: i64,
    ) -> Result<Option<(i64, i64)>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT start_ms, end_ms FROM task_session_segments WHERE session_id=?1 ORDER BY id",
            )
            .map_err(|error| error.to_string())?;
        let segments: Vec<(i64, Option<i64>)> = stmt
            .query_map(params![record.id], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, Option<i64>>(1)?))
            })
            .map_err(|error| error.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?;
        let mut start = record.started_at_ms;
        let mut end = record.ended_at_ms.unwrap_or(record.started_at_ms);
        for (s, e) in segments {
            start = start.min(s);
            end = end.max(match e {
                Some(e) => e,
                None if record.status == "running" => now_ms.max(s),
                None => s,
            });
        }
        Ok(Some((start, end.max(start))))
    }

    fn records(&self, todo_id: Option<&str>) -> Result<Vec<SessionRecord>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id,todo_id,status,source,started_at_ms,ended_at_ms,note,
                        idle_threshold_seconds,idle_generated,created_at_ms,updated_at_ms
                 FROM task_sessions ORDER BY started_at_ms DESC, id DESC",
            )
            .map_err(|error| error.to_string())?;
        let rows = stmt
            .query_map([], read_record)
            .map_err(|error| error.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?;
        Ok(rows
            .into_iter()
            .filter(|record| todo_id.map_or(true, |todo| record.todo_id == todo))
            .collect())
    }

    fn record(&self, id: &str) -> Result<Option<SessionRecord>, String> {
        self.conn
            .query_row(
                "SELECT id,todo_id,status,source,started_at_ms,ended_at_ms,note,
                        idle_threshold_seconds,idle_generated,created_at_ms,updated_at_ms
                 FROM task_sessions WHERE id=?1",
                params![id],
                read_record,
            )
            .optional()
            .map_err(|error| error.to_string())
    }

    /// True only for a running session. Paused/interrupted sessions still
    /// occupy the active slot but are not actively being worked on.
    pub(crate) fn has_running_active(&self) -> bool {
        self.active_record()
            .ok()
            .flatten()
            .is_some_and(|record| record.status == "running")
    }

    fn active_record(&self) -> Result<Option<SessionRecord>, String> {
        self.conn
            .query_row(
                "SELECT id,todo_id,status,source,started_at_ms,ended_at_ms,note,
                        idle_threshold_seconds,idle_generated,created_at_ms,updated_at_ms
                 FROM task_sessions WHERE status IN ('running','paused','interrupted')
                 ORDER BY started_at_ms DESC LIMIT 1",
                [],
                read_record,
            )
            .optional()
            .map_err(|error| error.to_string())
    }

    pub fn list_sessions(
        &self,
        todo_id: Option<&str>,
        now_ms: i64,
        masks: &BTreeMap<i64, u64>,
    ) -> Result<Vec<TaskSession>, String> {
        let records = self.records(todo_id)?;
        let mut sessions = Vec::with_capacity(records.len());
        for record in &records {
            sessions.push(self.build_wire(record, now_ms, masks)?);
        }
        Ok(sessions)
    }

    pub fn get_session(
        &self,
        id: &str,
        now_ms: i64,
        masks: &BTreeMap<i64, u64>,
    ) -> Result<TaskSession, String> {
        let record = self
            .record(id)?
            .ok_or_else(|| "任务会话不存在".to_string())?;
        self.build_wire(&record, now_ms, masks)
    }

    fn closed_segments(&self, session_id: &str) -> Result<Vec<(i64, i64)>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT start_ms,end_ms FROM task_session_segments
                 WHERE session_id=?1 AND end_ms IS NOT NULL ORDER BY start_ms,id",
            )
            .map_err(|error| error.to_string())?;
        let rows = stmt
            .query_map(params![session_id], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
            })
            .map_err(|error| error.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?;
        Ok(rows
            .into_iter()
            .map(|(start, end)| (start, end.max(start)))
            .collect())
    }

    fn open_segment(&self, session_id: &str) -> Result<Option<i64>, String> {
        self.conn
            .query_row(
                "SELECT start_ms FROM task_session_segments
                 WHERE session_id=?1 AND end_ms IS NULL ORDER BY id DESC LIMIT 1",
                params![session_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| error.to_string())
    }

    fn build_wire(
        &self,
        record: &SessionRecord,
        now_ms: i64,
        masks: &BTreeMap<i64, u64>,
    ) -> Result<TaskSession, String> {
        let mut closed = self.closed_segments(&record.id)?;
        closed.sort_by_key(|(start, _)| *start);
        let open_start = self.open_segment(&record.id)?;
        let closed_ms: i64 = closed
            .iter()
            .map(|(start, end)| (end - start).max(0))
            .sum();
        let running_ms = if record.status == "running" {
            open_start
                .map(|start| (now_ms - start).max(0))
                .unwrap_or(0)
        } else {
            0
        };
        let raw_seconds = (closed_ms + running_ms) / 1000;

        let mut idle_stmt = self
            .conn
            .prepare(
                "SELECT id,start_ms,end_ms,seconds,status,resolved_at_ms
                 FROM task_session_idle_segments WHERE session_id=?1
                 ORDER BY start_ms, id",
            )
            .map_err(|error| error.to_string())?;
        let idle_segments: Vec<TaskSessionIdleSegment> = idle_stmt
            .query_map(params![record.id], |row| {
                Ok(TaskSessionIdleSegment {
                    id: row.get(0)?,
                    start_ms: row.get(1)?,
                    end_ms: row.get(2)?,
                    seconds: row.get(3)?,
                    status: row.get(4)?,
                    resolved_at_ms: row.get(5)?,
                })
            })
            .map_err(|error| error.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?;
        let pending_idle_seconds: i64 = idle_segments
            .iter()
            .filter(|segment| segment.status == "pending")
            .map(|segment| segment.seconds)
            .sum();
        let excluded_idle_seconds: i64 = idle_segments
            .iter()
            .filter(|segment| segment.status != "counted")
            .map(|segment| segment.seconds)
            .sum();
        let confirmed_seconds = raw_seconds.saturating_sub(excluded_idle_seconds).max(0);

        let mut active_segments = closed.clone();
        if record.status == "running" {
            if let Some(start) = open_start {
                if now_ms > start {
                    active_segments.push((start, now_ms));
                }
            }
        }
        let input_active_seconds = count_active_seconds(&active_segments, masks);

        Ok(TaskSession {
            id: record.id.clone(),
            todo_id: record.todo_id.clone(),
            status: record.status.clone(),
            source: record.source.clone(),
            started_at_ms: record.started_at_ms,
            ended_at_ms: record.ended_at_ms,
            updated_at_ms: record.updated_at_ms,
            note: record.note.clone(),
            raw_seconds,
            confirmed_seconds,
            pending_idle_seconds,
            input_active_seconds,
            idle_threshold_seconds: record.idle_threshold_seconds,
            segment_started_at_ms: if matches!(record.status.as_str(), "running" | "interrupted")
            {
                open_start
            } else {
                None
            },
            computed_at_ms: now_ms,
            idle_segments,
        })
    }

    pub fn start_session(
        &mut self,
        input: &StartTaskSessionInput,
        now_ms: i64,
        masks: &BTreeMap<i64, u64>,
        has_observations: bool,
    ) -> Result<TaskSession, String> {
        let todo_id = normalize_todo_id(&input.todo_id)?;
        let note = normalize_note(input.note.as_deref())?;
        let settings = self.get_settings()?;
        let threshold = validate_threshold(
            input
                .idle_threshold_seconds
                .unwrap_or(settings.idle_threshold_seconds),
        )?;
        let tx = self
            .conn
            .transaction()
            .map_err(|error| error.to_string())?;
        if let Some(active) = active_record_in(&tx)? {
            if !input.replace_active {
                return Err(ACTIVE_SESSION_ERROR.into());
            }
            if active.todo_id == todo_id {
                return Err("该任务已有活动会话，请直接继续或结束它".into());
            }
            stop_record_in_tx(&tx, &active, now_ms, masks, has_observations)?;
        }
        let id = next_id("sess", now_ms);
        tx.execute(
            "INSERT INTO task_sessions(
                id,todo_id,status,source,started_at_ms,ended_at_ms,note,
                idle_threshold_seconds,idle_generated,created_at_ms,updated_at_ms,active_slot
             ) VALUES(?1,?2,'running','timer',?3,NULL,?4,?5,0,?3,?3,1)",
            params![id, todo_id, now_ms, note, threshold],
        )
        .map_err(|error| error.to_string())?;
        tx.execute(
            "INSERT INTO task_session_segments(session_id,start_ms,end_ms) VALUES(?1,?2,NULL)",
            params![id, now_ms],
        )
        .map_err(|error| error.to_string())?;
        tx.commit().map_err(|error| error.to_string())?;
        self.get_session(&id, now_ms, masks)
    }

    pub fn pause_session(
        &mut self,
        id: &str,
        now_ms: i64,
        masks: &BTreeMap<i64, u64>,
    ) -> Result<TaskSession, String> {
        let tx = self
            .conn
            .transaction()
            .map_err(|error| error.to_string())?;
        let record = require_record_in(&tx, id)?;
        if record.status != "running" {
            return Err("只有进行中的会话可以暂停".into());
        }
        close_open_segment_in(&tx, id, now_ms)?;
        tx.execute(
            "UPDATE task_sessions SET status='paused', updated_at_ms=?2 WHERE id=?1",
            params![id, now_ms],
        )
        .map_err(|error| error.to_string())?;
        tx.commit().map_err(|error| error.to_string())?;
        self.get_session(id, now_ms, masks)
    }

    pub fn resume_session(
        &mut self,
        id: &str,
        now_ms: i64,
        masks: &BTreeMap<i64, u64>,
    ) -> Result<TaskSession, String> {
        let tx = self
            .conn
            .transaction()
            .map_err(|error| error.to_string())?;
        let record = require_record_in(&tx, id)?;
        match record.status.as_str() {
            "paused" => {}
            "interrupted" => return Err("中断的会话请先选择继续或结束并校正时间".into()),
            "running" => return Err("会话已经在进行中".into()),
            _ => return Err("已结束的会话不能继续".into()),
        }
        let last_closed_end = closed_segments_in(&tx, id)?
            .iter()
            .map(|(_, end)| *end)
            .max()
            .unwrap_or(record.started_at_ms);
        let segment_start = now_ms.max(last_closed_end);
        tx.execute(
            "UPDATE task_sessions SET status='running', updated_at_ms=?2 WHERE id=?1",
            params![id, now_ms],
        )
        .map_err(|error| error.to_string())?;
        tx.execute(
            "INSERT INTO task_session_segments(session_id,start_ms,end_ms) VALUES(?1,?2,NULL)",
            params![id, segment_start],
        )
        .map_err(|error| error.to_string())?;
        tx.commit().map_err(|error| error.to_string())?;
        self.get_session(id, now_ms, masks)
    }

    pub fn stop_session(
        &mut self,
        id: &str,
        now_ms: i64,
        masks: &BTreeMap<i64, u64>,
        has_observations: bool,
    ) -> Result<TaskSession, String> {
        let tx = self
            .conn
            .transaction()
            .map_err(|error| error.to_string())?;
        let record = require_record_in(&tx, id)?;
        if record.status == "completed" {
            tx.commit().map_err(|error| error.to_string())?;
            return self.get_session(id, now_ms, masks);
        }
        if record.status == "interrupted" {
            return Err("中断的会话请先选择继续或结束并校正结束时间".into());
        }
        stop_record_in_tx(&tx, &record, now_ms, masks, has_observations)?;
        tx.commit().map_err(|error| error.to_string())?;
        self.get_session(id, now_ms, masks)
    }

    /// Resolve a session left unfinished by a previous process. Continuing
    /// drops the unverified open segment and starts fresh at `now_ms`; ending
    /// optionally closes the open segment at a user-corrected end time. The
    /// shutdown gap is never counted without that correction.
    pub fn resolve_recovered_session(
        &mut self,
        id: &str,
        action: &str,
        end_at_ms: Option<i64>,
        now_ms: i64,
        masks: &BTreeMap<i64, u64>,
        has_observations: bool,
    ) -> Result<TaskSession, String> {
        let tx = self
            .conn
            .transaction()
            .map_err(|error| error.to_string())?;
        let record = require_record_in(&tx, id)?;
        if record.status != "interrupted" {
            return Err("该会话不是待恢复的中断会话".into());
        }
        match action {
            "continue" => {
                tx.execute(
                    "DELETE FROM task_session_segments WHERE session_id=?1 AND end_ms IS NULL",
                    params![id],
                )
                .map_err(|error| error.to_string())?;
                tx.execute(
                    "DELETE FROM task_session_idle_segments WHERE session_id=?1",
                    params![id],
                )
                .map_err(|error| error.to_string())?;
                tx.execute(
                    "UPDATE task_sessions SET status='running', ended_at_ms=NULL,
                     idle_generated=0, updated_at_ms=?2 WHERE id=?1",
                    params![id, now_ms],
                )
                .map_err(|error| error.to_string())?;
                tx.execute(
                    "INSERT INTO task_session_segments(session_id,start_ms,end_ms) VALUES(?1,?2,NULL)",
                    params![id, now_ms],
                )
                .map_err(|error| error.to_string())?;
            }
            "stop" => {
                let closed = segments_in(&tx, id)?;
                let open = closed.iter().find(|(_, end)| end.is_none()).map(|(s, _)| *s);
                let last_closed_end = closed
                    .iter()
                    .filter_map(|(_, end)| *end)
                    .max()
                    .unwrap_or(record.started_at_ms);
                if let Some(end) = end_at_ms {
                    if end < record.started_at_ms {
                        return Err("结束时间不能早于会话开始时间".into());
                    }
                    if end > now_ms + 5_000 {
                        return Err("结束时间不能晚于当前时间".into());
                    }
                    if let Some(open_start) = open {
                        if end < open_start {
                            return Err("结束时间不能早于当前计时段开始时间".into());
                        }
                        tx.execute(
                            "UPDATE task_session_segments SET end_ms=?2
                             WHERE session_id=?1 AND end_ms IS NULL",
                            params![id, end],
                        )
                        .map_err(|error| error.to_string())?;
                    } else if end < last_closed_end {
                        return Err("结束时间不能早于已记录时段".into());
                    }
                } else if let Some(open_start) = open {
                    // No correction: close with zero elapsed rather than
                    // charging the time the app was shut down.
                    tx.execute(
                        "UPDATE task_session_segments SET end_ms=?2
                         WHERE session_id=?1 AND end_ms IS NULL",
                        params![id, open_start],
                    )
                    .map_err(|error| error.to_string())?;
                }
                let final_end = end_at_ms
                    .map(|end| end.max(last_closed_end))
                    .unwrap_or(last_closed_end)
                    .max(record.started_at_ms);
                tx.execute(
                    "UPDATE task_sessions SET status='completed', ended_at_ms=?2,
                     idle_generated=0, updated_at_ms=?3, active_slot=NULL WHERE id=?1",
                    params![id, final_end, now_ms],
                )
                .map_err(|error| error.to_string())?;
                scan_idle_in_tx(&tx, &record, masks, has_observations)?;
            }
            _ => return Err("恢复操作无效".into()),
        }
        tx.commit().map_err(|error| error.to_string())?;
        self.get_session(id, now_ms, masks)
    }

    pub fn add_manual_session(
        &mut self,
        input: &ManualTaskSessionInput,
        now_ms: i64,
        masks: &BTreeMap<i64, u64>,
    ) -> Result<TaskSession, String> {
        let todo_id = normalize_todo_id(&input.todo_id)?;
        let note = normalize_note(input.note.as_deref())?;
        validate_range(input.started_at_ms, input.ended_at_ms, now_ms)?;
        let settings = self.get_settings()?;
        let tx = self
            .conn
            .transaction()
            .map_err(|error| error.to_string())?;
        let id = next_id("sess", now_ms);
        tx.execute(
            "INSERT INTO task_sessions(
                id,todo_id,status,source,started_at_ms,ended_at_ms,note,
                idle_threshold_seconds,idle_generated,created_at_ms,updated_at_ms,active_slot
             ) VALUES(?1,?2,'completed','manual',?3,?4,?5,?6,1,?7,?7,NULL)",
            params![
                id,
                todo_id,
                input.started_at_ms,
                input.ended_at_ms,
                note,
                settings.idle_threshold_seconds,
                now_ms
            ],
        )
        .map_err(|error| error.to_string())?;
        tx.execute(
            "INSERT INTO task_session_segments(session_id,start_ms,end_ms) VALUES(?1,?2,?3)",
            params![id, input.started_at_ms, input.ended_at_ms],
        )
        .map_err(|error| error.to_string())?;
        tx.commit().map_err(|error| error.to_string())?;
        self.get_session(&id, now_ms, masks)
    }

    pub fn update_session(
        &mut self,
        id: &str,
        patch: &UpdateTaskSessionInput,
        now_ms: i64,
        masks: &BTreeMap<i64, u64>,
        has_observations: bool,
    ) -> Result<TaskSession, String> {
        let tx = self
            .conn
            .transaction()
            .map_err(|error| error.to_string())?;
        let record = require_record_in(&tx, id)?;
        let note = match patch.note.as_deref() {
            Some(value) => normalize_note(Some(value))?,
            None => record.note.clone(),
        };
        let changing_times = patch.started_at_ms.is_some() || patch.ended_at_ms.is_some();
        if changing_times && record.status != "completed" {
            return Err("只能修改已结束会话的时间；进行中的会话请先暂停或结束".into());
        }
        if changing_times {
            let new_start = patch.started_at_ms.unwrap_or(record.started_at_ms);
            let new_end = patch
                .ended_at_ms
                .unwrap_or(record.ended_at_ms.unwrap_or(record.started_at_ms));
            validate_range(new_start, new_end, now_ms)?;
            if record.source == "manual" {
                tx.execute(
                    "DELETE FROM task_session_segments WHERE session_id=?1",
                    params![id],
                )
                .map_err(|error| error.to_string())?;
                tx.execute(
                    "INSERT INTO task_session_segments(session_id,start_ms,end_ms) VALUES(?1,?2,?3)",
                    params![id, new_start, new_end],
                )
                .map_err(|error| error.to_string())?;
                tx.execute(
                    "DELETE FROM task_session_idle_segments WHERE session_id=?1",
                    params![id],
                )
                .map_err(|error| error.to_string())?;
            } else {
                let segments = self::timed_segments_in(&tx, id)?;
                if segments.is_empty() {
                    tx.execute(
                        "INSERT INTO task_session_segments(session_id,start_ms,end_ms) VALUES(?1,?2,?3)",
                        params![id, new_start, new_end],
                    )
                    .map_err(|error| error.to_string())?;
                } else {
                    let first = segments[0];
                    let last = *segments.last().unwrap();
                    if new_start > first.end {
                        return Err("开始时间不能晚于第一段计时结束时间".into());
                    }
                    if new_end < last.start {
                        return Err("结束时间不能早于最后一段计时开始时间".into());
                    }
                    if first.id == last.id {
                        tx.execute(
                            "UPDATE task_session_segments SET start_ms=?2, end_ms=?3 WHERE id=?1",
                            params![first.id, new_start, new_end],
                        )
                        .map_err(|error| error.to_string())?;
                    } else {
                        if first.start != new_start {
                            tx.execute(
                                "UPDATE task_session_segments SET start_ms=?2 WHERE id=?1",
                                params![first.id, new_start],
                            )
                            .map_err(|error| error.to_string())?;
                        }
                        if last.end != new_end {
                            tx.execute(
                                "UPDATE task_session_segments SET end_ms=?2 WHERE id=?1",
                                params![last.id, new_end],
                            )
                            .map_err(|error| error.to_string())?;
                        }
                    }
                }
                tx.execute(
                    "DELETE FROM task_session_idle_segments WHERE session_id=?1",
                    params![id],
                )
                .map_err(|error| error.to_string())?;
            }
            tx.execute(
                "UPDATE task_sessions SET started_at_ms=?2, ended_at_ms=?3, note=?4,
                 updated_at_ms=?5, idle_generated=?6 WHERE id=?1",
                params![
                    id,
                    new_start,
                    new_end,
                    note,
                    now_ms,
                    if record.source == "manual" { 1 } else { 0 }
                ],
            )
            .map_err(|error| error.to_string())?;
            let updated = require_record_in(&tx, id)?;
            if updated.source != "manual" {
                scan_idle_in_tx(&tx, &updated, masks, has_observations)?;
            }
        } else {
            tx.execute(
                "UPDATE task_sessions SET note=?2, updated_at_ms=?3 WHERE id=?1",
                params![id, note, now_ms],
            )
            .map_err(|error| error.to_string())?;
        }
        tx.commit().map_err(|error| error.to_string())?;
        self.get_session(id, now_ms, masks)
    }

    pub fn resolve_idle_segment(
        &mut self,
        session_id: &str,
        segment_id: &str,
        resolution: &str,
        now_ms: i64,
        masks: &BTreeMap<i64, u64>,
    ) -> Result<TaskSession, String> {
        if !matches!(resolution, "counted" | "rest" | "deducted") {
            return Err("空闲处理方式无效".into());
        }
        let tx = self
            .conn
            .transaction()
            .map_err(|error| error.to_string())?;
        require_record_in(&tx, session_id)?;
        let updated = tx
            .execute(
                "UPDATE task_session_idle_segments SET status=?3, resolved_at_ms=?4
                 WHERE id=?1 AND session_id=?2",
                params![segment_id, session_id, resolution, now_ms],
            )
            .map_err(|error| error.to_string())?;
        if updated == 0 {
            return Err("待确认空闲段不存在".into());
        }
        tx.commit().map_err(|error| error.to_string())?;
        self.get_session(session_id, now_ms, masks)
    }

    pub fn delete_session(&mut self, id: &str) -> Result<(), String> {
        let tx = self
            .conn
            .transaction()
            .map_err(|error| error.to_string())?;
        let exists: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM task_sessions WHERE id=?1",
                params![id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| error.to_string())?;
        if exists.is_none() {
            return Err("任务会话不存在".into());
        }
        tx.execute(
            "DELETE FROM task_session_idle_segments WHERE session_id=?1",
            params![id],
        )
        .map_err(|error| error.to_string())?;
        tx.execute(
            "DELETE FROM task_session_segments WHERE session_id=?1",
            params![id],
        )
        .map_err(|error| error.to_string())?;
        tx.execute("DELETE FROM task_sessions WHERE id=?1", params![id])
            .map_err(|error| error.to_string())?;
        tx.commit().map_err(|error| error.to_string())?;
        Ok(())
    }

    /// Generate pending idle segments for completed timer sessions that have
    /// not been scanned yet. Called when the main window loads sessions.
    pub fn scan_unscanned_completed(
        &mut self,
        now_ms: i64,
        masks: &BTreeMap<i64, u64>,
        has_observations: bool,
    ) -> Result<(), String> {
        let tx = self
            .conn
            .transaction()
            .map_err(|error| error.to_string())?;
        let mut stmt = tx
            .prepare(
                "SELECT id,todo_id,status,source,started_at_ms,ended_at_ms,note,
                        idle_threshold_seconds,idle_generated,created_at_ms,updated_at_ms
                 FROM task_sessions
                 WHERE status='completed' AND idle_generated=0
                 ORDER BY started_at_ms",
            )
            .map_err(|error| error.to_string())?;
        let records = stmt
            .query_map([], read_record)
            .map_err(|error| error.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?;
        drop(stmt);
        for record in &records {
            scan_idle_in_tx(&tx, record, masks, has_observations)?;
        }
        tx.execute(
            "UPDATE task_sessions SET idle_generated=1
             WHERE status='completed' AND idle_generated=0",
            params![],
        )
        .map_err(|error| error.to_string())?;
        tx.commit().map_err(|error| error.to_string())?;
        let _ = now_ms;
        Ok(())
    }

    /// Test hook: force a completed timer session back through the offline
    /// idle scan used when the main window loads sessions.
    #[cfg(test)]
    pub(crate) fn reset_idle_scan_for_test(&mut self, id: &str) -> Result<(), String> {
        self.conn
            .execute(
                "DELETE FROM task_session_idle_segments WHERE session_id=?1",
                params![id],
            )
            .map_err(|error| error.to_string())?;
        self.conn
            .execute(
                "UPDATE task_sessions SET idle_generated=0 WHERE id=?1",
                params![id],
            )
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    pub fn export_archive(&self) -> Result<SessionsArchiveFile, String> {
        let settings = self.get_settings()?;
        let records = self.records(None)?;
        let mut sessions = Vec::with_capacity(records.len());
        for record in records {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT start_ms,end_ms FROM task_session_segments
                     WHERE session_id=?1 ORDER BY start_ms,id",
                )
                .map_err(|error| error.to_string())?;
            let segments = stmt
                .query_map(params![record.id], |row| {
                    Ok(SessionArchiveSegment {
                        start_ms: row.get(0)?,
                        end_ms: row.get(1)?,
                    })
                })
                .map_err(|error| error.to_string())?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|error| error.to_string())?;
            let mut idle_stmt = self
                .conn
                .prepare(
                    "SELECT id,start_ms,end_ms,seconds,status,resolved_at_ms
                     FROM task_session_idle_segments WHERE session_id=?1
                     ORDER BY start_ms,id",
                )
                .map_err(|error| error.to_string())?;
            let idle_segments = idle_stmt
                .query_map(params![record.id], |row| {
                    Ok(SessionArchiveIdle {
                        id: row.get(0)?,
                        start_ms: row.get(1)?,
                        end_ms: row.get(2)?,
                        seconds: row.get(3)?,
                        status: row.get(4)?,
                        resolved_at_ms: row.get(5)?,
                    })
                })
                .map_err(|error| error.to_string())?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|error| error.to_string())?;
            sessions.push(SessionArchiveRecord {
                id: record.id,
                todo_id: record.todo_id,
                status: record.status,
                source: record.source,
                started_at_ms: record.started_at_ms,
                ended_at_ms: record.ended_at_ms,
                note: record.note,
                idle_threshold_seconds: record.idle_threshold_seconds,
                created_at_ms: record.created_at_ms,
                updated_at_ms: record.updated_at_ms,
                segments,
                idle_segments,
            });
        }
        Ok(SessionsArchiveFile {
            version: SESSIONS_ARCHIVE_VERSION,
            settings,
            sessions,
        })
    }

    pub fn validate_archive(file: &SessionsArchiveFile) -> Result<(), String> {
        if file.version != SESSIONS_ARCHIVE_VERSION {
            return Err(format!(
                "任务会话归档版本无效：v{}（当前仅支持 v{SESSIONS_ARCHIVE_VERSION}）",
                file.version
            ));
        }
        validate_threshold(file.settings.idle_threshold_seconds)?;
        let mut active_count = 0usize;
        let mut seen_ids = BTreeSet::new();
        let mut seen_idle = BTreeSet::new();
        for record in &file.sessions {
            if record.id.trim().is_empty() || record.id.len() > 200 {
                return Err("任务会话 ID 无效".into());
            }
            if !seen_ids.insert(record.id.clone()) {
                return Err(format!("任务会话 ID 重复：{}", record.id));
            }
            normalize_todo_id(&record.todo_id)?;
            normalize_note(Some(&record.note))?;
            if !matches!(
                record.status.as_str(),
                "running" | "paused" | "interrupted" | "completed"
            ) {
                return Err(format!("任务会话状态无效：{}", record.status));
            }
            if !matches!(record.source.as_str(), "timer" | "manual") {
                return Err(format!("任务会话来源无效：{}", record.source));
            }
            validate_threshold(record.idle_threshold_seconds)?;
            if record.started_at_ms <= 0 {
                return Err("任务会话开始时间无效".into());
            }
            if record.status == "completed" {
                let end = record
                    .ended_at_ms
                    .ok_or_else(|| "已结束会话缺少结束时间".to_string())?;
                if end <= record.started_at_ms {
                    return Err("任务会话结束时间无效".into());
                }
            }
            if matches!(
                record.status.as_str(),
                "running" | "paused" | "interrupted"
            ) {
                active_count += 1;
            }
            let mut open_segments = 0;
            let mut last_end: Option<i64> = None;
            for segment in &record.segments {
                if segment.start_ms <= 0 {
                    return Err("任务会话时段开始时间无效".into());
                }
                if let Some(end) = segment.end_ms {
                    if end < segment.start_ms {
                        return Err("任务会话时段结束时间无效".into());
                    }
                    if let Some(prev) = last_end {
                        if segment.start_ms < prev {
                            return Err("任务会话时段重叠或顺序无效".into());
                        }
                    }
                    last_end = Some(end);
                } else {
                    open_segments += 1;
                }
            }
            if open_segments > 1 {
                return Err("任务会话包含多个未结束时段".into());
            }
            if record.status == "completed" && open_segments > 0 {
                return Err("已结束会话不能包含未结束时段".into());
            }
            let mut raw_seconds = 0i64;
            let mut running_segments = Vec::new();
            for segment in &record.segments {
                if let Some(end) = segment.end_ms {
                    let end = end.max(segment.start_ms);
                    raw_seconds += (end - segment.start_ms) / 1000;
                    running_segments.push((segment.start_ms, end));
                }
            }
            let _ = running_segments;
            let mut excluded = 0i64;
            for idle in &record.idle_segments {
                if !seen_idle.insert((record.id.clone(), idle.id.clone())) {
                    return Err("任务会话空闲段 ID 重复".into());
                }
                if idle.end_ms <= idle.start_ms || idle.seconds <= 0 {
                    return Err("任务会话空闲段时长无效".into());
                }
                if (idle.end_ms - idle.start_ms) / 1000 < idle.seconds {
                    return Err("任务会话空闲段秒数无效".into());
                }
                if !matches!(
                    idle.status.as_str(),
                    "pending" | "counted" | "rest" | "deducted"
                ) {
                    return Err(format!("空闲段状态无效：{}", idle.status));
                }
                if idle.status != "counted" {
                    excluded += idle.seconds;
                }
            }
            if record.status == "completed" && excluded > raw_seconds {
                return Err("空闲段合计超过会话计时时长".into());
            }
        }
        if active_count > 1 {
            return Err("任务会话归档包含多个活动会话".into());
        }
        Ok(())
    }

    pub fn replace_from_archive(
        &mut self,
        file: &SessionsArchiveFile,
        _now_ms: i64,
    ) -> Result<usize, String> {
        Self::validate_archive(file)?;
        let tx = self
            .conn
            .transaction()
            .map_err(|error| error.to_string())?;
        tx.execute("DELETE FROM task_session_idle_segments", [])
            .map_err(|error| error.to_string())?;
        tx.execute("DELETE FROM task_session_segments", [])
            .map_err(|error| error.to_string())?;
        tx.execute("DELETE FROM task_sessions", [])
            .map_err(|error| error.to_string())?;
        tx.execute(
            "INSERT INTO task_session_settings(key,value) VALUES('idle_threshold_seconds',?1)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![file.settings.idle_threshold_seconds.to_string()],
        )
        .map_err(|error| error.to_string())?;
        for record in &file.sessions {
            // An archived active session must not silently resume after a
            // restore; it becomes interrupted for the user to resolve.
            let status = match record.status.as_str() {
                "running" | "paused" => "interrupted",
                other => other,
            };
            let active_slot: Option<i64> = if matches!(status, "running" | "paused" | "interrupted") {
                Some(1)
            } else {
                None
            };
            let idle_generated = if status == "completed" { 1 } else { 0 };
            tx.execute(
                "INSERT INTO task_sessions(
                    id,todo_id,status,source,started_at_ms,ended_at_ms,note,
                    idle_threshold_seconds,idle_generated,created_at_ms,updated_at_ms,active_slot
                 ) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
                params![
                    record.id,
                    record.todo_id,
                    status,
                    record.source,
                    record.started_at_ms,
                    record.ended_at_ms,
                    record.note,
                    record.idle_threshold_seconds,
                    idle_generated,
                    record.created_at_ms,
                    record.updated_at_ms,
                    active_slot
                ],
            )
            .map_err(|error| error.to_string())?;
            for segment in &record.segments {
                tx.execute(
                    "INSERT INTO task_session_segments(session_id,start_ms,end_ms)
                     VALUES(?1,?2,?3)",
                    params![record.id, segment.start_ms, segment.end_ms],
                )
                .map_err(|error| error.to_string())?;
            }
            for idle in &record.idle_segments {
                tx.execute(
                    "INSERT INTO task_session_idle_segments(
                        id,session_id,start_ms,end_ms,seconds,status,resolved_at_ms
                     ) VALUES(?1,?2,?3,?4,?5,?6,?7)",
                    params![
                        idle.id,
                        record.id,
                        idle.start_ms,
                        idle.end_ms,
                        idle.seconds,
                        idle.status,
                        idle.resolved_at_ms
                    ],
                )
                .map_err(|error| error.to_string())?;
            }
        }
        tx.commit().map_err(|error| error.to_string())?;
        Ok(file.sessions.len())
    }
}

fn read_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<SessionRecord> {
    Ok(SessionRecord {
        id: row.get(0)?,
        todo_id: row.get(1)?,
        status: row.get(2)?,
        source: row.get(3)?,
        started_at_ms: row.get(4)?,
        ended_at_ms: row.get(5)?,
        note: row.get(6)?,
        idle_threshold_seconds: row.get(7)?,
        created_at_ms: row.get(9)?,
        updated_at_ms: row.get(10)?,
    })
}

fn init_schema(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS task_sessions(
            id TEXT PRIMARY KEY,
            todo_id TEXT NOT NULL,
            status TEXT NOT NULL,
            source TEXT NOT NULL,
            started_at_ms INTEGER NOT NULL,
            ended_at_ms INTEGER,
            note TEXT NOT NULL DEFAULT '',
            idle_threshold_seconds INTEGER NOT NULL,
            idle_generated INTEGER NOT NULL DEFAULT 0,
            created_at_ms INTEGER NOT NULL,
            updated_at_ms INTEGER NOT NULL,
            active_slot INTEGER UNIQUE
        );
        CREATE INDEX IF NOT EXISTS task_sessions_todo ON task_sessions(todo_id);
        CREATE TABLE IF NOT EXISTS task_session_segments(
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            session_id TEXT NOT NULL REFERENCES task_sessions(id) ON DELETE CASCADE,
            start_ms INTEGER NOT NULL,
            end_ms INTEGER,
            CHECK(end_ms IS NULL OR end_ms >= start_ms)
        );
        CREATE INDEX IF NOT EXISTS task_session_segments_session
            ON task_session_segments(session_id);
        CREATE TABLE IF NOT EXISTS task_session_idle_segments(
            id TEXT PRIMARY KEY,
            session_id TEXT NOT NULL REFERENCES task_sessions(id) ON DELETE CASCADE,
            start_ms INTEGER NOT NULL,
            end_ms INTEGER NOT NULL,
            seconds INTEGER NOT NULL,
            status TEXT NOT NULL,
            resolved_at_ms INTEGER,
            UNIQUE(session_id, start_ms, end_ms)
        );
        CREATE INDEX IF NOT EXISTS task_session_idle_session
            ON task_session_idle_segments(session_id);
        CREATE TABLE IF NOT EXISTS task_session_settings(
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );",
    )
    .map_err(|error| error.to_string())?;
    conn.execute(
        "INSERT OR IGNORE INTO task_session_settings(key,value)
         VALUES('idle_threshold_seconds', ?1)",
        params![DEFAULT_IDLE_THRESHOLD_SECONDS.to_string()],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

fn recover_interrupted(conn: &mut Connection) -> Result<(), String> {
    let tx = conn.transaction().map_err(|error| error.to_string())?;
    tx.execute(
        "UPDATE task_sessions SET status='interrupted'
         WHERE status IN ('running','paused')",
        [],
    )
    .map_err(|error| error.to_string())?;
    tx.commit().map_err(|error| error.to_string())?;
    Ok(())
}

fn validate_range(start_ms: i64, end_ms: i64, now_ms: i64) -> Result<(), String> {
    if start_ms <= 0 {
        return Err("开始时间无效".into());
    }
    if end_ms <= start_ms {
        return Err("结束时间必须晚于开始时间".into());
    }
    if end_ms - start_ms > MAX_MANUAL_SESSION_MS {
        return Err("单次会话不能超过 31 天".into());
    }
    if end_ms > now_ms + 5_000 {
        return Err("结束时间不能晚于当前时间".into());
    }
    Ok(())
}

fn active_record_in(tx: &Transaction<'_>) -> Result<Option<SessionRecord>, String> {
    tx.query_row(
        "SELECT id,todo_id,status,source,started_at_ms,ended_at_ms,note,
                idle_threshold_seconds,idle_generated,created_at_ms,updated_at_ms
         FROM task_sessions WHERE status IN ('running','paused','interrupted')
         ORDER BY started_at_ms DESC LIMIT 1",
        [],
        read_record,
    )
    .optional()
    .map_err(|error| error.to_string())
}

fn require_record_in(tx: &Transaction<'_>, id: &str) -> Result<SessionRecord, String> {
    tx.query_row(
        "SELECT id,todo_id,status,source,started_at_ms,ended_at_ms,note,
                idle_threshold_seconds,idle_generated,created_at_ms,updated_at_ms
         FROM task_sessions WHERE id=?1",
        params![id],
        read_record,
    )
    .optional()
    .map_err(|error| error.to_string())?
    .ok_or_else(|| "任务会话不存在".to_string())
}

fn segments_in(tx: &Transaction<'_>, session_id: &str) -> Result<Vec<(i64, Option<i64>)>, String> {
    let mut stmt = tx
        .prepare(
            "SELECT start_ms,end_ms FROM task_session_segments
             WHERE session_id=?1 ORDER BY start_ms,id",
        )
        .map_err(|error| error.to_string())?;
    let rows = stmt
        .query_map(params![session_id], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, Option<i64>>(1)?))
        })
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    Ok(rows)
}

#[derive(Clone, Copy)]
struct TimedSegment {
    id: i64,
    start: i64,
    end: i64,
}

fn timed_segments_in(tx: &Transaction<'_>, session_id: &str) -> Result<Vec<TimedSegment>, String> {
    let mut stmt = tx
        .prepare(
            "SELECT id,start_ms,end_ms FROM task_session_segments
             WHERE session_id=?1 AND end_ms IS NOT NULL ORDER BY start_ms,id",
        )
        .map_err(|error| error.to_string())?;
    let rows = stmt
        .query_map(params![session_id], |row| {
            Ok(TimedSegment {
                id: row.get(0)?,
                start: row.get(1)?,
                end: row.get::<_, i64>(2)?.max(row.get(1)?),
            })
        })
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    if rows.windows(2).any(|pair| pair[1].start < pair[0].end) {
        return Err("会话时段存在重叠，无法调整时间".into());
    }
    Ok(rows)
}

fn closed_segments_in(
    tx: &Transaction<'_>,
    session_id: &str,
) -> Result<Vec<(i64, i64)>, String> {
    Ok(segments_in(tx, session_id)?
        .into_iter()
        .filter_map(|(start, end)| end.map(|end| (start, end.max(start))))
        .collect())
}

fn close_open_segment_in(tx: &Transaction<'_>, session_id: &str, now_ms: i64) -> Result<(), String> {
    let open: Option<i64> = tx
        .query_row(
            "SELECT start_ms FROM task_session_segments
             WHERE session_id=?1 AND end_ms IS NULL ORDER BY id DESC LIMIT 1",
            params![session_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    if let Some(start) = open {
        let end = now_ms.max(start);
        tx.execute(
            "UPDATE task_session_segments SET end_ms=?2
             WHERE session_id=?1 AND end_ms IS NULL",
            params![session_id, end],
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn stop_record_in_tx(
    tx: &Transaction<'_>,
    record: &SessionRecord,
    now_ms: i64,
    masks: &BTreeMap<i64, u64>,
    has_observations: bool,
) -> Result<(), String> {
    match record.status.as_str() {
        "running" => close_open_segment_in(tx, &record.id, now_ms)?,
        "paused" => {}
        "interrupted" => {
            // No explicit correction: close with zero elapsed so shutdown
            // time is never counted silently.
            let open: Option<i64> = tx
                .query_row(
                    "SELECT start_ms FROM task_session_segments
                     WHERE session_id=?1 AND end_ms IS NULL ORDER BY id DESC LIMIT 1",
                    params![record.id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|error| error.to_string())?;
            if let Some(start) = open {
                tx.execute(
                    "UPDATE task_session_segments SET end_ms=?2
                     WHERE session_id=?1 AND end_ms IS NULL",
                    params![record.id, start],
                )
                .map_err(|error| error.to_string())?;
            }
        }
        _ => {}
    }
    let closed = closed_segments_in(tx, &record.id)?;
    let last_end = closed.iter().map(|(_, end)| *end).max().unwrap_or(record.started_at_ms);
    let ended_at = if record.status == "interrupted" {
        last_end.max(record.started_at_ms)
    } else {
        now_ms.max(last_end).max(record.started_at_ms)
    };
    tx.execute(
        "UPDATE task_sessions SET status='completed', ended_at_ms=?2,
         idle_generated=0, updated_at_ms=?3, active_slot=NULL WHERE id=?1",
        params![record.id, ended_at, now_ms],
    )
    .map_err(|error| error.to_string())?;
    let completed = require_record_in(tx, &record.id)?;
    scan_idle_in_tx(tx, &completed, masks, has_observations)?;
    Ok(())
}

fn scan_idle_in_tx(
    tx: &Transaction<'_>,
    record: &SessionRecord,
    masks: &BTreeMap<i64, u64>,
    has_observations: bool,
) -> Result<(), String> {
    if record.source == "manual" {
        tx.execute(
            "DELETE FROM task_session_idle_segments WHERE session_id=?1",
            params![record.id],
        )
        .map_err(|error| error.to_string())?;
        tx.execute(
            "UPDATE task_sessions SET idle_generated=1 WHERE id=?1",
            params![record.id],
        )
        .map_err(|error| error.to_string())?;
        return Ok(());
    }
    let segments = closed_segments_in(tx, &record.id)?;
    let gaps = detect_idle_gaps(
        &segments,
        masks,
        record.idle_threshold_seconds,
        has_observations,
    );
    tx.execute(
        "DELETE FROM task_session_idle_segments WHERE session_id=?1",
        params![record.id],
    )
    .map_err(|error| error.to_string())?;
    for gap in gaps {
        let id = format!("idle-{}-{}-{}", record.id, gap.start_ms, gap.end_ms);
        tx.execute(
            "INSERT OR IGNORE INTO task_session_idle_segments(
                id,session_id,start_ms,end_ms,seconds,status,resolved_at_ms
             ) VALUES(?1,?2,?3,?4,?5,'pending',NULL)",
            params![id, record.id, gap.start_ms, gap.end_ms, gap.seconds],
        )
        .map_err(|error| error.to_string())?;
    }
    tx.execute(
        "UPDATE task_sessions SET idle_generated=1 WHERE id=?1",
        params![record.id],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}
