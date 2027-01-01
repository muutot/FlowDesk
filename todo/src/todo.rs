//! Local to-do list stored as one JSON file next to the other data files.
//!
//! The whole list is kept in memory behind a mutex: the active top level is
//! capped at `MAX_ITEMS`, so every mutation re-sorts and rewrites the full file atomically
//! instead of patching it in place. Sorting happens before the write so the
//! on-disk order is exactly what `list` returns — an optional client-side sort
//! reorders only an in-memory copy, never the stored file.
//!
//! Parents and children share one flat table (`parent_id` links them, nested up
//! to `MAX_DEPTH` levels deep counting the top-level row as level 1). Completion
//! cascades across the whole subtree: finishing a node finishes everything under
//! it, and finishing the last child finishes its parent all the way up — unless
//! that parent has `manual_complete` set, in which case it stays open until the
//! user completes it explicitly.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64};

use crate::file_util::{quarantine, sibling};
use chrono::{Datelike, Local, NaiveDate};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

mod limits;
mod file;
mod store;
mod query;
mod import;
mod crud;
mod progress;
mod reorder;
mod completion;
mod archive;
mod tree;
mod sort;
mod recurrence;
mod validation;
#[cfg(test)]
mod tests;

#[allow(unused_imports)]
use limits::*;
#[allow(unused_imports)]
use file::*;
#[allow(unused_imports)]
use store::*;
#[allow(unused_imports)]
use query::*;
#[allow(unused_imports)]
use import::*;
#[allow(unused_imports)]
use crud::*;
#[allow(unused_imports)]
use progress::*;
#[allow(unused_imports)]
use reorder::*;
#[allow(unused_imports)]
use completion::*;
#[allow(unused_imports)]
use archive::*;
#[allow(unused_imports)]
use tree::*;
#[allow(unused_imports)]
use sort::*;
#[allow(unused_imports)]
use recurrence::*;
#[allow(unused_imports)]
use validation::*;

pub use limits::{
    MAX_CHILDREN, MAX_DEPTH, MAX_ITEMS, MAX_NOTES_CHARS, MAX_PROGRESS_CHARS,
    MAX_PROGRESS_ENTRIES, MAX_TAG_CHARS, MAX_TAGS, MAX_TITLE_CHARS, MAX_TOTAL_ITEMS,
};

/// Schema version this build writes, on disk and in exports. v1–v5 share the
/// item layout; v6 adds `sort_order` to persist a user-chosen child order;
/// v7 adds `recurrence_anchor_day` so monthly series keep their original day
/// after passing through a short month; v8 adds `manual_complete` so a parent
/// can require an explicit click instead of auto-completing with its last child;
/// v9 adds `archived` so completed rows stay separate from rows the user has
/// explicitly archived (older completed rows load as completed, not archived);
/// v10 adds `planned_date` so 加入今天 records the planned calendar day on the
/// item itself (older files load without a planned date); v11 adds the
/// recurrence upgrade fields (interval, weekly weekday mask, monthly layout,
/// completion basis, catch-up policy, end conditions, pause, stable series
/// identity and the series template) so a single occurrence can be edited
/// without changing the rest of the series.
/// `reminder_lead_seconds` has always been seconds — an earlier build wrongly
/// treated v4 as minutes and scaled it.
pub const TODO_SCHEMA_VERSION: u32 = 11;

/// One appended progress note. `at` is an RFC 3339 local timestamp.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgressEntry {
    pub at: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoItem {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub notes: String,
    pub done: bool,
    /// Completed rows stay in the completed view until the user explicitly
    /// archives them. Archived rows are only loaded by the archive view.
    #[serde(default)]
    pub archived: bool,
    pub created_at: String,
    #[serde(default)]
    pub done_at: Option<String>,
    #[serde(default)]
    pub due_date: Option<String>,
    #[serde(default)]
    pub due_time: Option<String>,
    /// Local calendar date (YYYY-MM-DD) the user planned to work on this
    /// item: 加入今天 sets today, 移出今天 clears it, and the deadline in
    /// `due_date` is never touched. Completed rows keep it so that day's plan
    /// can still show them.
    #[serde(default)]
    pub planned_date: Option<String>,
    /// Simple recurrence: "daily" | "weekly" | "monthly" | none.
    #[serde(default)]
    pub repeat_rule: Option<String>,
    /// Day of month (1–31) a monthly series returns to after short months.
    /// Derived from the first due date and preserved across generated cycles.
    #[serde(default)]
    pub recurrence_anchor_day: Option<u32>,
    /// Every N days/weeks/months (1–99); defaults to 1 for legacy files.
    #[serde(default = "default_repeat_interval")]
    pub repeat_interval: u32,
    /// Monday=1 … Sunday=7 for weekly multi-select. Empty keeps the anchor
    /// weekday for legacy weekly rows.
    #[serde(default)]
    pub repeat_weekdays: Vec<u8>,
    /// "day" (default) | "nth_weekday" | "last_day".
    #[serde(default)]
    pub repeat_month_mode: Option<String>,
    /// Nth weekday of the month (1–5; 5 falls back to the last occurrence).
    #[serde(default)]
    pub repeat_month_nth: Option<u8>,
    /// Monday=1 … Sunday=7 for `nth_weekday`.
    #[serde(default)]
    pub repeat_month_weekday: Option<u8>,
    /// "due" (default) | "completion".
    #[serde(default)]
    pub repeat_basis: Option<String>,
    /// "keep_all" (default) | "latest_only" | "wait_done".
    #[serde(default)]
    pub repeat_catch_up: Option<String>,
    /// Inclusive last scheduled date (`YYYY-MM-DD`).
    #[serde(default)]
    pub repeat_until: Option<String>,
    /// Total occurrences including the first (1–999).
    #[serde(default)]
    pub repeat_count: Option<u32>,
    /// Paused series stay on the item but stop generating next occurrences.
    #[serde(default)]
    pub repeat_paused: bool,
    /// Stable id shared by every occurrence in a series.
    #[serde(default)]
    pub recurrence_series_id: Option<String>,
    /// 1-based occurrence number within the series.
    #[serde(default)]
    pub recurrence_index: Option<u32>,
    /// Scheduled date this occurrence occupies in the series. A "this only"
    /// due-date override changes `due_date` while this keeps the next
    /// occurrence on the original schedule.
    #[serde(default)]
    pub recurrence_cursor_date: Option<String>,
    /// Series-level content and rule defaults used when generating the next
    /// occurrence, so a "this only" edit does not leak into future cycles.
    #[serde(default)]
    pub recurrence_template: Option<TodoRecurrenceTemplate>,
    /// Planned duration in minutes. None means a single point in time.
    #[serde(default)]
    pub duration_minutes: Option<u32>,
    /// Per-task early reminder. None uses the global setting; 0 = at due only.
    #[serde(default)]
    pub reminder_lead_seconds: Option<u32>,
    /// 0 = none, 1 = low, 2 = medium, 3 = high.
    #[serde(default)]
    pub priority: u8,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub parent_id: Option<String>,
    /// Position among siblings. New children take slot 0 and shift the existing
    /// siblings down, so the newest sub-item sits at the top of the group;
    /// existing files default to their array order. Top-level rows use it once
    /// the user drags them into a manual order (active roots only; finished
    /// roots sort by finish time). The UI writes the full sibling order at once.
    #[serde(default)]
    pub sort_order: Option<usize>,
    /// When true, finishing every child leaves this item open: the upward
    /// auto-completion cascade stops here and only an explicit toggle finishes
    /// it. Reopening any child still reopens this item.
    #[serde(default)]
    pub manual_complete: bool,
    #[serde(default)]
    pub progress: Vec<ProgressEntry>,
}

/// Series-level fields copied to each generated occurrence. The item itself
/// stays self-contained for display and legacy consumers; this snapshot is
/// what a "only this occurrence" edit leaves untouched.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoRecurrenceTemplate {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub due_time: Option<String>,
    #[serde(default)]
    pub duration_minutes: Option<u32>,
    #[serde(default)]
    pub reminder_lead_seconds: Option<u32>,
    #[serde(default)]
    pub priority: u8,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub manual_complete: bool,
    #[serde(default)]
    pub repeat_rule: Option<String>,
    #[serde(default = "default_repeat_interval")]
    pub repeat_interval: u32,
    #[serde(default)]
    pub repeat_weekdays: Vec<u8>,
    #[serde(default)]
    pub recurrence_anchor_day: Option<u32>,
    #[serde(default)]
    pub repeat_month_mode: Option<String>,
    #[serde(default)]
    pub repeat_month_nth: Option<u8>,
    #[serde(default)]
    pub repeat_month_weekday: Option<u8>,
    #[serde(default)]
    pub repeat_basis: Option<String>,
    #[serde(default)]
    pub repeat_catch_up: Option<String>,
    #[serde(default)]
    pub repeat_until: Option<String>,
    #[serde(default)]
    pub repeat_count: Option<u32>,
    #[serde(default)]
    pub repeat_paused: bool,
}

pub(super) fn default_repeat_interval() -> u32 {
    1
}

impl TodoItem {
    fn is_child(&self) -> bool {
        self.parent_id.is_some()
    }
}

/// Fields accepted when creating an item. Every field but `title` may be absent.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct TodoInput {
    pub title: String,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub due_date: Option<String>,
    #[serde(default)]
    pub due_time: Option<String>,
    /// Planned calendar date (YYYY-MM-DD); absent leaves the item unplanned.
    #[serde(default)]
    pub planned_date: Option<String>,
    #[serde(default)]
    pub repeat_rule: Option<String>,
    #[serde(default)]
    pub repeat_interval: Option<u32>,
    #[serde(default)]
    pub repeat_weekdays: Option<Vec<u8>>,
    #[serde(default)]
    pub repeat_month_mode: Option<String>,
    #[serde(default)]
    pub repeat_month_nth: Option<u8>,
    #[serde(default)]
    pub repeat_month_weekday: Option<u8>,
    #[serde(default)]
    pub repeat_basis: Option<String>,
    #[serde(default)]
    pub repeat_catch_up: Option<String>,
    #[serde(default)]
    pub repeat_until: Option<String>,
    #[serde(default)]
    pub repeat_count: Option<u32>,
    #[serde(default)]
    pub repeat_paused: Option<bool>,
    #[serde(default)]
    pub duration_minutes: Option<u32>,
    #[serde(default)]
    pub reminder_lead_seconds: Option<u32>,
    #[serde(default = "default_priority")]
    pub priority: u8,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub parent_id: Option<String>,
    /// Whether finishing every child leaves the item open until it is clicked
    /// explicitly. `None` uses the default for new items (on); `Some(false)`
    /// opts out of manual completion.
    #[serde(default)]
    pub manual_complete: Option<bool>,
}

fn default_priority() -> u8 {
    0
}

/// Sparse update. A field that is absent is left alone; a field that is present
/// as `null` is cleared. `double_option` is what distinguishes the two on the
/// wire, since plain `Option<T>` collapses them into one case.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct TodoPatch {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    /// Cleared with an explicit `null`, which a plain `Option` cannot express:
    /// absent (unchanged) and null (clear) would both deserialize to `None`.
    #[serde(default, deserialize_with = "double_option")]
    pub due_date: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub due_time: Option<Option<String>>,
    /// `Some(None)` clears the planned day (移出今天); absent leaves it alone.
    #[serde(default, deserialize_with = "double_option")]
    pub planned_date: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub repeat_rule: Option<Option<String>>,
    #[serde(default)]
    pub repeat_interval: Option<u32>,
    #[serde(default)]
    pub repeat_weekdays: Option<Vec<u8>>,
    #[serde(default, deserialize_with = "double_option")]
    pub repeat_month_mode: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub repeat_month_nth: Option<Option<u8>>,
    #[serde(default, deserialize_with = "double_option")]
    pub repeat_month_weekday: Option<Option<u8>>,
    #[serde(default, deserialize_with = "double_option")]
    pub repeat_basis: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub repeat_catch_up: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub repeat_until: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub repeat_count: Option<Option<u32>>,
    #[serde(default)]
    pub repeat_paused: Option<bool>,
    /// "this" limits the edit to this occurrence; "future" (default) also
    /// propagates series fields and rule changes to pending later occurrences.
    #[serde(default)]
    pub recurrence_scope: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    pub duration_minutes: Option<Option<u32>>,
    #[serde(default, deserialize_with = "double_option")]
    pub reminder_lead_seconds: Option<Option<u32>>,
    #[serde(default)]
    pub priority: Option<u8>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    #[serde(default)]
    pub manual_complete: Option<bool>,
    /// `Some(None)` moves the row to the top level; `Some(Some(parent))` makes
    /// it a child of that row. An absent key leaves the parent untouched.
    #[serde(default, deserialize_with = "double_option")]
    pub parent_id: Option<Option<String>>,
}

fn double_option<'de, D, T>(de: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(de).map(Some)
}

/// The answer to a completion toggle: the target itself plus every other item
/// the cascade changed.
#[derive(Clone, Debug, Serialize)]
pub struct TodoDoneResult {
    pub item: TodoItem,
    pub cascaded: Vec<TodoItem>,
}

/// Read-only counts shown before an import is committed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TodoImportPreview {
    pub version: u32,
    pub top_level: usize,
    pub children: usize,
    pub total: usize,
}

/// Direct-child completion counts for one parent. Done children live in the
/// archive, so normal views read the ratio from this summary instead of
/// loading the archived rows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TodoChildStat {
    pub total: usize,
    pub done: usize,
}

/// Lightweight metadata for normal views that never fetch completed or
/// archived items.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TodoSummary {
    pub active: usize,
    /// Finished rows not yet archived (`done && !archived`).
    pub completed: usize,
    /// Rows explicitly archived by the user (`archived`, always also done).
    pub archived: usize,
    pub done_today: usize,
    /// Non-archived top-level rows, matching the active capacity quota.
    pub top_level: usize,
    pub children: BTreeMap<String, TodoChildStat>,
}

/// Load-time health of one local JSON store, shared by the todo and meeting
/// stores so the UI can warn about read-only, unreadable or quarantined files.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StoreHealth {
    /// Absolute path of the store file.
    pub path: String,
    /// Whether mutations are refused because the file could not be safely read.
    pub read_only: bool,
    /// Human-readable load failure, cleared after a successful explicit import
    /// or snapshot restore.
    pub load_error: Option<String>,
    /// Where corrupt content was moved (`.bad` / `.bad.N`), cleared together
    /// with `load_error`.
    pub quarantined_to: Option<String>,
}

/// Persisted to-do list. Cheap to share: all state sits behind one mutex.
pub struct TodoStore {
    file: PathBuf,
    items: Mutex<Vec<TodoItem>>,
    /// Serializes mutations from reading the list through persisting and
    /// installing the next list. The items mutex is held only to clone or
    /// swap the in-memory list, never across serialization and disk I/O, so
    /// readers and the reminder scheduler do not wait for a rewrite.
    commit_lock: Mutex<()>,
    /// Bumped per `create` so two items made in the same millisecond still get
    /// distinct ids; a fresh process starts again at 0 and the timestamp part
    /// keeps it unique across runs.
    seq: AtomicU64,
    /// Bumped after every committed mutation. A scheduler waits on this
    /// instead of polling the list, so an idle list costs it no wake-ups.
    changed: watch::Sender<u64>,
    /// Set when load found a file it cannot safely write back: a newer schema,
    /// corrupt JSON that could not be quarantined, or an unreadable file. Never
    /// cleared by edits — only by an explicit successful import or snapshot
    /// restore.
    read_only: AtomicBool,
    /// Why load left the list empty, cleared together with `read_only`.
    load_error: Mutex<Option<String>>,
    /// Where a corrupt file was moved during load, cleared together with
    /// `load_error`.
    quarantined_to: Mutex<Option<String>>,
}

impl TodoStore {
    /// A missing file is an empty list. A file that exists but no longer parses
    /// is moved aside once so the bad content is preserved for inspection. A
    /// version this build does not know, or any file that cannot be safely
    /// read/quarantined, leaves the store read-only: an older build must never
    /// destroy data it cannot read, even on the next unrelated edit.
    pub fn load(file: PathBuf) -> Self { store::load(file) }

    /// Store health for the UI: read-only lock and load/quarantine diagnostics.
    pub fn health(&self) -> StoreHealth { store::health(self) }

    /// Resolves as soon as any mutation commits; never resolves while the list
    /// is untouched.
    pub fn subscribe(&self) -> watch::Receiver<u64> { store::subscribe(self) }

    /// Serialize the whole list in the same format used on disk, so an export
    /// can be restored with `import_json`.
    pub fn export_json(&self) -> Result<String, String> { import::export_json(self) }

    /// Replace the current list from an exported JSON text. Validates version,
    /// fields, structure and capacity before touching the live list, so a bad
    /// file leaves the existing todos untouched.
    pub fn import_json(&self, text: &str) -> Result<usize, String> { import::import_json(self, text) }

    /// Inspect an export without committing it: no file writes, no memory
    /// changes and no subscriber notification. Repairs legacy fields on its
    /// private copy so the reported shape matches a successful import.
    pub fn preview_import_json(&self, text: &str) -> Result<TodoImportPreview, String> { import::preview_import_json(self, text) }

    /// Replace the list after saving an exact recovery point beside todos.json.
    /// The snapshot is written before the commit, so any validation or snapshot
    /// failure leaves both the live list and the current file untouched. This is
    /// the explicit user action that also clears a load-time write lock: the
    /// user has supplied a replacement for a file this build could not read.
    pub fn import_json_with_snapshot(&self, text: &str) -> Result<usize, String> { import::import_json_with_snapshot(self, text) }

    /// Restore the most recent import snapshot. The snapshot is deliberately
    /// retained so a repeated restore is idempotent; it never snapshots itself.
    /// A read-only store may restore too: the snapshot is an independent file,
    /// and the unreadable `todos.json` is renamed to a backup beside it before
    /// the restored list replaces it.
    pub fn restore_todos_snapshot(&self) -> Result<usize, String> { import::restore_todos_snapshot(self) }

    /// Re-read `todos.json` from disk after an external archive restore.
    pub fn reload_from_file(&self) -> Result<(), String> { store::reload_from_disk(self) }

    pub fn list(&self) -> Vec<TodoItem> { query::list(self) }

    /// Open items only. Normal views load this instead of the whole list so
    /// finished rows are neither transferred nor rendered until the completed
    /// view or archive is opened.
    pub fn list_active(&self) -> Vec<TodoItem> { query::list_active(self) }

    /// Completed items that have not been archived yet, newest finish first.
    /// Loaded only when the completed view is opened.
    pub fn list_completed(&self) -> Vec<TodoItem> { query::list_completed(self) }

    /// Explicitly archived items only, newest finish first. Loaded only when
    /// the archive is opened.
    pub fn list_archived(&self) -> Vec<TodoItem> { query::list_archived(self) }

    /// Every non-archived row with a `planned_date`, active and completed, in
    /// the store's sort order. Backs 「我的今天」, 「昨日待整理」 and the
    /// calendar's planned-day overlays without loading the whole completed or
    /// archive lists.
    pub fn list_planned(&self) -> Vec<TodoItem> { query::list_planned(self) }

    /// Counts for the normal views: active/completed/archived totals, how many
    /// finished today (local date, matching `done_at`'s wall-clock prefix) and
    /// the direct-child completion ratio of every parent, including children
    /// that live in the completed view or archive.
    pub fn summary(&self) -> TodoSummary { query::summary(self) }

    /// The rows needed to show the given ids in a detail view: each requested
    /// item, its ancestors and the whole subtree of those ancestors (so opening
    /// a parent from a lazily resolved row still has every child). Unknown ids
    /// are ignored. Used for linked archived todos in meetings.
    pub fn subtrees_by_ids(&self, ids: &[String]) -> Vec<TodoItem> { query::subtrees_by_ids(self, ids) }

    pub fn create(&self, input: TodoInput) -> Result<TodoItem, String> { crud::create(self, input) }

    pub fn update(&self, id: &str, patch: TodoPatch) -> Result<TodoItem, String> { crud::update(self, id, patch) }

    pub fn set_done(&self, id: &str, done: bool) -> Result<TodoDoneResult, String> { completion::set_done(self, id, done) }

    /// Move every completed, not-yet-archived row into the archive. Active and
    /// already archived rows are left untouched; returns how many rows moved.
    pub fn archive_completed(&self) -> Result<u32, String> { archive::archive_completed(self) }

    /// Archive or unarchive one completed row. Archiving an unfinished row is
    /// rejected; unarchiving keeps the row completed so it returns to the
    /// completed view rather than the active list.
    pub fn set_archived(&self, id: &str, archived: bool) -> Result<TodoItem, String> { archive::set_archived(self, id, archived) }

    /// Returns how many rows were removed — an item takes its whole subtree
    /// with it, at every level.
    pub fn delete(&self, id: &str) -> Result<u32, String> { crud::delete(self, id) }

    /// Clear completed rows that have not been archived. Archived rows stay in
    /// the archive; active rows stay in the list.
    pub fn clear_done(&self) -> Result<u32, String> { archive::clear_done(self) }

    /// Clear completed, unarchived todos after writing a recovery point beside
    /// todos.json. The commit lock covers the count, snapshot and commit, and
    /// a snapshot failure aborts before anything is cleared. The snapshot is
    /// one-shot: a later import or clear overwrites it.
    pub fn clear_done_with_snapshot(&self) -> Result<u32, String> { archive::clear_done_with_snapshot(self) }

    /// Clear only explicitly archived rows, leaving active and completed rows
    /// untouched.
    pub fn clear_archived(&self) -> Result<u32, String> { archive::clear_archived(self) }

    /// Clear archived rows after saving the same recovery snapshot used before
    /// imports and clear-completed.
    pub fn clear_archived_with_snapshot(&self) -> Result<u32, String> { archive::clear_archived_with_snapshot(self) }

    pub fn add_progress(&self, id: &str, text: &str) -> Result<TodoItem, String> { progress::add_progress(self, id, text) }

    /// Edit one progress entry in place. The timestamp stays put: the note was
    /// written at the original moment, and only its wording is being corrected.
    pub fn update_progress(
        &self,
        id: &str,
        index: usize,
        text: &str,
    ) -> Result<TodoItem, String> { progress::update_progress(self, id, index, text) }

    pub fn delete_progress(&self, id: &str, index: usize) -> Result<TodoItem, String> { progress::delete_progress(self, id, index) }

    /// Replace the sibling order under one parent, at any level. The caller
    /// sends every child id exactly once; a partial or duplicated list is
    /// rejected rather than silently dropping a row. Only `sort_order` changes —
    /// due dates and priorities still govern rows without a manual slot.
    pub fn reorder_children(&self, parent_id: &str, ordered_ids: &[String]) -> Result<Vec<TodoItem>, String> { reorder::reorder_children(self, parent_id, ordered_ids) }

    /// Replace the manual order of the active top-level rows. `ordered_ids`
    /// must list every unfinished, unarchived root exactly once; finished roots
    /// keep sorting by finish time and stay outside the manual slots, so the
    /// normal list's active-only slice is already complete here.
    pub fn reorder_roots(&self, ordered_ids: &[String]) -> Result<Vec<TodoItem>, String> { reorder::reorder_roots(self, ordered_ids) }
}

/// Validate an archive/export text and return its preview plus normalized
/// current-schema JSON. Public entry point for the complete local archive.
pub fn normalize_import_text(text: &str) -> Result<(TodoImportPreview, String), String> {
    import::normalize_export_text(text)
}
