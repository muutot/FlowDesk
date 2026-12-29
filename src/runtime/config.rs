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
    let path = Path::new(file);
    if path.as_os_str().is_empty() {
        return Err("数据库路径不能为空".into());
    }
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

/// Resolve a configured log file against the portable `logs` directory.
/// Relative paths accept only normal components and must not escape; a single
/// legacy leading `logs` component (from the default `logs/monitor.log`) is
/// stripped because `log_dir` already points at `logs`. Absolute paths are
/// explicit operator choices and stay untouched.
pub(super) fn resolve_log_path(file: &mut String, log_dir: &Path) -> Result<(), String> {
    if file.trim().is_empty() {
        return Err("日志路径不能为空".into());
    }
    let path = Path::new(file);
    if path.is_absolute() {
        return Ok(());
    }
    let mut parts: Vec<&std::ffi::OsStr> = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => parts.push(part),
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
