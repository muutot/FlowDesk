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

use chrono::{Datelike, Local, NaiveDate};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

/// Hard cap on active (non-archived) top-level items; keeps the JSON rewrite
/// cost bounded. Archived rows stay out of this quota but still count toward
/// `MAX_TOTAL_ITEMS`.
pub const MAX_ITEMS: usize = 500;
/// One top-level row plus a full set of direct children each: the whole-list
/// cap that create, import, restore and recurrence all share. Nesting deeper
/// stays bounded by this same total.
pub const MAX_TOTAL_ITEMS: usize = MAX_ITEMS * (MAX_CHILDREN + 1);
/// `char`-based (not byte) caps so CJK text counts the way the user sees it.
pub const MAX_TITLE_CHARS: usize = 200;
pub const MAX_NOTES_CHARS: usize = 2000;
pub const MAX_TAG_CHARS: usize = 24;
pub const MAX_TAGS: usize = 8;
pub const MAX_CHILDREN: usize = 100;
/// Deepest a single tree may go, counting the top-level item as level 1.
pub const MAX_DEPTH: usize = 5;
pub const MAX_PROGRESS_ENTRIES: usize = 200;
pub const MAX_PROGRESS_CHARS: usize = 500;

/// Schema version this build writes, on disk and in exports. v1–v5 share the
/// item layout; v6 adds `sort_order` to persist a user-chosen child order;
/// v7 adds `recurrence_anchor_day` so monthly series keep their original day
/// after passing through a short month; v8 adds `manual_complete` so a parent
/// can require an explicit click instead of auto-completing with its last child;
/// v9 adds `archived` so completed rows stay separate from rows the user has
/// explicitly archived (older completed rows load as completed, not archived).
/// `reminder_lead_seconds` has always been seconds — an earlier build wrongly
/// treated v4 as minutes and scaled it.
pub const TODO_SCHEMA_VERSION: u32 = 9;
/// Highest stamp any released build has written (the 3.4.0 export used 5).
const MAX_KNOWN_TODO_VERSION: u32 = 9;
/// Largest per-task early reminder, in seconds (one day). Shared by input
/// validation and by the repair of values an earlier build corrupted.
const MAX_REMINDER_LEAD_SECONDS: u32 = 86_400;

const ERR_EMPTY_TITLE: &str = "待办内容不能为空";
const ERR_TITLE_TOO_LONG: &str = "待办内容最多 200 个字符";
const ERR_FULL: &str = "活跃待办已达上限 500 条（归档待办不占此配额）";
const ERR_MISSING_ID: &str = "待办不存在";
const ERR_NOT_DONE: &str = "只有已完成的待办才能归档";
const ERR_NOTES_TOO_LONG: &str = "备注最多 2000 个字符";
const ERR_BAD_DATE: &str = "截止日期格式应为 YYYY-MM-DD";
const ERR_BAD_TIME: &str = "截止时间格式应为 HH:MM 或 HH:MM:SS";
const ERR_TIME_NEEDS_DATE: &str = "截止时间必须配合截止日期";
const ERR_BAD_PRIORITY: &str = "优先级必须是 0 到 3";
const ERR_TOO_MANY_TAGS: &str = "标签最多 8 个";
const ERR_TAG_TOO_LONG: &str = "单个标签最多 24 个字符";
const ERR_MISSING_PARENT: &str = "父待办不存在";
/// A completed or archived row cannot take new children: an active child under
/// it would surface as a top-level row and turn into an orphan once the parent
/// is cleared.
const ERR_FINISHED_PARENT: &str = "已完成或已归档的待办不能添加子项";
const ERR_FINISHED_NEW_PARENT: &str = "已完成或已归档的待办不能作为父项";
const ERR_TOO_DEEP: &str = "待办层级最多 5 层（含顶层）";
const ERR_CYCLE: &str = "待办文件存在循环引用";
const ERR_TOO_MANY_CHILDREN: &str = "同一父待办下最多 100 个子项";
const ERR_PARENT_LOOP: &str = "不能把待办移到它自己或它的子项下";
const ERR_REPEAT_CHILD: &str = "子项不支持独立重复规则";
const ERR_REPEAT_NEEDS_DATE: &str = "重复任务必须有截止日期";
const ERR_BAD_ORDER: &str = "子项顺序必须包含该父项下的全部子项，且不重复";
const ERR_BAD_ROOT_ORDER: &str = "顶层顺序必须包含全部未完成顶层待办，且不重复";
const ERR_EMPTY_PROGRESS: &str = "进展内容不能为空";
const ERR_PROGRESS_TOO_LONG: &str = "进展内容最多 500 个字符";
const ERR_TOO_MANY_PROGRESS: &str = "进展记录最多 200 条";
const ERR_MISSING_PROGRESS: &str = "进展记录不存在";
/// The on-disk file could not be safely read. Until the user explicitly imports
/// a replacement, every mutation is refused so a future version or damaged file
/// is never overwritten with a list this build invented.
const ERR_READ_ONLY: &str = "待办文件无法读取，为了保护原有数据已暂停写入；请导入备份后再继续";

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
    /// Simple recurrence: "daily" | "weekly" | "monthly" | none.
    #[serde(default)]
    pub repeat_rule: Option<String>,
    /// Day of month (1–31) a monthly series returns to after short months.
    /// Derived from the first due date and preserved across generated cycles.
    #[serde(default)]
    pub recurrence_anchor_day: Option<u32>,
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
    #[serde(default)]
    pub repeat_rule: Option<String>,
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
    /// Opt out of auto-completion by the last finished child (default off).
    #[serde(default)]
    pub manual_complete: bool,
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
    #[serde(default, deserialize_with = "double_option")]
    pub repeat_rule: Option<Option<String>>,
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

#[derive(Deserialize)]
struct TodoFileIn {
    version: u32,
    #[serde(default)]
    items: Vec<TodoItem>,
}

/// Same shape for writing. Borrowing the items avoids cloning the whole list
/// into a throwaway payload on every save.
#[derive(Serialize)]
struct TodoFileOut<'a> {
    version: u32,
    items: &'a [TodoItem],
}

/// Persisted to-do list. Cheap to share: all state sits behind one mutex.
pub struct TodoStore {
    file: PathBuf,
    items: Mutex<Vec<TodoItem>>,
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
    pub fn load(file: PathBuf) -> Self {
        let (items, read_only, load_error, quarantined_to) =
            match fs::read_to_string(&file) {
                Ok(text) => match serde_json::from_str::<TodoFileIn>(&text) {
                    Ok(mut parsed) if version_supported(parsed.version) => {
                        repair_loaded_items(&mut parsed.items);
                        (parsed.items, false, None, None)
                    }
                    Ok(parsed) => {
                        let message = format!(
                            "todos.json 版本 {} 不受支持（本程序支持 1–{}）",
                            parsed.version,
                            TODO_SCHEMA_VERSION
                        );
                        crate::twarn!(
                            "todo",
                            "{}（原路径 {}），已跳过读取且暂停写入",
                            message,
                            file.display()
                        );
                        (Vec::new(), true, Some(message), None)
                    }
                    Err(error) => match quarantine(&file) {
                        Some(bad) => {
                            let message = format!(
                                "待办文件内容无法解析（{}），损坏内容已改名保留",
                                error
                            );
                            crate::twarn!(
                                "todo",
                                "todos.json 解析失败（{}），原路径 {} 已隔离到 {}",
                                error,
                                file.display(),
                                bad.display()
                            );
                            (
                                Vec::new(),
                                false,
                                Some(message),
                                Some(bad.display().to_string()),
                            )
                        }
                        None => {
                            let message =
                                "待办文件内容无法解析，且原文件无法改名保留，已暂停写入"
                                    .to_string();
                            crate::twarn!(
                                "todo",
                                "todos.json 解析失败（{}），原路径 {} 无法改名保留，已暂停写入",
                                error,
                                file.display()
                            );
                            (Vec::new(), true, Some(message), None)
                        }
                    },
                },
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    (Vec::new(), false, None, None)
                }
                Err(error) => {
                    let message = format!(
                        "待办文件无法读取（{}），已暂停写入以保护原文件",
                        error
                    );
                    crate::twarn!(
                        "todo",
                        "todos.json 无法读取（{}），原路径 {}，已跳过读取且暂停写入",
                        error,
                        file.display()
                    );
                    (Vec::new(), true, Some(message), None)
                }
            };
        let (changed, _) = watch::channel(0u64);
        Self {
            file,
            items: Mutex::new(items),
            seq: AtomicU64::new(0),
            changed,
            read_only: AtomicBool::new(read_only),
            load_error: Mutex::new(load_error),
            quarantined_to: Mutex::new(quarantined_to),
        }
    }

    /// Store health for the UI: read-only lock and load/quarantine diagnostics.
    pub fn health(&self) -> StoreHealth {
        StoreHealth {
            path: self.file.display().to_string(),
            read_only: self.read_only.load(std::sync::atomic::Ordering::Relaxed),
            load_error: self.load_error.lock().clone(),
            quarantined_to: self.quarantined_to.lock().clone(),
        }
    }

    /// A successful explicit import or snapshot restore replaces the file this
    /// build could not read, so the lock and its diagnostics clear together.
    fn clear_load_failure(&self) {
        self.read_only
            .store(false, std::sync::atomic::Ordering::Relaxed);
        *self.load_error.lock() = None;
        *self.quarantined_to.lock() = None;
    }

    /// Guard every mutating entry point before it touches the list or `seq`.
    fn check_writable(&self) -> Result<(), String> {
        if self.read_only.load(std::sync::atomic::Ordering::Relaxed) {
            Err(ERR_READ_ONLY.to_string())
        } else {
            Ok(())
        }
    }

    /// A blank payload has no version stamp, so report it as an unsupported
    /// file instead of letting JSON parsing fail with a generic syntax error.
    fn check_import(&self, text: &str) -> Result<(), String> {
        if text.trim().is_empty() {
            return Err("待办文件版本不支持".to_string());
        }
        Ok(())
    }

    /// Resolves as soon as any mutation commits; never resolves while the list
    /// is untouched.
    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }

    /// Serialize the whole list in the same format used on disk, so an export
    /// can be restored with `import_json`.
    pub fn export_json(&self) -> Result<String, String> {
        let mut items = self.items.lock().clone();
        sort_items(&mut items);
        TodoFileOut { version: TODO_SCHEMA_VERSION, items: &items }.to_json()
    }

    /// Replace the current list from an exported JSON text. Validates version,
    /// fields, structure and capacity before touching the live list, so a bad
    /// file leaves the existing todos untouched.
    pub fn import_json(&self, text: &str) -> Result<usize, String> {
        self.check_import(text)?;
        let mut items = validated_items(text)?;
        sort_items(&mut items);
        let count = items.len();
        let mut current = self.items.lock();
        self.commit(&mut current, items)?;
        Ok(count)
    }

    /// Inspect an export without committing it: no file writes, no memory
    /// changes and no subscriber notification. Repairs legacy fields on its
    /// private copy so the reported shape matches a successful import.
    pub fn preview_import_json(&self, text: &str) -> Result<TodoImportPreview, String> {
        let (version, items) = validated_items_with_version(text)?;
        let top_level = items.iter().filter(|item| !item.is_child()).count();
        let total = items.len();
        Ok(TodoImportPreview {
            version,
            top_level,
            children: total - top_level,
            total,
        })
    }

    /// Replace the list after saving an exact recovery point beside todos.json.
    /// The snapshot is written before the commit, so any validation or snapshot
    /// failure leaves both the live list and the current file untouched. This is
    /// the explicit user action that also clears a load-time write lock: the
    /// user has supplied a replacement for a file this build could not read.
    pub fn import_json_with_snapshot(&self, text: &str) -> Result<usize, String> {
        self.check_import(text)?;
        let mut items = validated_items(text)?;
        sort_items(&mut items);
        let count = items.len();
        let mut current = self.items.lock();
        self.write_snapshot_locked(&current)?;
        self.commit(&mut current, items)?;
        self.clear_load_failure();
        Ok(count)
    }

    /// Restore the most recent import snapshot. The snapshot is deliberately
    /// retained so a repeated restore is idempotent; it never snapshots itself.
    /// A read-only store may restore too: the snapshot is an independent file,
    /// and the unreadable `todos.json` is renamed to a backup beside it before
    /// the restored list replaces it.
    pub fn restore_todos_snapshot(&self) -> Result<usize, String> {
        let snapshot = sibling(&self.file, ".import-snapshot");
        let text = fs::read_to_string(&snapshot)
            .map_err(|_| "没有可恢复的待办导入快照".to_string())?;
        self.check_import(&text)?;
        let mut items = validated_items(&text)?;
        sort_items(&mut items);
        let count = items.len();
        let mut current = self.items.lock();
        if self.read_only.load(std::sync::atomic::Ordering::Relaxed) {
            let backup = backup_unreadable_file(&self.file)?;
            if let Err(error) = self.commit(&mut current, items) {
                if let Some(backup) = backup {
                    let _ = fs::remove_file(&self.file);
                    let _ = fs::rename(&backup, &self.file);
                }
                return Err(error);
            }
            self.clear_load_failure();
            Ok(count)
        } else {
            self.commit(&mut current, items)?;
            self.clear_load_failure();
            Ok(count)
        }
    }

    pub fn list(&self) -> Vec<TodoItem> {
        let mut items = self.items.lock().clone();
        sort_items(&mut items);
        items
    }

    /// Open items only. Normal views load this instead of the whole list so
    /// finished rows are neither transferred nor rendered until the completed
    /// view or archive is opened.
    pub fn list_active(&self) -> Vec<TodoItem> {
        let mut items: Vec<TodoItem> = self
            .items
            .lock()
            .iter()
            .filter(|item| !item.done && !item.archived)
            .cloned()
            .collect();
        sort_items(&mut items);
        items
    }

    /// Completed items that have not been archived yet, newest finish first.
    /// Loaded only when the completed view is opened.
    pub fn list_completed(&self) -> Vec<TodoItem> {
        let mut items: Vec<TodoItem> = self
            .items
            .lock()
            .iter()
            .filter(|item| item.done && !item.archived)
            .cloned()
            .collect();
        sort_items(&mut items);
        items
    }

    /// Explicitly archived items only, newest finish first. Loaded only when
    /// the archive is opened.
    pub fn list_archived(&self) -> Vec<TodoItem> {
        let mut items: Vec<TodoItem> = self
            .items
            .lock()
            .iter()
            .filter(|item| item.archived)
            .cloned()
            .collect();
        sort_items(&mut items);
        items
    }

    /// Counts for the normal views: active/completed/archived totals, how many
    /// finished today (local date, matching `done_at`'s wall-clock prefix) and
    /// the direct-child completion ratio of every parent, including children
    /// that live in the completed view or archive.
    pub fn summary(&self) -> TodoSummary {
        let items = self.items.lock();
        let today = Local::now().format("%Y-%m-%d").to_string();
        let mut active = 0usize;
        let mut completed = 0usize;
        let mut archived = 0usize;
        let mut done_today = 0usize;
        let mut children: BTreeMap<String, TodoChildStat> = BTreeMap::new();
        for item in items.iter() {
            if item.archived {
                archived += 1;
            } else if item.done {
                completed += 1;
            } else {
                active += 1;
            }
            if item.done
                && item
                    .done_at
                    .as_deref()
                    .is_some_and(|at| at.starts_with(&today))
            {
                done_today += 1;
            }
            if let Some(parent_id) = item.parent_id.as_ref() {
                let stat = children
                    .entry(parent_id.clone())
                    .or_insert(TodoChildStat { total: 0, done: 0 });
                stat.total += 1;
                if item.done {
                    stat.done += 1;
                }
            }
        }
        TodoSummary {
            active,
            completed,
            archived,
            done_today,
            children,
        }
    }

    /// The rows needed to show the given ids in a detail view: each requested
    /// item, its ancestors and the whole subtree of those ancestors (so opening
    /// a parent from a lazily resolved row still has every child). Unknown ids
    /// are ignored. Used for linked archived todos in meetings.
    pub fn subtrees_by_ids(&self, ids: &[String]) -> Vec<TodoItem> {
        let items = self.items.lock();
        let mut wanted: HashSet<String> = HashSet::new();
        for id in ids {
            let Some(item) = items.iter().find(|item| &item.id == id) else {
                continue;
            };
            wanted.insert(item.id.clone());
            let mut ancestor = item.parent_id.clone();
            let mut seen: HashSet<String> = HashSet::new();
            while let Some(parent_id) = ancestor {
                if !seen.insert(parent_id.clone()) {
                    break;
                }
                let Some(parent) = items.iter().find(|item| item.id == parent_id) else {
                    break;
                };
                wanted.insert(parent.id.clone());
                ancestor = parent.parent_id.clone();
            }
        }
        loop {
            let before = wanted.len();
            for item in items.iter() {
                if let Some(parent_id) = item.parent_id.as_ref() {
                    if wanted.contains(parent_id) {
                        wanted.insert(item.id.clone());
                    }
                }
            }
            if wanted.len() == before {
                break;
            }
        }
        let mut out: Vec<TodoItem> = items
            .iter()
            .filter(|item| wanted.contains(&item.id))
            .cloned()
            .collect();
        sort_items(&mut out);
        out
    }

    pub fn create(&self, input: TodoInput) -> Result<TodoItem, String> {
        self.check_writable()?;
        let title = clean_title(&input.title)?;
        let notes = clean_notes(input.notes.as_deref().unwrap_or(""))?;
        let due_date = clean_due_date(input.due_date.as_deref())?;
        let due_time = clean_due_time(input.due_time.as_deref(), due_date.as_deref())?;
        let repeat_rule = clean_repeat_rule(input.repeat_rule.as_deref())?;
        let recurrence_anchor_day = monthly_anchor(&repeat_rule, due_date.as_deref());
        check_priority(input.priority)?;
        let tags = clean_tags(input.tags)?;
        // Children are ordered explicitly and a new child goes to the top of
        // its sibling group; top-level rows keep sort_items' view.
        let mut sort_order = None;
        let mut items = self.items.lock();

        if let Some(parent_id) = input.parent_id.as_deref() {
            // The parent must exist, still be active (neither completed nor
            // archived), sit above the depth cap and not be part of a parent
            // loop. A dangling parent link inside the chain is already rejected
            // by check_limits below.
            let tree = TodoIndex::new(&items);
            let parent_depth = tree.item_depth(parent_id)?;
            let parent_index = tree
                .find(parent_id)
                .ok_or_else(|| ERR_MISSING_PARENT.to_string())?;
            if items[parent_index].done || items[parent_index].archived {
                return Err(ERR_FINISHED_PARENT.to_string());
            }
            if parent_depth >= MAX_DEPTH {
                return Err(ERR_TOO_DEEP.to_string());
            }
            if tree.children_of(parent_id).len() >= MAX_CHILDREN {
                return Err(ERR_TOO_MANY_CHILDREN.to_string());
            }
            // Slot 0 is the top of the group; existing siblings shift down one
            // slot below once the new row is built.
            sort_order = Some(0);
        } else if items
            .iter()
            .filter(|item| !item.is_child() && !item.archived)
            .count()
            >= MAX_ITEMS
        {
            return Err(ERR_FULL.to_string());
        }
        validate_repeat_eligibility(
            repeat_rule.as_deref(),
            due_date.as_deref(),
            input.parent_id.is_some(),
        )?;

        let now = Local::now();
        let seq = self
            .seq
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            + 1;
        let item = TodoItem {
            id: format!("t{}-{}", now.timestamp_millis(), seq),
            title,
            notes,
            done: false,
            archived: false,
            created_at: now.to_rfc3339(),
            done_at: None,
            due_date,
            due_time,
            repeat_rule,
            recurrence_anchor_day,
            duration_minutes: clean_duration(input.duration_minutes)?,
            reminder_lead_seconds: clean_reminder_lead(input.reminder_lead_seconds)?,
            priority: input.priority,
            tags,
            parent_id: input.parent_id,
            sort_order,
            manual_complete: input.manual_complete,
            progress: Vec::new(),
        };
        let mut next = items.clone();
        // Keep the new child at the top of its sibling group: every existing
        // sibling moves down one slot. Only the clone is touched, so a failed
        // limit check below leaves the live list unchanged.
        if let Some(parent_id) = item.parent_id.as_deref() {
            for sibling in next.iter_mut() {
                if sibling.parent_id.as_deref() == Some(parent_id) {
                    let order = sibling.sort_order.unwrap_or(0).saturating_add(1);
                    sibling.sort_order = Some(order);
                }
            }
        }
        next.push(item.clone());
        check_limits(&next)?;
        sort_items(&mut next);
        self.commit(&mut items, next)?;
        Ok(item)
    }

    pub fn update(&self, id: &str, patch: TodoPatch) -> Result<TodoItem, String> {
        self.check_writable()?;
        let mut items = self.items.lock();
        let mut next = items.clone();
        let (index, current) = next
            .iter()
            .enumerate()
            .find(|(_, item)| item.id == id)
            .map(|(i, item)| (i, item.clone()))
            .ok_or_else(|| ERR_MISSING_ID.to_string())?;

        let mut updated = current.clone();
        if let Some(title) = patch.title {
            updated.title = clean_title(&title)?;
        }
        if let Some(notes) = patch.notes {
            updated.notes = clean_notes(&notes)?;
        }
        if let Some(priority) = patch.priority {
            check_priority(priority)?;
            updated.priority = priority;
        }
        if let Some(tags) = patch.tags {
            updated.tags = clean_tags(tags)?;
        }
        if let Some(manual_complete) = patch.manual_complete {
            updated.manual_complete = manual_complete;
        }
        if let Some(due_date) = patch.due_date {
            updated.due_date = clean_due_date(due_date.as_deref())?;
        }
        if let Some(due_time) = patch.due_time {
            updated.due_time = clean_due_time(due_time.as_deref(), updated.due_date.as_deref())?;
        }
        if let Some(repeat_rule) = patch.repeat_rule {
            updated.repeat_rule = clean_repeat_rule(repeat_rule.as_deref())?;
        }
        if let Some(duration) = patch.duration_minutes {
            updated.duration_minutes = clean_duration(duration)?;
        }
        if let Some(lead) = patch.reminder_lead_seconds {
            updated.reminder_lead_seconds = clean_reminder_lead(lead)?;
        }
        // Clearing the date must clear the time too: the pair is one contract,
        // and a dangling HH:MM would render a due moment with no day.
        if updated.due_date.is_none() {
            updated.due_time = None;
        }
        let mut parent_changed = false;
        if let Some(parent_patch) = patch.parent_id {
            let new_parent = parent_patch
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty());
            if new_parent != updated.parent_id {
                if let Some(parent_id) = new_parent.as_deref() {
                    if parent_id == id {
                        return Err(ERR_PARENT_LOOP.to_string());
                    }
                    let tree = TodoIndex::new(&next);
                    let parent_index = tree
                        .find(parent_id)
                        .ok_or_else(|| ERR_MISSING_PARENT.to_string())?;
                    if next[parent_index].done || next[parent_index].archived {
                        return Err(ERR_FINISHED_NEW_PARENT.to_string());
                    }
                    if tree
                        .descendant_ids(id)
                        .iter()
                        .any(|child| child == parent_id)
                    {
                        return Err(ERR_PARENT_LOOP.to_string());
                    }
                    let parent_depth = tree.item_depth(parent_id)?;
                    if parent_depth + tree.subtree_height(id) > MAX_DEPTH {
                        return Err(ERR_TOO_DEEP.to_string());
                    }
                    if tree.children_of(parent_id).len() >= MAX_CHILDREN {
                        return Err(ERR_TOO_MANY_CHILDREN.to_string());
                    }
                    drop(tree);
                    // Like a newly created child, a moved row takes slot 0 and
                    // pushes the existing siblings down one slot.
                    for sibling in next.iter_mut() {
                        if sibling.parent_id.as_deref() == Some(parent_id) {
                            let order = sibling.sort_order.unwrap_or(0).saturating_add(1);
                            sibling.sort_order = Some(order);
                        }
                    }
                    updated.parent_id = Some(parent_id.to_string());
                    updated.sort_order = Some(0);
                } else {
                    updated.parent_id = None;
                    updated.sort_order = None;
                }
                parent_changed = true;
            }
        }
        validate_repeat_eligibility(
            updated.repeat_rule.as_deref(),
            updated.due_date.as_deref(),
            updated.parent_id.is_some(),
        )?;
        // A changed rule/date moves the anchor; an untouched monthly series
        // keeps its original day even while its current due date sits on a
        // short-month fallback (e.g. Feb 28 for an anchor of 31).
        let schedule_changed = updated.due_date != current.due_date
            || updated.repeat_rule != current.repeat_rule;
        if schedule_changed
            || updated.recurrence_anchor_day.is_none()
            || updated.repeat_rule.as_deref() != Some("monthly")
        {
            updated.recurrence_anchor_day =
                monthly_anchor(&updated.repeat_rule, updated.due_date.as_deref());
        }

        next[index] = updated.clone();
        if parent_changed {
            check_limits(&next)?;
        }
        sort_items(&mut next);
        self.commit(&mut items, next)?;
        Ok(updated)
    }

    pub fn set_done(&self, id: &str, done: bool) -> Result<TodoDoneResult, String> {
        self.check_writable()?;
        let mut items = self.items.lock();
        let mut next = items.clone();
        let now = Local::now().to_rfc3339();
        let mut cascaded: Vec<TodoItem> = Vec::new();

        let tree = TodoIndex::new(&items);
        let target_index = tree.find(id).ok_or_else(|| ERR_MISSING_ID.to_string())?;
        let target = next[target_index].clone();

        apply_done(&mut next, target_index, done, &now);

        // A toggle carries the whole subtree along, however deep it goes.
        for descendant_id in tree.descendant_ids(id) {
            let Some(descendant_index) = tree.find(&descendant_id) else {
                continue;
            };
            let before = next[descendant_index].clone();
            apply_done(&mut next, descendant_index, done, &now);
            if before != next[descendant_index] {
                cascaded.push(next[descendant_index].clone());
            }
        }

        // Walk up the chain: finishing the last open child finishes its parent,
        // and reopening something reopens every finished ancestor. A parent with
        // `manual_complete` is never finished this way — it stays open (and so
        // do its ancestors) until the user toggles it itself. A cycle in a
        // hand-edited file stops as soon as an id repeats.
        let mut ancestor = target.parent_id.clone();
        let mut seen: HashSet<String> = HashSet::new();
        seen.insert(id.to_string());
        while let Some(parent_id) = ancestor {
            if !seen.insert(parent_id.clone()) {
                break;
            }
            let Some(parent_index) = tree.find(&parent_id) else {
                break;
            };
            let parent_manual = next[parent_index].manual_complete;
            let parent_done = next[parent_index].done;
            let parent_parent = next[parent_index].parent_id.clone();
            if done {
                if parent_manual {
                    break;
                }
                let all_children_done = tree
                    .children_of(&parent_id)
                    .iter()
                    .all(|&child| next[child].done);
                if !all_children_done || parent_done {
                    break;
                }
                apply_done(&mut next, parent_index, true, &now);
                cascaded.push(next[parent_index].clone());
            } else {
                if !parent_done {
                    break;
                }
                apply_done(&mut next, parent_index, false, &now);
                cascaded.push(next[parent_index].clone());
            }
            ancestor = parent_parent;
        }

        let item = next
            .get(target_index)
            .cloned()
            .ok_or_else(|| ERR_MISSING_ID.to_string())?;
        drop(tree);
        // Recurrence completes the current cycle and schedules the next one for
        // every top-level root that actually transitioned false -> true in
        // this call, including a parent auto-completed by its last child (a
        // manual-complete parent starts the next cycle only when clicked).
        // Re-applying the same completion does not open a new cycle.
        let completed_roots: Vec<TodoItem> = if done {
            let was_done: HashMap<&str, bool> = items
                .iter()
                .filter(|item| item.parent_id.is_none())
                .map(|item| (item.id.as_str(), item.done))
                .collect();
            next.iter()
                .filter(|item| {
                    item.parent_id.is_none()
                        && item.done
                        && was_done.get(item.id.as_str()).copied() == Some(false)
                })
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        let mut generated_occurrence = false;
        for root in completed_roots {
            let (Some(rule), Some(date)) = (root.repeat_rule.as_deref(), root.due_date.as_deref()) else {
                continue;
            };
            let anchor_day = if rule == "monthly" {
                root.recurrence_anchor_day.or_else(|| {
                    NaiveDate::parse_from_str(date, "%Y-%m-%d")
                        .ok()
                        .map(|d| d.day())
                })
            } else {
                None
            };
            let Some(next_date) = next_occurrence(date, rule, anchor_day) else {
                continue;
            };
            let seq = self.seq.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            let mut occurrence = root.clone();
            occurrence.id = format!("t{}-{}", Local::now().timestamp_millis(), seq);
            occurrence.done = false;
            occurrence.archived = false;
            occurrence.done_at = None;
            occurrence.created_at = Local::now().to_rfc3339();
            occurrence.due_date = Some(next_date);
            occurrence.recurrence_anchor_day = anchor_day;
            occurrence.progress = Vec::new();
            next.push(occurrence);
            generated_occurrence = true;
        }
        if generated_occurrence {
            check_limits(&next)?;
        }
        sort_items(&mut next);
        self.commit(&mut items, next)?;
        Ok(TodoDoneResult { item, cascaded })
    }

    /// Move every completed, not-yet-archived row into the archive. Active and
    /// already archived rows are left untouched; returns how many rows moved.
    pub fn archive_completed(&self) -> Result<u32, String> {
        self.check_writable()?;
        let mut items = self.items.lock();
        let mut next = items.clone();
        let mut count = 0u32;
        for item in next.iter_mut() {
            if item.done && !item.archived {
                item.archived = true;
                count += 1;
            }
        }
        if count == 0 {
            return Ok(0);
        }
        self.commit(&mut items, next)?;
        Ok(count)
    }

    /// Archive or unarchive one completed row. Archiving an unfinished row is
    /// rejected; unarchiving keeps the row completed so it returns to the
    /// completed view rather than the active list.
    pub fn set_archived(&self, id: &str, archived: bool) -> Result<TodoItem, String> {
        self.check_writable()?;
        let mut items = self.items.lock();
        let mut next = items.clone();
        let index = next
            .iter()
            .position(|item| item.id == id)
            .ok_or_else(|| ERR_MISSING_ID.to_string())?;
        if archived && !next[index].done {
            return Err(ERR_NOT_DONE.to_string());
        }
        if next[index].archived == archived {
            return Ok(next[index].clone());
        }
        next[index].archived = archived;
        let updated = next[index].clone();
        self.commit(&mut items, next)?;
        Ok(updated)
    }

    /// Returns how many rows were removed — an item takes its whole subtree
    /// with it, at every level.
    pub fn delete(&self, id: &str) -> Result<u32, String> {
        self.check_writable()?;
        let mut items = self.items.lock();
        let mut next = items.clone();
        let tree = TodoIndex::new(&next);
        if tree.find(id).is_none() {
            return Err(ERR_MISSING_ID.to_string());
        }
        let mut removed_ids: HashSet<String> = HashSet::new();
        removed_ids.insert(id.to_string());
        removed_ids.extend(tree.descendant_ids(id));
        drop(tree);
        let before = next.len();
        next.retain(|item| !removed_ids.contains(&item.id));
        let removed = (before - next.len()) as u32;
        self.commit(&mut items, next)?;
        Ok(removed)
    }

    /// Clear completed rows that have not been archived. Archived rows stay in
    /// the archive; active rows stay in the list.
    pub fn clear_done(&self) -> Result<u32, String> {
        self.check_writable()?;
        let mut items = self.items.lock();
        let (count, next) = Self::retain_unarchived_done(&items);
        if count == 0 {
            return Ok(0);
        }
        self.commit(&mut items, next)?;
        Ok(count)
    }

    /// Clear completed, unarchived todos after writing a recovery point beside
    /// todos.json. The list lock covers the count, snapshot and commit, and a
    /// snapshot failure aborts before anything is cleared. The snapshot is
    /// one-shot: a later import or clear overwrites it.
    pub fn clear_done_with_snapshot(&self) -> Result<u32, String> {
        self.check_writable()?;
        let mut items = self.items.lock();
        let (count, next) = Self::retain_unarchived_done(&items);
        if count == 0 {
            return Ok(0);
        }
        self.write_snapshot_locked(&items)?;
        self.commit(&mut items, next)?;
        Ok(count)
    }

    /// Clear only explicitly archived rows, leaving active and completed rows
    /// untouched.
    pub fn clear_archived(&self) -> Result<u32, String> {
        self.check_writable()?;
        let mut items = self.items.lock();
        let (count, next) = Self::retain_unarchived(&items);
        if count == 0 {
            return Ok(0);
        }
        self.commit(&mut items, next)?;
        Ok(count)
    }

    /// Clear archived rows after saving the same recovery snapshot used before
    /// imports and clear-completed.
    pub fn clear_archived_with_snapshot(&self) -> Result<u32, String> {
        self.check_writable()?;
        let mut items = self.items.lock();
        let (count, next) = Self::retain_unarchived(&items);
        if count == 0 {
            return Ok(0);
        }
        self.write_snapshot_locked(&items)?;
        self.commit(&mut items, next)?;
        Ok(count)
    }

    pub fn add_progress(&self, id: &str, text: &str) -> Result<TodoItem, String> {
        self.check_writable()?;
        let trimmed = clean_progress_text(text)?;
        let mut items = self.items.lock();
        let mut next = items.clone();
        let item = next
            .iter_mut()
            .find(|item| item.id == id)
            .ok_or_else(|| ERR_MISSING_ID.to_string())?;
        if item.progress.len() >= MAX_PROGRESS_ENTRIES {
            return Err(ERR_TOO_MANY_PROGRESS.to_string());
        }
        item.progress.push(ProgressEntry {
            at: Local::now().to_rfc3339(),
            text: trimmed.to_string(),
        });
        let updated = item.clone();
        self.commit(&mut items, next)?;
        Ok(updated)
    }

    /// Edit one progress entry in place. The timestamp stays put: the note was
    /// written at the original moment, and only its wording is being corrected.
    pub fn update_progress(
        &self,
        id: &str,
        index: usize,
        text: &str,
    ) -> Result<TodoItem, String> {
        self.check_writable()?;
        let trimmed = clean_progress_text(text)?;
        let mut items = self.items.lock();
        let mut next = items.clone();
        let item = next
            .iter_mut()
            .find(|item| item.id == id)
            .ok_or_else(|| ERR_MISSING_ID.to_string())?;
        let entry = item
            .progress
            .get_mut(index)
            .ok_or_else(|| ERR_MISSING_PROGRESS.to_string())?;
        entry.text = trimmed.to_string();
        let updated = item.clone();
        self.commit(&mut items, next)?;
        Ok(updated)
    }

    pub fn delete_progress(&self, id: &str, index: usize) -> Result<TodoItem, String> {
        self.check_writable()?;
        let mut items = self.items.lock();
        let mut next = items.clone();
        let item = next
            .iter_mut()
            .find(|item| item.id == id)
            .ok_or_else(|| ERR_MISSING_ID.to_string())?;
        if index >= item.progress.len() {
            return Err(ERR_MISSING_PROGRESS.to_string());
        }
        item.progress.remove(index);
        let updated = item.clone();
        self.commit(&mut items, next)?;
        Ok(updated)
    }

    /// Replace the sibling order under one parent, at any level. The caller
    /// sends every child id exactly once; a partial or duplicated list is
    /// rejected rather than silently dropping a row. Only `sort_order` changes —
    /// due dates and priorities still govern rows without a manual slot.
    pub fn reorder_children(&self, parent_id: &str, ordered_ids: &[String]) -> Result<Vec<TodoItem>, String> {
        self.check_writable()?;
        let mut items = self.items.lock();
        let mut next = items.clone();
        if !next.iter().any(|item| item.id == parent_id) {
            return Err(ERR_MISSING_PARENT.to_string());
        }
        let ids: HashSet<&str> =
            ordered_ids.iter().map(String::as_str).collect();
        let children: Vec<&TodoItem> = next
            .iter()
            .filter(|item| item.parent_id.as_deref() == Some(parent_id))
            .collect();
        if ids.len() != ordered_ids.len()
            || children.len() != ordered_ids.len()
            || children.iter().any(|item| !ids.contains(item.id.as_str()))
        {
            return Err(ERR_BAD_ORDER.to_string());
        }
        for (position, id) in ordered_ids.iter().enumerate() {
            if let Some(item) = next.iter_mut().find(|item| item.id == *id) {
                item.sort_order = Some(position);
            }
        }
        let mut children: Vec<TodoItem> = next
            .iter()
            .filter(|item| item.parent_id.as_deref() == Some(parent_id))
            .cloned()
            .collect();
        children.sort_by_key(|item| item.sort_order.unwrap_or(usize::MAX));
        self.commit(&mut items, next)?;
        Ok(children)
    }

    /// Replace the manual order of the active top-level rows. `ordered_ids`
    /// must list every unfinished, unarchived root exactly once; finished roots
    /// keep sorting by finish time and stay outside the manual slots, so the
    /// normal list's active-only slice is already complete here.
    pub fn reorder_roots(&self, ordered_ids: &[String]) -> Result<Vec<TodoItem>, String> {
        self.check_writable()?;
        let mut items = self.items.lock();
        let mut next = items.clone();
        {
            let ids: HashSet<&str> = ordered_ids.iter().map(String::as_str).collect();
            let active_roots: Vec<&TodoItem> = next
                .iter()
                .filter(|item| item.parent_id.is_none() && !item.done && !item.archived)
                .collect();
            if ids.len() != ordered_ids.len()
                || active_roots.len() != ordered_ids.len()
                || active_roots.iter().any(|item| !ids.contains(item.id.as_str()))
            {
                return Err(ERR_BAD_ROOT_ORDER.to_string());
            }
        }
        for (position, id) in ordered_ids.iter().enumerate() {
            if let Some(item) = next.iter_mut().find(|item| item.id == *id) {
                item.sort_order = Some(position);
            }
        }
        let mut roots: Vec<TodoItem> = next
            .iter()
            .filter(|item| item.parent_id.is_none() && !item.done && !item.archived)
            .cloned()
            .collect();
        roots.sort_by_key(|item| item.sort_order.unwrap_or(usize::MAX));
        self.commit(&mut items, next)?;
        Ok(roots)
    }

    /// Split the list into completed-but-unarchived rows and the rows that
    /// remain (active and archived). A finished child under an unfinished
    /// parent is removed on its own. Both clear-completed methods use this
    /// count so the returned number always matches the commit. Surviving rows
    /// whose parent was removed are promoted to the top level.
    fn retain_unarchived_done(items: &[TodoItem]) -> (u32, Vec<TodoItem>) {
        let mut next: Vec<TodoItem> = items
            .iter()
            .filter(|item| !(item.done && !item.archived))
            .cloned()
            .collect();
        promote_orphans(&mut next);
        ((items.len() - next.len()) as u32, next)
    }

    /// Split the list into archived rows and the rows that remain. Surviving
    /// rows whose archived parent was removed are promoted to the top level.
    fn retain_unarchived(items: &[TodoItem]) -> (u32, Vec<TodoItem>) {
        let mut next: Vec<TodoItem> = items.iter().filter(|item| !item.archived).cloned().collect();
        promote_orphans(&mut next);
        ((items.len() - next.len()) as u32, next)
    }

    /// Persist `next`, then make it visible and wake anything waiting on the
    /// list. The order matters: a subscriber that wakes must find the new list,
    /// and the file must never be ahead of what a failed write left in memory.
    fn commit(&self, items: &mut Vec<TodoItem>, next: Vec<TodoItem>) -> Result<(), String> {
        self.persist(&next)?;
        *items = next;
        self.changed.send_modify(|revision| *revision += 1);
        Ok(())
    }

    /// Write-through with a temp file + rename so a crash mid-save leaves the
    /// previous todos.json intact rather than a truncated one.
    fn persist(&self, items: &[TodoItem]) -> Result<(), String> {
        if let Some(parent) = self.file.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let text = TodoFileOut { version: TODO_SCHEMA_VERSION, items }.to_compact_json()?;
        let tmp = sibling(&self.file, ".tmp");
        fs::write(&tmp, text).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &self.file).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Capture the current list exactly as it is on disk before an import or
    /// clear replaces it. A missing file still gets a canonical empty-list
    /// snapshot. The caller must hold the list lock; the snapshot is written to
    /// a distinct temp name and atomically renamed, so a failure aborts the
    /// mutation before it commits.
    fn write_snapshot_locked(&self, current: &[TodoItem]) -> Result<(), String> {
        let text = match fs::read(&self.file) {
            Ok(raw) => raw,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                TodoFileOut { version: TODO_SCHEMA_VERSION, items: &current }.to_json()?.into_bytes()
            }
            Err(e) => return Err(e.to_string()),
        };
        if let Some(parent) = self.file.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let tmp = sibling(&self.file, ".import-snapshot.tmp");
        fs::write(&tmp, text).map_err(|e| e.to_string())?;
        fs::rename(&tmp, sibling(&self.file, ".import-snapshot"))
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

impl TodoFileOut<'_> {
    fn to_json(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self).map_err(|e| e.to_string())
    }

    /// Compact on-disk form: the same fields without pretty indentation.
    fn to_compact_json(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|e| e.to_string())
    }
}

/// Parent links and id lookup indexed once from one list snapshot. Tree walks
/// use `children_of` instead of scanning the whole table per node, so
/// completion, reparenting and deletion stay linear in the affected subtree.
struct TodoIndex<'a> {
    items: &'a [TodoItem],
    by_id: HashMap<&'a str, usize>,
    children: HashMap<&'a str, Vec<usize>>,
}

impl<'a> TodoIndex<'a> {
    fn new(items: &'a [TodoItem]) -> Self {
        let mut by_id = HashMap::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            // First row wins on a duplicate id, matching `iter().find`.
            by_id.entry(item.id.as_str()).or_insert(index);
        }
        let mut children: HashMap<&'a str, Vec<usize>> = HashMap::new();
        for (index, item) in items.iter().enumerate() {
            if let Some(parent) = item.parent_id.as_deref() {
                children.entry(parent).or_default().push(index);
            }
        }
        Self { items, by_id, children }
    }

    fn find(&self, id: &str) -> Option<usize> {
        self.by_id.get(id).copied()
    }

    /// Direct children in table order; a parent absent from the table has none.
    fn children_of(&self, id: &str) -> &[usize] {
        match self.children.get(id) {
            Some(children) => children,
            None => &[],
        }
    }

    /// Every id below `id` in the forest, nearest level first. Cycle-safe so a
    /// hand-edited parent loop cannot make completion or deletion run forever.
    fn descendant_ids(&self, id: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut frontier = vec![id.to_string()];
        let mut seen: HashSet<String> = HashSet::new();
        seen.insert(id.to_string());
        let mut cursor = 0;
        while cursor < frontier.len() {
            let parent = frontier[cursor].clone();
            cursor += 1;
            for &child_index in self.children_of(&parent) {
                let child = &self.items[child_index];
                if seen.insert(child.id.clone()) {
                    out.push(child.id.clone());
                    frontier.push(child.id.clone());
                }
            }
        }
        out
    }

    /// Deepest level inside the subtree rooted at `id`, counting `id` itself as
    /// 1. Cycle-safe so a hand-edited parent loop cannot make a reparent check
    /// spin.
    fn subtree_height(&self, id: &str) -> usize {
        if self.find(id).is_none() {
            return 0;
        }
        let mut height = 0;
        let mut frontier = vec![(id.to_string(), 1usize)];
        let mut seen: HashSet<String> = HashSet::new();
        let mut cursor = 0;
        while cursor < frontier.len() {
            let (node, depth) = frontier[cursor].clone();
            cursor += 1;
            if !seen.insert(node.clone()) {
                continue;
            }
            height = height.max(depth);
            for &child_index in self.children_of(&node) {
                frontier.push((self.items[child_index].id.clone(), depth + 1));
            }
        }
        height
    }

    /// 1-based level of `id`, counting a top-level row as level 1. A missing row
    /// is `ERR_MISSING_PARENT` and a parent loop is `ERR_CYCLE`. A dangling link
    /// further up the chain counts only what exists; `check_limits` rejects the
    /// missing parent on the next validated write.
    fn item_depth(&self, id: &str) -> Result<usize, String> {
        let mut seen: HashSet<&str> = HashSet::new();
        let mut current = Some(id);
        let mut depth = 0;
        while let Some(node) = current {
            if !seen.insert(node) {
                return Err(ERR_CYCLE.to_string());
            }
            let Some(index) = self.find(node) else {
                if depth == 0 {
                    return Err(ERR_MISSING_PARENT.to_string());
                }
                return Ok(depth);
            };
            let item = &self.items[index];
            depth += 1;
            current = item.parent_id.as_deref();
        }
        Ok(depth)
    }
}

/// Clear rows whose parent was just removed from the surviving list: they
/// become top-level rows with no sort slot, so a later limit check never
/// rejects the whole list as "父待办不存在".
fn promote_orphans(items: &mut [TodoItem]) {
    let dangling: Vec<bool> = {
        let alive: HashSet<&str> = items.iter().map(|item| item.id.as_str()).collect();
        items
            .iter()
            .map(|item| {
                item.parent_id
                    .as_deref()
                    .is_some_and(|parent| !alive.contains(parent))
            })
            .collect()
    };
    for (item, dangling) in items.iter_mut().zip(dangling) {
        if dangling {
            item.parent_id = None;
            item.sort_order = None;
        }
    }
}

/// Flip one item's completion flag. Re-applying the same value is a no-op so a
/// double click cannot move an already-finished row to the top of its group.
/// Reopening an archived row clears its archived flag so it returns to the
/// active list; completing an unarchived row leaves it in the completed view.
fn apply_done(items: &mut [TodoItem], index: usize, done: bool, now: &str) {
    let item = &mut items[index];
    if item.done != done {
        item.done = done;
        item.done_at = if done { Some(now.to_string()) } else { None };
        if !done {
            item.archived = false;
        }
        // A finished root leaves the manual top-level order, so reopening it
        // falls back to the view order instead of an old slot that a later
        // root drag may already have reused.
        if done && item.parent_id.is_none() {
            item.sort_order = None;
        }
    }
}

fn clean_title(title: &str) -> Result<String, String> {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        return Err(ERR_EMPTY_TITLE.to_string());
    }
    if trimmed.chars().count() > MAX_TITLE_CHARS {
        return Err(ERR_TITLE_TOO_LONG.to_string());
    }
    Ok(trimmed.to_string())
}

fn clean_progress_text(text: &str) -> Result<String, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(ERR_EMPTY_PROGRESS.to_string());
    }
    if trimmed.chars().count() > MAX_PROGRESS_CHARS {
        return Err(ERR_PROGRESS_TOO_LONG.to_string());
    }
    Ok(trimmed.to_string())
}

fn clean_notes(notes: &str) -> Result<String, String> {
    let trimmed = notes.trim();
    if trimmed.chars().count() > MAX_NOTES_CHARS {
        return Err(ERR_NOTES_TOO_LONG.to_string());
    }
    Ok(trimmed.to_string())
}

fn clean_due_date(date: Option<&str>) -> Result<Option<String>, String> {
    match date.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(value) => {
            NaiveDate::parse_from_str(value, "%Y-%m-%d").map_err(|_| ERR_BAD_DATE.to_string())?;
            Ok(Some(value.to_string()))
        }
    }
}

fn days_in_month(year: i32, month: u32) -> u32 {
    if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)
    }
    .and_then(|next| next.pred_opt())
    .map_or(28, |last| last.day())
}

/// Day-of-month anchor for a monthly series; other rules carry none.
fn monthly_anchor(rule: &Option<String>, due_date: Option<&str>) -> Option<u32> {
    if rule.as_deref() != Some("monthly") {
        return None;
    }
    let date = due_date?;
    NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .ok()
        .map(|d| d.day())
}

/// `HH:MM` only makes sense next to a date, so the pair is validated together.
fn next_occurrence(date: &str, rule: &str, anchor_day: Option<u32>) -> Option<String> {
    let d = NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?;
    let next = match rule {
        "daily" => d.succ_opt()?,
        "weekly" => d.succ_opt()?.checked_add_signed(chrono::Duration::days(6))?,
        "monthly" => {
            let (y, m) = if d.month() == 12 { (d.year() + 1, 1) } else { (d.year(), d.month() + 1) };
            // Keep the series' original day when the next month has it; only
            // short months fall back to their last day. The stored anchor is
            // what makes 31 Jan -> 28 Feb -> 31 Mar work across cycles.
            let anchor = anchor_day
                .filter(|day| (1..=31).contains(day))
                .unwrap_or_else(|| d.day());
            let day = anchor.min(days_in_month(y, m));
            NaiveDate::from_ymd_opt(y, m, day)?
        }
        _ => return None,
    };
    Some(next.format("%Y-%m-%d").to_string())
}

fn clean_repeat_rule(value: Option<&str>) -> Result<Option<String>, String> {
    match value.map(str::trim).filter(|v| !v.is_empty()) {
        None => Ok(None),
        Some("daily" | "weekly" | "monthly") => Ok(Some(value.unwrap().trim().to_string())),
        Some(_) => Err("重复规则只能是每天/每周/每月".to_string()),
    }
}

/// Only top-level tasks with a due date can open a recurring series; an
/// occurrence is generated from the due date when the series completes.
fn validate_repeat_eligibility(
    repeat_rule: Option<&str>,
    due_date: Option<&str>,
    is_child: bool,
) -> Result<(), String> {
    if repeat_rule.is_none() {
        return Ok(());
    }
    if is_child {
        return Err(ERR_REPEAT_CHILD.to_string());
    }
    if due_date.is_none() {
        return Err(ERR_REPEAT_NEEDS_DATE.to_string());
    }
    Ok(())
}

fn clean_duration(value: Option<u32>) -> Result<Option<u32>, String> {
    match value {
        None | Some(0) => Ok(None),
        Some(minutes) if minutes > 1440 => Err("时长不能超过 24 小时".to_string()),
        Some(minutes) => Ok(Some(minutes)),
    }
}

fn clean_reminder_lead(value: Option<u32>) -> Result<Option<u32>, String> {
    match value {
        None => Ok(None),
        Some(seconds) if seconds > MAX_REMINDER_LEAD_SECONDS => {
            Err("提前提醒不能超过 1 天".to_string())
        }
        Some(seconds) => Ok(Some(seconds)),
    }
}

/// Shared import/restore validation. Parse, check the version, repair legacy
/// fields, then validate every repaired value and the resulting structure and
/// capacity before a single byte of the live list is touched.
fn validate_import_items(items: &[TodoItem]) -> Result<(), String> {
    check_limits(items)?;
    let ids: HashSet<&str> = items.iter().map(|item| item.id.as_str()).collect();
    if ids.len() != items.len() {
        return Err("待办文件包含重复 ID".to_string());
    }
    for item in items {
        clean_title(&item.title)?;
        clean_notes(&item.notes)?;
        check_priority(item.priority)?;
        clean_tags(item.tags.clone())?;
        clean_repeat_rule(item.repeat_rule.as_deref())?;
        clean_duration(item.duration_minutes)?;
        if let Some(seconds) = item.reminder_lead_seconds {
            if seconds > MAX_REMINDER_LEAD_SECONDS {
                return Err("提前提醒不能超过 1 天".to_string());
            }
        }
        clean_due_date(item.due_date.as_deref())?;
        validate_repeat_eligibility(
            item.repeat_rule.as_deref(),
            item.due_date.as_deref(),
            item.parent_id.is_some(),
        )?;
        clean_due_time(item.due_time.as_deref(), item.due_date.as_deref())?;
        if let Some(day) = item.recurrence_anchor_day {
            if !(1..=31).contains(&day) {
                return Err("重复锚点日期无效".to_string());
            }
            if item.repeat_rule.as_deref() != Some("monthly") || item.due_date.is_none() {
                return Err("重复锚点只能用于有截止日期的每月重复待办".to_string());
            }
        }
        if item.progress.len() > MAX_PROGRESS_ENTRIES {
            return Err(ERR_TOO_MANY_PROGRESS.to_string());
        }
        for entry in &item.progress {
            clean_progress_text(&entry.text)?;
        }
    }
    Ok(())
}

/// Parse and fully validate an export, returning a private, repaired copy.
fn validated_items(text: &str) -> Result<Vec<TodoItem>, String> {
    validated_items_with_version(text).map(|(_, items)| items)
}

fn validated_items_with_version(text: &str) -> Result<(u32, Vec<TodoItem>), String> {
    let mut parsed: TodoFileIn = serde_json::from_str(text)
        .map_err(|_| "待办文件格式不正确".to_string())?;
    if !version_supported(parsed.version) {
        return Err("待办文件版本不支持".to_string());
    }
    repair_loaded_items(&mut parsed.items);
    validate_import_items(&parsed.items)?;
    Ok((parsed.version, parsed.items))
}

/// Shared structural/capacity check for every path that can grow the list.
/// A flat table may hold at most `MAX_ITEMS` non-archived top-level rows,
/// `MAX_CHILDREN` under each parent, `MAX_DEPTH` levels per tree and
/// `MAX_TOTAL_ITEMS` rows in total (archived rows included). Parent loops are
/// rejected instead of walked forever.
fn check_limits(items: &[TodoItem]) -> Result<(), String> {
    let top_level = items
        .iter()
        .filter(|item| !item.is_child() && !item.archived)
        .count();
    if top_level > MAX_ITEMS {
        return Err(ERR_FULL.to_string());
    }
    if items.len() > MAX_TOTAL_ITEMS {
        return Err(format!("待办总数已达上限 {MAX_TOTAL_ITEMS} 条"));
    }
    let mut counters: HashMap<&str, usize> = HashMap::new();
    let ids: HashSet<&str> = items.iter().map(|item| item.id.as_str()).collect();
    let parents: HashMap<&str, Option<&str>> = items
        .iter()
        .map(|item| (item.id.as_str(), item.parent_id.as_deref()))
        .collect();
    for item in items {
        if let Some(parent) = item.parent_id.as_deref() {
            if !ids.contains(parent) {
                return Err(ERR_MISSING_PARENT.to_string());
            }
            // Walk to the root counting every level; stop on a repeated id so
            // a hand-edited parent loop is reported instead of spinning.
            let mut node = Some(item.id.as_str());
            let mut seen: HashSet<&str> = HashSet::new();
            let mut depth = 0;
            while let Some(id) = node {
                if !seen.insert(id) {
                    return Err(ERR_CYCLE.to_string());
                }
                depth += 1;
                if depth > MAX_DEPTH {
                    return Err(ERR_TOO_DEEP.to_string());
                }
                node = parents.get(id).copied().flatten();
            }
            let count = counters.entry(parent).or_insert(0);
            *count += 1;
            if *count > MAX_CHILDREN {
                return Err(ERR_TOO_MANY_CHILDREN.to_string());
            }
        }
    }
    Ok(())
}

/// Every version stamp a released build has written. v1–v5 are the on-disk
/// layout (identical apart from fields that gained defaults); v5 was stamped
/// only by the 3.4.0 export and has that same layout. v6 adds `sort_order`,
/// v7 adds `recurrence_anchor_day`, v8 adds `manual_complete`, v9 adds
/// `archived`. Anything above is a file from a build that knows more than
/// this one.
fn version_supported(version: u32) -> bool {
    (1..=MAX_KNOWN_TODO_VERSION).contains(&version)
}

/// Repair what an earlier build wrote wrongly. 3.4.0 multiplied every per-task
/// lead by 60 on each load and saved the result, so a file can hold leads far
/// beyond the one-day cap input validation enforces. A value above the cap
/// cannot be one the user chose: divide it back down. Leads that are still in
/// range are indistinguishable from deliberate ones and are left alone.
fn repair_loaded_items(items: &mut [TodoItem]) {
    // Legacy files have no sort_order: their existing array order is the best
    // available user order, so number siblings by first-seen position.
    let mut counters: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    for item in items {
        if let Some(parent) = &item.parent_id {
            if item.sort_order.is_none() {
                let next = counters.entry(parent.clone()).or_insert(0);
                item.sort_order = Some(*next);
                *next += 1;
            }
        }
        while let Some(seconds) = item.reminder_lead_seconds {
            if seconds <= MAX_REMINDER_LEAD_SECONDS {
                break;
            }
            item.reminder_lead_seconds = Some(seconds / 60);
        }
        if !item.done {
            item.archived = false;
        }
        // v7 adds the monthly anchor: older files derive it from the current
        // due date, while newly written files keep their existing anchor.
        if item.recurrence_anchor_day.is_none()
            && item.repeat_rule.as_deref() == Some("monthly")
            && item.due_date.is_some()
        {
            item.recurrence_anchor_day =
                monthly_anchor(&item.repeat_rule, item.due_date.as_deref());
        }
    }
}

fn clean_due_time(time: Option<&str>, date: Option<&str>) -> Result<Option<String>, String> {
    let value = match time.map(str::trim).filter(|s| !s.is_empty()) {
        None => return Ok(None),
        Some(value) => value,
    };
    if date.is_none() {
        return Err(ERR_TIME_NEEDS_DATE.to_string());
    }
    // Accept HH:MM (legacy) and HH:MM:SS; normalize both to HH:MM:SS so the
    // stored wire format is stable and the UI can always split into six boxes.
    let parts: Vec<&str> = value.split(':').collect();
    if parts.len() != 2 && parts.len() != 3 {
        return Err(ERR_BAD_TIME.to_string());
    }
    if !parts.iter().all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_digit())) {
        return Err(ERR_BAD_TIME.to_string());
    }
    let hour: u8 = parts[0].parse().map_err(|_| ERR_BAD_TIME.to_string())?;
    let minute: u8 = parts[1].parse().map_err(|_| ERR_BAD_TIME.to_string())?;
    let second: u8 = if parts.len() == 3 {
        parts[2].parse().map_err(|_| ERR_BAD_TIME.to_string())?
    } else {
        0
    };
    if hour > 23 || minute > 59 || second > 59 {
        return Err(ERR_BAD_TIME.to_string());
    }
    Ok(Some(format!("{hour:02}:{minute:02}:{second:02}")))
}

fn check_priority(priority: u8) -> Result<(), String> {
    if priority > 3 {
        return Err(ERR_BAD_PRIORITY.to_string());
    }
    Ok(())
}

/// Trim, drop empties, de-duplicate keeping first-seen order, then enforce caps.
fn clean_tags(tags: Vec<String>) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for tag in tags {
        let trimmed = tag.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.chars().count() > MAX_TAG_CHARS {
            return Err(ERR_TAG_TOO_LONG.to_string());
        }
        if !out.iter().any(|seen| seen == trimmed) {
            out.push(trimmed.to_string());
        }
    }
    if out.len() > MAX_TAGS {
        return Err(ERR_TOO_MANY_TAGS.to_string());
    }
    Ok(out)
}

/// Open items first by due date (undated last), then by priority, then age.
/// Finished items after, newest finish first.
fn sort_items(items: &mut [TodoItem]) {
    // Sub-items are stored flat with their parent id, but their deliberate
    // order must survive every save. Sort the top-level group by manual slots
    // when set (active rows only) and otherwise in view order, and each sibling
    // group in `sort_order`, then emit every parent directly before its
    // descendants (depth first). Building the order explicitly instead of
    // comparing pairs keeps the relation transitive: ordering a same-parent
    // pair by `sort_order` but a cross-parent pair by view order can form
    // cycles (a < b < c < a), which makes Rust's sort panic and abort the
    // process. Rows whose parent is missing from this slice (`list_active` and
    // friends drop finished rows) or whose parent links form a loop are treated
    // as roots so every row is emitted exactly once.
    let len = items.len();
    if len < 2 {
        return;
    }
    let mut by_id: HashMap<&str, usize> = HashMap::with_capacity(len);
    for (index, item) in items.iter().enumerate() {
        // First row wins on a duplicate id so a hand-edited file cannot point
        // two rows at each other through the same id.
        by_id.entry(item.id.as_str()).or_insert(index);
    }
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); len];
    let mut roots: Vec<usize> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let parent = item
            .parent_id
            .as_deref()
            .and_then(|parent_id| by_id.get(parent_id).copied())
            .filter(|&parent| parent != index);
        match parent {
            Some(parent) => children[parent].push(index),
            None => roots.push(index),
        }
    }
    // Both comparators end on the row's own position, so rows that tie on
    // every visible field (duplicate ids in a hand-edited file) still have a
    // strict total order.
    let view = |a: usize, b: usize| compare_todo_view(&items[a], &items[b]).then_with(|| a.cmp(&b));
    // Active roots honor a manual order when one was saved; rows without a
    // slot, finished roots and rows promoted from a broken parent chain keep
    // the view order. Active roots always sort before finished ones, so a
    // mixed full-list slice stays a strict total order (comparing slots only
    // inside the active group avoids cycles) while the completed/archived
    // views keep their newest-first order.
    let root_slot = |index: usize| {
        if items[index].parent_id.is_none() {
            items[index].sort_order.unwrap_or(usize::MAX)
        } else {
            usize::MAX
        }
    };
    let active = |index: usize| !items[index].done && !items[index].archived;
    roots.sort_by(|&a, &b| match (active(a), active(b)) {
        (true, true) => root_slot(a).cmp(&root_slot(b)).then_with(|| view(a, b)),
        (false, false) => view(a, b),
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
    });
    for siblings in children.iter_mut() {
        siblings.sort_by(|&a, &b| {
            let a_order = items[a].sort_order.unwrap_or(usize::MAX);
            let b_order = items[b].sort_order.unwrap_or(usize::MAX);
            a_order.cmp(&b_order).then_with(|| view(a, b))
        });
    }

    fn emit(
        start: usize,
        children: &[Vec<usize>],
        emitted: &mut [bool],
        order: &mut Vec<usize>,
    ) {
        // Iterative descent: a hand-edited file may nest deeper than the UI cap.
        let mut stack = vec![start];
        while let Some(index) = stack.pop() {
            if emitted[index] {
                continue;
            }
            emitted[index] = true;
            order.push(index);
            for &child in children[index].iter().rev() {
                if !emitted[child] {
                    stack.push(child);
                }
            }
        }
    }

    let mut order: Vec<usize> = Vec::with_capacity(len);
    let mut emitted = vec![false; len];
    for &root in &roots {
        emit(root, &children, &mut emitted, &mut order);
    }
    // Rows left over sit only inside a parent loop (a hand-edited file still
    // opens for inspection): promote the first remaining row of each loop to a
    // root so every row is emitted exactly once.
    let mut leftovers: Vec<usize> = (0..len).filter(|&index| !emitted[index]).collect();
    leftovers.sort_by(|&a, &b| view(a, b));
    for index in leftovers {
        if !emitted[index] {
            emit(index, &children, &mut emitted, &mut order);
        }
    }

    // Reorder in place: `order[position]` is the original index that belongs at
    // `position`. Each position is fixed with at most one swap.
    let mut current: Vec<usize> = (0..len).collect();
    let mut position_of: Vec<usize> = (0..len).collect();
    for position in 0..len {
        let wanted = order[position];
        let from = position_of[wanted];
        if from == position {
            continue;
        }
        items.swap(position, from);
        let moved = current[position];
        current.swap(position, from);
        position_of[wanted] = position;
        position_of[moved] = from;
    }
}

fn compare_todo_view(a: &TodoItem, b: &TodoItem) -> Ordering {
    match (a.done, b.done) {
        (false, false) => match (&a.due_date, &b.due_date) {
            (Some(a_due), Some(b_due)) => a_due
                .cmp(b_due)
                .then_with(|| b.priority.cmp(&a.priority))
                .then_with(|| a.created_at.cmp(&b.created_at))
                .then_with(|| a.id.cmp(&b.id)),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => b
                .priority
                .cmp(&a.priority)
                .then_with(|| a.created_at.cmp(&b.created_at))
                .then_with(|| a.id.cmp(&b.id)),
        },
        (true, true) => match (&a.done_at, &b.done_at) {
            (Some(a_done), Some(b_done)) => b_done.cmp(a_done).then_with(|| a.id.cmp(&b.id)),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => a.id.cmp(&b.id),
        },
        (false, true) => Ordering::Less,
        (true, false) => Ordering::Greater,
    }
}

fn sibling(file: &Path, suffix: &str) -> PathBuf {
    let mut raw = file.as_os_str().to_os_string();
    raw.push(suffix);
    PathBuf::from(raw)
}

/// Rename an unreadable `todos.json` aside before a read-only snapshot restore
/// writes over it. A missing file has nothing to preserve; a failed rename
/// aborts the restore before the file is touched. Existing backups are never
/// overwritten: `.restore-backup` gets a numeric suffix when already present.
fn backup_unreadable_file(file: &Path) -> Result<Option<PathBuf>, String> {
    let mut candidate = sibling(file, ".restore-backup");
    let mut seq = 1u32;
    while fs::symlink_metadata(&candidate).is_ok() {
        candidate = sibling(file, &format!(".restore-backup.{seq}"));
        seq += 1;
    }
    match fs::rename(file, &candidate) {
        Ok(()) => Ok(Some(candidate)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

/// Move a corrupt file aside, returning where the bad bytes were preserved.
/// A failed rename means the original still sits at `file`; load must stay
/// read-only so a later save cannot replace it.
fn quarantine(file: &Path) -> Option<PathBuf> {
    // A rename can fail (locked file, read-only volume); the caller keeps going
    // with an empty list either way, but refuses to write if it failed.
    let bad = sibling(file, ".bad");
    if fs::rename(file, &bad).is_ok() {
        Some(bad)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Workspace tests run in many processes and threads: make each helper
    /// directory unique process-wide so no two workers share a Windows file.
    static TEST_UNIQUE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    /// Own temp dir per test: unique by name so parallel test threads never
    /// share a todos.json, and removed when the test ends (also on panic).
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "flowdesk-todo-{}-{}",
                std::process::id(),
                name
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn file(&self) -> PathBuf {
            self.0.join("todos.json")
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn store(dir: &TempDir) -> TodoStore {
        TodoStore::load(dir.file())
    }

    fn input(title: &str) -> TodoInput {
        TodoInput {
            title: title.to_string(),
            ..Default::default()
        }
    }

    fn child(store: &TodoStore, parent: &TodoItem, title: &str) -> TodoItem {
        store
            .create(TodoInput {
                title: title.to_string(),
                parent_id: Some(parent.id.clone()),
                ..Default::default()
            })
            .unwrap()
    }

    /// Build an export whose rows are already repaired, then check it against
    /// a store that is left untouched.
    fn export_of(count: usize) -> String {
        let dir = TempDir::new(&format!("export-source-{}-{}", count, TEST_UNIQUE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        let s = store(&dir);
        let parent = s.create(input("父")).unwrap();
        for i in 0..count {
            child(&s, &parent, &format!("子 {i}"));
        }
        let text = s.export_json().unwrap();
        drop(s);
        // Drop the store before the directory so Windows can remove todos.json.
        text
    }

    /// A minimal row with every current `TodoItem` field, used for boundary
    /// payloads that must be imported in one shot.
    fn row(id: &str, title: &str, parent_id: Option<&str>) -> TodoItem {
        TodoItem {
            id: id.into(),
            title: title.into(),
            notes: String::new(),
            done: false,
            archived: false,
            created_at: "2026-12-15T09:00:00+08:00".into(),
            done_at: None,
            due_date: None,
            due_time: None,
            repeat_rule: None,
            recurrence_anchor_day: None,
            duration_minutes: None,
            reminder_lead_seconds: None,
            priority: 0,
            tags: Vec::new(),
            parent_id: parent_id.map(str::to_string),
            sort_order: None,
            manual_complete: false,
            progress: Vec::new(),
        }
    }

    #[test]
    fn full_top_level_plus_children_roundtrips() {
        let dir = TempDir::new("full-with-children");
        let s = store(&dir);
        let mut payload = export_of(MAX_CHILDREN);
        let parsed: serde_json::Value = serde_json::from_str(&payload).unwrap();
        let parent: TodoItem = serde_json::from_value(parsed["items"][0].clone()).unwrap();
        let mut rows: Vec<TodoItem> = parsed["items"]
            .as_array()
            .unwrap()
            .iter()
            .cloned()
            .map(|row| serde_json::from_value(row).unwrap())
            .collect();
        for i in 0..MAX_ITEMS - 1 {
            rows.push(row(&format!("top-{i}"), &format!("顶层 {i}"), None));
        }
        payload = serde_json::to_string(&serde_json::json!({
            "version": TODO_SCHEMA_VERSION,
            "items": rows,
        })).unwrap();

        let preview = s.preview_import_json(&payload).unwrap();
        assert_eq!(preview.top_level, MAX_ITEMS);
        assert_eq!(preview.total, MAX_ITEMS + MAX_CHILDREN);
        assert_eq!(s.import_json(&payload).unwrap(), MAX_ITEMS + MAX_CHILDREN);
        assert_eq!(s.list().len(), MAX_ITEMS + MAX_CHILDREN);
        assert_eq!(store(&dir).list().len(), MAX_ITEMS + MAX_CHILDREN);
        assert!(parent.id.starts_with('t'));
    }

    #[test]
    fn import_rejects_invalid_rows_without_touching_live_list() {
        let dir = TempDir::new("invalid-import");
        let s = store(&dir);
        let original = s.create(input("原样保留")).unwrap();
        let original_file = fs::read(dir.file()).unwrap();
        let base: serde_json::Value = serde_json::from_str(&s.export_json().unwrap()).unwrap();
        let row: TodoItem = serde_json::from_value(base["items"][0].clone()).unwrap();
        let bad_row = |change: serde_json::Value| -> String {
            let mut bad = serde_json::to_value(&row).unwrap();
            for (key, value) in change.as_object().unwrap() {
                bad[key] = value.clone();
            }
            serde_json::json!({ "version": TODO_SCHEMA_VERSION, "items": [bad] }).to_string()
        };
        let bad_payloads = [
            bad_row(serde_json::json!({ "title": "  " })),
            bad_row(serde_json::json!({ "priority": 4 })),
            bad_row(serde_json::json!({ "due_date": "2026-02-30" })),
            bad_row(serde_json::json!({ "due_time": "44:00" })),
            bad_row(serde_json::json!({ "tags": ["标".repeat(MAX_TAG_CHARS + 1)] })),
            bad_row(serde_json::json!({ "repeat_rule": "yearly" })),
            bad_row(serde_json::json!({ "duration_minutes": 1441 })),
            format!(
                r#"{{"version":{TODO_SCHEMA_VERSION},"items":[{},{}]}}"#,
                base["items"][0], base["items"][0]
            ),
            bad_row(serde_json::json!({ "parent_id": "missing" })),
            format!(
                r#"{{"version":{TODO_SCHEMA_VERSION},"items":[{},{}]}}"#,
                serde_json::json!({
                    "id": "a", "title": "A", "done": false,
                    "created_at": "2026-12-15T09:00:00+08:00", "parent_id": "b"
                }),
                serde_json::json!({
                    "id": "b", "title": "B", "done": false,
                    "created_at": "2026-12-15T09:00:00+08:00", "parent_id": "a"
                })
            ),
        ];
        for payload in bad_payloads {
            assert!(s.import_json(&payload).is_err(), "应整份拒绝: {payload}");
            assert!(s.import_json_with_snapshot(&payload).is_err());
            assert!(s.preview_import_json(&payload).is_err());
            assert_eq!(s.list().len(), 1);
            assert_eq!(fs::read(dir.file()).unwrap(), original_file);
        }
        assert_eq!(s.list()[0].id, original.id);

        // Repairable legacy values are repaired, not rejected.
        let legacy = serde_json::json!({
            "version": 4,
            "items": [{
                "id": "l1", "title": "旧", "done": false,
                "created_at": "2026-12-15T09:00:00+08:00",
                "reminder_lead_seconds": 108000,
                "parent_id": null,
            }, {
                "id": "l2", "title": "旧子", "done": false,
                "created_at": "2026-12-15T09:00:00+08:00",
                "reminder_lead_seconds": 6480000,
                "parent_id": "l1",
            }]
        });
        assert_eq!(s.import_json(&legacy.to_string()).unwrap(), 2);
        let leads: Vec<_> = s.list().into_iter().map(|i| i.reminder_lead_seconds).collect();
        assert!(leads.contains(&Some(1800)));
        assert!(s.list().iter().filter(|i| i.is_child()).all(|i| i.sort_order.is_some()));
    }

    #[test]
    fn import_snapshot_and_restore_are_exact_and_idempotent() {
        let dir = TempDir::new("snapshot-restore");
        let s = store(&dir);
        let a = s.create(input("A")).unwrap();
        let snapshot_file = dir.0.join("todos.json.import-snapshot");
        let incoming = export_of(2);
        assert_eq!(s.import_json_with_snapshot(&incoming).unwrap(), 3);
        let before_import = fs::read(&snapshot_file).unwrap();
        let after_import = fs::read(dir.file()).unwrap();
        assert_eq!(fs::read(&snapshot_file).unwrap(), before_import);
        assert_eq!(s.restore_todos_snapshot().unwrap(), 1);
        let restored = s.list();
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].id, a.id);
        assert_eq!(fs::read(&snapshot_file).unwrap(), fs::read(dir.file()).unwrap());
        let after_restore = fs::read(dir.file()).unwrap();
        assert_eq!(s.restore_todos_snapshot().unwrap(), 1);
        assert_eq!(s.list(), restored);
        assert_eq!(fs::read(dir.file()).unwrap(), after_restore);
        assert_ne!(after_import, after_restore);
    }

    #[test]
    fn preview_import_reports_counts_and_writes_nothing() {
        let dir = TempDir::new("preview-readonly");
        let s = store(&dir);
        let existing = s.create(input("现有")).unwrap();
        let before = fs::read(dir.file()).unwrap();
        let rx = s.subscribe();
        let incoming = export_of(2);
        let preview = s.preview_import_json(&incoming).unwrap();
        assert_eq!(preview.version, TODO_SCHEMA_VERSION);
        assert_eq!(preview.top_level, 1);
        assert_eq!(preview.children, 2);
        assert_eq!(preview.total, 3);
        assert_eq!(s.list().len(), 1);
        assert_eq!(fs::read(dir.file()).unwrap(), before);
        assert!(!dir.0.join("todos.json.import-snapshot").exists());
        assert!(!rx.has_changed().unwrap());

        let too_many_children = format!(
            r#"{{"version":{TODO_SCHEMA_VERSION},"items":[{},{}]}}"#,
            serde_json::json!({
                "id": "p", "title": "P", "done": false,
                "created_at": "2026-12-15T09:00:00+08:00"
            }),
            serde_json::json!({
                "id": "c", "title": "C", "done": false,
                "created_at": "2026-12-15T09:00:00+08:00", "parent_id": "p"
            })
        );
        assert!(s.preview_import_json(&too_many_children).is_ok());
        assert_eq!(existing.title, "现有");
    }

    #[test]
    fn total_cap_derived_from_top_level_and_child_limits() {
        assert_eq!(MAX_TOTAL_ITEMS, MAX_ITEMS * (MAX_CHILDREN + 1));
    }

    #[test]
    fn check_limits_boundary() {
        let dir = TempDir::new("limits-boundary");
        let s = store(&dir);
        let mut rows: Vec<TodoItem> = (0..MAX_ITEMS - 1)
            .map(|i| row(&format!("top-{i}"), &format!("T{i}"), None))
            .collect();
        let mut repeating = row("repeat", "重复", None);
        repeating.due_date = Some("2026-12-09".into());
        repeating.repeat_rule = Some("daily".into());
        rows.push(repeating);
        let mut children = Vec::new();
        for i in 0..MAX_CHILDREN {
            children.push(row(&format!("child-{i}"), &format!("C{i}"), Some("top-0")));
        }
        rows.extend(children.iter().cloned());
        let payload = |rows: &[TodoItem]| -> String {
            serde_json::json!({ "version": TODO_SCHEMA_VERSION, "items": rows }).to_string()
        };
        assert_eq!(s.import_json(&payload(&rows)).unwrap(), MAX_ITEMS + MAX_CHILDREN);
        let before = s.list();
        let mut full = rows.clone();
        full.push(row("extra-top", "多余", None));
        assert_eq!(s.import_json(&payload(&full)).unwrap_err(), ERR_FULL);
        assert_eq!(s.list(), before);
        *full.last_mut().unwrap() = row("extra-child", "多余", Some("top-0"));
        assert_eq!(s.import_json(&payload(&full)).unwrap_err(), ERR_TOO_MANY_CHILDREN);
        assert_eq!(s.list(), before);
        assert_eq!(
            s.set_done("repeat", true).unwrap_err(),
            ERR_FULL
        );
        assert_eq!(s.list(), before);

        let mut too_many = rows.clone();
        too_many.push(row("extra", "多余", None));
        assert_eq!(s.import_json(&payload(&too_many)).unwrap_err(), ERR_FULL);
        *too_many.last_mut().unwrap() = row("extra", "多余", Some("top-0"));
        assert_eq!(s.import_json(&payload(&too_many)).unwrap_err(), ERR_TOO_MANY_CHILDREN);
    }

    #[test]
    fn create_trims_and_persists() {
        let dir = TempDir::new("create-trims");
        let s = store(&dir);
        let item = s.create(input("  写周报  ")).unwrap();
        assert_eq!(item.title, "写周报");
        assert!(!item.done);
        assert!(item.done_at.is_none());
        assert_eq!(item.priority, 0);
        assert!(item.tags.is_empty());
        assert!(item.progress.is_empty());
        assert!(item.id.starts_with('t'));
        assert_eq!(s.list().len(), 1);
        assert!(dir.file().is_file());
    }

    #[test]
    fn ids_are_unique_within_process() {
        let dir = TempDir::new("ids-unique");
        let s = store(&dir);
        let a = s.create(input("a")).unwrap();
        let b = s.create(input("b")).unwrap();
        assert_ne!(a.id, b.id);
    }

    #[test]
    fn blank_title_is_rejected() {
        let dir = TempDir::new("blank-title");
        let s = store(&dir);
        assert_eq!(s.create(input("   ")).unwrap_err(), ERR_EMPTY_TITLE);
        assert_eq!(s.create(input("")).unwrap_err(), ERR_EMPTY_TITLE);
        assert!(s.list().is_empty());
    }

    #[test]
    fn title_over_limit_is_rejected() {
        let dir = TempDir::new("long-title");
        let s = store(&dir);
        let ok = "待".repeat(MAX_TITLE_CHARS);
        assert!(s.create(input(&ok)).is_ok());
        let too_long = "待".repeat(MAX_TITLE_CHARS + 1);
        assert_eq!(s.create(input(&too_long)).unwrap_err(), ERR_TITLE_TOO_LONG);
    }

    #[test]
    fn full_top_level_list_is_rejected() {
        let dir = TempDir::new("full-list");
        let s = store(&dir);
        for i in 0..MAX_ITEMS {
            s.create(input(&format!("item {i}"))).unwrap();
        }
        assert_eq!(s.list().len(), MAX_ITEMS);
        assert_eq!(s.create(input("one more")).unwrap_err(), ERR_FULL);
    }

    #[test]
    fn notes_priority_tags_and_due_are_validated() {
        let dir = TempDir::new("field-validation");
        let s = store(&dir);

        let long_notes = "备".repeat(MAX_NOTES_CHARS + 1);
        assert_eq!(
            s.create(TodoInput { notes: Some(long_notes), ..input("a") })
                .unwrap_err(),
            ERR_NOTES_TOO_LONG
        );
        assert_eq!(
            s.create(TodoInput { priority: 4, ..input("a") }).unwrap_err(),
            ERR_BAD_PRIORITY
        );
        assert_eq!(
            s.create(TodoInput { due_date: Some("2026-02-30".into()), ..input("a") })
                .unwrap_err(),
            ERR_BAD_DATE
        );
        assert_eq!(
            s.create(TodoInput { due_time: Some("9:00".into()), ..input("a") })
                .unwrap_err(),
            ERR_TIME_NEEDS_DATE
        );
        assert_eq!(
            s.create(TodoInput {
                due_date: Some("2026-12-10".into()),
                due_time: Some("24:00".into()),
                ..input("a")
            })
            .unwrap_err(),
            ERR_BAD_TIME
        );
        assert_eq!(
            s.create(TodoInput {
                tags: vec!["标".repeat(MAX_TAG_CHARS + 1)],
                ..input("a")
            })
            .unwrap_err(),
            ERR_TAG_TOO_LONG
        );
        let many: Vec<String> = (0..=MAX_TAGS).map(|i| format!("t{i}")).collect();
        assert_eq!(
            s.create(TodoInput { tags: many, ..input("a") }).unwrap_err(),
            ERR_TOO_MANY_TAGS
        );

        // Deduplicate + drop empties, keeping first-seen order.
        let ok = s
            .create(TodoInput {
                tags: vec![" 工作 ".into(), "".into(), "工作".into(), "本周".into()],
                priority: 3,
                due_date: Some("2026-12-10".into()),
                due_time: Some("18:00".into()),
                ..input("a")
            })
            .unwrap();
        assert_eq!(ok.tags, vec!["工作".to_string(), "本周".to_string()]);
        assert_eq!(ok.priority, 3);
        assert_eq!(ok.due_time.as_deref(), Some("18:00:00"));
    }

    #[test]
    fn patch_clears_due_pair_together() {
        let dir = TempDir::new("patch-clear");
        let s = store(&dir);
        let item = s
            .create(TodoInput {
                due_date: Some("2026-12-10".into()),
                due_time: Some("18:00".into()),
                ..input("a")
            })
            .unwrap();
        let cleared = s
            .update(&item.id, TodoPatch { due_date: Some(None), ..Default::default() })
            .unwrap();
        assert!(cleared.due_date.is_none());
        assert!(cleared.due_time.is_none(), "清空日期必须同时清空时间");
    }

    #[test]
    fn patch_leaves_absent_fields_alone() {
        let dir = TempDir::new("patch-sparse");
        let s = store(&dir);
        let item = s
            .create(TodoInput {
                notes: Some("原始备注".into()),
                priority: 2,
                ..input("原样")
            })
            .unwrap();
        let updated = s
            .update(&item.id, TodoPatch { title: Some("改名".into()), ..Default::default() })
            .unwrap();
        assert_eq!(updated.title, "改名");
        assert_eq!(updated.notes, "原始备注");
        assert_eq!(updated.priority, 2);
    }

    #[test]
    fn children_nest_up_to_the_depth_limit() {
        let dir = TempDir::new("multi-level-depth");
        let s = store(&dir);
        let root = s.create(input("第 1 层")).unwrap();
        let mut parent = root.clone();
        for level in 2..=MAX_DEPTH {
            let kid = child(&s, &parent, &format!("第 {level} 层"));
            assert_eq!(kid.parent_id.as_deref(), Some(parent.id.as_str()));
            parent = kid;
        }
        assert_eq!(s.list().len(), MAX_DEPTH);
        assert_eq!(
            s.create(TodoInput {
                title: "太深".into(),
                parent_id: Some(parent.id.clone()),
                ..Default::default()
            })
            .unwrap_err(),
            ERR_TOO_DEEP
        );
        assert_eq!(
            s.create(TodoInput {
                title: "孤儿".into(),
                parent_id: Some("t404".into()),
                ..Default::default()
            })
            .unwrap_err(),
            ERR_MISSING_PARENT
        );
        // The rejected rows were never written.
        assert_eq!(s.list().len(), MAX_DEPTH);
    }

    #[test]
    fn import_rejects_trees_deeper_than_the_limit() {
        let dir = TempDir::new("too-deep-import");
        let s = store(&dir);
        let mut rows: Vec<TodoItem> = vec![row("n1", "第 1 层", None)];
        for level in 2..=MAX_DEPTH + 1 {
            rows.push(row(
                &format!("n{level}"),
                &format!("第 {level} 层"),
                Some(&format!("n{}", level - 1)),
            ));
        }
        let too_deep =
            serde_json::json!({ "version": TODO_SCHEMA_VERSION, "items": &rows }).to_string();
        assert_eq!(s.preview_import_json(&too_deep).unwrap_err(), ERR_TOO_DEEP);
        assert_eq!(s.import_json(&too_deep).unwrap_err(), ERR_TOO_DEEP);
        assert!(s.list().is_empty());

        let allowed = serde_json::json!({
            "version": TODO_SCHEMA_VERSION,
            "items": &rows[..MAX_DEPTH],
        })
        .to_string();
        assert_eq!(s.import_json(&allowed).unwrap(), MAX_DEPTH);
    }

    #[test]
    fn cyclic_parents_are_rejected_on_import_and_safe_on_loaded_files() {
        let dir = TempDir::new("cycle");
        let s = store(&dir);
        let cyclic = r#"{"version":6,"items":[
            {"id":"a","title":"A","done":false,"created_at":"2026-12-15T09:00:00+08:00","parent_id":"b"},
            {"id":"b","title":"B","done":false,"created_at":"2026-12-15T09:00:00+08:00","parent_id":"a"}
        ]}"#;
        assert_eq!(s.import_json(cyclic).unwrap_err(), ERR_CYCLE);
        assert_eq!(s.preview_import_json(cyclic).unwrap_err(), ERR_CYCLE);
        assert!(s.list().is_empty());

        // A hand-edited file with a loop still loads for inspection, and every
        // walk over it terminates instead of hanging.
        fs::write(dir.file(), cyclic).unwrap();
        let loaded = store(&dir);
        assert_eq!(loaded.list().len(), 2);
        assert_eq!(
            loaded
                .create(TodoInput {
                    title: "挂在环下".into(),
                    parent_id: Some("a".into()),
                    ..Default::default()
                })
                .unwrap_err(),
            ERR_CYCLE
        );
        assert_eq!(
            loaded.create(input("新顶层")).unwrap_err(),
            ERR_CYCLE,
            "写回前必须拒绝循环结构"
        );
        let toggled = loaded.set_done("a", true).unwrap();
        assert!(toggled.item.done);
        assert_eq!(loaded.delete("a").unwrap(), 2);
        assert!(loaded.list().is_empty());
    }

    #[test]
    fn nested_children_roundtrip_through_export_and_import() {
        let dir = TempDir::new("nested-roundtrip");
        let s = store(&dir);
        let root = s.create(input("根")).unwrap();
        let mid = child(&s, &root, "中");
        let leaf_a = child(&s, &mid, "叶 A");
        let leaf_b = child(&s, &mid, "叶 B");
        // Creation prepends to [leaf_b, leaf_a]; reorder to the reverse so the
        // export/import check below proves an explicit order round-trips.
        let wanted = vec![leaf_a.id.clone(), leaf_b.id.clone()];
        s.reorder_children(&mid.id, &wanted).unwrap();

        let text = s.export_json().unwrap();
        let preview = s.preview_import_json(&text).unwrap();
        assert_eq!(preview.top_level, 1);
        assert_eq!(preview.children, 3, "所有层级的非顶层行都计入子项");
        assert_eq!(preview.total, 4);

        let other = TempDir::new("nested-roundtrip-other");
        let t = store(&other);
        assert_eq!(t.import_json(&text).unwrap(), 4);
        let listed = t.list();
        assert_eq!(listed.len(), 4);
        let mid_after = listed.iter().find(|item| item.id == mid.id).unwrap();
        assert_eq!(mid_after.parent_id.as_deref(), Some(root.id.as_str()));
        let nested: Vec<String> = listed
            .iter()
            .filter(|item| item.parent_id.as_deref() == Some(mid.id.as_str()))
            .map(|item| item.id.clone())
            .collect();
        assert_eq!(nested, wanted);
        assert!(listed
            .iter()
            .find(|item| item.id == leaf_a.id)
            .unwrap()
            .sort_order
            .is_some());
    }

    #[test]
    fn children_count_is_capped() {
        let dir = TempDir::new("child-cap");
        let s = store(&dir);
        let parent = s.create(input("父")).unwrap();
        for i in 0..MAX_CHILDREN {
            child(&s, &parent, &format!("子 {i}"));
        }
        let before: Vec<(String, Option<usize>)> = s
            .list()
            .into_iter()
            .filter(|item| item.parent_id.as_deref() == Some(parent.id.as_str()))
            .map(|item| (item.id, item.sort_order))
            .collect();
        assert_eq!(
            s.create(TodoInput { title: "多一个".into(), parent_id: Some(parent.id.clone()), ..Default::default() })
                .unwrap_err(),
            ERR_TOO_MANY_CHILDREN
        );
        // A rejected create must not shift the existing siblings.
        let after: Vec<(String, Option<usize>)> = s
            .list()
            .into_iter()
            .filter(|item| item.parent_id.as_deref() == Some(parent.id.as_str()))
            .map(|item| (item.id, item.sort_order))
            .collect();
        assert_eq!(after, before);
    }

    #[test]
    fn children_can_be_reordered_persistently() {
        let dir = TempDir::new("child-reorder");
        let s = store(&dir);
        let parent = s.create(input("父")).unwrap();
        let a = child(&s, &parent, "A");
        let b = child(&s, &parent, "B");
        let c = child(&s, &parent, "C");
        let wanted = vec![c.id.clone(), a.id.clone(), b.id.clone()];
        s.reorder_children(&parent.id, &wanted).unwrap();
        let actual: Vec<String> = s.list().iter().filter(|item| item.is_child()).map(|item| item.id.clone()).collect();
        assert_eq!(actual, wanted);
        assert_eq!(store(&dir).list().iter().filter(|item| item.is_child()).map(|item| item.id.clone()).collect::<Vec<_>>(), wanted);
        assert_eq!(s.reorder_children(&parent.id, &[a.id.clone()]).unwrap_err(), ERR_BAD_ORDER);
        assert_eq!(s.reorder_children(&parent.id, &[a.id.clone(), a.id.clone(), b.id.clone()]).unwrap_err(), ERR_BAD_ORDER);
    }

    #[test]
    fn reorder_children_accepts_completed_and_archived_siblings() {
        let dir = TempDir::new("child-reorder-finished");
        let s = store(&dir);
        let parent = s.create(input("父")).unwrap();
        let active = child(&s, &parent, "进行中");
        let done = child(&s, &parent, "已完成");
        let archived = child(&s, &parent, "已归档");
        s.set_done(&done.id, true).unwrap();
        s.set_done(&archived.id, true).unwrap();
        s.set_archived(&archived.id, true).unwrap();

        // The detail subs tab lists finished children too, so a drag carries
        // every direct child id, finished ones included.
        let wanted = vec![archived.id.clone(), active.id.clone(), done.id.clone()];
        s.reorder_children(&parent.id, &wanted).unwrap();
        let actual: Vec<String> = s
            .list()
            .into_iter()
            .filter(|item| item.parent_id.as_deref() == Some(parent.id.as_str()))
            .map(|item| item.id)
            .collect();
        assert_eq!(actual, wanted);

        // Leaving a finished sibling out is still rejected as a partial order.
        assert_eq!(
            s.reorder_children(&parent.id, &[active.id.clone(), done.id.clone()])
                .unwrap_err(),
            ERR_BAD_ORDER
        );
    }

    #[test]
    fn roots_can_be_reordered_persistently() {
        let dir = TempDir::new("root-reorder");
        let s = store(&dir);
        let dated = s
            .create(TodoInput {
                title: "有截止".into(),
                due_date: Some("2026-12-01".into()),
                ..Default::default()
            })
            .unwrap();
        let later = s.create(input("无截止甲")).unwrap();
        let _other = s.create(input("无截止乙")).unwrap();
        let before: Vec<String> = s.list_active().iter().map(|item| item.id.clone()).collect();
        assert_eq!(before[0], dated.id, "view order puts the dated root first");
        let mut wanted = before.clone();
        wanted.reverse();
        let returned = s.reorder_roots(&wanted).unwrap();
        assert_eq!(
            returned.iter().map(|item| item.id.clone()).collect::<Vec<_>>(),
            wanted
        );
        assert_eq!(
            returned.iter().map(|item| item.sort_order).collect::<Vec<_>>(),
            vec![Some(0), Some(1), Some(2)]
        );
        let listed: Vec<String> = s
            .list_active()
            .into_iter()
            .map(|item| item.id)
            .collect();
        assert_eq!(listed, wanted);
        assert_eq!(
            store(&dir)
                .list_active()
                .into_iter()
                .map(|item| item.id)
                .collect::<Vec<_>>(),
            wanted,
            "manual root order survives a reload"
        );
        assert_eq!(
            s.reorder_roots(&[wanted[0].clone()]).unwrap_err(),
            ERR_BAD_ROOT_ORDER
        );
        assert_eq!(
            s.reorder_roots(&[wanted[0].clone(), wanted[0].clone(), wanted[1].clone()])
                .unwrap_err(),
            ERR_BAD_ROOT_ORDER
        );
        assert_eq!(
            s.reorder_roots(&[wanted[0].clone(), wanted[1].clone(), "t404".into()])
                .unwrap_err(),
            ERR_BAD_ROOT_ORDER
        );
        let kid = child(&s, &later, "子项");
        assert_eq!(
            s.reorder_roots(&[wanted[0].clone(), wanted[1].clone(), kid.id.clone()])
                .unwrap_err(),
            ERR_BAD_ROOT_ORDER
        );
    }

    #[test]
    fn finished_roots_stay_outside_the_manual_order() {
        let dir = TempDir::new("root-reorder-finished");
        let s = store(&dir);
        let a = s.create(input("A")).unwrap();
        let b = s.create(input("B")).unwrap();
        let c = s.create(input("C")).unwrap();
        let wanted = vec![c.id.clone(), a.id.clone(), b.id.clone()];
        s.reorder_roots(&wanted).unwrap();
        // Completing a root clears its manual slot; the completed view stays
        // newest-finish-first and the remaining active roots keep their slots.
        s.set_done(&a.id, true).unwrap();
        assert_eq!(
            s.list_completed()
                .iter()
                .find(|item| item.id == a.id)
                .unwrap()
                .sort_order,
            None
        );
        assert_eq!(
            s.list_active()
                .into_iter()
                .map(|item| item.id)
                .collect::<Vec<_>>(),
            vec![c.id.clone(), b.id.clone()]
        );
        // Mixed full-list sorting keeps active slots first and finished rows
        // after them in view order, without tripping over slot/view cycles.
        assert_eq!(
            s.list()
                .into_iter()
                .filter(|item| item.parent_id.is_none())
                .map(|item| item.id)
                .collect::<Vec<_>>(),
            vec![c.id.clone(), b.id.clone(), a.id.clone()]
        );
        // A finished root is not part of the active top-level order.
        assert_eq!(
            s.reorder_roots(&[b.id.clone(), c.id.clone(), a.id.clone()])
                .unwrap_err(),
            ERR_BAD_ROOT_ORDER
        );
        s.reorder_roots(&[b.id.clone(), c.id.clone()]).unwrap();
        assert_eq!(
            s.list_active()
                .into_iter()
                .map(|item| item.id)
                .collect::<Vec<_>>(),
            vec![b.id.clone(), c.id.clone()]
        );
        // Reopening falls back to the view order after the ordered active rows.
        s.set_done(&a.id, false).unwrap();
        assert_eq!(
            s.list_active()
                .into_iter()
                .map(|item| item.id)
                .collect::<Vec<_>>(),
            vec![b.id.clone(), c.id.clone(), a.id.clone()]
        );
    }

    #[test]
    fn nested_siblings_keep_independent_orders() {
        let dir = TempDir::new("nested-reorder");
        let s = store(&dir);
        let root = s.create(input("根")).unwrap();
        let a = child(&s, &root, "A");
        let b = child(&s, &root, "B");
        let a1 = child(&s, &a, "A1");
        let a2 = child(&s, &a, "A2");
        // Creation prepends, so the stored order is [a2, a1]; reorder to the
        // reverse so the call below is a real change, not a no-op.
        let wanted = vec![a1.id.clone(), a2.id.clone()];
        assert_eq!(s.reorder_children(&a.id, &wanted).unwrap().len(), 2);
        assert_eq!(
            s.reorder_children(&a.id, &[a1.id.clone()]).unwrap_err(),
            ERR_BAD_ORDER,
            "重排只接受该父项下的全部直接子项"
        );
        assert_eq!(
            s.reorder_children("t404", &wanted).unwrap_err(),
            ERR_MISSING_PARENT
        );

        let listed = store(&dir).list();
        let deep: Vec<String> = listed
            .iter()
            .filter(|item| item.parent_id.as_deref() == Some(a.id.as_str()))
            .map(|item| item.id.clone())
            .collect();
        assert_eq!(deep, wanted);
        let top: Vec<String> = listed
            .iter()
            .filter(|item| item.parent_id.as_deref() == Some(root.id.as_str()))
            .map(|item| item.id.clone())
            .collect();
        // New children prepend, so the later-created B now sits above A.
        assert_eq!(top, vec![b.id.clone(), a.id.clone()]);
    }

    #[test]
    fn new_children_are_inserted_at_the_top() {
        let dir = TempDir::new("child-prepend");
        let s = store(&dir);
        let parent = s.create(input("父")).unwrap();
        let a = child(&s, &parent, "A");
        let b = child(&s, &parent, "B");
        let c = child(&s, &parent, "C");
        let order = |items: &[TodoItem], parent_id: &str| -> Vec<String> {
            items
                .iter()
                .filter(|item| item.parent_id.as_deref() == Some(parent_id))
                .map(|item| item.id.clone())
                .collect()
        };
        assert_eq!(
            order(&s.list(), &parent.id),
            vec![c.id.clone(), b.id.clone(), a.id.clone()]
        );
        // The slots stay dense so a later drag reorder starts from a clean list.
        let slots: Vec<Option<usize>> = s
            .list()
            .into_iter()
            .filter(|item| item.parent_id.as_deref() == Some(parent.id.as_str()))
            .map(|item| item.sort_order)
            .collect();
        assert_eq!(slots, vec![Some(0), Some(1), Some(2)]);

        // A user-chosen order survives: the next new child still lands first
        // and the reordered siblings shift down one slot together.
        let wanted = vec![a.id.clone(), b.id.clone(), c.id.clone()];
        s.reorder_children(&parent.id, &wanted).unwrap();
        let d = child(&s, &parent, "D");
        assert_eq!(
            order(&s.list(), &parent.id),
            vec![d.id.clone(), a.id.clone(), b.id.clone(), c.id.clone()]
        );
        // Nested levels prepend independently of their parent's siblings.
        let a1 = child(&s, &a, "A1");
        let a2 = child(&s, &a, "A2");
        assert_eq!(
            order(&s.list(), &a.id),
            vec![a2.id.clone(), a1.id.clone()]
        );
        // And the order survives a reload from disk.
        drop(s);
        let reopened = store(&dir);
        assert_eq!(
            order(&reopened.list(), &parent.id),
            vec![d.id.clone(), a.id.clone(), b.id.clone(), c.id.clone()]
        );
        assert_eq!(order(&reopened.list(), &a.id), vec![a2.id, a1.id]);
    }

    #[test]
    fn reparent_moves_subtree_and_prepends_to_new_parent() {
        let dir = TempDir::new("reparent-move");
        let s = store(&dir);
        let source = s.create(input("来源")).unwrap();
        let target = s.create(input("目标")).unwrap();
        let moved = child(&s, &source, "待移动");
        let grandchild = child(&s, &moved, "孙项");
        let b = child(&s, &target, "B");
        let c = child(&s, &target, "C");
        let order = |items: &[TodoItem], parent_id: &str| -> Vec<String> {
            items
                .iter()
                .filter(|item| item.parent_id.as_deref() == Some(parent_id))
                .map(|item| item.id.clone())
                .collect()
        };
        assert_eq!(order(&s.list(), &target.id), vec![c.id.clone(), b.id.clone()]);

        let updated = s
            .update(
                &moved.id,
                TodoPatch {
                    parent_id: Some(Some(target.id.clone())),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(updated.parent_id.as_deref(), Some(target.id.as_str()));
        assert_eq!(updated.sort_order, Some(0));
        let listed = s.list();
        // The moved row takes slot 0 and the old siblings shift down together.
        assert_eq!(
            order(&listed, &target.id),
            vec![moved.id.clone(), c.id.clone(), b.id.clone()]
        );
        assert!(order(&listed, &source.id).is_empty());
        // The whole subtree travels with it.
        assert_eq!(
            listed
                .iter()
                .find(|item| item.id == grandchild.id)
                .unwrap()
                .parent_id
                .as_deref(),
            Some(moved.id.as_str())
        );
        let slots: Vec<Option<usize>> = listed
            .iter()
            .filter(|item| item.parent_id.as_deref() == Some(target.id.as_str()))
            .map(|item| item.sort_order)
            .collect();
        assert_eq!(slots, vec![Some(0), Some(1), Some(2)]);

        // Updating another field leaves the parent and sibling slots untouched.
        s.update(
            &moved.id,
            TodoPatch {
                title: Some("改名".into()),
                ..Default::default()
            },
        )
        .unwrap();
        let after_title = s.list();
        assert_eq!(
            order(&after_title, &target.id),
            vec![moved.id.clone(), c.id.clone(), b.id.clone()]
        );
        assert_eq!(
            after_title
                .iter()
                .find(|item| item.id == moved.id)
                .unwrap()
                .sort_order,
            Some(0)
        );

        drop(s);
        let reopened = store(&dir);
        let listed = reopened.list();
        assert_eq!(
            order(&listed, &target.id),
            vec![moved.id.clone(), c.id, b.id]
        );
        assert_eq!(
            listed
                .iter()
                .find(|item| item.id == moved.id)
                .unwrap()
                .parent_id
                .as_deref(),
            Some(target.id.as_str())
        );
    }

    #[test]
    fn reparent_to_top_level_clears_parent_and_order() {
        let dir = TempDir::new("reparent-root");
        let s = store(&dir);
        let parent = s.create(input("父")).unwrap();
        let a = child(&s, &parent, "A");
        let b = child(&s, &parent, "B");
        let updated = s
            .update(
                &a.id,
                TodoPatch {
                    parent_id: Some(None),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(updated.parent_id, None);
        assert_eq!(updated.sort_order, None);
        let listed = s.list();
        assert!(listed.iter().any(|item| item.id == a.id && !item.is_child()));
        let remaining: Vec<String> = listed
            .iter()
            .filter(|item| item.parent_id.as_deref() == Some(parent.id.as_str()))
            .map(|item| item.id.clone())
            .collect();
        assert_eq!(remaining, vec![b.id.clone()]);

        // An empty parent string is the same request as an explicit null.
        let b_rooted = s
            .update(
                &b.id,
                TodoPatch {
                    parent_id: Some(Some("  ".into())),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(b_rooted.parent_id, None);
        assert_eq!(b_rooted.sort_order, None);

        // Asking an already top-level row to stay top-level is a no-op.
        let unchanged = s
            .update(
                &parent.id,
                TodoPatch {
                    parent_id: Some(None),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(unchanged.parent_id, None);
        assert_eq!(unchanged.sort_order, None);

        drop(s);
        let reopened = store(&dir);
        assert!(reopened
            .list()
            .iter()
            .filter(|item| item.id == a.id || item.id == b.id)
            .all(|item| !item.is_child() && item.sort_order.is_none()));
    }

    #[test]
    fn reparent_rejects_self_descendant_and_missing_parent() {
        let dir = TempDir::new("reparent-invalid");
        let s = store(&dir);
        let root = s.create(input("根")).unwrap();
        let a = child(&s, &root, "A");
        let a1 = child(&s, &a, "A1");
        let before = s.list();

        assert_eq!(
            s.update(
                &root.id,
                TodoPatch {
                    parent_id: Some(Some(root.id.clone())),
                    ..Default::default()
                },
            )
            .unwrap_err(),
            ERR_PARENT_LOOP
        );
        assert_eq!(
            s.update(
                &root.id,
                TodoPatch {
                    parent_id: Some(Some(a1.id.clone())),
                    ..Default::default()
                },
            )
            .unwrap_err(),
            ERR_PARENT_LOOP
        );
        assert_eq!(
            s.update(
                &a.id,
                TodoPatch {
                    parent_id: Some(Some(a1.id.clone())),
                    ..Default::default()
                },
            )
            .unwrap_err(),
            ERR_PARENT_LOOP
        );
        assert_eq!(
            s.update(
                &a.id,
                TodoPatch {
                    parent_id: Some(Some("missing-parent".into())),
                    ..Default::default()
                },
            )
            .unwrap_err(),
            ERR_MISSING_PARENT
        );
        assert_eq!(s.list(), before);
    }

    #[test]
    fn reparent_counts_the_whole_subtree_against_the_depth_limit() {
        let dir = TempDir::new("reparent-depth");
        let s = store(&dir);
        let target = s.create(input("目标 1")).unwrap();
        let t2 = child(&s, &target, "目标 2");
        let t3 = child(&s, &t2, "目标 3");
        let t4 = child(&s, &t3, "目标 4");
        let moving = s.create(input("待移动")).unwrap();
        let leaf = child(&s, &moving, "叶子");

        // Target parent is at depth 4; the moved subtree is 2 levels tall.
        assert_eq!(
            s.update(
                &moving.id,
                TodoPatch {
                    parent_id: Some(Some(t4.id.clone())),
                    ..Default::default()
                },
            )
            .unwrap_err(),
            ERR_TOO_DEEP
        );
        assert!(s.list().iter().any(|item| item.id == moving.id && !item.is_child()));

        // A leaf fits exactly at the 5th level.
        let placed = s
            .update(
                &leaf.id,
                TodoPatch {
                    parent_id: Some(Some(t4.id.clone())),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(placed.parent_id.as_deref(), Some(t4.id.as_str()));
        let listed = s.list();
        assert_eq!(
            TodoIndex::new(&listed).item_depth(&leaf.id).unwrap(),
            MAX_DEPTH
        );
    }

    #[test]
    fn reparent_respects_the_children_cap() {
        let dir = TempDir::new("reparent-cap");
        let s = store(&dir);
        let parent = s.create(input("父")).unwrap();
        for i in 0..MAX_CHILDREN {
            child(&s, &parent, &format!("子 {i}"));
        }
        let extra = s.create(input("多一个")).unwrap();
        assert_eq!(
            s.update(
                &extra.id,
                TodoPatch {
                    parent_id: Some(Some(parent.id.clone())),
                    ..Default::default()
                },
            )
            .unwrap_err(),
            ERR_TOO_MANY_CHILDREN
        );
        assert!(s.list().iter().any(|item| item.id == extra.id && !item.is_child()));
    }

    #[test]
    fn repeating_task_cannot_become_a_child() {
        let dir = TempDir::new("reparent-repeat");
        let s = store(&dir);
        let parent = s.create(input("父")).unwrap();
        let repeating = s
            .create(TodoInput {
                title: "重复".into(),
                due_date: Some("2026-12-26".into()),
                repeat_rule: Some("daily".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(
            s.update(
                &repeating.id,
                TodoPatch {
                    parent_id: Some(Some(parent.id.clone())),
                    ..Default::default()
                },
            )
            .unwrap_err(),
            ERR_REPEAT_CHILD
        );
        let listed = s.list();
        let stored = listed.iter().find(|item| item.id == repeating.id).unwrap();
        assert_eq!(stored.parent_id, None);
        assert_eq!(stored.sort_order, None);
    }

    #[test]
    fn parent_patch_distinguishes_absent_null_and_value() {
        let absent: TodoPatch = serde_json::from_str(r#"{"title":"x"}"#).unwrap();
        assert_eq!(absent.parent_id, None);
        let cleared: TodoPatch = serde_json::from_str(r#"{"parent_id":null}"#).unwrap();
        assert_eq!(cleared.parent_id, Some(None));
        let moved: TodoPatch = serde_json::from_str(r#"{"parent_id":"p1"}"#).unwrap();
        assert_eq!(moved.parent_id, Some(Some("p1".into())));
    }

    #[test]
    fn legacy_files_keep_their_child_order() {
        let dir = TempDir::new("legacy-child-order");
        let s = store(&dir);
        let parent = s.create(input("父")).unwrap();
        let parent_id = parent.id.clone();
        let a = child(&s, &parent, "A");
        let b = child(&s, &parent, "B");
        let legacy = serde_json::json!({
            "version": 4,
            "items": [
                parent,
                serde_json::json!({ "id": b.id, "title": "B", "done": false, "created_at": "2026-12-10T09:00:00+08:00", "parent_id": parent_id }),
                serde_json::json!({ "id": a.id, "title": "A", "done": false, "created_at": "2026-12-10T09:01:00+08:00", "parent_id": parent_id })
            ]
        });
        fs::write(dir.file(), legacy.to_string()).unwrap();
        let reopened = store(&dir);
        let ids: Vec<String> = reopened.list().iter().filter(|item| item.is_child()).map(|item| item.id.clone()).collect();
        assert_eq!(ids, vec![b.id, a.id]);
    }

    #[test]
    fn finishing_parent_cascades_to_children() {
        let dir = TempDir::new("cascade-down");
        let s = store(&dir);
        let parent = s.create(input("父")).unwrap();
        child(&s, &parent, "子 A");
        child(&s, &parent, "子 B");

        let result = s.set_done(&parent.id, true).unwrap();
        assert!(result.item.done);
        assert_eq!(result.cascaded.len(), 2);
        assert!(s.list().iter().all(|item| item.done));
        assert!(s.list().iter().filter(|item| item.is_child()).all(|item| item.done_at.is_some()));

        let reopened = s.set_done(&parent.id, false).unwrap();
        assert!(!reopened.item.done);
        assert_eq!(reopened.cascaded.len(), 2);
        assert!(s.list().iter().all(|item| !item.done && item.done_at.is_none()));
    }

    #[test]
    fn finishing_last_child_finishes_parent() {
        let dir = TempDir::new("cascade-up");
        let s = store(&dir);
        let parent = s.create(input("父")).unwrap();
        let a = child(&s, &parent, "子 A");
        let b = child(&s, &parent, "子 B");

        let first = s.set_done(&a.id, true).unwrap();
        assert!(first.cascaded.is_empty(), "还有子项未完成，父项不应完成");
        assert!(!s.list().iter().find(|i| i.id == parent.id).unwrap().done);

        let second = s.set_done(&b.id, true).unwrap();
        assert_eq!(second.cascaded.len(), 1);
        assert_eq!(second.cascaded[0].id, parent.id);
        assert!(second.cascaded[0].done);
    }

    #[test]
    fn reopening_one_child_reopens_parent() {
        let dir = TempDir::new("reopen-child");
        let s = store(&dir);
        let parent = s.create(input("父")).unwrap();
        let a = child(&s, &parent, "子 A");
        let b = child(&s, &parent, "子 B");
        s.set_done(&parent.id, true).unwrap();

        let reopened = s.set_done(&a.id, false).unwrap();
        assert!(!reopened.item.done);
        let parent_after = s.list().into_iter().find(|i| i.id == parent.id).unwrap();
        assert!(!parent_after.done, "子项被重新打开时父项必须跟着打开");
        assert!(s.list().iter().find(|i| i.id == b.id).unwrap().done);
    }

    #[test]
    fn manual_parent_waits_for_explicit_completion() {
        let dir = TempDir::new("manual-parent");
        let s = store(&dir);
        let parent = s
            .create(TodoInput {
                title: "父".to_string(),
                manual_complete: true,
                ..Default::default()
            })
            .unwrap();
        assert!(parent.manual_complete);
        let a = child(&s, &parent, "子 A");
        let b = child(&s, &parent, "子 B");

        let first = s.set_done(&a.id, true).unwrap();
        assert!(first.cascaded.is_empty());
        let second = s.set_done(&b.id, true).unwrap();
        assert!(
            second.cascaded.is_empty(),
            "开启手动完成后，最后子项完成也不应自动完成父项"
        );
        let after_children = s.list().into_iter().find(|i| i.id == parent.id).unwrap();
        assert!(!after_children.done);
        assert!(after_children.done_at.is_none());
        assert!(s.list().iter().filter(|i| i.is_child()).all(|i| i.done));

        let explicit = s.set_done(&parent.id, true).unwrap();
        assert!(explicit.item.done);
        assert!(explicit.cascaded.is_empty(), "子项都已完成，显式完成父项不再级联");
        assert!(s.list().iter().find(|i| i.id == parent.id).unwrap().done);

        // 重开任一子项仍会重开已手动完成的父项。
        let reopened = s.set_done(&a.id, false).unwrap();
        assert!(!reopened.item.done);
        assert_eq!(reopened.cascaded.len(), 1);
        assert_eq!(reopened.cascaded[0].id, parent.id);
        assert!(!reopened.cascaded[0].done);
    }

    #[test]
    fn manual_middle_node_blocks_upward_cascade_until_clicked() {
        let dir = TempDir::new("manual-middle");
        let s = store(&dir);
        let root = s.create(input("根")).unwrap();
        let a = child(&s, &root, "A");
        let a1 = child(&s, &a, "A1");
        let b = child(&s, &root, "B");
        s.update(
            &a.id,
            TodoPatch {
                manual_complete: Some(true),
                ..Default::default()
            },
        )
        .unwrap();

        // 孙项完成：A 需手动完成，根也不能被带上。
        let done_a1 = s.set_done(&a1.id, true).unwrap();
        assert!(done_a1.cascaded.is_empty());
        let listed = s.list();
        assert!(!listed.iter().find(|i| i.id == a.id).unwrap().done);
        assert!(!listed.iter().find(|i| i.id == root.id).unwrap().done);

        // 显式完成 A 后，根还差 B；完成 B 才会自动完成根。
        let done_a = s.set_done(&a.id, true).unwrap();
        assert!(done_a.item.done);
        assert!(done_a.cascaded.is_empty());
        let done_b = s.set_done(&b.id, true).unwrap();
        assert_eq!(done_b.cascaded.len(), 1);
        assert_eq!(done_b.cascaded[0].id, root.id);
        assert!(done_b.cascaded[0].done);
    }

    #[test]
    fn clearing_manual_flag_does_not_retroactively_complete_parent() {
        let dir = TempDir::new("manual-toggle");
        let s = store(&dir);
        let parent = s
            .create(TodoInput {
                title: "父".to_string(),
                manual_complete: true,
                ..Default::default()
            })
            .unwrap();
        let a = child(&s, &parent, "子 A");
        s.set_done(&a.id, true).unwrap();
        assert!(!s.list().iter().find(|i| i.id == parent.id).unwrap().done);

        // 关闭开关不会立刻补完成；下一次子项完成时才恢复自动完成。
        let cleared = s
            .update(
                &parent.id,
                TodoPatch {
                    manual_complete: Some(false),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(!cleared.manual_complete);
        assert!(!s.list().iter().find(|i| i.id == parent.id).unwrap().done);

        let b = child(&s, &parent, "子 B");
        let done_b = s.set_done(&b.id, true).unwrap();
        assert!(done_b.cascaded.iter().any(|i| i.id == parent.id && i.done));
    }

    #[test]
    fn manual_repeating_parent_only_schedules_next_when_clicked() {
        let dir = TempDir::new("manual-repeat");
        let s = store(&dir);
        let parent = s
            .create(TodoInput {
                title: "每周清理".to_string(),
                due_date: Some("2026-12-09".to_string()),
                repeat_rule: Some("weekly".to_string()),
                manual_complete: true,
                ..Default::default()
            })
            .unwrap();
        let only = child(&s, &parent, "子项");
        s.set_done(&only.id, true).unwrap();
        assert_eq!(s.list().len(), 2, "父项未手动完成时不应生成下一实例");
        assert!(s
            .list()
            .iter()
            .find(|i| i.id == parent.id)
            .is_some_and(|i| !i.done));

        let done = s.set_done(&parent.id, true).unwrap();
        assert!(done.item.done);
        let items = s.list();
        let next: Vec<_> = items
            .iter()
            .filter(|i| i.id != parent.id && i.title == "每周清理")
            .collect();
        assert_eq!(next.len(), 1);
        assert_eq!(next[0].due_date.as_deref(), Some("2026-12-16"));
        assert!(next[0].manual_complete, "下一实例沿用父项的手动完成设置");
        assert!(!next[0].done);
    }

    #[test]
    fn manual_complete_roundtrips_through_disk_and_import() {
        let dir = TempDir::new("manual-roundtrip");
        let s = store(&dir);
        let parent = s
            .create(TodoInput {
                title: "手动父项".to_string(),
                manual_complete: true,
                ..Default::default()
            })
            .unwrap();
        let exported = s.export_json().unwrap();
        assert!(exported.contains("\"manual_complete\": true"));

        let reloaded = store(&dir);
        assert!(reloaded
            .list()
            .iter()
            .find(|i| i.id == parent.id)
            .unwrap()
            .manual_complete);

        let other_dir = TempDir::new("manual-import");
        let other = store(&other_dir);
        assert_eq!(other.import_json(&exported).unwrap(), 1);
        assert!(other.list()[0].manual_complete);
    }

    #[test]
    fn repeated_toggle_is_idempotent() {
        let dir = TempDir::new("idempotent");
        let s = store(&dir);
        let parent = s.create(input("父")).unwrap();
        child(&s, &parent, "子");
        let first = s.set_done(&parent.id, true).unwrap();
        let again = s.set_done(&parent.id, true).unwrap();
        assert!(again.cascaded.is_empty());
        assert_eq!(again.item.done_at, first.item.done_at, "重复设置不得刷新完成时间");
    }

    #[test]
    fn deleting_parent_removes_children() {
        let dir = TempDir::new("delete-parent");
        let s = store(&dir);
        let parent = s.create(input("父")).unwrap();
        child(&s, &parent, "子 A");
        child(&s, &parent, "子 B");
        assert_eq!(s.delete(&parent.id).unwrap(), 3);
        assert!(s.list().is_empty());
        assert_eq!(s.delete(&parent.id).unwrap_err(), ERR_MISSING_ID);
    }

    #[test]
    fn deleting_a_middle_node_removes_its_whole_subtree() {
        let dir = TempDir::new("nested-delete");
        let s = store(&dir);
        let root = s.create(input("根")).unwrap();
        let a = child(&s, &root, "A");
        let a1 = child(&s, &a, "A1");
        let a1a = child(&s, &a1, "A1a");
        let b = child(&s, &root, "B");

        assert_eq!(s.delete(&a.id).unwrap(), 3, "A 以及 A1、A1a 都应被删掉");
        let left = s.list();
        assert_eq!(left.len(), 2);
        assert!(left.iter().any(|item| item.id == root.id));
        assert!(left.iter().any(|item| item.id == b.id));
        assert!(left
            .iter()
            .all(|item| item.id != a.id && item.id != a1.id && item.id != a1a.id));
        assert_eq!(s.delete(&root.id).unwrap(), 2);
        assert!(s.list().is_empty());
    }

    #[test]
    fn nested_completion_cascades_down_and_up_the_whole_chain() {
        let dir = TempDir::new("nested-cascade");
        let s = store(&dir);
        let root = s.create(input("根")).unwrap();
        let a = child(&s, &root, "A");
        let a1 = child(&s, &a, "A1");
        let a2 = child(&s, &a, "A2");
        let b = child(&s, &root, "B");

        let done_a = s.set_done(&a.id, true).unwrap();
        assert!(done_a.item.done);
        assert_eq!(done_a.cascaded.len(), 2, "完成中间节点要带上全部孙项");
        assert!(s.list().iter().find(|i| i.id == a1.id).unwrap().done);
        assert!(s.list().iter().find(|i| i.id == a2.id).unwrap().done);
        assert!(
            !s.list().iter().find(|i| i.id == root.id).unwrap().done,
            "B 未完成，根节点不应完成"
        );
        assert!(!s.list().iter().find(|i| i.id == b.id).unwrap().done);

        let done_b = s.set_done(&b.id, true).unwrap();
        assert_eq!(done_b.cascaded.len(), 1);
        assert_eq!(done_b.cascaded[0].id, root.id);
        assert!(s.list().iter().all(|item| item.done));

        let reopened = s.set_done(&root.id, false).unwrap();
        assert!(!reopened.item.done);
        assert_eq!(reopened.cascaded.len(), 4, "重开根节点要打开整棵子树");
        assert!(s
            .list()
            .iter()
            .all(|item| !item.done && item.done_at.is_none()));
    }

    #[test]
    fn reopening_a_deep_child_reopens_its_ancestors() {
        let dir = TempDir::new("nested-reopen");
        let s = store(&dir);
        let root = s.create(input("根")).unwrap();
        let a = child(&s, &root, "A");
        let a1 = child(&s, &a, "A1");
        let a2 = child(&s, &a, "A2");
        let b = child(&s, &root, "B");
        s.set_done(&root.id, true).unwrap();

        let reopened = s.set_done(&a1.id, false).unwrap();
        assert!(!reopened.item.done);
        assert_eq!(reopened.cascaded.len(), 2, "A 和根节点都要重新打开");
        let listed = s.list();
        assert!(!listed.iter().find(|i| i.id == a.id).unwrap().done);
        assert!(!listed.iter().find(|i| i.id == root.id).unwrap().done);
        assert!(listed.iter().find(|i| i.id == a2.id).unwrap().done);
        assert!(listed.iter().find(|i| i.id == b.id).unwrap().done);

        // Reopening the middle node opens its whole subtree too.
        let mid = s.set_done(&a.id, false).unwrap();
        assert!(mid.cascaded.iter().any(|item| item.id == a2.id && !item.done));
        let listed = s.list();
        assert!(listed
            .iter()
            .filter(|item| item.id == a.id || item.id == a1.id || item.id == a2.id)
            .all(|item| !item.done));
        assert!(listed.iter().find(|item| item.id == b.id).unwrap().done);
    }

    #[test]
    fn clear_done_removes_nested_done_rows() {
        let dir = TempDir::new("nested-clear-done");
        let s = store(&dir);
        let root = s.create(input("根")).unwrap();
        let a = child(&s, &root, "A");
        child(&s, &a, "A1");
        child(&s, &root, "B");
        s.set_done(&a.id, true).unwrap();
        assert_eq!(s.clear_done().unwrap(), 2, "A 与 A1 一起清掉，根和 B 留下");
        let left = s.list();
        assert_eq!(left.len(), 2);
        assert!(left.iter().all(|item| !item.done));
    }

    #[test]
    fn clear_done_removes_children_too() {
        let dir = TempDir::new("clear-done");
        let s = store(&dir);
        let parent = s.create(input("父")).unwrap();
        let a = child(&s, &parent, "子 A");
        child(&s, &parent, "子 B");
        s.set_done(&a.id, false).unwrap();
        s.set_done(&parent.id, true).unwrap();
        assert_eq!(s.clear_done().unwrap(), 3, "父项及其子项都已完成，应一起清掉");
        assert!(s.list().is_empty());

        // A parent with one finished and one open child stays: only the
        // finished child row goes. (Finishing the *only* child would cascade
        // the parent closed, which is the case covered above.)
        let keep = s.create(input("留下")).unwrap();
        let done_kid = child(&s, &keep, "已完成子项");
        child(&s, &keep, "未完成子项");
        s.set_done(&done_kid.id, true).unwrap();
        assert_eq!(s.clear_done().unwrap(), 1);
        let left = s.list();
        assert_eq!(left.len(), 2, "未完成的父项与其未完成子项必须留下");
        assert!(left.iter().any(|i| i.id == keep.id && !i.done));
    }

    #[test]
    fn clear_done_with_snapshot_counts_done_children_too() {
        let dir = TempDir::new("clear-snapshot-count");
        let s = store(&dir);
        let parent = s.create(input("父")).unwrap();
        let done_child = child(&s, &parent, "已完成子项");
        child(&s, &parent, "未完成子项");
        s.set_done(&done_child.id, true).unwrap();
        assert_eq!(s.clear_done_with_snapshot().unwrap(), 1);
        let left = s.list();
        assert_eq!(left.len(), 2);
        assert!(left.iter().any(|i| i.id == parent.id && !i.done));
        assert!(left.iter().all(|i| i.id != done_child.id));
    }

    #[test]
    fn clear_done_with_snapshot_is_a_noop_when_nothing_is_done() {
        let dir = TempDir::new("clear-snapshot-zero");
        let s = store(&dir);
        s.create(input("未完成")).unwrap();
        let live_before = fs::read(dir.file()).unwrap();
        let rx = s.subscribe();
        let snapshot = dir.0.join("todos.json.import-snapshot");
        let tmp = dir.0.join("todos.json.import-snapshot.tmp");

        assert_eq!(s.clear_done_with_snapshot().unwrap(), 0);
        assert!(!snapshot.exists());
        assert!(!tmp.exists());
        assert_eq!(fs::read(dir.file()).unwrap(), live_before);
        assert!(!rx.has_changed().unwrap());
    }

    #[test]
    fn clear_done_snapshot_is_exact_and_restore_is_idempotent() {
        let dir = TempDir::new("clear-snapshot-restore");
        let s = store(&dir);
        let keep = s.create(input("未完成")).unwrap();
        let done = s.create(input("已完成")).unwrap();
        s.set_done(&done.id, true).unwrap();
        let before = s.list();
        let before_bytes = fs::read(dir.file()).unwrap();
        let snapshot = dir.0.join("todos.json.import-snapshot");

        assert_eq!(s.clear_done_with_snapshot().unwrap(), 1);
        assert_eq!(fs::read(&snapshot).unwrap(), before_bytes);
        assert_eq!(s.list().len(), 1);
        assert!(s.list().iter().all(|i| i.id != done.id));

        assert_eq!(s.restore_todos_snapshot().unwrap(), 2);
        assert_eq!(s.list(), before);
        let restored_bytes = fs::read(dir.file()).unwrap();
        assert_eq!(fs::read(&snapshot).unwrap(), restored_bytes);
        assert_eq!(s.restore_todos_snapshot().unwrap(), 2);
        assert_eq!(s.list(), before);
        assert_eq!(fs::read(dir.file()).unwrap(), restored_bytes);
        assert!(s.list().iter().any(|i| i.id == keep.id));
    }

    #[test]
    fn clear_done_snapshot_failure_aborts_the_clear() {
        let dir = TempDir::new("clear-snapshot-failure");
        let s = store(&dir);
        s.create(input("未完成")).unwrap();
        let done = s.create(input("已完成")).unwrap();
        s.set_done(&done.id, true).unwrap();
        let before = s.list();
        let before_bytes = fs::read(dir.file()).unwrap();
        let rx = s.subscribe();
        // A directory at the snapshot destination makes the atomic rename fail
        // on every platform without relying on permissions or ACL tricks.
        fs::create_dir(dir.0.join("todos.json.import-snapshot")).unwrap();

        assert!(s.clear_done_with_snapshot().is_err());
        assert_eq!(s.list(), before);
        assert_eq!(fs::read(dir.file()).unwrap(), before_bytes);
        assert!(!rx.has_changed().unwrap());
    }

    #[test]
    fn progress_can_be_added_and_removed() {
        let dir = TempDir::new("progress");
        let s = store(&dir);
        let item = s.create(input("带进展")).unwrap();
        let with_one = s.add_progress(&item.id, "  写完一半  ").unwrap();
        assert_eq!(with_one.progress.len(), 1);
        assert_eq!(with_one.progress[0].text, "写完一半");
        assert!(!with_one.progress[0].at.is_empty());
        s.add_progress(&item.id, "补了测试").unwrap();

        assert_eq!(s.add_progress(&item.id, "   ").unwrap_err(), ERR_EMPTY_PROGRESS);
        let long = "进".repeat(MAX_PROGRESS_CHARS + 1);
        assert_eq!(s.add_progress(&item.id, &long).unwrap_err(), ERR_PROGRESS_TOO_LONG);

        let after_delete = s.delete_progress(&item.id, 0).unwrap();
        assert_eq!(after_delete.progress.len(), 1);
        assert_eq!(after_delete.progress[0].text, "补了测试");
        assert_eq!(s.delete_progress(&item.id, 5).unwrap_err(), ERR_MISSING_PROGRESS);
    }

    #[test]
    fn list_is_sorted_due_then_priority_then_done() {
        let dir = TempDir::new("sort");
        let s = store(&dir);
        let undated = s.create(input("无期")).unwrap();
        let later = s
            .create(TodoInput { due_date: Some("2026-12-20".into()), ..input("晚") })
            .unwrap();
        let soon_high = s
            .create(TodoInput { due_date: Some("2026-12-10".into()), priority: 3, ..input("近期高") })
            .unwrap();
        let soon_low = s
            .create(TodoInput { due_date: Some("2026-12-10".into()), priority: 1, ..input("近期低") })
            .unwrap();
        s.set_done(&later.id, true).unwrap();

        let ids: Vec<String> = s.list().into_iter().map(|i| i.id).collect();
        assert_eq!(
            ids,
            vec![soon_high.id, soon_low.id, undated.id, later.id],
            "未完成按截止日期升序（无期垫底）、同期按优先级降序；已完成在后"
        );
    }

    #[test]
    fn done_items_sort_newest_first() {
        let dir = TempDir::new("sort-done");
        let s = store(&dir);
        let a = s.create(input("a")).unwrap();
        let b = s.create(input("b")).unwrap();
        s.set_done(&a.id, true).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        s.set_done(&b.id, true).unwrap();
        let ids: Vec<String> = s.list().iter().map(|i| i.id.clone()).collect();
        assert_eq!(ids, vec![b.id, a.id], "最近完成的排在最前");
    }

    #[test]
    fn disk_order_matches_list_order() {
        let dir = TempDir::new("disk-order");
        let s = store(&dir);
        for (title, due) in [("c", None), ("a", Some("2026-12-11")), ("b", Some("2026-12-10"))] {
            s.create(TodoInput { due_date: due.map(str::to_string), ..input(title) })
                .unwrap();
        }
        let memory: Vec<String> = s.list().into_iter().map(|i| i.title).collect();
        let reloaded: Vec<String> = store(&dir).list().into_iter().map(|i| i.title).collect();
        assert_eq!(memory, reloaded);
        assert_eq!(memory, vec!["b".to_string(), "a".to_string(), "c".to_string()]);
    }

    #[test]
    fn sort_items_puts_children_under_their_parent_even_when_view_order_differs() {
        let mut a = row("a", "子 A", Some("p1"));
        a.sort_order = Some(0);
        a.created_at = "2026-12-14T09:28:54+08:00".into();
        a.done = true;
        a.done_at = Some("2026-12-26T17:49:00+08:00".into());
        let mut b = row("b", "子 B", Some("p1"));
        b.sort_order = Some(1);
        b.due_date = Some("2026-12-23".into());
        b.created_at = "2026-12-14T16:50:03+08:00".into();
        let mut c = row("c", "子 C", Some("p2"));
        c.sort_order = Some(0);
        c.created_at = "2026-12-11T08:54:45+08:00".into();
        let mut p1 = row("p1", "父一", None);
        p1.created_at = "2026-12-14T09:00:00+08:00".into();
        let mut p2 = row("p2", "父二", None);
        p2.created_at = "2026-12-11T08:00:00+08:00".into();
        // Same-parent siblings follow sort_order even when their view order is
        // the opposite; roots follow the view order; each parent sits directly
        // before its children.
        let mut items = vec![a, b, c, p1, p2];
        sort_items(&mut items);
        let ids: Vec<&str> = items.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids, vec!["p2", "c", "p1", "a", "b"]);
    }

    #[test]
    fn sort_items_keeps_partial_slices_and_parent_loops_deterministic() {
        let mut orphan = row("o", "孤儿子项", Some("gone"));
        orphan.due_date = Some("2026-12-10".into());
        let mut root = row("r", "顶层", None);
        root.created_at = "2026-12-12T09:00:00+08:00".into();
        let mut a = row("a", "环 A", Some("b"));
        a.sort_order = Some(0);
        let mut b = row("b", "环 B", Some("a"));
        b.sort_order = Some(0);
        let mut items = vec![orphan, root, a, b];
        sort_items(&mut items);
        let ids: Vec<&str> = items.iter().map(|item| item.id.as_str()).collect();
        // A parent missing from a filtered slice behaves like a root in view
        // order, and a parent loop still emits every row exactly once.
        assert_eq!(ids, vec!["o", "r", "a", "b"]);
    }

    #[test]
    fn completing_a_child_does_not_panic_when_sibling_and_view_order_conflict() {
        // Mirrors the reported crash: several parents whose children are ordered
        // by sort_order while their due dates (and the children of other
        // parents) put them in a different view order. Completing a child used
        // to feed a cyclic comparator to Rust's sort, which panicked with
        // "comparison function does not correctly implement a total order" and
        // aborted the app.
        let dir = TempDir::new("toggle-conflict-order");
        let s = store(&dir);
        fn add(
            items: &mut Vec<TodoItem>,
            id: &str,
            parent: Option<&str>,
            order: Option<usize>,
            created: &str,
        ) {
            let mut item = row(id, id, parent);
            item.sort_order = order;
            item.created_at = created.into();
            items.push(item);
        }
        let mut items: Vec<TodoItem> = Vec::new();
        add(&mut items, "p1", None, None, "2026-12-14T09:00:00+08:00");
        add(&mut items, "a", Some("p1"), Some(0), "2026-12-14T09:28:54+08:00");
        add(&mut items, "b", Some("p1"), Some(1), "2026-12-14T16:50:03+08:00");
        items.iter_mut().find(|item| item.id == "b").unwrap().due_date = Some("2026-12-23".into());
        add(&mut items, "p1c", Some("p1"), Some(2), "2026-12-16T14:47:39+08:00");
        add(&mut items, "p1d", Some("p1"), Some(3), "2026-12-16T14:47:52+08:00");
        add(&mut items, "p1e", Some("p1"), Some(4), "2026-12-21T11:21:04+08:00");
        add(&mut items, "p1f", Some("p1"), Some(5), "2026-12-21T11:21:08+08:00");
        add(&mut items, "p2", None, None, "2026-12-11T08:00:00+08:00");
        add(&mut items, "c", Some("p2"), Some(0), "2026-12-11T08:54:45+08:00");
        add(&mut items, "p2b", Some("p2"), Some(1), "2026-12-11T08:54:49+08:00");
        add(&mut items, "p2c", Some("p2"), Some(2), "2026-12-11T08:56:41+08:00");
        add(&mut items, "p2d", Some("p2"), Some(3), "2026-12-11T09:04:21+08:00");
        for r in 3..=6 {
            let parent = format!("p{r}");
            add(&mut items, &parent, None, None, &format!("2026-12-1{r}T08:00:00+08:00"));
            for k in 0..3 {
                let id = format!("p{r}c{k}");
                add(
                    &mut items,
                    &id,
                    Some(&parent),
                    Some(k),
                    &format!("2026-12-1{r}T0{}:00:00+08:00", k + 1),
                );
                if k == 1 {
                    let done = items.iter_mut().find(|item| item.id == id).unwrap();
                    done.done = true;
                    done.done_at = Some(format!("2026-12-2{r}T10:00:00+08:00"));
                }
            }
        }
        let payload =
            serde_json::json!({ "version": TODO_SCHEMA_VERSION, "items": &items }).to_string();
        assert_eq!(s.import_json(&payload).unwrap(), items.len());
        assert_eq!(s.list().len(), items.len());

        let result = s.set_done("a", true).unwrap();
        assert!(result.item.done);
        let listed = s.list();
        let ids: Vec<&str> = listed.iter().map(|item| item.id.as_str()).collect();
        let root_ids: Vec<&str> = listed
            .iter()
            .filter(|item| item.parent_id.is_none())
            .map(|item| item.id.as_str())
            .collect();
        assert_eq!(
            root_ids,
            vec!["p2", "p3", "p4", "p1", "p5", "p6"],
            "顶层仍按视图顺序"
        );
        let expected_groups: [(&str, Vec<&str>); 6] = [
            ("p1", vec!["a", "b", "p1c", "p1d", "p1e", "p1f"]),
            ("p2", vec!["c", "p2b", "p2c", "p2d"]),
            ("p3", vec!["p3c0", "p3c1", "p3c2"]),
            ("p4", vec!["p4c0", "p4c1", "p4c2"]),
            ("p5", vec!["p5c0", "p5c1", "p5c2"]),
            ("p6", vec!["p6c0", "p6c1", "p6c2"]),
        ];
        for (parent, children) in expected_groups {
            let start = ids.iter().position(|id| *id == parent).unwrap();
            assert_eq!(
                &ids[start + 1..start + 1 + children.len()],
                children.as_slice(),
                "子项紧跟父项并按保存顺序排列: {parent}"
            );
        }

        let active = s.list_active();
        let completed = s.list_completed();
        assert!(active.iter().all(|item| !item.done && !item.archived));
        assert!(completed.iter().all(|item| item.done && !item.archived));
        assert_eq!(active.len() + completed.len(), items.len());
        assert!(s.list_archived().is_empty());
        let active_p1: Vec<&str> = active
            .iter()
            .filter(|item| item.parent_id.as_deref() == Some("p1"))
            .map(|item| item.id.as_str())
            .collect();
        assert_eq!(
            active_p1,
            vec!["b", "p1c", "p1d", "p1e", "p1f"],
            "过滤掉已完成子项后其余兄弟顺序不变"
        );
        assert_eq!(completed.iter().filter(|item| item.id == "a").count(), 1);
        let reloaded: Vec<String> = store(&dir).list().into_iter().map(|item| item.id).collect();
        assert_eq!(
            reloaded,
            ids.iter().map(|id| id.to_string()).collect::<Vec<_>>(),
            "写回磁盘的顺序与列表一致"
        );
    }

    #[test]
    fn reload_round_trips_every_field() {
        let dir = TempDir::new("round-trip");
        let s = store(&dir);
        let parent = s
            .create(TodoInput {
                title: "父".into(),
                notes: Some("备注内容".into()),
                due_date: Some("2026-12-10".into()),
                due_time: Some("18:30".into()),
                priority: 2,
                tags: vec!["工作".into()],
                ..Default::default()
            })
            .unwrap();
        let kid = child(&s, &parent, "子");
        s.add_progress(&parent.id, "一条进展").unwrap();
        s.set_done(&kid.id, true).unwrap();

        let items = store(&dir).list();
        let parent_after = items.iter().find(|i| i.id == parent.id).unwrap();
        assert_eq!(parent_after.notes, "备注内容");
        assert_eq!(parent_after.due_date.as_deref(), Some("2026-12-10"));
        assert_eq!(parent_after.due_time.as_deref(), Some("18:30:00"));
        assert_eq!(parent_after.priority, 2);
        assert_eq!(parent_after.tags, vec!["工作".to_string()]);
        assert_eq!(parent_after.progress.len(), 1);
        assert!(parent_after.done, "最后一个子项完成后父项也应完成");
        let kid_after = items.iter().find(|i| i.id == kid.id).unwrap();
        assert_eq!(kid_after.parent_id.as_deref(), Some(parent.id.as_str()));
        assert!(kid_after.done);
    }

    #[test]
    fn v1_file_is_migrated_without_loss() {
        let dir = TempDir::new("migrate-v1");
        fs::write(
            dir.file(),
            r#"{"version":1,"items":[{"id":"t1-1","title":"旧待办","done":false,"created_at":"2026-12-01T09:00:00+08:00","done_at":null}]}"#,
        )
        .unwrap();
        let s = store(&dir);
        let items = s.list();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "旧待办");
        assert_eq!(items[0].notes, "");
        assert_eq!(items[0].priority, 0);
        assert!(items[0].due_date.is_none());
        assert!(items[0].tags.is_empty());
        assert!(items[0].parent_id.is_none());
        assert!(!items[0].manual_complete, "旧文件缺少新字段时默认不手动完成");
        assert!(items[0].progress.is_empty());

        s.create(input("新待办")).unwrap();
        assert!(fs::read_to_string(dir.file())
            .unwrap()
            .contains(&format!("\"version\":{TODO_SCHEMA_VERSION}")));
    }

    #[test]
    fn newer_schema_version_is_left_untouched() {
        let dir = TempDir::new("future-version");
        let original = r#"{"version":10,"items":[{"id":"t1-1","title":"未来","done":false,"created_at":"2026-12-01T09:00:00+08:00"}]}"#;
        fs::write(dir.file(), original).unwrap();
        let s = store(&dir);
        assert!(s.list().is_empty());
        assert_eq!(fs::read_to_string(dir.file()).unwrap(), original);
        assert!(!dir.0.join("todos.json.bad").exists(), "不能把未来版本当作损坏文件");
    }

    #[test]
    fn per_task_lead_keeps_its_seconds_across_restarts() {
        let dir = TempDir::new("lead-seconds");
        let item = store(&dir)
            .create(TodoInput {
                title: "半小时前提醒".to_string(),
                reminder_lead_seconds: Some(1800),
                ..Default::default()
            })
            .unwrap();
        // 3.4.0 multiplied by 60 on every load (30 min -> 30 h -> 1800 h), and
        // the next unrelated save made the wrong value permanent.
        for _ in 0..3 {
            let s = store(&dir);
            assert_eq!(s.list()[0].reminder_lead_seconds, Some(1800));
            s.set_done(&item.id, true).unwrap();
            s.set_done(&item.id, false).unwrap();
        }
        let s = store(&dir);
        assert_eq!(s.list()[0].reminder_lead_seconds, Some(1800));
    }

    #[test]
    fn leads_multiplied_by_an_earlier_build_are_repaired() {
        let dir = TempDir::new("lead-repair");
        let lead = |id: &str, seconds: u32| {
            format!(
                r#"{{"id":"{id}","title":"{id}","done":false,"created_at":"2026-12-01T09:00:00+08:00","reminder_lead_seconds":{seconds}}}"#
            )
        };
        fs::write(
            dir.file(),
            format!(
                r#"{{"version":4,"items":[{},{},{},{}]}}"#,
                lead("once", 108_000),
                lead("twice", 6_480_000),
                lead("ambiguous", 36_000),
                lead("plain", 1800)
            ),
        )
        .unwrap();
        let s = store(&dir);
        let lead_of = |id: &str| {
            s.list()
                .into_iter()
                .find(|i| i.id == id)
                .unwrap()
                .reminder_lead_seconds
        };
        // Out of range: undo the multiplication until the value fits again.
        assert_eq!(lead_of("once"), Some(1800));
        assert_eq!(lead_of("twice"), Some(1800));
        // In range: a 60x error cannot be told from a deliberate choice.
        assert_eq!(lead_of("ambiguous"), Some(36_000));
        assert_eq!(lead_of("plain"), Some(1800));
    }

    #[test]
    fn exported_list_can_be_imported_back() {
        let dir = TempDir::new("export-import");
        let s = store(&dir);
        s.create(TodoInput {
            title: "导出再导入".to_string(),
            reminder_lead_seconds: Some(900),
            ..Default::default()
        })
        .unwrap();
        let exported = s.export_json().unwrap();
        assert!(exported.contains(&format!("\"version\": {TODO_SCHEMA_VERSION}")));
        s.clear_done().unwrap();
        s.create(input("会被替换")).unwrap();
        // 3.4.0 exported "version": 5 while import rejected anything above 4.
        assert_eq!(s.import_json(&exported).unwrap(), 1);
        let items = s.list();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "导出再导入");
        assert_eq!(items[0].reminder_lead_seconds, Some(900));
    }

    #[test]
    fn import_accepts_the_version_stamp_3_4_0_exported() {
        let dir = TempDir::new("import-v5");
        let s = store(&dir);
        let text = r#"{"version":5,"items":[{"id":"t1-1","title":"旧导出","done":false,"created_at":"2026-12-01T09:00:00+08:00"}]}"#;
        assert_eq!(s.import_json(text).unwrap(), 1);
        assert_eq!(s.list()[0].title, "旧导出");
        assert!(s
            .import_json(&format!(
                r#"{{"version":{},"items":[]}}"#,
                TODO_SCHEMA_VERSION + 1
            ))
            .is_err());
        assert!(s.import_json(r#"{"version":0,"items":[]}"#).is_err());
    }

    #[test]
    fn subscribers_are_notified_only_by_committed_mutations() {
        let dir = TempDir::new("subscribe");
        let s = store(&dir);
        let rx = s.subscribe();
        assert!(!rx.has_changed().unwrap(), "空闲列表不应唤醒订阅者");
        let item = s.create(input("新建")).unwrap();
        assert!(rx.has_changed().unwrap());
        let rx = s.subscribe();
        // A rejected mutation changes nothing and must stay silent.
        assert!(s.update("missing", TodoPatch::default()).is_err());
        assert!(!rx.has_changed().unwrap());
        s.set_done(&item.id, true).unwrap();
        assert!(rx.has_changed().unwrap());
    }

    #[test]
    fn broken_json_does_not_panic_and_is_moved_aside() {
        let dir = TempDir::new("broken-json");
        fs::write(dir.file(), "{not json at all").unwrap();
        let s = store(&dir);
        assert!(s.list().is_empty());
        assert!(dir.0.join("todos.json.bad").is_file());
        assert!(s.create(input("还能用")).is_ok());
    }

    #[test]
    fn missing_id_is_reported_for_every_mutation() {
        let dir = TempDir::new("missing-id");
        let s = store(&dir);
        assert_eq!(s.set_done("t404", true).unwrap_err(), ERR_MISSING_ID);
        assert_eq!(s.delete("t404").unwrap_err(), ERR_MISSING_ID);
        assert_eq!(s.add_progress("t404", "x").unwrap_err(), ERR_MISSING_ID);
        assert_eq!(s.delete_progress("t404", 0).unwrap_err(), ERR_MISSING_ID);
        assert_eq!(s.update("t404", TodoPatch::default()).unwrap_err(), ERR_MISSING_ID);
    }

    #[test]
    fn update_progress_edits_text_keeps_time() {
        let dir = TempDir::new("progress-edit");
        let s = store(&dir);
        let item = s.create(input("a")).unwrap();
        s.add_progress(&item.id, "old").unwrap();
        let before = s.list().into_iter().find(|i| i.id == item.id).unwrap();
        let at = before.progress[0].at.clone();
        let after = s.update_progress(&item.id, 0, "  new text  ").unwrap();
        assert_eq!(after.progress[0].text, "new text");
        assert_eq!(after.progress[0].at, at, "修改进展不应改时间戳");
        assert_eq!(
            s.update_progress(&item.id, 0, "   ").unwrap_err(),
            ERR_EMPTY_PROGRESS
        );
        assert_eq!(
            s.update_progress(&item.id, 9, "x").unwrap_err(),
            ERR_MISSING_PROGRESS
        );
    }

    #[test]
    fn future_version_file_survives_every_mutation_path() {
        let dir = TempDir::new("future-version-write");
        let original = r#"{"version":10,"items":[{"id":"t1-1","title":"未来","done":false,"created_at":"2026-12-01T09:00:00+08:00"}]}"#;
        fs::write(dir.file(), original).unwrap();
        let s = store(&dir);
        assert!(s.list().is_empty());
        assert_eq!(s.create(input("新待办")).unwrap_err(), ERR_READ_ONLY);
        assert_eq!(
            s.update("t1-1", TodoPatch::default()).unwrap_err(),
            ERR_READ_ONLY
        );
        assert_eq!(s.set_done("t1-1", true).unwrap_err(), ERR_READ_ONLY);
        assert_eq!(s.delete("t1-1").unwrap_err(), ERR_READ_ONLY);
        assert_eq!(
            s.import_json_with_snapshot(original).unwrap_err(),
            "待办文件版本不支持"
        );
        assert_eq!(fs::read_to_string(dir.file()).unwrap(), original);
        // Reading/exporting the (empty) in-memory view stays available so the
        // user can still inspect state and import a replacement through the UI.
        s.export_json().unwrap();
        assert_eq!(fs::read_to_string(dir.file()).unwrap(), original);
    }

    #[test]
    fn future_version_file_recovers_after_explicit_import() {
        let dir = TempDir::new("future-version-import");
        let original = r#"{"version":10,"items":[{"id":"t1-1","title":"未来","done":false,"created_at":"2026-12-01T09:00:00+08:00"}]}"#;
        fs::write(dir.file(), original).unwrap();
        let s = store(&dir);
        // A rejected import must not release the lock.
        assert_eq!(
            s.import_json_with_snapshot(original).unwrap_err(),
            "待办文件版本不支持"
        );
        assert_eq!(
            s.import_json_with_snapshot(r#"{"version":6,"items":[]}"#)
                .unwrap(),
            0
        );
        assert_eq!(s.create(input("新待办")).unwrap().title, "新待办");
        assert!(fs::read_to_string(dir.file()).unwrap().contains("新待办"));
    }

    #[test]
    fn corrupt_file_that_cannot_be_quarantined_stays_read_only() {
        let dir = TempDir::new("corrupt-unmoved");
        // A directory at todos.json makes reads and renames both fail on Windows.
        fs::create_dir(dir.file()).unwrap();
        let s = store(&dir);
        assert_eq!(s.create(input("新待办")).unwrap_err(), ERR_READ_ONLY);
    }

    #[test]
    fn load_health_exposes_read_only_and_quarantine() {
        // A newer schema stays read-only with a diagnostic and is untouched.
        let future = TempDir::new("health-future");
        let original = r#"{"version":10,"items":[{"id":"t1-1","title":"未来","done":false,"created_at":"2026-12-01T09:00:00+08:00"}]}"#;
        fs::write(future.file(), original).unwrap();
        let s = store(&future);
        let health = s.health();
        assert_eq!(health.path, future.file().display().to_string());
        assert!(health.read_only);
        assert!(health
            .load_error
            .as_deref()
            .is_some_and(|error| error.contains("版本 10") && error.contains("不受支持")));
        assert_eq!(health.quarantined_to, None);
        assert_eq!(fs::read_to_string(future.file()).unwrap(), original);
        // An explicit import with its recovery snapshot clears the lock and
        // every diagnostic field.
        assert_eq!(
            s.import_json_with_snapshot(&format!(
                r#"{{"version":{},"items":[]}}"#,
                TODO_SCHEMA_VERSION
            ))
            .unwrap(),
            0
        );
        let healed = s.health();
        assert!(!healed.read_only);
        assert_eq!(healed.load_error, None);
        assert_eq!(healed.quarantined_to, None);

        // A snapshot restore clears the same fields.
        let restore = TempDir::new("health-restore");
        fs::write(
            restore.0.join("todos.json.import-snapshot"),
            r#"{"version":9,"items":[]}"#,
        )
        .unwrap();
        fs::write(restore.file(), original).unwrap();
        let s = store(&restore);
        assert!(s.health().read_only);
        assert_eq!(s.restore_todos_snapshot().unwrap(), 0);
        let healed = s.health();
        assert!(!healed.read_only);
        assert_eq!(healed.load_error, None);
        assert_eq!(healed.quarantined_to, None);

        // Corrupt JSON is moved to `.bad`; health points at the preserved bytes.
        let corrupt = TempDir::new("health-corrupt");
        let bad_bytes = "{not json";
        fs::write(corrupt.file(), bad_bytes).unwrap();
        let s = store(&corrupt);
        let health = s.health();
        assert!(!health.read_only);
        assert!(health
            .load_error
            .as_deref()
            .is_some_and(|error| error.contains("无法解析")));
        let bad = corrupt.0.join("todos.json.bad");
        let expected = bad.display().to_string();
        assert_eq!(health.quarantined_to.as_deref(), Some(expected.as_str()));
        assert_eq!(fs::read_to_string(&bad).unwrap(), bad_bytes);
        assert!(!corrupt.file().exists());
        // Once the corrupt file is gone, a fresh load is healthy.
        let healthy = store(&corrupt).health();
        assert!(!healthy.read_only);
        assert_eq!(healthy.load_error, None);
        assert_eq!(healthy.quarantined_to, None);

        // A rename that fails (existing `.bad` directory) leaves the original
        // bytes in place and the store read-only without claiming quarantine.
        let locked = TempDir::new("health-locked-rename");
        fs::write(locked.file(), bad_bytes).unwrap();
        fs::create_dir(locked.0.join("todos.json.bad")).unwrap();
        let s = store(&locked);
        let health = s.health();
        assert!(health.read_only);
        assert!(health
            .load_error
            .as_deref()
            .is_some_and(|error| error.contains("无法改名保留")));
        assert_eq!(health.quarantined_to, None);
        assert_eq!(fs::read_to_string(locked.file()).unwrap(), bad_bytes);

        // An unreadable path is read-only with no quarantine target.
        let unreadable = TempDir::new("health-unreadable");
        fs::create_dir(unreadable.file()).unwrap();
        let health = store(&unreadable).health();
        assert!(health.read_only);
        assert!(health
            .load_error
            .as_deref()
            .is_some_and(|error| error.contains("无法读取")));
        assert_eq!(health.quarantined_to, None);
    }

    #[test]
    fn next_occurrence_keeps_monthly_anchor_and_short_month_end() {
        assert_eq!(
            next_occurrence("2026-01-31", "monthly", Some(31)),
            Some("2026-02-28".to_string())
        );
        assert_eq!(
            next_occurrence("2024-01-31", "monthly", Some(31)),
            Some("2024-02-29".to_string())
        );
        assert_eq!(
            next_occurrence("2026-11-30", "monthly", Some(30)),
            Some("2026-12-30".to_string())
        );
        assert_eq!(
            next_occurrence("2026-12-31", "monthly", Some(31)),
            Some("2027-01-31".to_string())
        );
        assert_eq!(
            next_occurrence("2026-02-28", "monthly", Some(31)),
            Some("2026-03-31".to_string())
        );
        assert_eq!(
            next_occurrence("2026-04-30", "monthly", Some(31)),
            Some("2026-05-31".to_string())
        );
    }

    #[test]
    fn monthly_series_returns_to_anchor_after_short_month() {
        let dir = TempDir::new("monthly-anchor-series");
        let s = store(&dir);
        let created = s
            .create(TodoInput {
                title: "月底对账".to_string(),
                due_date: Some("2026-01-31".to_string()),
                repeat_rule: Some("monthly".to_string()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(created.recurrence_anchor_day, Some(31));
        let mut current = created;
        for expected in ["2026-02-28", "2026-03-31", "2026-04-30", "2026-05-31"] {
            s.set_done(&current.id, true).unwrap();
            let next = s
                .list()
                .into_iter()
                .find(|item| {
                    !item.done
                        && item.title == "月底对账"
                        && item.due_date.as_deref() == Some(expected)
                })
                .unwrap_or_else(|| panic!("missing occurrence {expected}"));
            assert_eq!(next.recurrence_anchor_day, Some(31));
            current = next;
        }
    }

    #[test]
    fn monthly_series_anchor_survives_leap_february() {
        let dir = TempDir::new("monthly-anchor-leap");
        let s = store(&dir);
        let created = s
            .create(TodoInput {
                title: "闰年对账".to_string(),
                due_date: Some("2024-01-31".to_string()),
                repeat_rule: Some("monthly".to_string()),
                ..Default::default()
            })
            .unwrap();
        s.set_done(&created.id, true).unwrap();
        let feb = s
            .list()
            .into_iter()
            .find(|item| !item.done && item.due_date.as_deref() == Some("2024-02-29"))
            .unwrap();
        assert_eq!(feb.recurrence_anchor_day, Some(31));
        s.set_done(&feb.id, true).unwrap();
        let mar = s
            .list()
            .into_iter()
            .find(|item| !item.done && item.due_date.as_deref() == Some("2024-03-31"))
            .unwrap();
        assert_eq!(mar.recurrence_anchor_day, Some(31));
    }

    #[test]
    fn import_rejects_invalid_monthly_anchor() {
        let dir = TempDir::new("monthly-anchor-invalid");
        let s = store(&dir);
        let payload = |rule: &str, day: u32| {
            serde_json::json!({
                "version": TODO_SCHEMA_VERSION,
                "items": [{
                    "id": "bad-anchor",
                    "title": "坏锚点",
                    "done": false,
                    "created_at": "2026-01-01T09:00:00+08:00",
                    "due_date": "2026-01-31",
                    "repeat_rule": rule,
                    "recurrence_anchor_day": day
                }]
            })
            .to_string()
        };
        assert_eq!(
            s.import_json(&payload("monthly", 32)).unwrap_err(),
            "重复锚点日期无效"
        );
        assert_eq!(
            s.import_json(&payload("daily", 15)).unwrap_err(),
            "重复锚点只能用于有截止日期的每月重复待办"
        );
        assert!(s.list().is_empty());
    }

    #[test]
    fn monthly_anchor_is_derived_for_legacy_import_and_load() {
        let legacy = serde_json::json!({
            "version": 6,
            "items": [{
                "id": "legacy",
                "title": "旧每月任务",
                "done": false,
                "created_at": "2026-01-01T09:00:00+08:00",
                "due_date": "2026-01-31",
                "repeat_rule": "monthly"
            }]
        })
        .to_string();
        let dir = TempDir::new("monthly-anchor-legacy-import");
        let s = store(&dir);
        s.import_json(&legacy).unwrap();
        let imported = s.list();
        assert_eq!(imported[0].recurrence_anchor_day, Some(31));
        assert!(s.export_json().unwrap().contains("\"recurrence_anchor_day\": 31"));

        let dir = TempDir::new("monthly-anchor-legacy-load");
        fs::write(dir.file(), legacy).unwrap();
        let loaded = store(&dir).list();
        assert_eq!(loaded[0].recurrence_anchor_day, Some(31));
    }

    #[test]
    fn persist_writes_compact_json_that_reloads_identically() {
        let dir = TempDir::new("persist-compact-json");
        let s = store(&dir);
        let created = s
            .create(TodoInput {
                title: "紧凑保存".to_string(),
                due_date: Some("2026-01-31".to_string()),
                repeat_rule: Some("monthly".to_string()),
                ..Default::default()
            })
            .unwrap();
        let on_disk = fs::read_to_string(dir.file()).unwrap();
        assert!(!on_disk.contains('\n'), "todos.json must stay compact");
        assert!(
            !on_disk.contains("  "),
            "todos.json must not be pretty-printed"
        );
        assert!(on_disk.starts_with('{'));

        let exported = s.export_json().unwrap();
        assert!(
            exported.contains("\n  \"items\": ["),
            "export_json must stay pretty"
        );
        assert!(exported.contains("\"recurrence_anchor_day\": 31"));

        let reloaded = TodoStore::load(dir.file()).list();
        assert_eq!(reloaded, s.list());
        assert_eq!(reloaded.len(), 1);
        assert_eq!(reloaded[0].id, created.id);
        assert_eq!(reloaded[0].recurrence_anchor_day, Some(31));
    }

    #[test]
    fn update_recomputes_anchor_only_when_schedule_changes() {
        let dir = TempDir::new("monthly-anchor-update");
        let s = store(&dir);
        let item = s
            .create(TodoInput {
                title: "每月任务".to_string(),
                due_date: Some("2026-01-31".to_string()),
                repeat_rule: Some("monthly".to_string()),
                ..Default::default()
            })
            .unwrap();
        let titled = s
            .update(
                &item.id,
                TodoPatch {
                    title: Some("改名".to_string()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(titled.recurrence_anchor_day, Some(31));

        let moved = s
            .update(
                &item.id,
                TodoPatch {
                    due_date: Some(Some("2026-02-15".to_string())),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(moved.recurrence_anchor_day, Some(15));

        let daily = s
            .update(
                &item.id,
                TodoPatch {
                    repeat_rule: Some(Some("daily".to_string())),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(daily.recurrence_anchor_day, None);

        let monthly_again = s
            .update(
                &item.id,
                TodoPatch {
                    repeat_rule: Some(Some("monthly".to_string())),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(monthly_again.recurrence_anchor_day, Some(15));
    }

    #[test]
    fn repeating_task_schedules_next_occurrence() {
        let dir = TempDir::new("repeat-task");
        let s = store(&dir);
        let item = s.create(TodoInput {
            title: "每日站会".to_string(),
            due_date: Some("2026-12-09".to_string()),
            repeat_rule: Some("daily".to_string()),
            ..Default::default()
        }).unwrap();
        s.set_done(&item.id, true).unwrap();
        let items = s.list();
        let next = items.iter().find(|i| i.id != item.id && i.title == "每日站会").unwrap();
        assert_eq!(next.due_date.as_deref(), Some("2026-12-10"));
        assert!(!next.done);
        assert_eq!(s.list().len(), 2);
    }

    #[test]
    fn repeating_completion_is_idempotent() {
        let dir = TempDir::new("repeat-idempotent");
        let s = store(&dir);
        let item = s.create(TodoInput {
            title: "每日站会".to_string(),
            due_date: Some("2026-12-09".to_string()),
            repeat_rule: Some("daily".to_string()),
            ..Default::default()
        }).unwrap();
        let first = s.set_done(&item.id, true).unwrap();
        let again = s.set_done(&item.id, true).unwrap();
        let items = s.list();
        let next: Vec<_> = items.iter().filter(|i| i.id != item.id && i.title == "每日站会").collect();
        assert_eq!(items.len(), 2, "重复完成不得生成多个后续实例");
        assert_eq!(next.len(), 1);
        assert_eq!(next[0].due_date.as_deref(), Some("2026-12-10"));
        assert_eq!(again.item.done_at, first.item.done_at, "重复完成不得刷新完成时间");
    }

    #[test]
    fn repeated_completion_still_cascades_to_new_children() {
        let dir = TempDir::new("repeat-cascade");
        let s = store(&dir);
        let parent = s.create(TodoInput {
            title: "每周清理".to_string(),
            due_date: Some("2026-12-09".to_string()),
            repeat_rule: Some("weekly".to_string()),
            ..Default::default()
        }).unwrap();
        let first = s.set_done(&parent.id, true).unwrap();
        // Completed parents no longer accept new children through the public
        // API; a child present in an imported/legacy list must still follow a
        // repeated completion toggle.
        let mut listed = s.list();
        let mut late_child = row("late-child", "后加的子项", Some(&parent.id));
        late_child.sort_order = Some(0);
        listed.push(late_child.clone());
        let payload = serde_json::to_string(&TodoFileOut {
            version: TODO_SCHEMA_VERSION,
            items: &listed,
        })
        .unwrap();
        assert_eq!(s.import_json(&payload).unwrap(), 3);
        let again = s.set_done(&parent.id, true).unwrap();
        assert_eq!(again.cascaded.len(), 1);
        assert_eq!(again.cascaded[0].id, late_child.id);
        assert!(again.cascaded[0].done);
        assert_eq!(s.list().len(), 3);
        assert_eq!(first.item.done_at, again.item.done_at);
    }

    #[test]
    fn repeating_parent_auto_completion_generates_next_occurrence() {
        let dir = TempDir::new("repeat-parent-cascade");
        let s = store(&dir);
        let parent = s.create(TodoInput {
            title: "每周清理".to_string(),
            due_date: Some("2026-12-09".to_string()),
            repeat_rule: Some("weekly".to_string()),
            ..Default::default()
        }).unwrap();
        let first = child(&s, &parent, "子项一");
        let second = child(&s, &parent, "子项二");

        // Finishing one child leaves the parent open and schedules nothing.
        s.set_done(&first.id, true).unwrap();
        assert_eq!(s.list().len(), 3);
        assert!(s
            .list()
            .iter()
            .find(|item| item.id == parent.id)
            .is_some_and(|item| !item.done));

        // Finishing the last child auto-completes the parent and opens the
        // next weekly cycle exactly once.
        let done = s.set_done(&second.id, true).unwrap();
        assert!(done
            .cascaded
            .iter()
            .any(|item| item.id == parent.id && item.done));
        let items = s.list();
        let occurrences: Vec<_> = items
            .iter()
            .filter(|item| item.id != parent.id && item.title == "每周清理")
            .collect();
        assert_eq!(occurrences.len(), 1);
        assert_eq!(occurrences[0].due_date.as_deref(), Some("2026-12-16"));
        assert!(!occurrences[0].done);
        assert!(occurrences[0].parent_id.is_none());
        assert_eq!(items.len(), 4);

        // Repeated completion of the last child is idempotent.
        let again = s.set_done(&second.id, true).unwrap();
        assert_eq!(done.item.done_at, again.item.done_at);
        assert_eq!(s.list().len(), 4);
    }

    #[test]
    fn repeating_parent_auto_completion_preserves_monthly_anchor() {
        let dir = TempDir::new("repeat-parent-monthly");
        let s = store(&dir);
        let parent = s.create(TodoInput {
            title: "月底对账".to_string(),
            due_date: Some("2026-01-31".to_string()),
            repeat_rule: Some("monthly".to_string()),
            ..Default::default()
        }).unwrap();
        let only_child = child(&s, &parent, "子项");
        s.set_done(&only_child.id, true).unwrap();
        let occurrence = s
            .list()
            .into_iter()
            .find(|item| item.id != parent.id && item.title == "月底对账")
            .expect("parent auto-completion must generate the next cycle");
        assert_eq!(occurrence.due_date.as_deref(), Some("2026-02-28"));
        assert_eq!(occurrence.recurrence_anchor_day, Some(31));
    }

    #[test]
    fn repeat_rules_reject_children_and_missing_due_dates() {
        let dir = TempDir::new("repeat-eligibility");
        let s = store(&dir);
        let parent = s.create(input("父项")).unwrap();
        let err = s
            .create(TodoInput {
                title: "子项重复".to_string(),
                parent_id: Some(parent.id.clone()),
                due_date: Some("2026-12-09".to_string()),
                repeat_rule: Some("daily".to_string()),
                ..Default::default()
            })
            .unwrap_err();
        assert_eq!(err, ERR_REPEAT_CHILD);

        let err = s
            .create(TodoInput {
                title: "无日期重复".to_string(),
                repeat_rule: Some("daily".to_string()),
                ..Default::default()
            })
            .unwrap_err();
        assert_eq!(err, ERR_REPEAT_NEEDS_DATE);

        let repeating = s
            .create(TodoInput {
                title: "重复任务".to_string(),
                due_date: Some("2026-12-09".to_string()),
                repeat_rule: Some("daily".to_string()),
                ..Default::default()
            })
            .unwrap();
        let err = s
            .update(
                &repeating.id,
                TodoPatch {
                    due_date: Some(None),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert_eq!(err, ERR_REPEAT_NEEDS_DATE);
        let err = s
            .update(
                &parent.id,
                TodoPatch {
                    repeat_rule: Some(Some("weekly".to_string())),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert_eq!(err, ERR_REPEAT_NEEDS_DATE);
        let child = child(&s, &parent, "普通子项");
        let err = s
            .update(
                &child.id,
                TodoPatch {
                    repeat_rule: Some(Some("daily".to_string())),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert_eq!(err, ERR_REPEAT_CHILD);

        let base = serde_json::to_value(&parent).unwrap();
        let mut bad = base.clone();
        bad["repeat_rule"] = serde_json::json!("daily");
        let payload = serde_json::json!({
            "version": TODO_SCHEMA_VERSION,
            "items": [bad],
        })
        .to_string();
        assert_eq!(s.import_json(&payload).unwrap_err(), ERR_REPEAT_NEEDS_DATE);
        let mut bad_child = serde_json::to_value(&child).unwrap();
        bad_child["repeat_rule"] = serde_json::json!("daily");
        let payload = serde_json::json!({
            "version": TODO_SCHEMA_VERSION,
            "items": [base, bad_child],
        })
        .to_string();
        assert_eq!(s.import_json(&payload).unwrap_err(), ERR_REPEAT_CHILD);
    }

    #[test]
    fn active_completed_and_archived_lists_split_without_losing_rows() {
        let dir = TempDir::new("split-active-archived");
        let s = store(&dir);
        let parent = s.create(input("父")).unwrap();
        let a = child(&s, &parent, "子 A");
        let b = child(&s, &parent, "子 B");
        s.set_done(&a.id, true).unwrap();

        let active = s.list_active();
        assert!(active.iter().all(|item| !item.done));
        assert!(active.iter().any(|item| item.id == parent.id));
        assert!(active.iter().any(|item| item.id == b.id));
        assert!(!active.iter().any(|item| item.id == a.id));
        // Completing is not archiving: the row waits in the completed view.
        let completed = s.list_completed();
        assert_eq!(completed.len(), 1);
        assert_eq!(completed[0].id, a.id);
        assert!(completed[0].done && !completed[0].archived);
        assert!(s.list_archived().is_empty());
        // `list` stays complete for export and the reminder scheduler.
        assert_eq!(s.list().len(), 3);

        // Only an explicit archive action moves completed rows to the archive.
        assert_eq!(s.archive_completed().unwrap(), 1);
        assert!(s.list_completed().is_empty());
        let archived = s.list_archived();
        assert_eq!(archived.len(), 1);
        assert_eq!(archived[0].id, a.id);
        assert!(archived[0].done && archived[0].archived);
        assert_eq!(s.archive_completed().unwrap(), 0, "重复归档不应再改动");

        // Finishing the last open child completes the whole tree; it still
        // needs another explicit archive action to join the archive.
        s.set_done(&b.id, true).unwrap();
        assert!(s.list_active().is_empty());
        let completed = s.list_completed();
        assert_eq!(completed.len(), 2);
        assert!(completed.iter().all(|item| item.done && !item.archived));
        assert_eq!(s.list_archived().len(), 1);
        assert_eq!(s.archive_completed().unwrap(), 2);
        let archived = s.list_archived();
        assert_eq!(archived.len(), 3);
        assert!(archived.iter().all(|item| item.done && item.archived));
    }

    #[test]
    fn set_archived_moves_single_rows_and_rejects_unfinished_rows() {
        let dir = TempDir::new("set-archived");
        let s = store(&dir);
        let done = s.create(input("完成")).unwrap();
        let open = s.create(input("进行中")).unwrap();
        s.set_done(&done.id, true).unwrap();
        assert_eq!(
            s.set_archived(&open.id, true).unwrap_err(),
            ERR_NOT_DONE
        );
        let archived = s.set_archived(&done.id, true).unwrap();
        assert!(archived.done && archived.archived);
        assert_eq!(s.list_completed().len(), 0);
        assert_eq!(s.list_archived().len(), 1);
        let back = s.set_archived(&done.id, false).unwrap();
        assert!(back.done && !back.archived);
        assert_eq!(s.list_completed().len(), 1);
        assert_eq!(s.list_archived().len(), 0);
        // Unarchiving keeps the completion time; it only leaves the archive.
        assert_eq!(back.done_at, archived.done_at);
    }

    #[test]
    fn reopening_an_archived_row_returns_it_to_the_active_list() {
        let dir = TempDir::new("reopen-archived");
        let s = store(&dir);
        let item = s.create(input("归档后重开")).unwrap();
        s.set_done(&item.id, true).unwrap();
        s.archive_completed().unwrap();
        assert!(s.list_active().is_empty());
        assert_eq!(s.list_archived().len(), 1);
        let reopened = s.set_done(&item.id, false).unwrap();
        assert!(!reopened.item.done);
        assert!(!reopened.item.archived);
        assert!(reopened.item.done_at.is_none());
        assert_eq!(s.list_active().len(), 1);
        assert!(s.list_completed().is_empty());
        assert!(s.list_archived().is_empty());
    }

    #[test]
    fn legacy_v8_done_rows_load_as_completed_not_archived() {
        let dir = TempDir::new("legacy-v8-completed");
        let original = r#"{"version":8,"items":[{"id":"t1-1","title":"旧完成项","done":true,"created_at":"2026-12-01T09:00:00+08:00","done_at":"2026-12-02T10:00:00+08:00"}]}"#;
        fs::write(dir.file(), original).unwrap();
        let s = store(&dir);
        assert!(s.list_active().is_empty());
        let completed = s.list_completed();
        assert_eq!(completed.len(), 1);
        assert!(completed[0].done && !completed[0].archived);
        assert!(s.list_archived().is_empty());
        let summary = s.summary();
        assert_eq!((summary.completed, summary.archived), (1, 0));
        // The next save stamps v9 and keeps the row completed.
        s.create(input("新待办")).unwrap();
        let text = fs::read_to_string(dir.file()).unwrap();
        assert!(text.contains(&format!("\"version\":{TODO_SCHEMA_VERSION}")));
        assert!(text.contains("\"archived\":false"));
    }

    #[test]
    fn archived_flag_on_unfinished_row_is_repaired_on_load() {
        let dir = TempDir::new("archived-without-done");
        let original = r#"{"version":9,"items":[{"id":"t1-1","title":"手改","done":false,"archived":true,"created_at":"2026-12-01T09:00:00+08:00"}]}"#;
        fs::write(dir.file(), original).unwrap();
        let s = store(&dir);
        let active = s.list_active();
        assert_eq!(active.len(), 1);
        assert!(!active[0].archived);
        assert!(s.list_archived().is_empty());
    }

    #[test]
    fn clear_done_keeps_archived_rows_and_clear_archived_keeps_completed_rows() {
        let dir = TempDir::new("clear-split");
        let s = store(&dir);
        let completed = s.create(input("已完成")).unwrap();
        let archived = s.create(input("已归档")).unwrap();
        let open = s.create(input("进行中")).unwrap();
        s.set_done(&completed.id, true).unwrap();
        s.set_done(&archived.id, true).unwrap();
        s.set_archived(&archived.id, true).unwrap();

        assert_eq!(s.clear_done().unwrap(), 1);
        let remaining = s.list();
        assert!(remaining.iter().any(|item| item.id == archived.id));
        assert!(remaining.iter().any(|item| item.id == open.id));
        assert!(!remaining.iter().any(|item| item.id == completed.id));

        assert_eq!(s.clear_archived().unwrap(), 1);
        let remaining = s.list();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, open.id);
    }

    #[test]
    fn clear_archived_with_snapshot_can_restore_archived_rows() {
        let dir = TempDir::new("clear-archived-snapshot");
        let s = store(&dir);
        let archived = s.create(input("归档保留")).unwrap();
        let completed = s.create(input("已完成保留")).unwrap();
        s.set_done(&archived.id, true).unwrap();
        s.archive_completed().unwrap();
        s.set_done(&completed.id, true).unwrap();
        assert_eq!(s.clear_archived_with_snapshot().unwrap(), 1);
        assert!(s.list_archived().is_empty());
        assert_eq!(s.list_completed().len(), 1);
        assert_eq!(s.restore_todos_snapshot().unwrap(), 2);
        assert_eq!(s.list_archived().len(), 1);
        assert_eq!(s.list_completed().len(), 1);
    }

    #[test]
    fn summary_counts_active_completed_archived_today_and_child_progress() {
        let dir = TempDir::new("todo-summary");
        let s = store(&dir);
        let parent = s.create(input("父")).unwrap();
        let a = child(&s, &parent, "子 A");
        let b = child(&s, &parent, "子 B");
        s.set_done(&a.id, true).unwrap();

        let summary = s.summary();
        assert_eq!(summary.active, 2);
        assert_eq!(summary.completed, 1);
        assert_eq!(summary.archived, 0);
        assert_eq!(summary.done_today, 1);
        assert_eq!(
            summary.children.get(&parent.id),
            Some(&TodoChildStat { total: 2, done: 1 })
        );
        assert!(!summary.children.contains_key(&a.id));

        s.archive_completed().unwrap();
        let summary = s.summary();
        assert_eq!(summary.completed, 0);
        assert_eq!(summary.archived, 1);
        assert_eq!(summary.done_today, 1);

        s.set_done(&b.id, true).unwrap();
        let summary = s.summary();
        assert_eq!(summary.active, 0);
        assert_eq!(summary.completed, 2);
        assert_eq!(summary.archived, 1);
        assert_eq!(summary.done_today, 3);
        assert_eq!(
            summary.children.get(&parent.id),
            Some(&TodoChildStat { total: 2, done: 2 })
        );

        s.archive_completed().unwrap();
        let summary = s.summary();
        assert_eq!(summary.completed, 0);
        assert_eq!(summary.archived, 3);
    }

    #[test]
    fn subtrees_by_ids_returns_the_requested_family_only() {
        let dir = TempDir::new("todo-subtrees");
        let s = store(&dir);
        let root = s.create(input("根")).unwrap();
        let branch = child(&s, &root, "分支");
        let leaf = child(&s, &branch, "叶子");
        let sibling = child(&s, &root, "兄弟");
        let other = s.create(input("另一棵树")).unwrap();

        let got = s.subtrees_by_ids(&[leaf.id.clone()]);
        let ids: HashSet<&str> = got.iter().map(|item| item.id.as_str()).collect();
        assert!(ids.contains(root.id.as_str()));
        assert!(ids.contains(branch.id.as_str()));
        assert!(ids.contains(leaf.id.as_str()));
        assert!(ids.contains(sibling.id.as_str()));
        assert!(!ids.contains(other.id.as_str()));

        let only_other = s.subtrees_by_ids(&[other.id.clone(), "missing".to_string()]);
        assert_eq!(only_other.len(), 1);
        assert_eq!(only_other[0].id, other.id);
        assert!(s.subtrees_by_ids(&[]).is_empty());
    }

    #[test]
    fn subtrees_by_ids_includes_completed_and_archived_children_of_an_active_parent() {
        let dir = TempDir::new("todo-subtrees-finished");
        let s = store(&dir);
        let parent = s.create(input("父")).unwrap();
        let active = child(&s, &parent, "进行中");
        let completed = child(&s, &parent, "已完成");
        let archived = child(&s, &parent, "已归档");
        s.set_done(&completed.id, true).unwrap();
        s.set_done(&archived.id, true).unwrap();
        s.set_archived(&archived.id, true).unwrap();

        // The normal list still carries only open rows, so the detail panel
        // needs the family closure to show finished children.
        let active_ids: HashSet<String> =
            s.list_active().into_iter().map(|item| item.id).collect();
        assert!(active_ids.contains(&parent.id));
        assert!(active_ids.contains(&active.id));
        assert!(!active_ids.contains(&completed.id));
        assert!(!active_ids.contains(&archived.id));

        let got = s.subtrees_by_ids(&[parent.id.clone()]);
        let by_id: HashMap<&str, &TodoItem> =
            got.iter().map(|item| (item.id.as_str(), item)).collect();
        assert_eq!(got.len(), 4);
        assert!(by_id.contains_key(active.id.as_str()));
        assert_eq!(
            by_id
                .get(completed.id.as_str())
                .map(|item| (item.done, item.archived)),
            Some((true, false))
        );
        assert_eq!(
            by_id
                .get(archived.id.as_str())
                .map(|item| (item.done, item.archived)),
            Some((true, true))
        );
    }

    #[test]
    fn clear_done_promotes_archived_orphans_and_allows_create() {
        let dir = TempDir::new("clear-done-promote");
        let s = store(&dir);
        let parent = s.create(input("父")).unwrap();
        let c1 = child(&s, &parent, "C1");
        let c2 = child(&s, &parent, "C2");
        s.set_done(&c1.id, true).unwrap();
        assert_eq!(s.archive_completed().unwrap(), 1);
        let finished = s.set_done(&c2.id, true).unwrap();
        assert_eq!(finished.cascaded.len(), 1);
        assert_eq!(finished.cascaded[0].id, parent.id);
        assert_eq!(s.clear_done_with_snapshot().unwrap(), 2);

        let archived = s.list_archived();
        assert_eq!(archived.len(), 1);
        assert_eq!(archived[0].id, c1.id);
        assert_eq!(archived[0].parent_id, None);
        assert_eq!(archived[0].sort_order, None);
        assert!(s
            .list()
            .iter()
            .all(|item| item.id != parent.id && item.id != c2.id));

        // The promoted orphan is persisted, so later writes no longer fail with
        // ERR_MISSING_PARENT.
        let created = s.create(input("新待办")).unwrap();
        assert_eq!(created.title, "新待办");
        drop(s);
        let reopened = store(&dir);
        assert_eq!(reopened.list_active().len(), 1);
        let archived = reopened.list_archived();
        assert_eq!(archived.len(), 1);
        assert_eq!(archived[0].parent_id, None);
    }

    #[test]
    fn clear_done_promotes_orphan_after_parent_unarchived() {
        let dir = TempDir::new("clear-done-unarchived-parent");
        let s = store(&dir);
        let parent = s.create(input("归档父")).unwrap();
        let c = child(&s, &parent, "归档子");
        s.set_done(&parent.id, true).unwrap();
        assert_eq!(s.archive_completed().unwrap(), 2);
        let back = s.set_archived(&parent.id, false).unwrap();
        assert!(back.done && !back.archived);

        assert_eq!(s.clear_done().unwrap(), 1);
        let archived = s.list_archived();
        assert_eq!(archived.len(), 1);
        assert_eq!(archived[0].id, c.id);
        assert_eq!(archived[0].parent_id, None);
        assert_eq!(archived[0].sort_order, None);
        assert_eq!(s.create(input("新待办")).unwrap().title, "新待办");
    }

    #[test]
    fn clear_archived_promotes_active_children_of_an_archived_parent() {
        let dir = TempDir::new("clear-archived-promote");
        let s = store(&dir);
        let payload = serde_json::json!({
            "version": TODO_SCHEMA_VERSION,
            "items": [
                {
                    "id": "p", "title": "归档父", "done": true, "archived": true,
                    "created_at": "2026-12-15T09:00:00+08:00",
                    "done_at": "2026-12-15T10:00:00+08:00",
                },
                {
                    "id": "c", "title": "活跃子", "done": false,
                    "created_at": "2026-12-15T09:01:00+08:00",
                    "parent_id": "p",
                },
            ],
        })
        .to_string();
        assert_eq!(s.import_json(&payload).unwrap(), 2);
        assert_eq!(s.clear_archived_with_snapshot().unwrap(), 1);
        let active = s.list_active();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].id, "c");
        assert_eq!(active[0].parent_id, None);
        assert_eq!(active[0].sort_order, None);
        assert_eq!(s.create(input("新待办")).unwrap().title, "新待办");

        assert_eq!(s.import_json(&payload).unwrap(), 2);
        assert_eq!(s.clear_archived().unwrap(), 1);
        let active = s.list_active();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].id, "c");
        assert_eq!(active[0].parent_id, None);
        assert_eq!(active[0].sort_order, None);
    }

    #[test]
    fn archived_top_level_rows_do_not_consume_active_quota() {
        let dir = TempDir::new("archived-quota");
        let s = store(&dir);
        let mut archived_rows: Vec<TodoItem> = (0..MAX_ITEMS)
            .map(|i| {
                let mut item = row(&format!("arch-{i}"), &format!("归档 {i}"), None);
                item.done = true;
                item.archived = true;
                item.done_at = Some("2026-12-15T10:00:00+08:00".into());
                item
            })
            .collect();
        let payload = serde_json::to_string(&TodoFileOut {
            version: TODO_SCHEMA_VERSION,
            items: &archived_rows,
        })
        .unwrap();
        assert_eq!(s.import_json(&payload).unwrap(), MAX_ITEMS);
        assert_eq!(s.list_archived().len(), MAX_ITEMS);
        assert_eq!(s.create(input("新顶层")).unwrap().title, "新顶层");
        assert_eq!(s.list_active().len(), 1);
        assert_eq!(s.list_archived().len(), MAX_ITEMS);

        // 499 archived top-level rows plus one active repeating root: completing
        // the root may schedule its next occurrence without tripping the cap.
        let mut rows: Vec<TodoItem> = archived_rows.drain(..(MAX_ITEMS - 1)).collect();
        let mut repeating = row("repeat", "重复", None);
        repeating.due_date = Some("2026-12-09".into());
        repeating.repeat_rule = Some("daily".into());
        rows.push(repeating);
        let payload = serde_json::to_string(&TodoFileOut {
            version: TODO_SCHEMA_VERSION,
            items: &rows,
        })
        .unwrap();
        assert_eq!(s.import_json(&payload).unwrap(), MAX_ITEMS);
        let done = s.set_done("repeat", true).unwrap();
        assert!(done.item.done);
        let listed = s.list();
        assert_eq!(listed.len(), MAX_ITEMS + 1);
        let occurrence = listed
            .iter()
            .find(|item| item.id != "repeat" && item.title == "重复")
            .expect("完成重复任务应生成下一次实例");
        assert!(!occurrence.done);
        assert_eq!(occurrence.due_date.as_deref(), Some("2026-12-10"));
        assert_eq!(occurrence.parent_id, None);
        assert_eq!(s.list_archived().len(), MAX_ITEMS - 1);
        assert!(
            ERR_FULL.contains("归档"),
            "上限文案应说明归档不占配额: {ERR_FULL}"
        );
    }

    #[test]
    fn finished_parents_reject_new_and_moved_children() {
        let dir = TempDir::new("finished-parent-guard");
        let s = store(&dir);
        let done_parent = s.create(input("已完成父")).unwrap();
        s.set_done(&done_parent.id, true).unwrap();
        let archived_parent = s.create(input("已归档父")).unwrap();
        s.set_done(&archived_parent.id, true).unwrap();
        s.set_archived(&archived_parent.id, true).unwrap();
        let active_parent = s.create(input("活跃父")).unwrap();
        let moving = s.create(input("待移动")).unwrap();
        let before = s.list();

        for parent in [&done_parent, &archived_parent] {
            assert_eq!(
                s.create(TodoInput {
                    title: "新子项".into(),
                    parent_id: Some(parent.id.clone()),
                    ..Default::default()
                })
                .unwrap_err(),
                ERR_FINISHED_PARENT
            );
            assert_eq!(s.list(), before);

            assert_eq!(
                s.update(
                    &moving.id,
                    TodoPatch {
                        parent_id: Some(Some(parent.id.clone())),
                        ..Default::default()
                    },
                )
                .unwrap_err(),
                ERR_FINISHED_NEW_PARENT
            );
            assert_eq!(s.list(), before);
        }

        // An unfinished parent keeps accepting both new children and moves.
        let created = child(&s, &active_parent, "活跃子");
        assert_eq!(
            created.parent_id.as_deref(),
            Some(active_parent.id.as_str())
        );
        let moved = s
            .update(
                &moving.id,
                TodoPatch {
                    parent_id: Some(Some(active_parent.id.clone())),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(
            moved.parent_id.as_deref(),
            Some(active_parent.id.as_str())
        );
    }

    #[test]
    fn snapshot_restore_recovers_read_only_future_version_file() {
        let dir = TempDir::new("restore-readonly-future");
        let snapshot_file = dir.0.join("todos.json.import-snapshot");
        let snapshot_json = r#"{"version":9,"items":[{"id":"old-1","title":"快照项","done":false,"created_at":"2026-12-01T09:00:00+08:00"}]}"#;
        fs::write(&snapshot_file, snapshot_json).unwrap();
        let original = r#"{"version":10,"items":[{"id":"future-1","title":"未来项","done":false,"created_at":"2026-12-01T09:00:00+08:00"}]}"#;
        fs::write(dir.file(), original).unwrap();
        let existing_backup = dir.0.join("todos.json.restore-backup");
        fs::write(&existing_backup, "既有备份").unwrap();

        let s = store(&dir);
        assert!(s.list().is_empty());
        assert_eq!(s.create(input("新待办")).unwrap_err(), ERR_READ_ONLY);
        assert_eq!(s.restore_todos_snapshot().unwrap(), 1);
        let restored = s.list();
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].id, "old-1");
        assert_eq!(restored[0].title, "快照项");
        assert_eq!(s.create(input("恢复后新建")).unwrap().title, "恢复后新建");
        assert_eq!(fs::read_to_string(&snapshot_file).unwrap(), snapshot_json);
        assert_eq!(fs::read_to_string(&existing_backup).unwrap(), "既有备份");
        let backup = dir.0.join("todos.json.restore-backup.1");
        assert_eq!(fs::read_to_string(&backup).unwrap(), original);
    }

    #[test]
    fn snapshot_restore_rejects_unsupported_snapshot_without_touching_file() {
        let dir = TempDir::new("restore-unsupported-snapshot");
        let snapshot_file = dir.0.join("todos.json.import-snapshot");
        let snapshot_json = r#"{"version":10,"items":[{"id":"future-1","title":"未来快照","done":false,"created_at":"2026-12-01T09:00:00+08:00"}]}"#;
        fs::write(&snapshot_file, snapshot_json).unwrap();
        let original = r#"{"version":10,"items":[{"id":"future-2","title":"当前未来项","done":false,"created_at":"2026-12-01T09:00:00+08:00"}]}"#;
        fs::write(dir.file(), original).unwrap();
        let before = fs::read(dir.file()).unwrap();

        let s = store(&dir);
        assert_eq!(
            s.restore_todos_snapshot().unwrap_err(),
            "待办文件版本不支持"
        );
        assert_eq!(fs::read(dir.file()).unwrap(), before);
        assert!(!dir.0.join("todos.json.restore-backup").exists());
        assert!(!dir.0.join("todos.json.restore-backup.1").exists());
        assert_eq!(s.create(input("仍被锁定")).unwrap_err(), ERR_READ_ONLY);
        assert_eq!(fs::read_to_string(&snapshot_file).unwrap(), snapshot_json);
        assert!(s.list().is_empty());
    }

    #[test]
    fn snapshot_restore_write_failure_rolls_back_backup_and_keeps_lock() {
        let dir = TempDir::new("restore-rollback");
        let snapshot_file = dir.0.join("todos.json.import-snapshot");
        let snapshot_json = r#"{"version":9,"items":[{"id":"old-1","title":"快照项","done":false,"created_at":"2026-12-01T09:00:00+08:00"}]}"#;
        fs::write(&snapshot_file, snapshot_json).unwrap();
        let original = r#"{"version":10,"items":[{"id":"future-1","title":"未来项","done":false,"created_at":"2026-12-01T09:00:00+08:00"}]}"#;
        fs::write(dir.file(), original).unwrap();
        // A directory at the temp write path makes persist fail after the
        // original file has been renamed aside.
        fs::create_dir(dir.0.join("todos.json.tmp")).unwrap();

        let s = store(&dir);
        assert!(s.restore_todos_snapshot().is_err());
        assert_eq!(fs::read_to_string(dir.file()).unwrap(), original);
        assert!(!dir.0.join("todos.json.restore-backup").exists());
        assert_eq!(s.create(input("仍被锁定")).unwrap_err(), ERR_READ_ONLY);
        assert!(s.list().is_empty());
        assert_eq!(fs::read_to_string(&snapshot_file).unwrap(), snapshot_json);
    }

    #[test]
    fn large_five_level_tree_operations_scale_linearly() {
        fn children_by_parent(rows: &[TodoItem]) -> HashMap<String, Vec<usize>> {
            let mut children: HashMap<String, Vec<usize>> = HashMap::new();
            for (index, item) in rows.iter().enumerate() {
                if let Some(parent) = item.parent_id.as_deref() {
                    children.entry(parent.to_string()).or_default().push(index);
                }
            }
            for indices in children.values_mut() {
                indices.sort_by_key(|&index| rows[index].sort_order.unwrap_or(usize::MAX));
            }
            children
        }
        fn preorder(rows: &[TodoItem]) -> Vec<String> {
            fn walk(
                rows: &[TodoItem],
                children: &HashMap<String, Vec<usize>>,
                parent: &str,
                out: &mut Vec<String>,
            ) {
                let Some(indices) = children.get(parent) else {
                    return;
                };
                for &index in indices {
                    out.push(rows[index].id.clone());
                    walk(rows, children, rows[index].id.as_str(), out);
                }
            }
            let children = children_by_parent(rows);
            let mut out = Vec::new();
            for item in rows.iter().filter(|item| item.parent_id.is_none()) {
                out.push(item.id.clone());
                walk(rows, &children, item.id.as_str(), &mut out);
            }
            out
        }
        fn bfs_descendants(rows: &[TodoItem], start: &str) -> Vec<String> {
            let children = children_by_parent(rows);
            let mut out = Vec::new();
            let mut frontier = vec![start.to_string()];
            let mut seen: HashSet<String> = HashSet::new();
            seen.insert(start.to_string());
            let mut cursor = 0;
            while cursor < frontier.len() {
                let parent = frontier[cursor].clone();
                cursor += 1;
                if let Some(indices) = children.get(&parent) {
                    for &index in indices {
                        let child = &rows[index];
                        if seen.insert(child.id.clone()) {
                            out.push(child.id.clone());
                            frontier.push(child.id.clone());
                        }
                    }
                }
            }
            out
        }

        const L2: usize = 10;
        const L3: usize = 10;
        const L4: usize = 10;
        const L5: usize = 9;
        let mut rows: Vec<TodoItem> = Vec::with_capacity(
            1 + L2 + L2 * L3 + L2 * L3 * L4 + L2 * L3 * L4 * L5,
        );
        rows.push(row("root", "根", None));
        for c in 0..L2 {
            let mut item = row(&format!("c{c}"), &format!("二级 {c}"), Some("root"));
            item.sort_order = Some(c);
            rows.push(item);
        }
        for c in 0..L2 {
            let parent = format!("c{c}");
            for g in 0..L3 {
                let mut item = row(
                    &format!("{parent}-g{g}"),
                    &format!("三级 {c}-{g}"),
                    Some(&parent),
                );
                item.sort_order = Some(g);
                rows.push(item);
            }
        }
        for c in 0..L2 {
            for g in 0..L3 {
                let parent = format!("c{c}-g{g}");
                for h in 0..L4 {
                    let mut item = row(
                        &format!("{parent}-h{h}"),
                        &format!("四级 {c}-{g}-{h}"),
                        Some(&parent),
                    );
                    item.sort_order = Some(h);
                    rows.push(item);
                }
            }
        }
        for c in 0..L2 {
            for g in 0..L3 {
                for h in 0..L4 {
                    let parent = format!("c{c}-g{g}-h{h}");
                    for l in 0..L5 {
                        let mut item = row(
                            &format!("{parent}-l{l}"),
                            &format!("五级 {c}-{g}-{h}-{l}"),
                            Some(&parent),
                        );
                        item.sort_order = Some(l);
                        rows.push(item);
                    }
                }
            }
        }
        let total = 1 + L2 + L2 * L3 + L2 * L3 * L4 + L2 * L3 * L4 * L5;
        assert_eq!(rows.len(), total);

        let started = std::time::Instant::now();
        let dir = TempDir::new("large-five-level-tree");
        let s = store(&dir);
        let payload = serde_json::to_string(&TodoFileOut {
            version: TODO_SCHEMA_VERSION,
            items: &rows,
        })
        .unwrap();
        assert_eq!(s.import_json(&payload).unwrap(), total);
        let expected_order = preorder(&rows);
        assert_eq!(
            s.list().into_iter().map(|item| item.id).collect::<Vec<_>>(),
            expected_order
        );

        let descendants = bfs_descendants(&rows, "root");
        assert_eq!(descendants.len(), total - 1);
        let done = s.set_done("root", true).unwrap();
        assert_eq!(done.item.id, "root");
        assert!(done.item.done);
        assert_eq!(
            done.cascaded
                .iter()
                .map(|item| item.id.clone())
                .collect::<Vec<_>>(),
            descendants
        );
        assert!(done.cascaded.iter().all(|item| item.done));
        assert_eq!(
            s.list().into_iter().map(|item| item.id).collect::<Vec<_>>(),
            expected_order
        );

        let reopened = s.set_done("root", false).unwrap();
        assert!(!reopened.item.done);
        assert!(reopened.item.done_at.is_none());
        assert_eq!(
            reopened
                .cascaded
                .iter()
                .map(|item| item.id.clone())
                .collect::<Vec<_>>(),
            descendants
        );
        assert!(reopened
            .cascaded
            .iter()
            .all(|item| !item.done && !item.archived));
        assert_eq!(
            s.list().into_iter().map(|item| item.id).collect::<Vec<_>>(),
            expected_order
        );

        let moved_id = "c0-g0-h0";
        let target_parent = "c0-g1";
        for item in rows.iter_mut() {
            if item.parent_id.as_deref() == Some(target_parent) {
                item.sort_order = Some(item.sort_order.unwrap_or(0) + 1);
            }
        }
        let moved_row = rows.iter_mut().find(|item| item.id == moved_id).unwrap();
        moved_row.parent_id = Some(target_parent.to_string());
        moved_row.sort_order = Some(0);
        let moved = s
            .update(
                moved_id,
                TodoPatch {
                    parent_id: Some(Some(target_parent.to_string())),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(moved.parent_id.as_deref(), Some(target_parent));
        assert_eq!(moved.sort_order, Some(0));
        let listed = s.list();
        assert_eq!(listed.len(), total);
        assert_eq!(
            listed
                .iter()
                .filter(|item| item.parent_id.as_deref() == Some(moved_id))
                .count(),
            L5
        );
        assert_eq!(
            listed.into_iter().map(|item| item.id).collect::<Vec<_>>(),
            preorder(&rows)
        );

        let before_reject = s.list();
        assert_eq!(
            s.update(
                "c0-g2",
                TodoPatch {
                    parent_id: Some(Some("c0-g3".into())),
                    ..Default::default()
                },
            )
            .unwrap_err(),
            ERR_TOO_DEEP
        );
        assert_eq!(s.list(), before_reject);

        let subtree_size = 1 + L3 + L3 * L4 + L3 * L4 * L5;
        assert_eq!(s.delete("c9").unwrap(), subtree_size as u32);
        let remaining = s.list();
        assert_eq!(remaining.len(), total - subtree_size);
        assert!(remaining.iter().all(|item| !item.id.starts_with("c9")));
        assert_eq!(
            s.delete("root").unwrap(),
            (total - subtree_size) as u32
        );
        assert!(s.list().is_empty());
        assert!(
            started.elapsed() < std::time::Duration::from_secs(60),
            "约 1 万行的树操作应在宽松超时内完成"
        );
    }

    #[test]
    fn sort_items_covers_duplicate_ids_self_links_ties_and_deep_trees() {
        fn assert_same_rows(before: &[TodoItem], after: &[TodoItem]) {
            let mut expected: Vec<(String, String)> = before
                .iter()
                .map(|item| (item.id.clone(), item.title.clone()))
                .collect();
            let mut actual: Vec<(String, String)> = after
                .iter()
                .map(|item| (item.id.clone(), item.title.clone()))
                .collect();
            expected.sort();
            actual.sort();
            assert_eq!(actual, expected, "排序不能丢项或重复");
        }

        // Duplicate ids: both rows survive, the first input row owns the parent
        // link, and fully tied view fields keep the original input order.
        let mut dup_a = row("dup", "重复 A", None);
        dup_a.created_at = "2026-12-15T09:00:00+08:00".into();
        let mut dup_b = row("dup", "重复 B", None);
        dup_b.created_at = "2026-12-15T09:00:00+08:00".into();
        let mut dup_child = row("kid", "子", Some("dup"));
        dup_child.sort_order = Some(0);
        let mut normal = row("norm", "普通根", None);
        normal.created_at = "2026-12-01T09:00:00+08:00".into();
        let before = vec![dup_a, dup_b, dup_child, normal];
        let mut items = before.clone();
        sort_items(&mut items);
        assert_same_rows(&before, &items);
        let titles: Vec<&str> = items.iter().map(|item| item.title.as_str()).collect();
        assert_eq!(
            titles,
            vec!["普通根", "重复 A", "子", "重复 B"],
            "首行优先持有子项，重复 id 保留原索引 tie-break"
        );

        // A self-referencing parent_id is treated as a root and emitted once.
        let mut self_ref = row("self", "自引用", Some("self"));
        self_ref.created_at = "2026-12-10T09:00:00+08:00".into();
        let mut other = row("other", "普通", None);
        other.created_at = "2026-12-12T09:00:00+08:00".into();
        let before = vec![self_ref, other];
        let mut items = before.clone();
        sort_items(&mut items);
        assert_same_rows(&before, &items);
        let ids: Vec<&str> = items.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids, vec!["self", "other"]);

        // Tied sort_order falls back to view order, then original index.
        let parent = row("p", "父", None);
        let mut child_b = row("cb", "子 B", Some("p"));
        child_b.sort_order = Some(0);
        child_b.created_at = "2026-12-09T09:00:00+08:00".into();
        let mut child_a = row("ca", "子 A", Some("p"));
        child_a.sort_order = Some(0);
        child_a.created_at = "2026-12-10T09:00:00+08:00".into();
        let mut tie_first = row("ct", "并列 1", Some("p"));
        tie_first.sort_order = Some(0);
        tie_first.created_at = "2026-12-15T09:00:00+08:00".into();
        let mut tie_second = row("ct", "并列 2", Some("p"));
        tie_second.sort_order = Some(0);
        tie_second.created_at = "2026-12-15T09:00:00+08:00".into();
        // Put the second duplicate before the first so the index tie-break is
        // observable: equal sort_order and equal view fields.
        let before = vec![parent, tie_second, child_b, tie_first, child_a];
        let mut items = before.clone();
        sort_items(&mut items);
        assert_same_rows(&before, &items);
        let titles: Vec<&str> = items.iter().map(|item| item.title.as_str()).collect();
        assert_eq!(titles, vec!["父", "子 B", "子 A", "并列 2", "并列 1"]);

        // A shuffled 5-level tree comes out in complete depth-first order with
        // every parent directly before its subtree.
        let mut root = row("r", "根", None);
        root.created_at = "2026-12-01T09:00:00+08:00".into();
        let mut l2 = row("l2", "二层", Some("r"));
        l2.sort_order = Some(0);
        let mut l2b = row("l2b", "二层 B", Some("r"));
        l2b.sort_order = Some(1);
        let mut l3 = row("l3", "三层", Some("l2"));
        l3.sort_order = Some(0);
        let mut l4 = row("l4", "四层", Some("l3"));
        l4.sort_order = Some(0);
        let mut l5 = row("l5", "五层", Some("l4"));
        l5.sort_order = Some(0);
        let mut ladder_other = row("other", "另一根", None);
        ladder_other.created_at = "2026-12-02T09:00:00+08:00".into();
        let before = vec![
            l4.clone(),
            ladder_other.clone(),
            l5.clone(),
            l2b.clone(),
            l3.clone(),
            l2.clone(),
            root.clone(),
        ];
        let mut items = before.clone();
        sort_items(&mut items);
        assert_same_rows(&before, &items);
        let ids: Vec<&str> = items.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids, vec!["r", "l2", "l3", "l4", "l5", "l2b", "other"]);
    }

    #[test]
    fn sort_items_orders_normal_trees_before_promoted_loops() {
        let mut normal_root = row("zroot", "正常根", None);
        normal_root.created_at = "2026-12-20T09:00:00+08:00".into();
        let mut normal_mid = row("zmid", "中间", Some("zroot"));
        normal_mid.sort_order = Some(0);
        let mut normal_leaf = row("zleaf", "叶子", Some("zmid"));
        normal_leaf.sort_order = Some(0);
        let mut loop_a = row("a", "环 A", Some("b"));
        loop_a.sort_order = Some(0);
        loop_a.created_at = "2026-12-01T09:00:00+08:00".into();
        let mut loop_b = row("b", "环 B", Some("a"));
        loop_b.sort_order = Some(0);
        loop_b.created_at = "2026-12-02T09:00:00+08:00".into();
        let before = vec![loop_a, normal_leaf, loop_b, normal_mid, normal_root];
        let mut items = before.clone();
        sort_items(&mut items);
        let mut expected: Vec<(String, String)> = before
            .iter()
            .map(|item| (item.id.clone(), item.title.clone()))
            .collect();
        let mut actual: Vec<(String, String)> = items
            .iter()
            .map(|item| (item.id.clone(), item.title.clone()))
            .collect();
        expected.sort();
        actual.sort();
        assert_eq!(actual, expected, "正常树和环中的行都不能丢失或重复");
        let ids: Vec<&str> = items.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["zroot", "zmid", "zleaf", "a", "b"],
            "正常多级树整体先输出，环在剩余行中按视图顺序提升"
        );
    }
}
