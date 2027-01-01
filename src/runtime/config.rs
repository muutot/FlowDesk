use super::*;

#[cfg(test)]
mod tests;

/// How a [`Runtime`] chooses its configuration and data roots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeMode {
    /// Installed/portable desktop app: config and logs live beside the
    /// executable, databases live in the sibling `db` directory, and the old
    /// per-user databases / bare working-directory database are migrated or
    /// adopted once.
    DesktopPortable,
    /// Optional localhost API service rooted at its working directory: reads
    /// `config.json` there when present, adopts a bare working-directory
    /// `monitor.sqlite` when creating the first config, and never inherits the
    /// executable/per-user desktop fallbacks.
    CompatService,
    /// Smoke/resource verification: always uses defaults under an isolated
    /// temp root and never reads user config, working-directory databases or
    /// environment overrides.
    TestIsolated,
}

/// Normalize a relative database path and reject anything that could escape
/// its designated `db` directory. Absolute paths and `:memory:` are returned as
/// `None` because they are explicit operator choices rather than portable
/// relative paths.
pub(super) fn relative_db_path(file: &str) -> Result<Option<PathBuf>, String> {
    if file == ":memory:" {
        return Ok(None);
    }
    if file.trim().is_empty() {
        return Err("数据库路径不能为空".into());
    }
    let path = Path::new(file);
    if path.is_absolute() {
        return Ok(None);
    }
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => normalized.push(part),
            Component::CurDir => {}
            Component::ParentDir => {
                return Err(format!("数据库相对路径不能逃出 db 目录: {file}"));
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(format!("数据库路径无效: {file}"));
            }
        }
    }
    if normalized.as_os_str().is_empty() {
        return Err(format!("数据库路径无效: {file}"));
    }
    Ok(Some(normalized))
}

/// Resolve a configured database path against the portable `db` directory.
/// Relative paths are validated so `..` cannot escape it; absolute paths are
/// kept untouched for backwards compatibility with explicit operator configs.
pub(super) fn resolve_db_path(file: &mut String, dir: &Path) -> Result<(), String> {
    if let Some(relative) = relative_db_path(file)? {
        *file = dir.join(relative).to_string_lossy().to_string();
    }
    Ok(())
}

pub(super) fn validate_config_db_paths(cfg: &Config) -> Result<(), String> {
    relative_db_path(&cfg.database.sqlite.path)?;
    if let Some(fallback) = &cfg.database.mongodb.fallback {
        relative_db_path(&fallback.path)?;
    }
    Ok(())
}

/// Validate and normalize a configured log file path into relative parts.
/// `Ok(None)` means an absolute path (an explicit operator choice that stays
/// untouched). Relative paths accept only normal components and must not
/// escape; a single legacy leading `logs` component (from the default
/// `logs/monitor.log`) is stripped because the log directory already points at
/// `logs`.
fn log_path_parts(file: &str) -> Result<Option<Vec<std::ffi::OsString>>, String> {
    if file.trim().is_empty() {
        return Err("日志路径不能为空".into());
    }
    let path = Path::new(file);
    if path.is_absolute() {
        return Ok(None);
    }
    let mut parts: Vec<std::ffi::OsString> = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => parts.push(part.to_os_string()),
            Component::CurDir => {}
            Component::ParentDir => {
                return Err(format!("日志相对路径不能逃出 logs 目录: {file}"));
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(format!("日志路径无效: {file}"));
            }
        }
    }
    if parts.first().and_then(|part| part.to_str()) == Some("logs") {
        parts.remove(0);
    }
    if parts.is_empty() {
        return Err(format!("日志路径无效: {file}"));
    }
    Ok(Some(parts))
}

/// Check a configured log path without resolving it against the logs
/// directory. Mirrors [`resolve_log_path`] so the config editor rejects the
/// same paths that would fail startup.
pub(super) fn validate_log_path(file: &str) -> Result<(), String> {
    log_path_parts(file).map(|_| ())
}

/// Resolve a configured log file against the portable `logs` directory.
/// Relative paths are validated by [`log_path_parts`]; absolute paths are
/// explicit operator choices and stay untouched.
pub(super) fn resolve_log_path(file: &mut String, log_dir: &Path) -> Result<(), String> {
    let Some(parts) = log_path_parts(file)? else {
        return Ok(());
    };
    let mut relative = PathBuf::new();
    for part in parts {
        relative.push(part);
    }
    *file = log_dir.join(relative).to_string_lossy().to_string();
    Ok(())
}

/// Copy, never move, the old per-user app-data databases into the portable
/// `db` directory on first run. The originals stay untouched so a rollback to
/// a previous build keeps working, and an interrupted copy just retries.
///
/// Only the two main databases are migrated. Their `-wal`/`-shm` sidecars are
/// deliberately NOT copied: replaying a stale WAL over a newer main file can
/// silently revert months of history. `copy_database_consistently` opens each
/// source read-only and uses `VACUUM INTO`, which folds any committed WAL
/// content into a single static image with no sidecars.
pub(super) fn migrate_legacy_databases(db_dir: &Path) {
    let Some(appdata) = std::env::var_os("APPDATA") else {
        return;
    };
    let root = std::path::PathBuf::from(appdata);
    // Read both directory names: the first is a pre-release build,
    // the second is the original identity used by older installs.
    let legacy_dirs = [
        root.join("dev.input.desktop"),
        root.join("top.keymouse.monitor"),
    ];
    for file in ["monitor.sqlite", "activity.sqlite"] {
        let target = db_dir.join(file);
        // Never clobber data that is already newer here; a partially
        // migrated run leaves both sides intact.
        if target.exists() {
            continue;
        }
        for legacy_dir in &legacy_dirs {
            let source = legacy_dir.join(file);
            if !source.exists() {
                continue;
            }
            match crate::storage::copy_database_consistently(&source, &target) {
                Ok(()) => {
                    tinfo!("storage", "已从 {} 迁移 {}", legacy_dir.display(), file);
                    break;
                }
                Err(e) => twarn!("storage", "迁移 {} 失败：{}", file, e),
            }
        }
    }
}

pub(super) fn load_config(dir: &Path, mode: RuntimeMode) -> Result<Config, String> {
    match mode {
        RuntimeMode::TestIsolated => Ok(Config::default()),
        RuntimeMode::DesktopPortable => {
            let exe_dir = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(Path::to_path_buf));
            let cwd = std::env::current_dir().ok();
            let config = load_config_with(dir, exe_dir.as_deref(), cwd.as_deref())?;
            // Best-effort: the portable config holds Mongo credentials and the
            // E2E passphrase; restrict it to the current user and SYSTEM
            // instead of inheriting the executable directory's ACL.
            harden_private_path(&dir.join("config.json"));
            Ok(config)
        }
        RuntimeMode::CompatService => load_config_with(dir, None, Some(dir)),
    }
}

/// Best-effort DACL hardening for files/directories holding portable secrets
/// or statistics. Failures only warn; startup must not be blocked.
pub(super) fn harden_private_path(path: &Path) {
    if let Err(error) = crate::security::restrict_to_current_user(path) {
        twarn!(
            "runtime",
            "收紧 {} 权限失败（便携目录需保持用户私有）：{}",
            path.display(),
            error
        );
    }
}

/// Reject a whitespace-only `sync.passphrase` (which used to silently disable
/// E2E encryption); `null` and `""` remain explicit plaintext choices.
pub(super) fn validate_sync_passphrase(cfg: &Config) -> Result<(), String> {
    if let Some(sync) = cfg.database.mongodb.sync.as_ref() {
        sync.validate_passphrase()
            .map_err(|e| format!("config.json 无效: {e}"))?;
    }
    Ok(())
}

/// Load (or create) `dir/config.json`. Relative database paths are persisted
/// as relative strings so moving a portable directory keeps pointing at the
/// moved `db` folder; they are resolved and containment-checked by
/// [`prepare_runtime_config`]. Legacy executable fallback and bare
/// working-directory database adoption are only used when explicit paths are
/// supplied: portable desktop passes its exe/cwd directories, while compat
/// service passes its working directory as `cwd` to preserve bare-db adoption.
pub(super) fn load_config_with(
    dir: &Path,
    exe_dir: Option<&Path>,
    cwd: Option<&Path>,
) -> Result<Config, String> {
    let target = dir.join("config.json");
    if !target.exists() {
        // Config lives beside the executable; the database directory never
        // holds a config. Only inherit from an old config found next to the
        // executable itself, so launching from an unrelated folder cannot
        // silently bind this app to that folder's database.
        let old = exe_dir.filter(|p| *p != dir && p.join("config.json").exists());
        let mut cfg = if let Some(old) = old {
            let cfg: Config = serde_json::from_str(
                &std::fs::read_to_string(old.join("config.json")).map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
            cfg
        } else {
            Config::default()
        };
        // Existing bare monitor.sqlite without config: keep its absolute path.
        if old.is_none() {
            if let Some(cwd) = cwd {
                if cwd.join("monitor.sqlite").exists() {
                    cfg.database.sqlite.path = cwd.join("monitor.sqlite").to_string_lossy().into();
                }
            }
        }
        validate_sync_passphrase(&cfg)?;
        validate_config_db_paths(&cfg)?;
        std::fs::write(
            &target,
            serde_json::to_string_pretty(&cfg).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    let cfg: Config =
        serde_json::from_str(&std::fs::read_to_string(target).map_err(|e| e.to_string())?)
            .map_err(|e| format!("config.json 无效: {}", e))?;
    // Every declared sync mode now drains on reconnect; reject unknown values
    // so a typo cannot silently disable backup reconciliation.
    let modes = [
        cfg.database.sqlite.backup.as_ref().map(|b| &b.sync_mode),
        cfg.database.mongodb.fallback.as_ref().map(|f| &f.sync_mode),
    ];
    for mode in modes.into_iter().flatten() {
        if !matches!(mode, FallbackSyncMode::Immediate | FallbackSyncMode::Tick) {
            return Err("config.json 无效: sync_mode 只支持 immediate 或 tick".into());
        }
    }
    validate_sync_passphrase(&cfg)?;
    validate_config_db_paths(&cfg)?;
    Ok(cfg)
}

/// Prepare the effective config and its isolated data directories for `dir`.
/// All relative databases resolve under `dir/db` and relative logs under
/// `dir/logs`; `TestIsolated` never reads or writes a user config file.
pub(super) fn prepare_runtime_config(
    dir: &Path,
    mode: RuntimeMode,
) -> Result<(Config, PathBuf, PathBuf), String> {
    let db_dir = dir.join("db");
    let log_dir = dir.join("logs");
    std::fs::create_dir_all(&db_dir).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&log_dir).map_err(|e| e.to_string())?;
    if mode == RuntimeMode::DesktopPortable {
        // Portable databases and logs (and files created inside later) must be
        // private to the current user; config.json is hardened in load_config
        // right after it is created/read.
        harden_private_path(&db_dir);
        harden_private_path(&log_dir);
    }
    let mut config = load_config(dir, mode)?;
    resolve_db_path(&mut config.database.sqlite.path, &db_dir)?;
    if let Some(fallback) = &mut config.database.mongodb.fallback {
        resolve_db_path(&mut fallback.path, &db_dir)?;
    }
    // A relative log file is placed under the sibling `logs` directory; an
    // absolute path from config keeps its location. Legacy configs storing
    // the default `logs/monitor.log` must not nest into `logs/logs/...`.
    resolve_log_path(&mut config.log.file, &log_dir)?;
    if let Some(parent) = Path::new(&config.log.file).parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    Ok((config, db_dir, log_dir))
}

/// Location of the portable `config.json` edited by the preferences UI.
pub(super) fn config_file_path(dir: &Path) -> PathBuf {
    dir.join("config.json")
}

/// Read the raw persisted `config.json` for the preferences editor. Unlike
/// [`Runtime::config`], relative database and log paths stay relative so
/// saving them back keeps a portable directory movable. A missing file yields
/// defaults; a malformed file is reported instead of being silently replaced.
pub(super) fn read_persisted_config(dir: &Path) -> Result<Config, String> {
    let target = config_file_path(dir);
    if !target.exists() {
        return Ok(Config::default());
    }
    let text = std::fs::read_to_string(&target)
        .map_err(|e| format!("读取 config.json 失败：{e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("config.json 无效: {e}"))
}

/// Relative database files placed in a subdirectory only work when that
/// directory already exists under `<dir>/db`: `Connection::open` panics on a
/// missing parent. Absolute paths get the same parent check. SQLite can also
/// fail when the target is a directory or contains invalid Windows file-name
/// characters, so those are rejected before the next launch.
fn validate_db_parent(dir: &Path, file: &str) -> Result<(), String> {
    if file == ":memory:" {
        return Ok(());
    }
    let (parent, target) = match relative_db_path(file)? {
        Some(relative) => {
            let target = dir.join("db").join(relative);
            (target.parent().map(Path::to_path_buf), target)
        }
        None => {
            let target = PathBuf::from(file);
            (
                target
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .map(Path::to_path_buf),
                target,
            )
        }
    };
    if let Some(parent) = parent {
        if !parent.exists() {
            return Err(format!(
                "数据库目录不存在：{}；请先创建该目录，或改用 db 目录下的简单文件名",
                parent.display()
            ));
        }
        if !parent.is_dir() {
            return Err(format!("数据库目录无效：{} 不是目录", parent.display()));
        }
    }
    if target.exists() && target.is_dir() {
        return Err(format!("数据库路径指向目录：{}", target.display()));
    }
    Ok(())
}

fn validate_db_path_chars(file: &str) -> Result<(), String> {
    if file == ":memory:" {
        return Ok(());
    }
    for component in Path::new(file).components() {
        if let Component::Normal(part) = component {
            let text = part.to_string_lossy();
            if text.chars().any(|c| {
                c.is_control() || matches!(c, '<' | '>' | '"' | '|' | '?' | '*' | ':')
            }) {
                return Err(format!("数据库路径包含不允许的文件名字符：{file}"));
            }
        }
    }
    Ok(())
}

fn validate_table_name_field(value: &str, field: &str) -> Result<(), String> {
    crate::database::validate_table_name(value).map_err(|e| format!("{field} 无效：{e}"))
}

/// Whether startup constructs a MongoDB client/backend for this config: always
/// for a MongoDB primary, and for a SQLite primary only when its backup is
/// enabled with the MongoDB target.
fn mongo_backend_active(db: &crate::config::DatabaseConfig) -> bool {
    match db.backend.to_lowercase().as_str() {
        "mongodb" | "mongo" => true,
        "sqlite" => db
            .sqlite
            .backup
            .as_ref()
            .is_some_and(|backup| backup.enable && backup.target.to_lowercase() == "mongodb"),
        _ => false,
    }
}

fn mongo_name_invalid(value: &str) -> bool {
    value.chars().any(|c| {
        c.is_whitespace()
            || c.is_control()
            || matches!(
                c,
                '/' | '\\' | '.' | '"' | '$' | '*' | '<' | '>' | ':' | '|' | '?' | '&' | '#'
            )
    })
}

/// Validate every field the runtime reads from `config.json`. Startup silently
/// clamps or falls back some invalid values (listener, log level/rotation, save
/// interval, archive days, log byte limits) and panics on a bad SQLite table
/// name, so the preferences editor rejects them before writing a config that
/// would break (or silently ignore part of) the next launch.
pub(super) fn validate_config(dir: &Path, cfg: &Config) -> Result<(), String> {
    let db = &cfg.database;
    let backend = db.backend.to_lowercase();
    if !matches!(backend.as_str(), "sqlite" | "mongodb" | "mongo") {
        return Err(format!(
            "database.backend 无效：只支持 sqlite、mongodb 或 mongo（当前为 {:?}）",
            db.backend
        ));
    }
    let sqlite_primary = backend == "sqlite";
    let mongo_active = mongo_backend_active(db);

    // Relative path syntax is checked by startup for both paths regardless of
    // which backend is active, so keep rejecting escaping/empty paths.
    relative_db_path(&db.sqlite.path).map_err(|e| format!("database.sqlite.path：{e}"))?;
    validate_db_path_chars(&db.sqlite.path).map_err(|e| format!("database.sqlite.path：{e}"))?;
    if sqlite_primary {
        validate_db_parent(dir, &db.sqlite.path)
            .map_err(|e| format!("database.sqlite.path：{e}"))?;
        validate_table_name_field(&db.sqlite.table, "database.sqlite.table")?;
        if let Some(backup) = &db.sqlite.backup {
            if backup.enable && backup.target.to_lowercase() != "mongodb" {
                return Err(format!(
                    "database.sqlite.backup.target 目前只支持 mongodb（当前为 {:?}）",
                    backup.target
                ));
            }
        }
    }
    if let Some(fallback) = &db.mongodb.fallback {
        relative_db_path(&fallback.path)
            .map_err(|e| format!("database.mongodb.fallback.path：{e}"))?;
        validate_db_path_chars(&fallback.path)
            .map_err(|e| format!("database.mongodb.fallback.path：{e}"))?;
        // The fallback SQLite database is only opened for a MongoDB primary
        // with fallback enabled; match startup instead of rejecting inactive
        // legacy settings.
        if matches!(backend.as_str(), "mongodb" | "mongo") && fallback.enable {
            validate_db_parent(dir, &fallback.path)
                .map_err(|e| format!("database.mongodb.fallback.path：{e}"))?;
            validate_table_name_field(&fallback.table, "database.mongodb.fallback.table")?;
        }
    }

    let mongo = &db.mongodb;
    // The sync passphrase is validated while loading config even when MongoDB
    // is not the active backend, so whitespace-only values stay rejected.
    if let Some(sync) = &mongo.sync {
        sync.validate_passphrase()
            .map_err(|e| format!("database.mongodb.sync：{e}"))?;
    }
    if mongo_active {
        // build_uri percent-encodes credentials/replicaSet/authSource/appName,
        // so only the raw-spliced database path and host list need checks.
        if !matches!(mongo.protocol.as_str(), "mongodb" | "mongodb+srv") {
            return Err(format!(
                "database.mongodb.protocol 无效：只支持 mongodb 或 mongodb+srv（当前为 {:?}）",
                mongo.protocol
            ));
        }
        if mongo.database.trim().is_empty() {
            return Err("database.mongodb.database 不能为空".into());
        }
        if mongo_name_invalid(&mongo.database) {
            return Err(
                "database.mongodb.database 不能包含空白字符、URI 保留字符或 MongoDB 名非法字符（/ \\ . \" $ * < > : | ? & #）"
                    .into(),
            );
        }
        if mongo.collection.trim().is_empty() || mongo.collection.chars().any(char::is_whitespace) {
            return Err("database.mongodb.collection 不能为空，也不能包含空白字符".into());
        }
        // replicaSet, authSource and appName are percent-encoded by
        // `common::database::build_uri`, so spaces and URI punctuation there
        // are valid; `authSource: ""` is skipped like a default. Only hosts are
        // spliced into the authority verbatim and still need character checks.
        if let Some(hosts) = &mongo.hosts {
            for (index, host) in hosts.iter().enumerate() {
                if host.trim().is_empty() {
                    return Err(format!("database.mongodb.hosts 第 {} 项不能为空", index + 1));
                }
                if host
                    .chars()
                    .any(|c| c.is_whitespace() || matches!(c, ',' | '/' | '?' | '#' | '@'))
                {
                    return Err(format!(
                        "database.mongodb.hosts 第 {} 项不能包含空白、逗号或 URI 保留字符：{host}",
                        index + 1
                    ));
                }
            }
        }
    }

    if cfg.host.trim().is_empty() || cfg.host.chars().any(char::is_whitespace) {
        return Err("host 不能为空，也不能包含空白字符".into());
    }
    if cfg.port == 0 {
        return Err("port 必须在 1–65535 之间".into());
    }
    let listener = cfg.listener.to_lowercase();
    if !matches!(listener.as_str(), "rawinput" | "native" | "rdev") {
        return Err(format!(
            "listener 无效：只支持 rawinput、native 或 rdev（当前为 {:?}）",
            cfg.listener
        ));
    }
    if !(1..=300).contains(&cfg.save_interval_secs) {
        return Err("save_interval_secs 必须在 1–300 秒之间".into());
    }

    validate_log_path(&cfg.log.file).map_err(|e| format!("log.file：{e}"))?;
    let level = cfg.log.level.to_lowercase();
    if !matches!(
        level.as_str(),
        "off" | "error" | "warn" | "info" | "debug" | "trace"
    ) {
        return Err(format!(
            "log.level 无效：只支持 off、error、warn、info、debug 或 trace（当前为 {:?}）",
            cfg.log.level
        ));
    }
    let rotation = cfg.log.rotation.to_lowercase();
    if !matches!(rotation.as_str(), "minutely" | "hourly" | "daily" | "never") {
        return Err(format!(
            "log.rotation 无效：只支持 minutely、hourly、daily 或 never（当前为 {:?}）",
            cfg.log.rotation
        ));
    }
    if !(1..=36_500).contains(&cfg.log.retention_days) {
        return Err("log.retention_days 必须在 1–36500 天之间".into());
    }
    if cfg.log.max_file_bytes == 0 || cfg.log.max_total_bytes == 0 {
        return Err("log.max_file_bytes 与 log.max_total_bytes 必须至少为 1 字节".into());
    }
    if cfg.log.max_file_bytes > cfg.log.max_total_bytes {
        return Err("log.max_file_bytes 不能大于 log.max_total_bytes".into());
    }
    if !(1..=36_500).contains(&cfg.activity_archive.keep_days) {
        return Err("activity_archive.keep_days 必须在 1–36500 天之间".into());
    }
    if !(1..=36_500).contains(&cfg.foreground_segments.keep_days) {
        return Err("foreground_segments.keep_days 必须在 1–36500 天之间".into());
    }
    if let Some(token) = &cfg.api_token {
        if !token.is_empty() && token.trim().is_empty() {
            return Err("api_token 不能只包含空白字符；留空表示不设置".into());
        }
    }
    Ok(())
}

/// Effective E2E device part of a MongoDB backend's identity, mirroring
/// `common::crypto::load_or_create_device_id` and `MongoBackend::identity`.
#[derive(Clone, Debug, PartialEq, Eq)]
enum DeviceIdentity {
    /// E2E sync disabled: `MongoBackend` renders an empty device suffix.
    Plain,
    /// Explicit `sync.device_id` or an existing `.device_id` file (trimmed).
    Known(String),
    /// Sync enabled with no id on disk yet; startup generates a fresh id, so
    /// no existing journal can match this configuration.
    Generated,
}

impl DeviceIdentity {
    fn from_config(
        dir: &Path,
        sync: Option<&flowdesk_common::config::MongoSyncConfig>,
    ) -> Self {
        let Some(sync) = sync else {
            return Self::Plain;
        };
        let active = sync
            .validate_passphrase()
            .ok()
            .flatten()
            .is_some();
        if !active {
            return Self::Plain;
        }
        if let Some(id) = sync
            .device_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
        {
            return Self::Known(id.to_string());
        }
        match std::fs::read_to_string(dir.join(".device_id"))
            .ok()
            .map(|id| id.trim().to_string())
            .filter(|id| !id.is_empty())
        {
            Some(id) => Self::Known(id),
            None => Self::Generated,
        }
    }

    fn suffix(&self) -> Option<String> {
        match self {
            Self::Plain => Some(String::new()),
            Self::Known(id) => Some(id.clone()),
            Self::Generated => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum BackendTarget {
    /// No fallback backend is constructed (renders like `Database`'s empty
    /// fallback identity part).
    None,
    /// Invalid backend name: no startup identity can be computed.
    Unknown,
    Sqlite {
        path: String,
        table: String,
    },
    Mongo {
        database: String,
        collection: String,
        device: DeviceIdentity,
    },
}

impl BackendTarget {
    fn identity(&self) -> Option<String> {
        match self {
            Self::None => Some(String::new()),
            Self::Unknown => None,
            Self::Sqlite { path, table } => Some(format!("sqlite:{path}:{table}")),
            Self::Mongo {
                database,
                collection,
                device,
            } => device
                .suffix()
                .map(|device| format!("mongodb:{database}/{collection}:{device}")),
        }
    }
}

/// Structured equivalent of `Database::journal_identity` for a config file.
/// Comparing identities (rather than raw config fields) avoids blocking edits
/// to inactive topology fields while still rejecting changes that would make
/// the next startup's journal guard refuse to load `sync_journal.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct TargetIdentity {
    primary: BackendTarget,
    fallback: BackendTarget,
}

impl TargetIdentity {
    fn identity(&self) -> Option<String> {
        let primary = self.primary.identity()?;
        let fallback = self.fallback.identity()?;
        Some(format!("{primary}|{fallback}"))
    }

    fn matches_journal(&self, journal_identity: &str) -> bool {
        self.identity()
            .is_some_and(|identity| identity == journal_identity)
    }
}

fn resolved_db_file(dir: &Path, file: &str) -> String {
    match relative_db_path(file) {
        Ok(Some(relative)) => dir.join("db").join(relative).to_string_lossy().to_string(),
        _ => file.to_string(),
    }
}

fn sqlite_target(dir: &Path, path: &str, table: &str) -> BackendTarget {
    BackendTarget::Sqlite {
        path: resolved_db_file(dir, path),
        table: table.to_string(),
    }
}

fn mongo_target(dir: &Path, mongo: &crate::config::MongoConfig) -> BackendTarget {
    BackendTarget::Mongo {
        database: mongo.database.clone(),
        collection: mongo.collection.clone(),
        device: DeviceIdentity::from_config(dir, mongo.sync.as_ref()),
    }
}

fn target_identity(dir: &Path, cfg: &Config) -> TargetIdentity {
    let db = &cfg.database;
    let (primary, fallback) = match db.backend.to_lowercase().as_str() {
        "mongodb" | "mongo" => {
            let fallback = db
                .mongodb
                .fallback
                .as_ref()
                .filter(|f| f.enable)
                .map(|f| sqlite_target(dir, &f.path, &f.table))
                .unwrap_or(BackendTarget::None);
            (mongo_target(dir, &db.mongodb), fallback)
        }
        "sqlite" => {
            let fallback = db
                .sqlite
                .backup
                .as_ref()
                .filter(|b| b.enable && b.target.to_lowercase() == "mongodb")
                .map(|_| mongo_target(dir, &db.mongodb))
                .unwrap_or(BackendTarget::None);
            (
                sqlite_target(dir, &db.sqlite.path, &db.sqlite.table),
                fallback,
            )
        }
        _ => (BackendTarget::Unknown, BackendTarget::Unknown),
    };
    TargetIdentity { primary, fallback }
}

#[derive(serde::Deserialize)]
struct JournalIdentityFile {
    #[serde(default)]
    identity: String,
}

fn read_journal_identity(dir: &Path) -> Result<String, String> {
    let path = dir.join("sync_journal.json");
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("无法读取 sync_journal.json：{e}"))?;
    let journal: JournalIdentityFile =
        serde_json::from_str(&text).map_err(|e| format!("sync_journal.json 无效：{e}"))?;
    Ok(journal.identity)
}

const RUNNING_TARGET_MARKER: &str = ".config-target-running.json";

#[derive(serde::Serialize, serde::Deserialize)]
struct RunningTargetMarker {
    #[serde(default)]
    running_target: String,
}

fn running_target_marker_path(dir: &Path) -> PathBuf {
    dir.join(RUNNING_TARGET_MARKER)
}

fn write_running_target_marker(dir: &Path, running_target: &str) -> Result<(), String> {
    let path = running_target_marker_path(dir);
    let tmp = dir.join(format!("{RUNNING_TARGET_MARKER}.tmp"));
    let text = serde_json::to_string(&RunningTargetMarker {
        running_target: running_target.to_string(),
    })
    .map_err(|e| e.to_string())?;
    std::fs::write(&tmp, text).map_err(|e| format!("写入 {} 失败：{e}", tmp.display()))?;
    if let Err(e) = std::fs::rename(&tmp, &path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("写入 {} 失败：{e}", path.display()));
    }
    Ok(())
}

fn remove_file_if_exists(path: &Path) {
    let _ = std::fs::remove_file(path);
}

fn backup_sync_journal(dir: &Path, journal_path: &Path) -> Result<PathBuf, String> {
    let mut candidate = dir.join("sync_journal.previous-target.json");
    if candidate.exists() {
        let mut found = None;
        for index in 1..=1000u32 {
            let next = dir.join(format!("sync_journal.previous-target.{index}.json"));
            if !next.exists() {
                found = Some(next);
                break;
            }
        }
        candidate = found.ok_or_else(|| "没有可用的同步日志备份文件名".to_string())?;
    }
    std::fs::rename(journal_path, &candidate)
        .map_err(|e| format!("备份 {} 失败：{e}", journal_path.display()))?;
    Ok(candidate)
}

/// Startup coordination for a database target change saved while the previous
/// process was still running. If that old process later wrote a
/// `sync_journal.json` for its old target, the journal identity no longer
/// matches the new config and startup would refuse to load it. When the marker
/// confirms the journal belongs to the previously running target, preserve the
/// journal under a backup name so pending writes are not lost and the new
/// target can start; otherwise leave the journal to the database guard.
pub(super) fn reconcile_pending_target_change(dir: &Path, config: &Config) {
    let marker_path = running_target_marker_path(dir);
    let Ok(text) = std::fs::read_to_string(&marker_path) else {
        return;
    };
    let marker: RunningTargetMarker = match serde_json::from_str(&text) {
        Ok(marker) => marker,
        Err(error) => {
            twarn!(
                "runtime",
                "忽略无法解析的数据库目标变更标记 {}：{}",
                marker_path.display(),
                error
            );
            remove_file_if_exists(&marker_path);
            return;
        }
    };
    let journal_path = dir.join("sync_journal.json");
    if !journal_path.exists() {
        remove_file_if_exists(&marker_path);
        return;
    }
    let journal_identity = match read_journal_identity(dir) {
        Ok(identity) => identity,
        Err(error) => {
            twarn!(
                "runtime",
                "无法读取 sync_journal.json，保留数据库目标变更标记以便后续启动协调：{}",
                error
            );
            return;
        }
    };
    if journal_identity.is_empty() {
        // Legacy journal without an identity: the database guard accepts it
        // for any target, so no coordination is needed.
        remove_file_if_exists(&marker_path);
        return;
    }
    let new_target = target_identity(dir, config);
    let Some(new_identity) = new_target.identity() else {
        // Unknown target (generated device id or unsupported backend): let
        // startup validation/database guard report it; keep the marker.
        return;
    };
    if new_identity == journal_identity {
        // Config was reverted to the journal's target; keep pending writes.
        remove_file_if_exists(&marker_path);
        return;
    }
    if marker.running_target.is_empty() || marker.running_target != journal_identity {
        // The journal belongs to neither the new config nor the runtime that
        // was running when the config changed; leave it to the DB guard.
        remove_file_if_exists(&marker_path);
        return;
    }
    match backup_sync_journal(dir, &journal_path) {
        Ok(backup) => {
            twarn!(
                "runtime",
                "数据库目标已更改；旧目标（{}）的未完成同步记录已备份为 {}，本次启动使用新目标",
                journal_identity,
                backup.display()
            );
            remove_file_if_exists(&marker_path);
        }
        Err(error) => {
            twarn!(
                "runtime",
                "数据库目标已更改，但备份旧目标的未完成同步记录失败；保留同步记录与变更标记，下次启动重试：{}",
                error
            );
        }
    }
}

/// Validate and atomically persist `config.json` for `dir`. The previous file
/// stays intact on any validation, serialization or write error, and the temp
/// file is removed on failure. Portable desktop mode restricts the new file to
/// the current user (matching startup hardening) before it replaces the old
/// one; the runtime's in-memory snapshot is not changed until the next launch.
pub(super) fn write_persisted_config(
    dir: &Path,
    mode: RuntimeMode,
    cfg: &Config,
) -> Result<Config, String> {
    validate_config(dir, cfg)?;
    let target = config_file_path(dir);
    if dir.join("sync_journal.json").exists() {
        if !target.exists() {
            return Err(
                "存在尚未完成的同步记录（sync_journal.json），但找不到当前 config.json，无法确认同步目标；请等待同步完成后再保存。"
                    .into(),
            );
        }
        let current = read_persisted_config(dir).map_err(|e| {
            format!(
                "存在尚未完成的同步记录（sync_journal.json），但无法读取当前 config.json：{e}"
            )
        })?;
        let journal_identity = read_journal_identity(dir).map_err(|e| {
            format!("存在尚未完成的同步记录（sync_journal.json），但无法解析当前同步目标：{e}")
        })?;
        let blocked = if journal_identity.is_empty() {
            target_identity(dir, &current) != target_identity(dir, cfg)
        } else {
            !target_identity(dir, cfg).matches_journal(&journal_identity)
        };
        if blocked {
            return Err(
                "存在尚未完成的同步记录（sync_journal.json）：请等待同步完成后再修改数据库目标、备份/回退设置或同步设备标识。"
                    .into(),
            );
        }
    }
    if let Some(parent) = target.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建配置目录失败：{e}"))?;
    }
    let json = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    let tmp = dir.join("config.json.tmp");
    let write = || -> std::io::Result<()> {
        use std::io::Write as _;
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(json.as_bytes())?;
        file.sync_all()?;
        Ok(())
    };
    if let Err(e) = write() {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("写入 config.json 失败：{e}"));
    }
    if mode == RuntimeMode::DesktopPortable {
        harden_private_path(&tmp);
    }
    if let Err(e) = std::fs::rename(&tmp, &target) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("替换 config.json 失败：{e}"));
    }
    if mode == RuntimeMode::DesktopPortable {
        harden_private_path(&target);
    }
    Ok(cfg.clone())
}

impl Runtime {
    /// Location of the raw `config.json` file edited by the preferences UI.
    pub fn config_file(&self) -> PathBuf {
        config_file_path(&self.data_dir)
    }

    /// Read the raw persisted config (relative paths preserved) for display.
    pub fn persisted_config(&self) -> Result<Config, String> {
        read_persisted_config(&self.data_dir)
    }

    /// Validate and atomically save edited config for the next launch. Saves
    /// are serialized so two concurrent requests cannot race the temp file.
    /// When the saved config targets a different database than this running
    /// process, record this process's target so the next launch can recognize
    /// a late `sync_journal.json` written for the old target and preserve it
    /// under a backup name instead of refusing to start.
    pub fn save_persisted_config(&self, cfg: &Config) -> Result<Config, String> {
        // Switching the database/sync target is destructive enough to earn an
        // automatic recovery point. Validate first so an invalid edit never
        // creates a point, and create the point before taking `config_save` so
        // an archive restore (operation -> config_save) cannot deadlock here.
        validate_config(&self.data_dir, cfg)?;
        if !self.data_dir.as_os_str().is_empty() {
            let running = target_identity(&self.data_dir, &self.config);
            let next = target_identity(&self.data_dir, cfg);
            if running != next {
                self.create_restore_point("sync-target-switch")?;
            }
        }
        self.save_persisted_config_inner(cfg)
    }

    /// Save `config.json` while the caller already owns the maintenance
    /// section. Complete-archive restore uses this so its already-created
    /// restore point is not duplicated and lock order stays operation ->
    /// config_save.
    pub(super) fn save_persisted_config_inner(&self, cfg: &Config) -> Result<Config, String> {
        let _guard = self.config_save.lock();
        let saved = write_persisted_config(&self.data_dir, self.mode, cfg)?;
        let running = target_identity(&self.data_dir, &self.config);
        let next = target_identity(&self.data_dir, &saved);
        if running == next {
            remove_file_if_exists(&running_target_marker_path(&self.data_dir));
        } else if let Some(running_identity) = running.identity() {
            if let Err(error) =
                write_running_target_marker(&self.data_dir, &running_identity)
            {
                twarn!("runtime", "记录运行中数据库目标失败：{}", error);
            }
        }
        Ok(saved)
    }
}
