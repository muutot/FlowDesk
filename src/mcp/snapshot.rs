use super::McpError;
use crate::analytics::{ActivityArchiveSummary, ActivityStore, Bucket};
use crate::categories::CategoryDef;
use crate::collection::{sanitize_ignored_apps, CollectionGate};
use crate::foreground_time::{
    categorize, ForegroundSegment, HourlyBackupRow, UsageBackupRow, UsageStore,
};
use crate::meeting::{self, MeetingItem, MEETING_SCHEMA_VERSION};
use crate::network_monitor::{DailyTraffic, NetworkStore};
use crate::sessions::{SessionStore, TaskSession};
use crate::todo::{self, TodoItem, TODO_SCHEMA_VERSION};
use chrono::NaiveDate;
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

/// Highest SQLite `PRAGMA user_version` this build understands. Existing
/// stores leave it at 0; version 1 is reserved for a future schema while any
/// newer value fails closed instead of being opened and silently mutated.
pub const SQLITE_SCHEMA_MAX_USER_VERSION: i64 = 1;
const SNAPSHOT_ATTEMPTS: usize = 4;
const JSON_IO_ATTEMPTS: usize = 6;
const JSON_PARSE_ATTEMPTS: usize = 3;
const MAX_COPY_BUFFER: usize = 64 * 1024;

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

struct TempGuard {
    dir: PathBuf,
}

impl TempGuard {
    fn create() -> Result<Self, McpError> {
        for _ in 0..16 {
            let seq = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0);
            let dir = std::env::temp_dir().join(format!(
                "flowdesk-mcp-{}-{}-{}",
                std::process::id(),
                nanos,
                seq
            ));
            match std::fs::create_dir(&dir) {
                Ok(()) => return Ok(Self { dir }),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(_) => {
                    return Err(McpError::new(
                        "temp_unavailable",
                        "无法创建临时快照目录",
                    ))
                }
            }
        }
        Err(McpError::new(
            "temp_unavailable",
            "无法创建临时快照目录",
        ))
    }
}

impl Drop for TempGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

pub struct SqliteModule<T> {
    pub store: T,
    pub user_version: i64,
}

struct PrivacyState {
    ignored_apps: Vec<String>,
    gate: CollectionGate,
}

pub struct TodoData {
    pub items: Vec<TodoItem>,
}

pub struct MeetingData {
    pub items: Vec<MeetingItem>,
}

pub struct JsonModule<T> {
    pub data: T,
    pub file_version: u32,
}

/// All read-only inputs for one tool call, taken from a fresh temp snapshot.
/// Stores are declared before the temp guard so connections drop first and the
/// directory can be removed on Windows without sharing violations.
pub struct Snapshot {
    pub activity: Option<SqliteModule<ActivityStore>>,
    pub foreground: Option<SqliteModule<UsageStore>>,
    pub network: Option<SqliteModule<NetworkStore>>,
    pub sessions: Option<SqliteModule<SessionStore>>,
    pub todos: Option<JsonModule<TodoData>>,
    pub meetings: Option<JsonModule<MeetingData>>,
    privacy: PrivacyState,
    _temp: TempGuard,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FileStamp {
    len: u64,
    modified: Option<SystemTime>,
    sha256: [u8; 32],
}

fn sibling_path(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

fn file_stamp(path: &Path) -> std::io::Result<Option<FileStamp>> {
    let metadata = match std::fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut len = 0u64;
    let mut buffer = [0u8; MAX_COPY_BUFFER];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        len = len.saturating_add(read as u64);
    }
    Ok(Some(FileStamp {
        len,
        modified: metadata.modified().ok(),
        sha256: hasher.finalize().into(),
    }))
}

fn copy_file_hashed(source: &Path, target: &Path) -> std::io::Result<FileStamp> {
    let modified = std::fs::metadata(source)?.modified().ok();
    let mut input = File::open(source)?;
    let mut output = File::create(target)?;
    let mut hasher = Sha256::new();
    let mut len = 0u64;
    let mut buffer = [0u8; MAX_COPY_BUFFER];
    loop {
        let read = input.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        output.write_all(&buffer[..read])?;
        len = len.saturating_add(read as u64);
    }
    output.flush()?;
    Ok(FileStamp {
        len,
        modified,
        sha256: hasher.finalize().into(),
    })
}

fn retry_delay(attempt: usize) {
    std::thread::sleep(Duration::from_millis(10 + 5 * attempt as u64));
}

fn is_retryable_io(error: &std::io::Error) -> bool {
    if matches!(
        error.kind(),
        ErrorKind::PermissionDenied | ErrorKind::Interrupted | ErrorKind::WouldBlock
    ) {
        return true;
    }
    // Windows sharing/delete-pending violations and lock violations.
    matches!(error.raw_os_error(), Some(5) | Some(32) | Some(33))
}

/// Copy the main database plus its `-wal`/`-journal` sidecars into `temp_dir`
/// and prove the copied bytes match the source before and after the copy.
/// Source files are only ever opened for reading with normal sharing flags;
/// SQLite never sees the source paths. The `-shm` file is intentionally not
/// copied: SQLite rebuilds it from the WAL in the temp directory.
fn copy_sqlite_snapshot(
    source_main: &Path,
    temp_dir: &Path,
) -> Result<Option<PathBuf>, McpError> {
    let main_name = source_main
        .file_name()
        .ok_or_else(|| McpError::new("data_unreadable", "数据库文件名无效"))?
        .to_os_string();
    let target_main = temp_dir.join(&main_name);
    let suffixes = ["", "-wal", "-journal"];
    let mut last_retryable = false;
    for attempt in 0..SNAPSHOT_ATTEMPTS {
        let mut sources: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut before: Vec<Option<FileStamp>> = Vec::new();
        let mut retry = false;
        for suffix in suffixes {
            let source = if suffix.is_empty() {
                source_main.to_path_buf()
            } else {
                sibling_path(source_main, suffix)
            };
            let mut target_name = main_name.clone();
            target_name.push(suffix);
            let target = temp_dir.join(target_name);
            match std::fs::metadata(&source) {
                Ok(metadata) if metadata.is_file() => {
                    let stamp = match file_stamp(&source) {
                        Ok(Some(stamp)) => stamp,
                        Ok(None) => {
                            retry = true;
                            break;
                        }
                        Err(error) if is_retryable_io(&error) => {
                            last_retryable = true;
                            retry = true;
                            break;
                        }
                        Err(_) => {
                            retry = true;
                            break;
                        }
                    };
                    sources.push((source, target));
                    before.push(Some(stamp));
                }
                Ok(_) => {
                    retry = true;
                    break;
                }
                Err(error) if error.kind() == ErrorKind::NotFound => {
                    before.push(None);
                }
                Err(error) if is_retryable_io(&error) => {
                    last_retryable = true;
                    retry = true;
                    break;
                }
                Err(_) => {
                    retry = true;
                    break;
                }
            }
        }
        if !retry && before.first().is_none_or(Option::is_none) {
            // A sidecar without a main database cannot be opened consistently.
            if before.iter().skip(1).any(Option::is_some) {
                retry = true;
            } else {
                return Ok(None);
            }
        }
        if !retry {
            let mut copied: Vec<FileStamp> = Vec::with_capacity(sources.len());
            for (source, target) in &sources {
                match copy_file_hashed(source, target) {
                    Ok(stamp) => copied.push(stamp),
                    Err(error) => {
                        if is_retryable_io(&error) {
                            last_retryable = true;
                        }
                        retry = true;
                        break;
                    }
                }
            }
            if !retry {
                // Verify against fresh source reads and confirm the source
                // file set did not change while copying.
                let mut after_sources: Vec<(PathBuf, Option<FileStamp>)> = Vec::new();
                for suffix in suffixes {
                    let source = if suffix.is_empty() {
                        source_main.to_path_buf()
                    } else {
                        sibling_path(source_main, suffix)
                    };
                    match file_stamp(&source) {
                        Ok(stamp) => after_sources.push((source, stamp)),
                        Err(error) if is_retryable_io(&error) => {
                            last_retryable = true;
                            retry = true;
                            break;
                        }
                        Err(_) => {
                            retry = true;
                            break;
                        }
                    }
                }
                if !retry {
                    let mut index = 0usize;
                    for (_, after) in &after_sources {
                        if after.is_some() {
                            if before.get(index).and_then(Option::as_ref).is_none()
                                || copied.get(index).is_none()
                            {
                                retry = true;
                                break;
                            }
                            if before[index].as_ref() != copied.get(index)
                                || after.as_ref() != copied.get(index)
                            {
                                retry = true;
                                break;
                            }
                            index += 1;
                        } else if before.get(index).and_then(Option::as_ref).is_some() {
                            retry = true;
                            break;
                        } else {
                            index += 1;
                        }
                    }
                }
            }
        }
        if !retry {
            return Ok(Some(target_main));
        }
        for (_, target) in &sources {
            let _ = std::fs::remove_file(target);
        }
        if attempt + 1 < SNAPSHOT_ATTEMPTS {
            retry_delay(attempt);
        }
    }
    Err(McpError::new(
        if last_retryable { "data_unreadable" } else { "data_busy" },
        "数据正在写入，无法取得一致的只读快照，请稍后重试",
    ))
}

fn require_tables(conn: &Connection, required_any: &[&str]) -> Result<bool, McpError> {
    let mut any = false;
    for table in required_any {
        let exists: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
                [table],
                |row| row.get(0),
            )
            .map_err(|_| McpError::new("schema_corrupt", "数据库结构损坏，无法读取"))?;
        if exists > 0 {
            any = true;
        }
    }
    Ok(any)
}

fn table_exists(conn: &Connection, table: &str) -> Result<bool, McpError> {
    let exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
            [table],
            |row| row.get(0),
        )
        .map_err(|_| McpError::new("schema_corrupt", "数据库结构损坏，无法读取"))?;
    Ok(exists > 0)
}

/// Validate the temp copy before any store migration runs. An empty file is a
/// transiently initialized database and is allowed to create its schema in the
/// temp copy; any non-empty file must pass `quick_check`, stay within the
/// supported `user_version` and contain the required tables.
fn preflight_sqlite(path: &Path, required: &[&str], one_of: bool) -> Result<i64, McpError> {
    let len = std::fs::metadata(path)
        .map(|metadata| metadata.len())
        .map_err(|_| McpError::new("data_unreadable", "无法读取数据库快照"))?;
    let conn = Connection::open(path)
        .map_err(|_| McpError::new("schema_corrupt", "数据库损坏或无法打开"))?;
    let quick: String = conn
        .query_row("PRAGMA quick_check", [], |row| row.get(0))
        .map_err(|_| McpError::new("schema_corrupt", "数据库损坏或无法打开"))?;
    if quick != "ok" {
        return Err(McpError::new("schema_corrupt", "数据库完整性检查失败"));
    }
    let user_version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(|_| McpError::new("schema_corrupt", "数据库版本信息损坏"))?;
    if user_version > SQLITE_SCHEMA_MAX_USER_VERSION {
        return Err(McpError::new(
            "schema_too_new",
            format!(
                "数据库 schema 版本 {user_version} 高于当前支持版本 {SQLITE_SCHEMA_MAX_USER_VERSION}"
            ),
        ));
    }
    if len > 0 {
        if one_of {
            if !require_tables(&conn, required)? {
                return Err(McpError::new(
                    "schema_corrupt",
                    "数据库缺少必要的数据表",
                ));
            }
        } else {
            for table in required {
                if !table_exists(&conn, table)? {
                    return Err(McpError::new(
                        "schema_corrupt",
                        "数据库缺少必要的数据表",
                    ));
                }
            }
        }
    }
    Ok(user_version)
}

fn store_error(error: String) -> McpError {
    if error.contains("版本不受支持") || error.contains("归档版本") {
        McpError::new("schema_too_new", "数据结构版本高于当前支持版本")
    } else {
        McpError::new("schema_corrupt", "数据库内容损坏或结构不兼容")
    }
}

fn load_activity(root: &Path, temp_dir: &Path) -> Result<Option<SqliteModule<ActivityStore>>, McpError> {
    let source = root.join("db").join("activity.sqlite");
    let Some(copy) = copy_sqlite_snapshot(&source, temp_dir)? else {
        return Ok(None);
    };
    let user_version = preflight_sqlite(&copy, &["minute_activity"], false)?;
    let store = ActivityStore::open(&copy).map_err(store_error)?;
    // Validates archive headers/version even for callers that do not query it.
    store.archive_summary().map_err(store_error)?;
    Ok(Some(SqliteModule { store, user_version }))
}

fn load_foreground(root: &Path, temp_dir: &Path) -> Result<Option<SqliteModule<UsageStore>>, McpError> {
    let source = root.join("db").join("foreground.sqlite");
    let Some(copy) = copy_sqlite_snapshot(&source, temp_dir)? else {
        return Ok(None);
    };
    // Pre-v3 databases used `app_sessions`; `UsageStore::open` migrates the
    // temp copy non-destructively, so either table is accepted here.
    let user_version = preflight_sqlite(&copy, &["daily_usage", "app_sessions"], true)?;
    let store = UsageStore::open(&copy).map_err(store_error)?;
    Ok(Some(SqliteModule { store, user_version }))
}

fn load_network(root: &Path, temp_dir: &Path) -> Result<Option<SqliteModule<NetworkStore>>, McpError> {
    let source = root.join("db").join("network.sqlite");
    let Some(copy) = copy_sqlite_snapshot(&source, temp_dir)? else {
        return Ok(None);
    };
    let user_version = preflight_sqlite(&copy, &["daily_traffic"], false)?;
    let store = NetworkStore::open(&copy).map_err(store_error)?;
    Ok(Some(SqliteModule { store, user_version }))
}

fn load_sessions(root: &Path, temp_dir: &Path) -> Result<Option<SqliteModule<SessionStore>>, McpError> {
    let source = root.join("db").join("sessions.sqlite");
    let Some(copy) = copy_sqlite_snapshot(&source, temp_dir)? else {
        return Ok(None);
    };
    let user_version = preflight_sqlite(
        &copy,
        &[
            "task_sessions",
            "task_session_segments",
            "task_session_idle_segments",
            "task_session_settings",
        ],
        false,
    )?;
    let store = SessionStore::open_snapshot(&copy).map_err(store_error)?;
    Ok(Some(SqliteModule { store, user_version }))
}

enum JsonRead {
    Absent,
    Text(String),
}

fn read_text_stable(path: &Path) -> Result<JsonRead, McpError> {
    let mut last_error: Option<std::io::Error> = None;
    for attempt in 0..JSON_IO_ATTEMPTS {
        match std::fs::read_to_string(path) {
            Ok(text) => return Ok(JsonRead::Text(text)),
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(JsonRead::Absent),
            Err(error) if is_retryable_io(&error) => {
                last_error = Some(error);
            }
            Err(_) => {
                return Err(McpError::new("data_unreadable", "无法读取本地数据文件"));
            }
        }
        if attempt + 1 < JSON_IO_ATTEMPTS {
            retry_delay(attempt);
        }
    }
    Err(McpError::new(
        if last_error.as_ref().is_some_and(is_retryable_io) {
            "data_busy"
        } else {
            "data_unreadable"
        },
        "数据文件正被占用，无法读取",
    ))
}

pub(super) enum JsonParseFailure {
    Corrupt,
    TooNew,
}

/// Read + validate a JSON document with bounded retries for both transient
/// Windows sharing violations during atomic rename and a partially observed
/// replacement window. A genuinely corrupt file still fails closed after the
/// retry budget.
pub(super) fn load_json_module<T>(
    path: &Path,
    parse: impl Fn(&str) -> Result<T, JsonParseFailure>,
    too_new_message: &str,
    corrupt_message: &str,
) -> Result<Option<T>, McpError> {
    for attempt in 0..JSON_PARSE_ATTEMPTS {
        let text = match read_text_stable(path)? {
            JsonRead::Absent => return Ok(None),
            JsonRead::Text(text) => text,
        };
        match parse(&text) {
            Ok(module) => return Ok(Some(module)),
            Err(JsonParseFailure::TooNew) => {
                return Err(McpError::new("schema_too_new", too_new_message));
            }
            Err(JsonParseFailure::Corrupt) => {
                if attempt + 1 < JSON_PARSE_ATTEMPTS {
                    retry_delay(attempt);
                    continue;
                }
                return Err(McpError::new("schema_corrupt", corrupt_message));
            }
        }
    }
    Err(McpError::new("schema_corrupt", corrupt_message))
}

fn header_version(text: &str, supported: u32) -> Result<u32, JsonParseFailure> {
    let value: Value = serde_json::from_str(text).map_err(|_| JsonParseFailure::Corrupt)?;
    let object = value.as_object().ok_or(JsonParseFailure::Corrupt)?;
    let raw = object
        .get("version")
        .and_then(Value::as_u64)
        .ok_or(JsonParseFailure::Corrupt)?;
    if raw > u64::from(supported) {
        return Err(JsonParseFailure::TooNew);
    }
    u32::try_from(raw)
        .ok()
        .filter(|version| *version >= 1)
        .ok_or(JsonParseFailure::Corrupt)
}

#[derive(Deserialize)]
struct TodoFile {
    version: u32,
    #[serde(default)]
    items: Vec<TodoItem>,
}

#[derive(Deserialize)]
struct MeetingFile {
    version: u32,
    #[serde(default)]
    items: Vec<MeetingItem>,
}

fn load_todos(
    root: &Path,
    _today: NaiveDate,
) -> Result<Option<JsonModule<TodoData>>, McpError> {
    load_json_module(
        &root.join("todos.json"),
        |text| {
            let source_version = header_version(text, TODO_SCHEMA_VERSION)?;
            let (preview, normalized) =
                todo::normalize_import_text(text).map_err(|_| JsonParseFailure::Corrupt)?;
            if preview.version != source_version {
                return Err(JsonParseFailure::Corrupt);
            }
            let file: TodoFile =
                serde_json::from_str(&normalized).map_err(|_| JsonParseFailure::Corrupt)?;
            if file.version != TODO_SCHEMA_VERSION {
                return Err(JsonParseFailure::Corrupt);
            }
            Ok(JsonModule {
                data: TodoData { items: file.items },
                file_version: source_version,
            })
        },
        "todos.json 版本高于当前支持版本",
        "todos.json 损坏或格式无效",
    )
}

fn load_meetings(
    root: &Path,
    today: NaiveDate,
) -> Result<Option<JsonModule<MeetingData>>, McpError> {
    load_json_module(
        &root.join("meetings.json"),
        |text| {
            let source_version = header_version(text, MEETING_SCHEMA_VERSION)?;
            let (version, _count, normalized) = meeting::normalize_archive_text(text, today)
                .map_err(|_| JsonParseFailure::Corrupt)?;
            if version != source_version {
                return Err(JsonParseFailure::Corrupt);
            }
            let file: MeetingFile =
                serde_json::from_str(&normalized).map_err(|_| JsonParseFailure::Corrupt)?;
            if file.version != MEETING_SCHEMA_VERSION {
                return Err(JsonParseFailure::Corrupt);
            }
            Ok(JsonModule {
                data: MeetingData { items: file.items },
                file_version: source_version,
            })
        },
        "meetings.json 版本高于当前支持版本",
        "meetings.json 损坏或格式无效",
    )
}

#[derive(Deserialize)]
struct PrivacyFile {
    #[serde(default)]
    ignored_apps: Vec<String>,
}

fn load_privacy(root: &Path) -> Result<PrivacyState, McpError> {
    for attempt in 0..JSON_PARSE_ATTEMPTS {
        let text = match read_text_stable(&root.join("privacy-settings.json")) {
            Ok(JsonRead::Absent) => {
                let gate = CollectionGate::new();
                return Ok(PrivacyState {
                    ignored_apps: Vec::new(),
                    gate,
                });
            }
            Ok(JsonRead::Text(text)) => text,
            Err(error) if error.code == "data_busy" => {
                return Err(McpError::new("privacy_settings_unreadable", "无法读取隐私设置"));
            }
            Err(_) => {
                return Err(McpError::new("privacy_settings_unreadable", "无法读取隐私设置"));
            }
        };
        let parsed = serde_json::from_str::<PrivacyFile>(&text);
        match parsed {
            Ok(file) => {
                let ignored_apps = sanitize_ignored_apps(&file.ignored_apps);
                let gate = CollectionGate::new();
                gate.set_ignored_apps(ignored_apps.clone());
                return Ok(PrivacyState { ignored_apps, gate });
            }
            Err(_) if attempt + 1 < JSON_PARSE_ATTEMPTS => {
                retry_delay(attempt);
            }
            Err(_) => {
                return Err(McpError::new(
                    "privacy_settings_invalid",
                    "隐私设置损坏，拒绝返回可能包含被忽略应用的数据",
                ));
            }
        }
    }
    Err(McpError::new(
        "privacy_settings_invalid",
        "隐私设置损坏，拒绝返回可能包含被忽略应用的数据",
    ))
}

impl Snapshot {
    pub fn load(data_root: &Path, today: NaiveDate) -> Result<Self, McpError> {
        if !data_root.is_dir() {
            return Err(McpError::new(
                "data_unreadable",
                "数据目录不存在或不可读",
            ));
        }
        let temp = TempGuard::create()?;
        let privacy = load_privacy(data_root)?;
        let todos = load_todos(data_root, today)?;
        let meetings = load_meetings(data_root, today)?;
        let activity = load_activity(data_root, &temp.dir)?;
        let foreground = load_foreground(data_root, &temp.dir)?;
        let network = load_network(data_root, &temp.dir)?;
        let sessions = load_sessions(data_root, &temp.dir)?;
        Ok(Self {
            activity,
            foreground,
            network,
            sessions,
            todos,
            meetings,
            privacy,
            _temp: temp,
        })
    }

    pub fn is_ignored(&self, app: &str) -> bool {
        self.privacy.gate.is_app_ignored(app)
    }

    pub fn ignored_apps_count(&self) -> usize {
        self.privacy.ignored_apps.len()
    }

    pub fn categories(&self) -> Result<Vec<CategoryDef>, McpError> {
        match &self.foreground {
            Some(module) => module
                .store
                .categories()
                .list_categories()
                .map_err(|_| McpError::new("schema_corrupt", "应用分类数据损坏")),
            None => Ok(crate::timeline::builtin_categories()),
        }
    }

    pub fn category_of(&self, app: &str) -> String {
        match &self.foreground {
            Some(module) => module.store.category_of(app),
            None => categorize(app).as_str().to_string(),
        }
    }

    pub fn activity_buckets_filtered(
        &self,
        start: &str,
        end: &str,
    ) -> Result<Vec<Bucket>, McpError> {
        let Some(module) = &self.activity else {
            return Ok(Vec::new());
        };
        let rows = module
            .store
            .range(start, end)
            .map_err(|error| store_error(error))?;
        Ok(rows
            .into_iter()
            .filter(|bucket| !self.is_ignored(&bucket.app))
            .collect())
    }

    pub fn foreground_rows_filtered(
        &self,
        start: &str,
        end: &str,
    ) -> Result<Vec<UsageBackupRow>, McpError> {
        let Some(module) = &self.foreground else {
            return Ok(Vec::new());
        };
        let rows = module
            .store
            .snapshot()
            .map_err(|_| McpError::new("schema_corrupt", "前台使用数据损坏"))?;
        Ok(rows
            .into_iter()
            .filter(|row| {
                row.seconds > 0
                    && row.date.as_str() >= start
                    && row.date.as_str() <= end
                    && !self.is_ignored(&row.app)
            })
            .collect())
    }

    pub fn hourly_for_day_filtered(&self, date: &str) -> Result<Vec<HourlyBackupRow>, McpError> {
        let Some(module) = &self.foreground else {
            return Ok(Vec::new());
        };
        let rows = module
            .store
            .hourly_for_day(date)
            .map_err(|_| McpError::new("schema_corrupt", "前台小时数据损坏"))?;
        Ok(rows
            .into_iter()
            .filter(|row| row.seconds > 0 && !self.is_ignored(&row.app))
            .collect())
    }

    pub fn segments_for_day_filtered(
        &self,
        date: &str,
    ) -> Result<Vec<ForegroundSegment>, McpError> {
        let Some(module) = &self.foreground else {
            return Ok(Vec::new());
        };
        let rows = module
            .store
            .segments_for_day(date)
            .map_err(|_| McpError::new("schema_corrupt", "前台区段数据损坏"))?;
        Ok(rows
            .into_iter()
            .filter(|row| row.end_secs > row.start_secs && !self.is_ignored(&row.app))
            .collect())
    }

    pub fn network_days(&self) -> Result<Vec<DailyTraffic>, McpError> {
        let Some(module) = &self.network else {
            return Ok(Vec::new());
        };
        module
            .store
            .all_days()
            .map_err(|_| McpError::new("schema_corrupt", "网络流量数据损坏"))
    }

    pub fn network_day(&self, date: &str) -> Result<Option<DailyTraffic>, McpError> {
        let Some(module) = &self.network else {
            return Ok(None);
        };
        module
            .store
            .day(date)
            .map_err(|_| McpError::new("schema_corrupt", "网络流量数据损坏"))
    }

    pub fn sessions_for_clock(&self, now_ms: i64) -> Result<Vec<TaskSession>, McpError> {
        let Some(module) = &self.sessions else {
            return Ok(Vec::new());
        };
        module
            .store
            .list_sessions(None, now_ms, &BTreeMap::new())
            .map_err(|_| McpError::new("schema_corrupt", "任务会话数据损坏"))
    }

    pub fn activity_archive_summary(&self) -> Result<Option<ActivityArchiveSummary>, McpError> {
        let Some(module) = &self.activity else {
            return Ok(None);
        };
        module.store.archive_summary().map(Some).map_err(store_error)
    }

    /// Distinct local dates with at least one non-ignored foreground segment.
    pub fn foreground_segment_dates(&self) -> Result<BTreeSet<String>, McpError> {
        let Some(module) = &self.foreground else {
            return Ok(BTreeSet::new());
        };
        let rows = module
            .store
            .snapshot_segments()
            .map_err(|_| McpError::new("schema_corrupt", "前台区段数据损坏"))?;
        Ok(rows
            .into_iter()
            .filter(|row| row.end_secs > row.start_secs && !self.is_ignored(&row.app))
            .map(|row| row.date)
            .collect())
    }
}
