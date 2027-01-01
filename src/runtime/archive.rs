//! Complete local archive: one `.flowdesk-archive.zip` with a manifest,
//! per-module schema versions, SHA-256 checksums, preview and maintenance-mode
//! restore, plus automatic restore points.
//!
//! Secrets (`config.json` database credentials, API token, sync E2E secret,
//! device id, sync journals) are deliberately never included. The archive
//! does contain todo titles, meeting content and statistics, so the UI and
//! README warn users to keep the file private.

use super::privacy::save_privacy_settings;
use super::*;
use crate::break_reminder::BreakReminderPersisted;
use crate::categories::{AppAssignment, CategoryDef, CategoryStore};
use crate::collection::{normalize_ignored_apps, sanitize_ignored_apps};
use crate::foreground_time::{HourlyBackupRow, SegmentBackupRow};
use crate::meeting::MEETING_SCHEMA_VERSION;
use crate::network_monitor::{NetworkBudgetSettings, NetworkSelection, SelectionMode};
use crate::sessions::{SessionStore, SessionsArchiveFile, SESSIONS_ARCHIVE_VERSION};
use crate::todo::TODO_SCHEMA_VERSION;
use crate::todo_reminder::{
    make_snooze_entry, upsert_snooze, ReminderSettings, SnoozeEntry,
};
use sha2::{Digest, Sha256};

mod zip;
#[cfg(test)]
mod tests;

/// Archive format identifier in `manifest.json`.
pub const ARCHIVE_FORMAT: &str = "flowdesk-archive";
/// Current archive format version. Readers reject newer versions.
pub const ARCHIVE_FORMAT_VERSION: u32 = 1;
/// Hard cap for a complete archive read into memory.
pub const MAX_ARCHIVE_BYTES: usize = 512 * 1024 * 1024;
/// Automatic restore points kept under `<data_dir>/restore-points`.
pub const RESTORE_POINTS_KEEP: usize = 3;
const ARCHIVE_SUFFIX: &str = ".flowdesk-archive.zip";

/// Known modules in display/restore order with the schema version this build
/// supports. Unknown modules are previewed and skipped on restore.
const KNOWN_MODULES: &[(&str, u32)] = &[
    ("stats", 1),
    ("foreground_hourly", 1),
    ("foreground_segments", 1),
    ("foreground_categories", 1),
    ("todos", TODO_SCHEMA_VERSION),
    ("meetings", MEETING_SCHEMA_VERSION),
    ("reminders", 1),
    ("tray_settings", 1),
    ("panel_placement", 1),
    ("privacy_settings", 1),
    ("network_settings", 1),
    ("preferences", 1),
    ("task_sessions", 1),
    ("reminder_snoozes", 1),
    ("quick_capture", 1),
    ("break_reminders", 1),
    ("period_reports", 1),
];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveDateRange {
    pub start: String,
    pub end: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveModulePreview {
    pub name: String,
    pub file: String,
    /// `ok` | `newer` | `missing` | `unknown`.
    pub status: String,
    pub schema_version: Option<u32>,
    pub supported_schema_version: Option<u32>,
    pub bytes: u64,
    pub count: Option<u64>,
    pub date_range: Option<ArchiveDateRange>,
    pub detail: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchivePreview {
    pub format: String,
    pub format_version: u32,
    pub app_version: String,
    pub generated_at: String,
    pub archive_bytes: u64,
    pub secrets_included: bool,
    pub data_date_range: Option<ArchiveDateRange>,
    pub modules: Vec<ArchiveModulePreview>,
    pub unknown_modules: Vec<String>,
    pub missing_modules: Vec<String>,
    pub warnings: Vec<String>,
    pub compatible: bool,
    pub blocked_reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveRestoreModuleResult {
    pub name: String,
    /// `restored` | `failed`.
    pub status: String,
    pub detail: Option<String>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveRestoreResult {
    pub restored_at: String,
    pub restore_point: Option<RestorePointInfo>,
    pub modules: Vec<ArchiveRestoreModuleResult>,
    pub skipped_unknown: Vec<String>,
    pub skipped_missing: Vec<String>,
    pub restart_required: bool,
    pub warnings: Vec<String>,
    pub failed_count: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RestorePointInfo {
    pub id: String,
    /// `archive` | `legacy-todo-snapshot`.
    pub kind: String,
    pub created_at: String,
    pub created_at_ms: i64,
    pub reason: String,
    pub size_bytes: u64,
    pub date_range: Option<ArchiveDateRange>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ArchiveManifestModule {
    schema_version: u32,
    file: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ArchiveManifestFile {
    path: String,
    sha256: String,
    bytes: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ArchiveRestorePointMeta {
    reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ArchiveManifest {
    format: String,
    format_version: u32,
    app_version: String,
    generated_at: String,
    secrets_included: bool,
    #[serde(default)]
    data_date_range: Option<ArchiveDateRange>,
    #[serde(default)]
    modules: BTreeMap<String, ArchiveManifestModule>,
    #[serde(default)]
    files: Vec<ArchiveManifestFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    restore_point: Option<ArchiveRestorePointMeta>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct RestorePointSidecar {
    reason: String,
    created_at: String,
    created_at_ms: i64,
    date_range: Option<ArchiveDateRange>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ForegroundHourlyFile {
    version: u32,
    #[serde(default)]
    rows: Vec<HourlyBackupRow>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ForegroundSegmentsFile {
    version: u32,
    #[serde(default)]
    rows: Vec<SegmentBackupRow>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ForegroundCategoriesFile {
    version: u32,
    #[serde(default)]
    categories: Vec<CategoryDef>,
    #[serde(default)]
    assignments: Vec<AppAssignment>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
struct ArchivedTraySettings {
    single_click_overview: bool,
    double_click_main: bool,
}

impl Default for ArchivedTraySettings {
    fn default() -> Self {
        Self {
            single_click_overview: true,
            double_click_main: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
struct ArchivedPanelPlacement {
    remember: bool,
    x: Option<i32>,
    y: Option<i32>,
    width: Option<u32>,
    height: Option<u32>,
}

impl Default for ArchivedPanelPlacement {
    fn default() -> Self {
        Self {
            remember: true,
            x: None,
            y: None,
            width: None,
            height: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
struct ArchivedQuickCapture {
    enabled: bool,
    shortcut: String,
}

impl Default for ArchivedQuickCapture {
    fn default() -> Self {
        Self {
            enabled: true,
            shortcut: "Ctrl+Shift+A".into(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct ArchivedSnoozes {
    #[serde(default)]
    entries: Vec<SnoozeEntry>,
}

/// Keep only snoozes whose key matches their linked reminder, strip any
/// pending-delivery marker, and deduplicate by target in fire-time order.
fn normalize_archived_snoozes(entries: Vec<SnoozeEntry>) -> Vec<SnoozeEntry> {
    let mut normalized = Vec::new();
    for entry in entries {
        let Some(candidate) = make_snooze_entry(&entry.reminder, entry.until) else {
            continue;
        };
        if candidate.key != entry.key {
            continue;
        }
        upsert_snooze(&mut normalized, candidate);
    }
    normalized
}

/// Structural validation mirroring the desktop shortcut rules closely enough
/// to reject archives that would be unusable on restore: at least one
/// modifier plus a non-modifier key, and no blank tokens.
fn normalize_archived_quick_capture(
    settings: ArchivedQuickCapture,
) -> Result<ArchivedQuickCapture, String> {
    let shortcut = settings.shortcut.trim();
    let shortcut = if shortcut.is_empty() {
        "Ctrl+Shift+A".to_string()
    } else {
        shortcut.to_string()
    };
    let tokens: Vec<&str> = shortcut.split('+').map(str::trim).collect();
    let modifiers = [
        "ctrl",
        "control",
        "alt",
        "option",
        "shift",
        "win",
        "windows",
        "super",
        "cmd",
        "command",
        "cmdorctrl",
    ];
    let Some((key, mods)) = tokens.split_last() else {
        return Err("快速捕获快捷键为空".into());
    };
    if tokens.len() < 2
        || tokens.iter().any(|token| token.is_empty())
        || key.chars().any(char::is_whitespace)
        || modifiers.contains(&key.to_ascii_lowercase().as_str())
    {
        return Err("快速捕获快捷键必须为“修饰键+按键”（例如 Ctrl+Shift+A）".into());
    }
    if !mods
        .iter()
        .any(|token| modifiers.contains(&token.to_ascii_lowercase().as_str()))
    {
        return Err("快速捕获快捷键必须包含至少一个修饰键（Ctrl、Alt、Shift 或 Win）".into());
    }
    Ok(ArchivedQuickCapture {
        enabled: settings.enabled,
        shortcut,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct NetworkSettingsFile {
    #[serde(default)]
    selection: NetworkSelection,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    budget: Option<NetworkBudgetSettings>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct ArchiveActivityArchivePrefs {
    enabled: bool,
    keep_days: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct ArchiveNetworkPrefs {
    enabled: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct ArchivePreferences {
    listener: String,
    save_interval_secs: u64,
    activity_archive: ArchiveActivityArchivePrefs,
    network: ArchiveNetworkPrefs,
}

struct BuiltModule {
    name: String,
    schema_version: u32,
    file: String,
    bytes: Vec<u8>,
}

struct BuiltArchive {
    bytes: Vec<u8>,
    manifest: ArchiveManifest,
}

enum ArchivePayload {
    Stats {
        text: String,
        prepared: PreparedImport,
    },
    ForegroundHourly(Vec<HourlyBackupRow>),
    ForegroundSegments(Vec<SegmentBackupRow>),
    ForegroundCategories {
        categories: Vec<CategoryDef>,
        assignments: Vec<AppAssignment>,
    },
    Text(String),
    Privacy {
        settings: PrivacySettings,
    },
    NetworkSettings {
        selection: NetworkSelection,
        budget: Option<NetworkBudgetSettings>,
    },
    Preferences {
        prefs: ArchivePreferences,
    },
    TaskSessions(SessionsArchiveFile),
}

enum ParsedModuleOutcome {
    Ok(Box<ParsedModuleData>),
    Newer { version: u32, detail: String },
}

struct ParsedModuleData {
    payload: ArchivePayload,
    schema_version: u32,
    count: Option<u64>,
    date_range: Option<ArchiveDateRange>,
    detail: Option<String>,
}

struct ParsedArchive {
    preview: ArchivePreview,
    modules: BTreeMap<String, ArchivePayload>,
}

fn known_supported_version(name: &str) -> Option<u32> {
    KNOWN_MODULES
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, version)| *version)
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn is_safe_archive_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 512
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.contains('\0')
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

fn write_atomic_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("创建目录 {} 失败：{error}", parent.display()))?;
    }
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let write = || -> std::io::Result<()> {
        use std::io::Write as _;
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    };
    if let Err(error) = write() {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("写入 {} 失败：{error}", path.display()));
    }
    if let Err(error) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("替换 {} 失败：{error}", path.display()));
    }
    Ok(())
}

fn rfc3339_ms(text: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|value| value.timestamp_millis())
}

fn system_time_to_local(time: std::time::SystemTime) -> (String, i64) {
    let utc: chrono::DateTime<chrono::Utc> = time.into();
    let local = utc.with_timezone(&Local);
    (
        local.to_rfc3339(),
        utc.timestamp_millis(),
    )
}

fn dates_to_range<I, S>(dates: I) -> Option<ArchiveDateRange>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut range: Option<ArchiveDateRange> = None;
    for date in dates {
        let date = date.as_ref();
        if date.len() != 10 {
            continue;
        }
        match &mut range {
            None => {
                range = Some(ArchiveDateRange {
                    start: date.to_string(),
                    end: date.to_string(),
                });
            }
            Some(existing) => {
                if date < existing.start.as_str() {
                    existing.start = date.to_string();
                }
                if date > existing.end.as_str() {
                    existing.end = date.to_string();
                }
            }
        }
    }
    range
}

fn merge_ranges(
    first: Option<ArchiveDateRange>,
    second: Option<ArchiveDateRange>,
) -> Option<ArchiveDateRange> {
    match (first, second) {
        (None, other) | (other, None) => other,
        (Some(a), Some(b)) => Some(ArchiveDateRange {
            start: a.start.min(b.start),
            end: a.end.max(b.end),
        }),
    }
}

fn stats_snapshot_summary(snapshot: &Value) -> (u64, Option<ArchiveDateRange>, String) {
    let metadata = snapshot["metadata"].as_array().map(Vec::len).unwrap_or(0);
    let activity = snapshot["activity"].as_array().map(Vec::len).unwrap_or(0);
    let foreground = snapshot["foreground"].as_array().map(Vec::len).unwrap_or(0);
    let network = snapshot["network"].as_array().map(Vec::len).unwrap_or(0);
    let mut dates: Vec<String> = Vec::new();
    for field in ["metadata", "activity", "foreground", "network"] {
        if let Some(rows) = snapshot[field].as_array() {
            for row in rows {
                if let Some(date) = row.get("date").and_then(Value::as_str) {
                    dates.push(date.to_string());
                }
            }
        }
    }
    let detail = format!(
        "日统计 {metadata} 天 · 分钟活动 {activity} 条 · 前台 {foreground} 天 · 网络 {network} 天"
    );
    (metadata as u64, dates_to_range(dates), detail)
}

fn stats_prepared_summary(prepared: &PreparedImport) -> (u64, Option<ArchiveDateRange>, String) {
    let mut dates: Vec<String> = Vec::new();
    dates.extend(prepared.metadata.iter().map(|row| row.date.clone()));
    dates.extend(prepared.rows.iter().map(|row| row.date.clone()));
    if let Some(rows) = &prepared.foreground_rows {
        dates.extend(rows.iter().map(|row| row.date.clone()));
    }
    if let Some(rows) = &prepared.network_rows {
        dates.extend(rows.iter().map(|row| row.date.clone()));
    }
    if dates.is_empty() {
        dates.extend(prepared.affected_dates.iter().cloned());
    }
    let detail = format!(
        "日统计 {} 天 · 分钟活动 {} 条 · 前台 {} 天 · 网络 {} 天",
        prepared.metadata.len(),
        prepared.rows.len(),
        prepared.foreground_rows.as_ref().map(Vec::len).unwrap_or(0),
        prepared.network_rows.as_ref().map(Vec::len).unwrap_or(0),
    );
    (prepared.metadata.len() as u64, dates_to_range(dates), detail)
}

fn hourly_range(rows: &[HourlyBackupRow]) -> Option<ArchiveDateRange> {
    dates_to_range(rows.iter().map(|row| row.date.as_str()))
}

fn segments_range(rows: &[SegmentBackupRow]) -> Option<ArchiveDateRange> {
    dates_to_range(rows.iter().map(|row| row.date.as_str()))
}

fn meeting_range(normalized_json: &str) -> Option<ArchiveDateRange> {
    let value: Value = serde_json::from_str(normalized_json).ok()?;
    let items = value.get("items")?.as_array()?;
    dates_to_range(
        items
            .iter()
            .filter_map(|item| item.get("date").and_then(Value::as_str)),
    )
}

fn maybe_meeting_range(original_text: &str) -> Option<ArchiveDateRange> {
    let value: Value = serde_json::from_str(original_text).ok()?;
    let items = value.get("items")?.as_array()?;
    dates_to_range(
        items
            .iter()
            .filter_map(|item| item.get("date").and_then(Value::as_str)),
    )
}

fn validate_preferences(prefs: &ArchivePreferences) -> Result<ArchivePreferences, String> {
    let listener = prefs.listener.trim().to_ascii_lowercase();
    if !matches!(listener.as_str(), "rawinput" | "native" | "rdev") {
        return Err(format!(
            "listener 无效：只支持 rawinput、native 或 rdev（当前为 {:?}）",
            prefs.listener
        ));
    }
    if !(1..=300).contains(&prefs.save_interval_secs) {
        return Err("save_interval_secs 必须在 1–300 秒之间".into());
    }
    if !(1..=36_500).contains(&prefs.activity_archive.keep_days) {
        return Err("activity_archive.keep_days 必须在 1–36500 天之间".into());
    }
    Ok(ArchivePreferences {
        listener,
        save_interval_secs: prefs.save_interval_secs,
        activity_archive: prefs.activity_archive.clone(),
        network: prefs.network.clone(),
    })
}

fn header_version(text: &str) -> Result<u32, String> {
    #[derive(Deserialize)]
    struct VersionHeader {
        version: u32,
    }
    let header: VersionHeader =
        serde_json::from_str(text).map_err(|_| "文件格式不正确（缺少版本字段）".to_string())?;
    if header.version == 0 {
        return Err("文件版本无效（version=0）".to_string());
    }
    Ok(header.version)
}

impl Runtime {
    /// Read-only preview of a complete archive; never touches any store.
    pub fn export_archive(&self) -> Result<Vec<u8>, String> {
        let save_error = self.flush().err();
        let _operation = self.operation.lock();
        Ok(self
            .build_archive_unlocked(save_error, None, true)?
            .bytes)
    }

    /// Create one automatic recovery point under `data_dir/restore-points`
    /// before a destructive operation. Skips silently when the runtime has no
    /// persistent data directory (isolated in-memory tests).
    pub fn create_restore_point(&self, reason: &str) -> Result<(), String> {
        if self.data_dir.as_os_str().is_empty() {
            return Ok(());
        }
        let _operation = self.operation.lock();
        self.flush_locked()
            .map_err(|error| format!("创建恢复点前保存数据失败：{error}"))?;
        self.write_restore_point_locked(reason).map(|_| ())
    }

    /// Caller already holds `operation` and has flushed/paused as needed.
    pub(super) fn create_restore_point_locked(&self, reason: &str) -> Result<(), String> {
        self.write_restore_point_locked(reason).map(|_| ())
    }

    fn write_restore_point_locked(
        &self,
        reason: &str,
    ) -> Result<Option<RestorePointInfo>, String> {
        if self.data_dir.as_os_str().is_empty() {
            return Ok(None);
        }
        let built = self
            .build_archive_unlocked(None, Some(reason), false)
            .map_err(|error| format!("创建恢复点失败：{error}"))?;
        let dir = restore_points_dir(&self.data_dir);
        std::fs::create_dir_all(&dir)
            .map_err(|error| format!("创建恢复点目录失败：{error}"))?;
        let now = Local::now();
        let base = format!("rp-{}", now.format("%Y%m%d-%H%M%S%3f"));
        let mut id = base.clone();
        let mut counter = 1u32;
        while dir.join(format!("{id}{ARCHIVE_SUFFIX}")).exists() {
            id = format!("{base}-{counter}");
            counter += 1;
        }
        let file = dir.join(format!("{id}{ARCHIVE_SUFFIX}"));
        write_atomic_file(&file, &built.bytes)
            .map_err(|error| format!("写入恢复点失败：{error}"))?;
        let created_at = built.manifest.generated_at.clone();
        let created_at_ms =
            rfc3339_ms(&created_at).unwrap_or_else(|| now.timestamp_millis());
        let date_range = built.manifest.data_date_range.clone();
        let sidecar = RestorePointSidecar {
            reason: reason.to_string(),
            created_at: created_at.clone(),
            created_at_ms,
            date_range: date_range.clone(),
        };
        let sidecar_bytes = serde_json::to_vec_pretty(&sidecar)
            .map_err(|error| format!("序列化恢复点信息失败：{error}"))?;
        let sidecar_path = restore_point_sidecar_path(&dir, &id);
        if let Err(error) = write_atomic_file(&sidecar_path, &sidecar_bytes) {
            let _ = std::fs::remove_file(&file);
            return Err(format!("写入恢复点信息失败：{error}"));
        }
        prune_restore_points(&dir);
        Ok(Some(RestorePointInfo {
            id,
            kind: "archive".into(),
            created_at,
            created_at_ms,
            reason: reason.to_string(),
            size_bytes: built.bytes.len() as u64,
            date_range,
        }))
    }

    fn build_archive_unlocked(
        &self,
        save_error: Option<String>,
        restore_reason: Option<&str>,
        strict_content: bool,
    ) -> Result<BuiltArchive, String> {
        // Seal the currently open foreground slice so the archive includes
        // elapsed time up to this instant instead of only sealed sessions.
        self.sync_foreground_pause();
        let mut modules: Vec<BuiltModule> = Vec::new();
        let mut overall_range: Option<ArchiveDateRange> = None;

        let stats_text = self.snapshot_backup_unlocked(save_error)?;
        let stats_value: Value =
            serde_json::from_str(&stats_text).map_err(|error| error.to_string())?;
        overall_range = merge_ranges(overall_range, stats_snapshot_summary(&stats_value).1);
        modules.push(BuiltModule {
            name: "stats".into(),
            schema_version: 1,
            file: "modules/stats.json".into(),
            bytes: stats_text.into_bytes(),
        });

        let hourly_rows = self.foreground.snapshot_hourly()?;
        let hourly_range_value = hourly_range(&hourly_rows);
        overall_range = merge_ranges(overall_range, hourly_range_value);
        let hourly_file = ForegroundHourlyFile {
            version: 1,
            rows: hourly_rows,
        };
        modules.push(BuiltModule {
            name: "foreground_hourly".into(),
            schema_version: 1,
            file: "modules/foreground-hourly.json".into(),
            bytes: serde_json::to_vec_pretty(&hourly_file)
                .map_err(|error| error.to_string())?,
        });

        let segment_rows = self.foreground.store().snapshot_segments()?;
        let segments_range_value = segments_range(&segment_rows);
        overall_range = merge_ranges(overall_range, segments_range_value);
        let segments_file = ForegroundSegmentsFile {
            version: 1,
            rows: segment_rows,
        };
        modules.push(BuiltModule {
            name: "foreground_segments".into(),
            schema_version: 1,
            file: "modules/foreground-segments.json".into(),
            bytes: serde_json::to_vec_pretty(&segments_file)
                .map_err(|error| error.to_string())?,
        });

        let mut categories = self.foreground.store().categories().list_categories()?;
        categories.retain(|category| !category.builtin);
        let assignments = self.foreground.store().categories().list_assignments()?;
        let categories_file = ForegroundCategoriesFile {
            version: 1,
            categories,
            assignments,
        };
        modules.push(BuiltModule {
            name: "foreground_categories".into(),
            schema_version: 1,
            file: "modules/foreground-categories.json".into(),
            bytes: serde_json::to_vec_pretty(&categories_file)
                .map_err(|error| error.to_string())?,
        });

        let ignored_apps = sanitize_ignored_apps(&self.get_privacy_settings().ignored_apps);
        let privacy_settings = PrivacySettings { ignored_apps };
        modules.push(BuiltModule {
            name: "privacy_settings".into(),
            schema_version: 1,
            file: "modules/privacy-settings.json".into(),
            bytes: serde_json::to_vec_pretty(&privacy_settings)
                .map_err(|error| error.to_string())?,
        });

        let selection = self.network.selection();
        let normalized_selection =
            SelectionMode::parse(&selection.mode, selection.adapter.as_deref())?
                .to_selection();
        let network_file = NetworkSettingsFile {
            selection: normalized_selection,
            budget: Some(self.network.budget_settings().sanitized()),
        };
        modules.push(BuiltModule {
            name: "network_settings".into(),
            schema_version: 1,
            file: "modules/network-settings.json".into(),
            bytes: serde_json::to_vec_pretty(&network_file)
                .map_err(|error| error.to_string())?,
        });

        let source_config = if !self.data_dir.as_os_str().is_empty()
            && self.config_file().exists()
        {
            match self.persisted_config() {
                Ok(config) => config,
                Err(error) if !strict_content => {
                    twarn!(
                        "runtime",
                        "创建恢复点时无法读取 config.json，改用运行时配置：{}",
                        error
                    );
                    self.config.clone()
                }
                Err(error) => return Err(error),
            }
        } else {
            self.config.clone()
        };
        let prefs = validate_preferences(&ArchivePreferences {
            listener: source_config.listener.clone(),
            save_interval_secs: source_config.save_interval_secs,
            activity_archive: ArchiveActivityArchivePrefs {
                enabled: source_config.activity_archive.enabled,
                keep_days: source_config.activity_archive.keep_days,
            },
            network: ArchiveNetworkPrefs {
                enabled: source_config.network.enabled,
            },
        })?;
        modules.push(BuiltModule {
            name: "preferences".into(),
            schema_version: 1,
            file: "modules/preferences.json".into(),
            bytes: serde_json::to_vec_pretty(&prefs).map_err(|error| error.to_string())?,
        });

        let sessions_file = self.sessions.lock().export_archive()?;
        let sessions_range = sessions_archive_range(&sessions_file);
        overall_range = merge_ranges(overall_range, sessions_range);
        modules.push(BuiltModule {
            name: "task_sessions".into(),
            schema_version: 1,
            file: "modules/task-sessions.json".into(),
            bytes: serde_json::to_vec_pretty(&sessions_file)
                .map_err(|error| error.to_string())?,
        });

        let content_modules: [(&str, &str, u32, fn(&str) -> Result<Vec<u8>, String>); 9] = [
            ("todos", "todos.json", TODO_SCHEMA_VERSION, |text| {
                let (_, normalized) = crate::todo::normalize_import_text(text)
                    .map_err(|error| format!("待办文件无效：{error}"))?;
                Ok(normalized.into_bytes())
            }),
            (
                "meetings",
                "meetings.json",
                MEETING_SCHEMA_VERSION,
                |text| {
                    let (_, _, normalized) =
                        crate::meeting::normalize_archive_text(text, Local::now().date_naive())
                            .map_err(|error| format!("会议文件无效：{error}"))?;
                    Ok(normalized.into_bytes())
                },
            ),
            ("reminders", "reminders.json", 1, |text| {
                let settings: ReminderSettings = serde_json::from_str(text)
                    .map_err(|error| format!("提醒设置格式无效：{error}"))?;
                serde_json::to_vec_pretty(&settings.clamped()).map_err(|error| error.to_string())
            }),
            ("tray_settings", "tray-settings.json", 1, |text| {
                let settings: ArchivedTraySettings = serde_json::from_str(text)
                    .map_err(|error| format!("托盘设置格式无效：{error}"))?;
                serde_json::to_vec_pretty(&settings).map_err(|error| error.to_string())
            }),
            ("panel_placement", "panel-placement.json", 1, |text| {
                let placement: ArchivedPanelPlacement = serde_json::from_str(text)
                    .map_err(|error| format!("悬浮窗位置格式无效：{error}"))?;
                serde_json::to_vec_pretty(&placement).map_err(|error| error.to_string())
            }),
            ("reminder_snoozes", "reminder-snoozes.json", 1, |text| {
                let parsed: ArchivedSnoozes = serde_json::from_str(text)
                    .map_err(|error| format!("稍后提醒格式无效：{error}"))?;
                let entries = normalize_archived_snoozes(parsed.entries);
                serde_json::to_vec_pretty(&ArchivedSnoozes { entries })
                    .map_err(|error| error.to_string())
            }),
            ("quick_capture", "quick-capture.json", 1, |text| {
                let parsed: ArchivedQuickCapture = serde_json::from_str(text)
                    .map_err(|error| format!("快速捕获设置格式无效：{error}"))?;
                let settings = normalize_archived_quick_capture(parsed)?;
                serde_json::to_vec_pretty(&settings).map_err(|error| error.to_string())
            }),
            ("break_reminders", "break-reminders.json", 1, |text| {
                let parsed: BreakReminderPersisted = serde_json::from_str(text)
                    .map_err(|error| format!("休息提醒设置格式无效：{error}"))?;
                serde_json::to_vec_pretty(&parsed.clamped()).map_err(|error| error.to_string())
            }),
            ("period_reports", "reports.json", 1, |text| {
                crate::period_report::normalize_period_reports_text(text)
                    .map(String::into_bytes)
            }),
        ];
        for (module_name, filename, schema_version, encode) in content_modules {
            let text = match self.read_optional_data_file(filename)? {
                Some(text) => text,
                None => continue,
            };
            let encoded = match encode(&text) {
                Ok(bytes) => bytes,
                Err(error) => {
                    if strict_content {
                        return Err(format!("{filename} 无法写入归档：{error}"));
                    }
                    twarn!(
                        "runtime",
                        "创建恢复点时跳过无法解析的 {}：{}",
                        filename,
                        error
                    );
                    continue;
                }
            };
            if module_name == "meetings" {
                overall_range = merge_ranges(overall_range, maybe_meeting_range(&text));
            }
            modules.push(BuiltModule {
                name: module_name.to_string(),
                schema_version,
                file: format!("modules/{}", filename),
                bytes: encoded,
            });
        }

        let mut manifest_modules = BTreeMap::new();
        let mut manifest_files = Vec::new();
        for module in &modules {
            manifest_modules.insert(
                module.name.clone(),
                ArchiveManifestModule {
                    schema_version: module.schema_version,
                    file: module.file.clone(),
                },
            );
            manifest_files.push(ArchiveManifestFile {
                path: module.file.clone(),
                sha256: sha256_hex(&module.bytes),
                bytes: module.bytes.len() as u64,
            });
        }
        manifest_files.sort_by(|a, b| a.path.cmp(&b.path));
        let manifest = ArchiveManifest {
            format: ARCHIVE_FORMAT.into(),
            format_version: ARCHIVE_FORMAT_VERSION,
            app_version: env!("CARGO_PKG_VERSION").into(),
            generated_at: Local::now().to_rfc3339(),
            secrets_included: false,
            data_date_range: overall_range,
            modules: manifest_modules,
            files: manifest_files,
            restore_point: restore_reason.map(|reason| ArchiveRestorePointMeta {
                reason: reason.to_string(),
            }),
        };
        let manifest_bytes =
            serde_json::to_vec_pretty(&manifest).map_err(|error| error.to_string())?;
        let mut entries = Vec::with_capacity(modules.len() + 1);
        entries.push(zip::ZipEntry {
            name: "manifest.json".into(),
            data: manifest_bytes,
        });
        for module in modules {
            entries.push(zip::ZipEntry {
                name: module.file,
                data: module.bytes,
            });
        }
        let bytes = zip::encode(&entries)?;
        Ok(BuiltArchive { bytes, manifest })
    }

    fn read_optional_data_file(&self, filename: &str) -> Result<Option<String>, String> {
        if self.data_dir.as_os_str().is_empty() {
            return Ok(None);
        }
        let path = self.data_dir.join(filename);
        match std::fs::read_to_string(&path) {
            Ok(text) => Ok(Some(text)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!("读取 {filename} 失败：{error}")),
        }
    }

    fn write_data_file(&self, filename: &str, text: &str) -> Result<(), String> {
        if self.data_dir.as_os_str().is_empty() {
            return Err("未配置数据目录，无法恢复该模块".into());
        }
        write_atomic_file(&self.data_dir.join(filename), text.as_bytes())
    }

    /// List automatic restore points newest first, plus the legacy
    /// `todos.json.import-snapshot` file so old recovery data stays visible.
    pub fn list_restore_points(&self) -> Result<Vec<RestorePointInfo>, String> {
        if self.data_dir.as_os_str().is_empty() {
            return Ok(Vec::new());
        }
        let dir = restore_points_dir(&self.data_dir);
        let mut points = Vec::new();
        for id in archive_point_ids(&dir) {
            let file = dir.join(format!("{id}{ARCHIVE_SUFFIX}"));
            let Ok(metadata) = std::fs::metadata(&file) else {
                continue;
            };
            let sidecar_path = restore_point_sidecar_path(&dir, &id);
            let sidecar = std::fs::read_to_string(&sidecar_path)
                .ok()
                .and_then(|text| serde_json::from_str::<RestorePointSidecar>(&text).ok());
            let (created_at, created_at_ms, reason, date_range) = match sidecar {
                Some(sidecar) => (
                    sidecar.created_at,
                    sidecar.created_at_ms,
                    sidecar.reason,
                    sidecar.date_range,
                ),
                None => {
                    let (created_at, created_at_ms) = metadata
                        .modified()
                        .map(system_time_to_local)
                        .unwrap_or_else(|_| (Local::now().to_rfc3339(), Local::now().timestamp_millis()));
                    (created_at, created_at_ms, String::new(), None)
                }
            };
            points.push(RestorePointInfo {
                id,
                kind: "archive".into(),
                created_at,
                created_at_ms,
                reason,
                size_bytes: metadata.len(),
                date_range,
            });
        }
        let legacy = self.data_dir.join("todos.json.import-snapshot");
        if let Ok(metadata) = std::fs::metadata(&legacy) {
            if metadata.is_file() {
                let (created_at, created_at_ms) = metadata
                    .modified()
                    .map(system_time_to_local)
                    .unwrap_or_else(|_| (Local::now().to_rfc3339(), Local::now().timestamp_millis()));
                points.push(RestorePointInfo {
                    id: "legacy-todo-snapshot".into(),
                    kind: "legacy-todo-snapshot".into(),
                    created_at,
                    created_at_ms,
                    reason: "todo-import-snapshot".into(),
                    size_bytes: metadata.len(),
                    date_range: None,
                });
            }
        }
        points.sort_by(|a, b| {
            b.created_at_ms
                .cmp(&a.created_at_ms)
                .then_with(|| b.id.cmp(&a.id))
        });
        Ok(points)
    }

    /// Re-read an automatic archive restore point and restore it through the
    /// same maintenance/preview validation path (which creates a fresh point
    /// first, so restoring the wrong point can itself be undone).
    pub fn restore_restore_point(&self, id: &str) -> Result<ArchiveRestoreResult, String> {
        if id == "legacy-todo-snapshot" {
            return Err("待办旧快照请通过待办恢复入口还原".into());
        }
        if self.data_dir.as_os_str().is_empty() {
            return Err("未配置数据目录，找不到恢复点".into());
        }
        let valid = id.starts_with("rp-")
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !valid {
            return Err("恢复点标识无效".into());
        }
        let file = restore_points_dir(&self.data_dir).join(format!("{id}{ARCHIVE_SUFFIX}"));
        if !file.is_file() {
            return Err("找不到该恢复点，可能已被清理".into());
        }
        let bytes = std::fs::read(&file).map_err(|error| format!("读取恢复点失败：{error}"))?;
        self.restore_archive_bytes(&bytes)
    }

    /// Restore a complete archive under maintenance mode: pause collection,
    /// flush pending data, create an automatic restore point, then validate
    /// and atomically write each module. Module-level failures are reported
    /// without aborting the remaining modules; the restore point stays.
    pub fn restore_archive_bytes(&self, bytes: &[u8]) -> Result<ArchiveRestoreResult, String> {
        let parsed = parse_archive(bytes)?;
        if !parsed.preview.compatible {
            return Err(parsed
                .preview
                .blocked_reason
                .clone()
                .unwrap_or_else(|| "归档版本与本程序不兼容，已拒绝恢复".into()));
        }
        let _operation = self.operation.lock();
        self.mutate_gate(|gate| {
            gate.set_operation_paused(true);
        });
        let outcome = self.restore_archive_in_maintenance(&parsed);
        self.mutate_gate(|gate| {
            gate.set_operation_paused(false);
        });
        outcome
    }

    fn restore_archive_in_maintenance(
        &self,
        parsed: &ParsedArchive,
    ) -> Result<ArchiveRestoreResult, String> {
        self.flush_locked()
            .map_err(|error| format!("恢复前保存待写入数据失败：{error}"))?;
        let restore_point = self
            .write_restore_point_locked("before-restore")?
            .ok_or_else(|| "未配置数据目录，无法创建恢复点，已取消恢复".to_string())?;
        let mut modules = Vec::new();
        let mut failed_count = 0u32;
        let mut restart_required = false;
        for (name, _) in KNOWN_MODULES {
            let Some(payload) = parsed.modules.get(*name) else {
                continue;
            };
            let detail = parsed
                .preview
                .modules
                .iter()
                .find(|module| module.name == *name)
                .and_then(|module| module.detail.clone());
            let outcome: Result<bool, String> = match payload {
                ArchivePayload::Stats { text, prepared } => self
                    .run_import_locked(
                        text,
                        prepared,
                        ImportMode::Overwrite,
                        None,
                        false,
                    )
                    .map(|_| false),
                ArchivePayload::ForegroundHourly(rows) => self
                    .foreground
                    .replace_hourly(rows)
                    .map(|_| false),
                ArchivePayload::ForegroundSegments(rows) => self
                    .foreground
                    .store()
                    .replace_segments(rows)
                    .map(|_| false),
                ArchivePayload::ForegroundCategories {
                    categories,
                    assignments,
                } => self
                    .foreground
                    .store()
                    .categories()
                    .replace_all(categories, assignments)
                    .map(|_| false),
                ArchivePayload::Text(text) => {
                    let filename = match *name {
                        "todos" => "todos.json",
                        "meetings" => "meetings.json",
                        "reminders" => "reminders.json",
                        "tray_settings" => "tray-settings.json",
                        "panel_placement" => "panel-placement.json",
                        "reminder_snoozes" => "reminder-snoozes.json",
                        "quick_capture" => "quick-capture.json",
                        "break_reminders" => "break-reminders.json",
                        "period_reports" => "reports.json",
                        other => return Err(format!("内部错误：未知的文本模块 {other}")),
                    };
                    self.write_data_file(filename, text).map(|_| false)
                }
                ArchivePayload::Privacy { settings } => {
                    if self.data_dir.as_os_str().is_empty() {
                        Err("未配置数据目录，无法恢复该模块".into())
                    } else {
                        save_privacy_settings(&self.data_dir, settings).map(|_| {
                            self.mutate_gate(|gate| {
                                gate.set_ignored_apps(settings.ignored_apps.clone());
                            });
                            false
                        })
                    }
                }
                ArchivePayload::NetworkSettings { selection, budget } => {
                    if self.data_dir.as_os_str().is_empty() {
                        Err("未配置数据目录，无法恢复该模块".into())
                    } else {
                        self.network
                            .apply_archive_settings(selection, budget.as_ref())
                            .map(|_| false)
                    }
                }
                ArchivePayload::TaskSessions(file) => self
                    .replace_task_sessions_from_archive(file)
                    .map(|_| false),
                ArchivePayload::Preferences { prefs } => {
                    if self.data_dir.as_os_str().is_empty() {
                        Err("未配置数据目录，无法恢复该模块".into())
                    } else {
                        (|| -> Result<bool, String> {
                            let mut cfg = self.persisted_config()?;
                            let before = (
                                cfg.listener.clone(),
                                cfg.save_interval_secs,
                                cfg.activity_archive.enabled,
                                cfg.activity_archive.keep_days,
                                cfg.network.enabled,
                            );
                            cfg.listener = prefs.listener.clone();
                            cfg.save_interval_secs = prefs.save_interval_secs;
                            cfg.activity_archive.enabled = prefs.activity_archive.enabled;
                            cfg.activity_archive.keep_days = prefs.activity_archive.keep_days;
                            cfg.network.enabled = prefs.network.enabled;
                            let after = (
                                cfg.listener.clone(),
                                cfg.save_interval_secs,
                                cfg.activity_archive.enabled,
                                cfg.activity_archive.keep_days,
                                cfg.network.enabled,
                            );
                            self.save_persisted_config_inner(&cfg)
                                .map(|_| before != after)
                        })()
                    }
                }
            };
            match outcome {
                Ok(changed) => {
                    restart_required |= changed;
                    modules.push(ArchiveRestoreModuleResult {
                        name: name.to_string(),
                        status: "restored".into(),
                        detail,
                        error: None,
                    });
                }
                Err(error) => {
                    failed_count += 1;
                    modules.push(ArchiveRestoreModuleResult {
                        name: name.to_string(),
                        status: "failed".into(),
                        detail,
                        error: Some(error),
                    });
                }
            }
        }
        Ok(ArchiveRestoreResult {
            restored_at: Local::now().to_rfc3339(),
            restore_point: Some(restore_point),
            modules,
            skipped_unknown: parsed.preview.unknown_modules.clone(),
            skipped_missing: parsed.preview.missing_modules.clone(),
            restart_required,
            warnings: Vec::new(),
            failed_count,
        })
    }
}

fn restore_points_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("restore-points")
}

fn restore_point_sidecar_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.meta.json"))
}

fn archive_point_ids(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut ids: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let id = name.strip_prefix("rp-")?.strip_suffix(ARCHIVE_SUFFIX)?;
            Some(format!("rp-{id}"))
        })
        .collect();
    ids.sort();
    ids
}

fn prune_restore_points(dir: &Path) {
    let ids = archive_point_ids(dir);
    if ids.len() <= RESTORE_POINTS_KEEP {
        return;
    }
    let remove_count = ids.len() - RESTORE_POINTS_KEEP;
    for id in ids.into_iter().take(remove_count) {
        let _ = std::fs::remove_file(dir.join(format!("{id}{ARCHIVE_SUFFIX}")));
        let _ = std::fs::remove_file(restore_point_sidecar_path(dir, &id));
    }
}

/// Read-only preview of complete-archive bytes without touching runtime state.
pub fn preview_archive(bytes: &[u8]) -> Result<ArchivePreview, String> {
    Ok(parse_archive(bytes)?.preview)
}

fn parse_archive(bytes: &[u8]) -> Result<ParsedArchive, String> {
    if bytes.len() > MAX_ARCHIVE_BYTES {
        return Err(format!(
            "归档文件过大（最多 {} MB）",
            MAX_ARCHIVE_BYTES / (1024 * 1024)
        ));
    }
    if bytes.is_empty() {
        return Err("归档文件为空或已被截断".into());
    }
    let entries = zip::decode(bytes)?;
    let mut manifest_bytes: Option<Vec<u8>> = None;
    let mut file_map: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for entry in entries {
        if entry.name == "manifest.json" {
            if manifest_bytes.is_some() {
                return Err("归档包含重复的 manifest.json".into());
            }
            manifest_bytes = Some(entry.data);
        } else {
            file_map.insert(entry.name, entry.data);
        }
    }
    let manifest_bytes =
        manifest_bytes.ok_or_else(|| "归档缺少 manifest.json".to_string())?;
    let manifest_value: Value = serde_json::from_slice(&manifest_bytes)
        .map_err(|error| format!("归档 manifest.json 格式无效：{error}"))?;
    let format = manifest_value
        .get("format")
        .and_then(Value::as_str)
        .unwrap_or("");
    if format != ARCHIVE_FORMAT {
        return Err("不是 FlowDesk 完整归档文件（format 标识不匹配）".into());
    }
    let format_version = manifest_value
        .get("format_version")
        .and_then(Value::as_u64)
        .ok_or_else(|| "归档格式版本无效".to_string())?;
    if format_version == 0 || format_version > u32::MAX as u64 {
        return Err("归档格式版本无效".into());
    }
    let format_version = format_version as u32;
    if format_version > ARCHIVE_FORMAT_VERSION {
        return Ok(future_format_preview(
            bytes.len(),
            &manifest_value,
            format_version,
        ));
    }
    if manifest_value
        .get("secrets_included")
        .and_then(Value::as_bool)
        == Some(true)
    {
        return Err("归档声明包含密钥（secrets_included=true），已拒绝读取".into());
    }
    let manifest: ArchiveManifest = serde_json::from_slice(&manifest_bytes)
        .map_err(|error| format!("归档 manifest.json 格式无效：{error}"))?;
    if manifest.secrets_included {
        return Err("归档声明包含密钥（secrets_included=true），已拒绝读取".into());
    }

    let mut declared: BTreeMap<String, ArchiveManifestFile> = BTreeMap::new();
    for file in &manifest.files {
        if !is_safe_archive_path(&file.path) {
            return Err(format!("归档清单包含无效路径：{}", file.path));
        }
        if declared.insert(file.path.clone(), file.clone()).is_some() {
            return Err(format!("归档清单包含重复文件：{}", file.path));
        }
    }
    for (path, data) in &file_map {
        let Some(meta) = declared.get(path) else {
            return Err(format!("归档包含未在清单中声明的文件：{path}"));
        };
        if data.len() as u64 != meta.bytes {
            return Err(format!("归档文件大小与清单不一致：{path}"));
        }
        if sha256_hex(data) != meta.sha256 {
            return Err(format!("归档文件 SHA-256 校验失败：{path}"));
        }
    }
    for path in declared.keys() {
        if !file_map.contains_key(path) {
            return Err(format!("归档文件不完整，缺少文件：{path}"));
        }
    }

    let mut preview_modules: Vec<ArchiveModulePreview> = Vec::new();
    let mut payloads: BTreeMap<String, ArchivePayload> = BTreeMap::new();
    let mut unknown_modules: Vec<String> = Vec::new();
    let mut missing_modules: Vec<String> = Vec::new();
    let mut blocked_reason: Option<String> = None;
    let mut overall_range = manifest.data_date_range.clone();
    let today = Local::now().date_naive();
    let mut used_files: BTreeMap<String, String> = BTreeMap::new();

    for (name, supported) in KNOWN_MODULES {
        let Some(module) = manifest.modules.get(*name) else {
            missing_modules.push((*name).to_string());
            preview_modules.push(ArchiveModulePreview {
                name: (*name).to_string(),
                file: String::new(),
                status: "missing".into(),
                schema_version: None,
                supported_schema_version: Some(*supported),
                bytes: 0,
                count: None,
                date_range: None,
                detail: Some("归档未包含此模块，恢复时保留本机现有数据".into()),
            });
            continue;
        };
        let Some(meta) = declared.get(&module.file) else {
            return Err(format!("归档清单缺少模块文件：{name}"));
        };
        if !is_safe_archive_path(&module.file) {
            return Err(format!("归档模块 {name} 文件路径无效"));
        }
        if used_files.insert(module.file.clone(), (*name).to_string()).is_some() {
            return Err(format!("归档模块 {name} 与其他模块指向同一文件"));
        }
        let data = file_map
            .get(&module.file)
            .ok_or_else(|| format!("归档文件不完整，缺少文件：{}", module.file))?;
        if module.schema_version == 0 {
            return Err(format!("归档模块 {name} 的 schema 版本无效"));
        }
        if module.schema_version > *supported {
            let reason = format!(
                "归档模块 {name} 的版本为 v{}，高于本程序支持的 v{supported}，已拒绝恢复",
                module.schema_version
            );
            if blocked_reason.is_none() {
                blocked_reason = Some(reason.clone());
            }
            preview_modules.push(ArchiveModulePreview {
                name: (*name).to_string(),
                file: module.file.clone(),
                status: "newer".into(),
                schema_version: Some(module.schema_version),
                supported_schema_version: Some(*supported),
                bytes: meta.bytes,
                count: None,
                date_range: None,
                detail: Some(reason),
            });
            continue;
        }
        match parse_known_module(name, data, module.schema_version, today) {
            Ok(ParsedModuleOutcome::Ok(parsed)) => {
                let parsed = *parsed;
                overall_range = merge_ranges(overall_range, parsed.date_range.clone());
                preview_modules.push(ArchiveModulePreview {
                    name: (*name).to_string(),
                    file: module.file.clone(),
                    status: "ok".into(),
                    schema_version: Some(parsed.schema_version),
                    supported_schema_version: Some(*supported),
                    bytes: meta.bytes,
                    count: parsed.count,
                    date_range: parsed.date_range.clone(),
                    detail: parsed.detail.clone(),
                });
                payloads.insert((*name).to_string(), parsed.payload);
            }
            Ok(ParsedModuleOutcome::Newer { version, detail }) => {
                let reason = format!(
                    "归档模块 {name} 的数据版本为 v{version}，高于本程序支持的 v{supported}，已拒绝恢复"
                );
                if blocked_reason.is_none() {
                    blocked_reason = Some(reason);
                }
                preview_modules.push(ArchiveModulePreview {
                    name: (*name).to_string(),
                    file: module.file.clone(),
                    status: "newer".into(),
                    schema_version: Some(version),
                    supported_schema_version: Some(*supported),
                    bytes: meta.bytes,
                    count: None,
                    date_range: None,
                    detail: Some(detail),
                });
            }
            Err(error) => {
                return Err(format!("归档模块 {name} 无效：{error}"));
            }
        }
    }
    for (name, module) in &manifest.modules {
        if known_supported_version(name).is_some() {
            continue;
        }
        let Some(meta) = declared.get(&module.file) else {
            return Err(format!("归档清单缺少模块文件：{name}"));
        };
        if !is_safe_archive_path(&module.file) {
            return Err(format!("归档模块 {name} 文件路径无效"));
        }
        if used_files.insert(module.file.clone(), name.clone()).is_some() {
            return Err(format!("归档模块 {name} 与其他模块指向同一文件"));
        }
        unknown_modules.push(name.clone());
        preview_modules.push(ArchiveModulePreview {
            name: name.clone(),
            file: module.file.clone(),
            status: "unknown".into(),
            schema_version: Some(module.schema_version),
            supported_schema_version: None,
            bytes: meta.bytes,
            count: None,
            date_range: None,
            detail: Some("未知模块，恢复时跳过".into()),
        });
    }

    let mut warnings = vec![
        "归档包含待办标题、会议内容与键鼠/前台统计明细，请妥善保管导出文件。".to_string(),
        "WebView 本地偏好（筛选条件、我的今天、外观等）不在归档中，不会迁移。".to_string(),
    ];
    if !missing_modules.is_empty() {
        warnings.push(format!(
            "归档未包含 {} 个可选模块，恢复时将保留本机现有数据。",
            missing_modules.len()
        ));
    }
    let compatible = blocked_reason.is_none();
    Ok(ParsedArchive {
        preview: ArchivePreview {
            format: manifest.format.clone(),
            format_version: manifest.format_version,
            app_version: manifest.app_version.clone(),
            generated_at: manifest.generated_at.clone(),
            archive_bytes: bytes.len() as u64,
            secrets_included: manifest.secrets_included,
            data_date_range: overall_range,
            modules: preview_modules,
            unknown_modules,
            missing_modules,
            warnings,
            compatible,
            blocked_reason,
        },
        modules: payloads,
    })
}

fn future_format_preview(
    archive_bytes: usize,
    manifest: &Value,
    format_version: u32,
) -> ParsedArchive {
    let reason = format!(
        "归档格式版本为 v{format_version}，高于本程序支持的 v{ARCHIVE_FORMAT_VERSION}，请升级 FlowDesk 后再恢复"
    );
    ParsedArchive {
        preview: ArchivePreview {
            format: ARCHIVE_FORMAT.into(),
            format_version,
            app_version: manifest
                .get("app_version")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            generated_at: manifest
                .get("generated_at")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            archive_bytes: archive_bytes as u64,
            secrets_included: false,
            data_date_range: None,
            modules: Vec::new(),
            unknown_modules: Vec::new(),
            missing_modules: Vec::new(),
            warnings: vec!["归档由更新版本的 FlowDesk 生成，当前程序无法恢复。".into()],
            compatible: false,
            blocked_reason: Some(reason),
        },
        modules: BTreeMap::new(),
    }
}

fn parse_known_module(
    name: &str,
    data: &[u8],
    manifest_version: u32,
    today: chrono::NaiveDate,
) -> Result<ParsedModuleOutcome, String> {
    match name {
        "stats" => parse_stats_module(data),
        "foreground_hourly" => parse_foreground_hourly_module(data),
        "foreground_segments" => parse_foreground_segments_module(data),
        "foreground_categories" => parse_foreground_categories_module(data),
        "todos" => parse_todos_module(data),
        "meetings" => parse_meetings_module(data, today),
        "reminders" => parse_reminders_module(data, manifest_version),
        "tray_settings" => parse_tray_settings_module(data, manifest_version),
        "panel_placement" => parse_panel_placement_module(data, manifest_version),
        "privacy_settings" => parse_privacy_module(data, manifest_version),
        "network_settings" => parse_network_settings_module(data, manifest_version),
        "preferences" => parse_preferences_module(data, manifest_version),
        "task_sessions" => parse_task_sessions_module(data, manifest_version),
        "reminder_snoozes" => parse_reminder_snoozes_module(data, manifest_version),
        "quick_capture" => parse_quick_capture_module(data, manifest_version),
        "break_reminders" => parse_break_reminders_module(data, manifest_version),
        "period_reports" => parse_period_reports_module(data, manifest_version),
        other => Err(format!("未知的内置模块 {other}")),
    }
}

fn parse_stats_module(data: &[u8]) -> Result<ParsedModuleOutcome, String> {
    let text =
        std::str::from_utf8(data).map_err(|_| "统计模块不是有效的 UTF-8 文本".to_string())?;
    let value: Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
    if let Some(schema) = value.get("schema").and_then(Value::as_str) {
        if let Some(version) = schema
            .strip_prefix("flowdesk-desktop/v")
            .or_else(|| schema.strip_prefix("keymouse-desktop/v"))
            .and_then(|value| value.parse::<u32>().ok())
        {
            if version > 1 {
                return Ok(ParsedModuleOutcome::Newer {
                    version,
                    detail: format!(
                        "统计备份版本为 {schema}，高于本程序支持的 flowdesk-desktop/v1"
                    ),
                });
            }
            if version != 1 {
                return Err(format!("不支持的统计备份版本：{schema}"));
            }
        } else if !matches!(schema, "flowdesk-desktop/v1" | "keymouse-desktop/v1") {
            return Err(format!("不支持的统计备份版本：{schema}"));
        }
    }
    let prepared =
        Runtime::prepare_import_backup(text, value, ImportMode::Overwrite)?;
    let (count, range, detail) = stats_prepared_summary(&prepared);
    Ok(ParsedModuleOutcome::Ok(Box::new(ParsedModuleData {
        payload: ArchivePayload::Stats {
            text: text.to_string(),
            prepared,
        },
        schema_version: 1,
        count: Some(count),
        date_range: range,
        detail: Some(detail),
    })))
}

fn parse_foreground_hourly_module(data: &[u8]) -> Result<ParsedModuleOutcome, String> {
    let file: ForegroundHourlyFile =
        serde_json::from_slice(data).map_err(|error| format!("前台小时记录格式无效：{error}"))?;
    if file.version > 1 {
        return Ok(ParsedModuleOutcome::Newer {
            version: file.version,
            detail: "前台小时记录版本较新，当前程序仅支持 v1".into(),
        });
    }
    if file.version != 1 {
        return Err("前台小时记录版本无效".into());
    }
    crate::foreground_time::UsageStore::validate_hourly_rows(&file.rows)?;
    let count = file.rows.len() as u64;
    let range = hourly_range(&file.rows);
    let detail = format!("小时记录 {count} 条");
    Ok(ParsedModuleOutcome::Ok(Box::new(ParsedModuleData {
        payload: ArchivePayload::ForegroundHourly(file.rows),
        schema_version: 1,
        count: Some(count),
        date_range: range,
        detail: Some(detail),
    })))
}

fn parse_foreground_segments_module(data: &[u8]) -> Result<ParsedModuleOutcome, String> {
    let file: ForegroundSegmentsFile =
        serde_json::from_slice(data).map_err(|error| format!("前台区段记录格式无效：{error}"))?;
    if file.version > 1 {
        return Ok(ParsedModuleOutcome::Newer {
            version: file.version,
            detail: "前台区段记录版本较新，当前程序仅支持 v1".into(),
        });
    }
    if file.version != 1 {
        return Err("前台区段记录版本无效".into());
    }
    crate::foreground_time::UsageStore::validate_segments(&file.rows)?;
    let count = file.rows.len() as u64;
    let range = segments_range(&file.rows);
    let detail = format!("前台区段 {count} 条");
    Ok(ParsedModuleOutcome::Ok(Box::new(ParsedModuleData {
        payload: ArchivePayload::ForegroundSegments(file.rows),
        schema_version: 1,
        count: Some(count),
        date_range: range,
        detail: Some(detail),
    })))
}

fn parse_foreground_categories_module(data: &[u8]) -> Result<ParsedModuleOutcome, String> {
    let file: ForegroundCategoriesFile = serde_json::from_slice(data)
        .map_err(|error| format!("应用分类格式无效：{error}"))?;
    if file.version > 1 {
        return Ok(ParsedModuleOutcome::Newer {
            version: file.version,
            detail: "应用分类版本较新，当前程序仅支持 v1".into(),
        });
    }
    if file.version != 1 {
        return Err("应用分类版本无效".into());
    }
    let (categories, assignments) =
        CategoryStore::validate_replace_all(&file.categories, &file.assignments)?;
    let count = (categories.len() + assignments.len()) as u64;
    let detail = format!(
        "自定义分类 {} 个 · 应用分配 {} 条",
        categories.len(),
        assignments.len()
    );
    Ok(ParsedModuleOutcome::Ok(Box::new(ParsedModuleData {
        payload: ArchivePayload::ForegroundCategories {
            categories,
            assignments,
        },
        schema_version: 1,
        count: Some(count),
        date_range: None,
        detail: Some(detail),
    })))
}

fn parse_todos_module(data: &[u8]) -> Result<ParsedModuleOutcome, String> {
    let text =
        std::str::from_utf8(data).map_err(|_| "待办模块不是有效的 UTF-8 文本".to_string())?;
    let version = header_version(text).map_err(|_| "待办文件格式不正确".to_string())?;
    if version > TODO_SCHEMA_VERSION {
        return Ok(ParsedModuleOutcome::Newer {
            version,
            detail: format!(
                "待办文件版本为 v{version}，高于本程序支持的 v{TODO_SCHEMA_VERSION}"
            ),
        });
    }
    let (preview, normalized) = crate::todo::normalize_import_text(text)
        .map_err(|error| format!("待办文件无效：{error}"))?;
    let detail = format!(
        "共 {} 条（顶层 {} · 子项 {}）",
        preview.total, preview.top_level, preview.children
    );
    Ok(ParsedModuleOutcome::Ok(Box::new(ParsedModuleData {
        payload: ArchivePayload::Text(normalized),
        schema_version: version,
        count: Some(preview.total as u64),
        date_range: None,
        detail: Some(detail),
    })))
}

fn parse_meetings_module(
    data: &[u8],
    today: chrono::NaiveDate,
) -> Result<ParsedModuleOutcome, String> {
    let text =
        std::str::from_utf8(data).map_err(|_| "会议模块不是有效的 UTF-8 文本".to_string())?;
    let version = header_version(text).map_err(|_| "会议文件格式不正确".to_string())?;
    if version > MEETING_SCHEMA_VERSION {
        return Ok(ParsedModuleOutcome::Newer {
            version,
            detail: format!(
                "会议文件版本为 v{version}，高于本程序支持的 v{MEETING_SCHEMA_VERSION}"
            ),
        });
    }
    let (_, count, normalized) = crate::meeting::normalize_archive_text(text, today)?;
    let range = meeting_range(&normalized);
    let detail = format!("会议 {count} 条");
    Ok(ParsedModuleOutcome::Ok(Box::new(ParsedModuleData {
        payload: ArchivePayload::Text(normalized),
        schema_version: version,
        count: Some(count as u64),
        date_range: range,
        detail: Some(detail),
    })))
}

fn parse_reminders_module(
    data: &[u8],
    manifest_version: u32,
) -> Result<ParsedModuleOutcome, String> {
    if manifest_version != 1 {
        return Err(format!("提醒设置模块版本不支持：v{manifest_version}"));
    }
    let settings: ReminderSettings = serde_json::from_slice(data)
        .map_err(|error| format!("提醒设置格式无效：{error}"))?;
    let settings = settings.clamped();
    let text =
        serde_json::to_string_pretty(&settings).map_err(|error| error.to_string())?;
    let detail = if settings.enabled {
        format!("已启用 · 提前 {} 分钟", settings.lead_minutes)
    } else {
        "已关闭".to_string()
    };
    Ok(ParsedModuleOutcome::Ok(Box::new(ParsedModuleData {
        payload: ArchivePayload::Text(text),
        schema_version: 1,
        count: Some(1),
        date_range: None,
        detail: Some(detail),
    })))
}

fn parse_tray_settings_module(
    data: &[u8],
    manifest_version: u32,
) -> Result<ParsedModuleOutcome, String> {
    if manifest_version != 1 {
        return Err(format!("托盘设置模块版本不支持：v{manifest_version}"));
    }
    let settings: ArchivedTraySettings = serde_json::from_slice(data)
        .map_err(|error| format!("托盘设置格式无效：{error}"))?;
    let text =
        serde_json::to_string_pretty(&settings).map_err(|error| error.to_string())?;
    let detail = format!(
        "单击总览：{} · 双击主窗口：{}",
        if settings.single_click_overview { "开" } else { "关" },
        if settings.double_click_main { "开" } else { "关" }
    );
    Ok(ParsedModuleOutcome::Ok(Box::new(ParsedModuleData {
        payload: ArchivePayload::Text(text),
        schema_version: 1,
        count: Some(1),
        date_range: None,
        detail: Some(detail),
    })))
}

fn parse_panel_placement_module(
    data: &[u8],
    manifest_version: u32,
) -> Result<ParsedModuleOutcome, String> {
    if manifest_version != 1 {
        return Err(format!("悬浮窗位置模块版本不支持：v{manifest_version}"));
    }
    let placement: ArchivedPanelPlacement = serde_json::from_slice(data)
        .map_err(|error| format!("悬浮窗位置格式无效：{error}"))?;
    let text =
        serde_json::to_string_pretty(&placement).map_err(|error| error.to_string())?;
    let detail = if placement.remember {
        if placement.x.is_some()
            && placement.y.is_some()
            && placement.width.is_some()
            && placement.height.is_some()
        {
            "记住位置 · 已保存窗口尺寸".to_string()
        } else {
            "记住位置 · 未保存窗口尺寸".to_string()
        }
    } else {
        "不记住位置".to_string()
    };
    Ok(ParsedModuleOutcome::Ok(Box::new(ParsedModuleData {
        payload: ArchivePayload::Text(text),
        schema_version: 1,
        count: Some(1),
        date_range: None,
        detail: Some(detail),
    })))
}

fn parse_reminder_snoozes_module(
    data: &[u8],
    manifest_version: u32,
) -> Result<ParsedModuleOutcome, String> {
    if manifest_version != 1 {
        return Err(format!("稍后提醒模块版本不支持：v{manifest_version}"));
    }
    let parsed: ArchivedSnoozes = serde_json::from_slice(data)
        .map_err(|error| format!("稍后提醒格式无效：{error}"))?;
    let entries = normalize_archived_snoozes(parsed.entries);
    let count = entries.len() as u64;
    let text = serde_json::to_string_pretty(&ArchivedSnoozes { entries })
        .map_err(|error| error.to_string())?;
    Ok(ParsedModuleOutcome::Ok(Box::new(ParsedModuleData {
        payload: ArchivePayload::Text(text),
        schema_version: 1,
        count: Some(count),
        date_range: None,
        detail: Some(format!("稍后提醒 {count} 条")),
    })))
}

fn parse_quick_capture_module(
    data: &[u8],
    manifest_version: u32,
) -> Result<ParsedModuleOutcome, String> {
    if manifest_version != 1 {
        return Err(format!("快速捕获设置模块版本不支持：v{manifest_version}"));
    }
    let parsed: ArchivedQuickCapture = serde_json::from_slice(data)
        .map_err(|error| format!("快速捕获设置格式无效：{error}"))?;
    let settings = normalize_archived_quick_capture(parsed)?;
    let text = serde_json::to_string_pretty(&settings).map_err(|error| error.to_string())?;
    let detail = if settings.enabled {
        format!("已启用 · {}", settings.shortcut)
    } else {
        format!("已关闭 · {}", settings.shortcut)
    };
    Ok(ParsedModuleOutcome::Ok(Box::new(ParsedModuleData {
        payload: ArchivePayload::Text(text),
        schema_version: 1,
        count: Some(1),
        date_range: None,
        detail: Some(detail),
    })))
}

fn parse_break_reminders_module(
    data: &[u8],
    manifest_version: u32,
) -> Result<ParsedModuleOutcome, String> {
    if manifest_version != 1 {
        return Err(format!("休息提醒模块版本不支持：v{manifest_version}"));
    }
    let parsed: BreakReminderPersisted = serde_json::from_slice(data)
        .map_err(|error| format!("休息提醒设置格式无效：{error}"))?;
    let persisted = parsed.clamped();
    let text = serde_json::to_string_pretty(&persisted).map_err(|error| error.to_string())?;
    let detail = if persisted.settings.enabled {
        format!(
            "已开启 · {} 分钟工作 / {} 分钟休息",
            persisted.settings.work_minutes, persisted.settings.break_minutes
        )
    } else {
        "已关闭".to_string()
    };
    Ok(ParsedModuleOutcome::Ok(Box::new(ParsedModuleData {
        payload: ArchivePayload::Text(text),
        schema_version: 1,
        count: Some(1),
        date_range: None,
        detail: Some(detail),
    })))
}

fn parse_period_reports_module(
    data: &[u8],
    manifest_version: u32,
) -> Result<ParsedModuleOutcome, String> {
    if manifest_version != 1 {
        return Err(format!("报告存储模块版本不支持：v{manifest_version}"));
    }
    let text = std::str::from_utf8(data).map_err(|_| "报告存储不是有效的 UTF-8 文本".to_string())?;
    let file = crate::period_report::parse_period_reports_text(text)?;
    let normalized = serde_json::to_string_pretty(&file).map_err(|error| error.to_string())?;
    let count = (file.snapshots.len() + file.weekly_reviews.len()) as u64;
    let date_range = file.snapshots.iter().fold(None, |range: Option<ArchiveDateRange>, snapshot| {
        Some(match range {
            None => ArchiveDateRange {
                start: snapshot.period_start.clone(),
                end: snapshot.period_end.clone(),
            },
            Some(range) => ArchiveDateRange {
                start: range.start.min(snapshot.period_start.clone()),
                end: range.end.max(snapshot.period_end.clone()),
            },
        })
    });
    let detail = format!(
        "报告快照 {} 个 · 周回顾 {} 周",
        file.snapshots.len(),
        file.weekly_reviews.len()
    );
    Ok(ParsedModuleOutcome::Ok(Box::new(ParsedModuleData {
        payload: ArchivePayload::Text(normalized),
        schema_version: 1,
        count: Some(count),
        date_range,
        detail: Some(detail),
    })))
}

fn parse_privacy_module(
    data: &[u8],
    manifest_version: u32,
) -> Result<ParsedModuleOutcome, String> {
    if manifest_version != 1 {
        return Err(format!("隐私设置模块版本不支持：v{manifest_version}"));
    }
    let settings: PrivacySettings = serde_json::from_slice(data)
        .map_err(|error| format!("隐私设置格式无效：{error}"))?;
    let ignored_apps = normalize_ignored_apps(&settings.ignored_apps)?;
    let settings = PrivacySettings { ignored_apps };
    let count = settings.ignored_apps.len() as u64;
    let detail = format!("忽略 {count} 个应用");
    Ok(ParsedModuleOutcome::Ok(Box::new(ParsedModuleData {
        payload: ArchivePayload::Privacy { settings },
        schema_version: 1,
        count: Some(count),
        date_range: None,
        detail: Some(detail),
    })))
}

fn parse_network_settings_module(
    data: &[u8],
    manifest_version: u32,
) -> Result<ParsedModuleOutcome, String> {
    if manifest_version != 1 {
        return Err(format!("网络设置模块版本不支持：v{manifest_version}"));
    }
    let file: NetworkSettingsFile = serde_json::from_slice(data)
        .map_err(|error| format!("网络设置格式无效：{error}"))?;
    let mode = SelectionMode::parse(&file.selection.mode, file.selection.adapter.as_deref())?;
    let selection = mode.to_selection();
    let budget = match file.budget {
        Some(budget) => Some(budget.validate()?),
        None => None,
    };
    let detail = match mode {
        SelectionMode::Auto => "自动选择网卡".to_string(),
        SelectionMode::All => "统计全部网卡".to_string(),
        SelectionMode::Specific(id) => format!("指定网卡：{id}"),
    };
    Ok(ParsedModuleOutcome::Ok(Box::new(ParsedModuleData {
        payload: ArchivePayload::NetworkSettings { selection, budget },
        schema_version: 1,
        count: Some(1),
        date_range: None,
        detail: Some(detail),
    })))
}

fn parse_preferences_module(
    data: &[u8],
    manifest_version: u32,
) -> Result<ParsedModuleOutcome, String> {
    if manifest_version != 1 {
        return Err(format!("偏好设置模块版本不支持：v{manifest_version}"));
    }
    let raw: ArchivePreferences = serde_json::from_slice(data)
        .map_err(|error| format!("偏好设置格式无效：{error}"))?;
    let prefs = validate_preferences(&raw)?;
    let detail = format!(
        "监听 {} · 保存间隔 {} 秒 · 压缩旧活动 {}（保留 {} 天）· 网络采样 {}",
        prefs.listener,
        prefs.save_interval_secs,
        if prefs.activity_archive.enabled { "开" } else { "关" },
        prefs.activity_archive.keep_days,
        if prefs.network.enabled { "开" } else { "关" },
    );
    Ok(ParsedModuleOutcome::Ok(Box::new(ParsedModuleData {
        payload: ArchivePayload::Preferences { prefs },
        schema_version: 1,
        count: Some(1),
        date_range: None,
        detail: Some(detail),
    })))
}


fn sessions_archive_range(file: &SessionsArchiveFile) -> Option<ArchiveDateRange> {
    let mut start_ms: Option<i64> = None;
    let mut end_ms: Option<i64> = None;
    for record in &file.sessions {
        start_ms = Some(start_ms.map_or(record.started_at_ms, |v| v.min(record.started_at_ms)));
        let record_end = record
            .segments
            .iter()
            .filter_map(|segment| segment.end_ms)
            .chain(record.ended_at_ms)
            .max()
            .unwrap_or(record.started_at_ms);
        end_ms = Some(end_ms.map_or(record_end, |v| v.max(record_end)));
    }
    let start = crate::sessions::local_date(start_ms?)?;
    let end = crate::sessions::local_date(end_ms?)?;
    Some(ArchiveDateRange { start, end })
}

fn parse_task_sessions_module(
    data: &[u8],
    manifest_version: u32,
) -> Result<ParsedModuleOutcome, String> {
    if manifest_version != 1 {
        return Err(format!("任务会话模块版本不支持：v{manifest_version}"));
    }
    let file: SessionsArchiveFile = serde_json::from_slice(data)
        .map_err(|error| format!("任务会话格式无效：{error}"))?;
    if file.version > SESSIONS_ARCHIVE_VERSION {
        return Ok(ParsedModuleOutcome::Newer {
            version: file.version,
            detail: format!(
                "任务会话版本较新，当前程序仅支持 v{SESSIONS_ARCHIVE_VERSION}"
            ),
        });
    }
    if file.version != SESSIONS_ARCHIVE_VERSION {
        return Err("任务会话版本无效".into());
    }
    SessionStore::validate_archive(&file)?;
    let count = file.sessions.len() as u64;
    let pending_idle: usize = file
        .sessions
        .iter()
        .flat_map(|record| record.idle_segments.iter())
        .filter(|idle| idle.status == "pending")
        .count();
    let detail = format!(
        "会话 {count} 条 · 待确认空闲 {pending_idle} 段 · 空闲阈值 {} 秒",
        file.settings.idle_threshold_seconds
    );
    let range = sessions_archive_range(&file);
    Ok(ParsedModuleOutcome::Ok(Box::new(ParsedModuleData {
        payload: ArchivePayload::TaskSessions(file),
        schema_version: 1,
        count: Some(count),
        date_range: range,
        detail: Some(detail),
    })))
}
