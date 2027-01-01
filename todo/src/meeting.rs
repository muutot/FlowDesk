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
use tokio::sync::watch;

use crate::file_util::{quarantine, sibling};
use crate::todo::StoreHealth;

mod model;
mod validation;
mod recurrence;
mod store;
#[cfg(test)]
mod tests;

#[allow(unused_imports)]
use model::*;
#[allow(unused_imports)]
use validation::*;
#[allow(unused_imports)]
use recurrence::*;
#[allow(unused_imports)]
use store::*;

pub use model::{MeetingInput, MeetingItem, MeetingOccurrenceData, MeetingOccurrenceInput};
pub(crate) use recurrence::MeetingSeries;
pub use validation::{
    MAX_DURATION_MINUTES, MAX_INTERVAL, MAX_LINKED_TODOS, MAX_LOCATION_CHARS, MAX_MEETINGS,
    MAX_NOTES_CHARS, MAX_OCCURRENCE_RECORDS, MAX_REMINDER_LEAD_SECONDS, MAX_SUMMARY_CHARS,
    MAX_TITLE_CHARS, MAX_TODO_ID_CHARS,
};

/// Schema version this build writes. Version 1/2 files (series-level location,
/// notes and todo ids) are still read: their content is attached in memory to
/// the next occurrence on or after today (or the last occurrence for a series
/// that has already ended; a one-off keeps its own date) and the file is
/// upgraded the next time it is written. Version 3 added per-occurrence content
/// and version 4 adds the optional series-level `reminder_lead_seconds`
/// (older files default to following the global reminder lead).
pub const MEETING_SCHEMA_VERSION: u32 = 4;

/// Persisted meeting schedule. All mutations happen under one mutex, and every
/// successful mutation rewrites the file atomically before publishing the new
/// in-memory list.
pub struct MeetingStore {
    file: PathBuf,
    items: Mutex<Vec<MeetingItem>>,
    /// Bumped per create so two meetings made in the same millisecond still get
    /// distinct ids.
    seq: AtomicU64,
    /// Revision watcher used by desktop reminders to wake on schedule edits.
    changed: watch::Sender<u64>,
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
    /// Re-read `meetings.json` after an external archive restore.
    pub fn reload_from_file(&self) -> Result<(), String> {
        store::reload_from_disk(self)
    }

    /// Subscribe to successful schedule mutations so the reminder scheduler
    /// can recompute its next wake-up without polling.
    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }
}

/// Validate an archive text and return its preview count and normalized JSON.
pub fn normalize_archive_text(
    text: &str,
    today: chrono::NaiveDate,
) -> Result<(u32, usize, String), String> {
    model::normalize_archive_text(text, today)
}
