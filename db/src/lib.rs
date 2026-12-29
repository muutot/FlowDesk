use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use flowdesk_common::config::{DatabaseConfig, FallbackConfig, MongoConfig, SqliteConfig};
use flowdesk_log::{terror, tinfo, twarn};

mod mongodb;
mod sqlite;
pub mod storage;

use self::mongodb::MongoBackend;
use self::sqlite::SqliteBackend;

pub(crate) fn write_json_str(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = std::fmt::Write::write_fmt(&mut *out, format_args!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

pub(crate) fn update_export_progress(
    progress: &ExportProgress,
    current: u64,
    total: u64,
    last_pct: &mut i32,
) -> i32 {
    let pct = if total > 0 {
        (current
            .checked_mul(100)
            .and_then(|v| v.checked_div(total))
            .unwrap_or(0)) as i32
    } else {
        0
    };
    if pct != *last_pct {
        progress.current.store(current, Ordering::Relaxed);
        progress.notify(current, total, false);
        *last_pct = pct;
    }
    pct
}

pub(crate) fn validate_import_count(v: u64) -> Result<u64, String> {
    if v > i64::MAX as u64 {
        Err(format!(
            "Import count {} exceeds the maximum supported value {}",
            v,
            i64::MAX
        ))
    } else {
        Ok(v)
    }
}

pub(crate) fn validate_import_date(date: &str) -> Result<(), String> {
    let b = date.as_bytes();
    let shape_ok = b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| matches!(i, 4 | 7) || c.is_ascii_digit());
    if shape_ok && chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").is_ok() {
        Ok(())
    } else {
        Err(format!("Invalid date '{}': expected YYYY-MM-DD format", date))
    }
}

/// Merge full-day counts with checked addition. Both SQLite and Mongo write
/// u64 counts into i64-backed fields, so every result must stay in range.
pub(crate) fn checked_merge_counts(
    base: &mut HashMap<String, u64>,
    incoming: &HashMap<String, u64>,
    date: &str,
) -> Result<(), String> {
    for (key, value) in incoming {
        let next = base
            .get(key)
            .copied()
            .unwrap_or(0)
            .checked_add(*value)
            .ok_or_else(|| format!("Import merge overflow for '{}' on '{}'", key, date))?;
        validate_import_count(next)?;
        base.insert(key.clone(), next);
    }
    Ok(())
}

/// Merge per-app `(keys, clicks)` totals with checked addition. Used by
/// logical-day Merge imports so app statistics follow the same additive
/// contract as per-key counts.
pub(crate) fn checked_merge_app_stats(
    base: &mut HashMap<String, (u64, u64)>,
    incoming: &HashMap<String, (u64, u64)>,
    date: &str,
) -> Result<(), String> {
    for (app, &(keys, clicks)) in incoming {
        let entry = base.entry(app.clone()).or_insert((0, 0));
        let next_keys = entry
            .0
            .checked_add(keys)
            .ok_or_else(|| format!("Import merge overflow for '{}' on '{}'", app, date))?;
        let next_clicks = entry
            .1
            .checked_add(clicks)
            .ok_or_else(|| format!("Import merge overflow for '{}' on '{}'", app, date))?;
        validate_import_count(next_keys)?;
        validate_import_count(next_clicks)?;
        *entry = (next_keys, next_clicks);
    }
    Ok(())
}

pub struct ExportProgress {
    pub total: AtomicU64,
    pub current: AtomicU64,
    pub done: AtomicBool,
    /// Event-driven progress sink. When present, progress changes are pushed
    /// directly to subscribers instead of being polled by a timer.
    sink: Option<watch::Sender<Option<(u64, u64, bool)>>>,
}

impl ExportProgress {
    pub fn new() -> Self {
        Self::with_sink(None)
    }

    /// Attach a watch sender so every progress change is pushed to SSE clients.
    pub fn with_sink(sink: Option<watch::Sender<Option<(u64, u64, bool)>>>) -> Self {
        Self {
            total: AtomicU64::new(0),
            current: AtomicU64::new(0),
            done: AtomicBool::new(false),
            sink,
        }
    }

    fn notify(&self, current: u64, total: u64, done: bool) {
        if let Some(tx) = &self.sink {
            let _ = tx.send(Some((current, total, done)));
        }
    }

    /// Publish the initial total; the export loop pushes subsequent updates.
    pub fn set_total(&self, total: u64) {
        self.total.store(total, Ordering::Relaxed);
        self.notify(0, total, false);
    }

    /// Push an absolute progress value (used by backends that iterate docs).
    pub fn update_current(&self, current: u64) {
        self.current.store(current, Ordering::Relaxed);
        let total = self.total.load(Ordering::Relaxed);
        self.notify(current, total, false);
    }

    /// Mark the export finished and push the completion sentinel.
    pub fn finish(&self) {
        self.done.store(true, Ordering::Relaxed);
        let total = self.total.load(Ordering::Relaxed);
        self.notify(total, total, true);
    }
}

/// Full-day record exchanged by backup/fallback synchronization. Using one
/// value keeps counts, peaks and app attribution grouped so a batch write can
/// replace a whole day without per-table drift.
#[derive(Clone, Debug, PartialEq)]
pub struct DayRow {
    pub date: String,
    pub counts: HashMap<String, u64>,
    pub peaks: (u64, u64),
    pub apps: HashMap<String, (u64, u64)>,
}

/// Failure returned by a backend JSON import. `remote` is true only when the
/// remote (MongoDB) side actually failed, so a local validation error never
/// extends the remote circuit breaker's backoff.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportFailure {
    pub message: String,
    pub remote: bool,
}

impl ImportFailure {
    pub fn local(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            remote: false,
        }
    }

    pub fn remote(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            remote: true,
        }
    }
}

impl From<String> for ImportFailure {
    fn from(message: String) -> Self {
        Self::local(message)
    }
}

impl std::fmt::Display for ImportFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ImportFailure {}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BackendType {
    Sqlite,
    MongoDb,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ImportMode {
    Overwrite,
    Merge,
}

impl ImportMode {
    /// Parse the `mode` query parameter. Unknown values are rejected instead
    /// of silently defaulting to Overwrite (the destructive mode).
    pub fn from_str(s: &str) -> Result<Self, String> {
        match s.to_lowercase().as_str() {
            "overwrite" => Ok(ImportMode::Overwrite),
            "merge" | "\u{53e0}\u{52a0}" => Ok(ImportMode::Merge),
            other => Err(format!(
                "Invalid import mode '{}', use 'overwrite' or 'merge'.",
                other
            )),
        }
    }
}

impl BackendType {
    pub fn from_str(s: &str) -> Result<Self, String> {
        match s.to_lowercase().as_str() {
            "mongodb" | "mongo" => Ok(BackendType::MongoDb),
            "sqlite" => Ok(BackendType::Sqlite),
            other => Err(format!("Invalid database backend '{}'", other)),
        }
    }
}

pub trait DatabaseBackend: Send {
    /// One-time connection preparation for lazy remote backends. Local
    /// backends are always ready.
    fn ensure_ready(&self) -> Result<(), String> {
        Ok(())
    }
    fn get_stats_for_day(&self, date_str: &str) -> Result<HashMap<String, u64>, String>;
    /// Counts this device itself persisted for `date_str`.
    ///
    /// This is the only valid base for a full-day snapshot write. Backends
    /// that aggregate multiple device snapshots for reporting (E2E secure
    /// MongoDB) override it to filter by the local `device_id`; writing an
    /// aggregate back into one device's snapshot would double count.
    fn get_local_stats_for_day(&self, date_str: &str) -> Result<HashMap<String, u64>, String> {
        self.get_stats_for_day(date_str)
    }
    fn get_stats_for_range(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<HashMap<String, u64>, String>;
    /// Per-day stats in one call, used to fold live (unflushed) deltas without
    /// issuing one query per day. Default keeps other backends working.
    fn get_stats_by_day(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<HashMap<String, HashMap<String, u64>>, String> {
        let mut out = HashMap::new();
        for date in self.get_dates()? {
            if date.as_str() >= start_date && date.as_str() <= end_date {
                out.insert(date.clone(), self.get_stats_for_day(&date)?);
            }
        }
        Ok(out)
    }
    /// Per-day total counts for a date range, sorted ascending by date.
    /// Used by the frontend trend chart. Returns `(date, total)`.
    ///
    /// No default: a backend that silently returns an empty series would
    /// render a blank trend chart instead of failing loudly. Every backend
    /// must implement this.
    fn get_daily_totals(
        &self,
        _start_date: &str,
        _end_date: &str,
    ) -> Result<Vec<(String, u64)>, String> {
        panic!("DatabaseBackend::get_daily_totals not implemented for this backend");
    }
    fn upsert_day_stats(&self, date_str: &str, data: &HashMap<String, u64>) -> Result<(), String>;
    /// Save one full-day snapshot. Backends with transactional local storage
    /// override this to commit counts, peaks and app attribution together.
    /// Values remain absolute, so retrying a snapshot cannot add counts twice.
    fn upsert_day_snapshot(
        &self,
        date_str: &str,
        data: &HashMap<String, u64>,
        peaks: (u64, u64),
        apps: &HashMap<String, (u64, u64)>,
    ) -> Result<(), String> {
        self.upsert_day_stats(date_str, data)?;
        self.upsert_daily_summary(date_str, peaks.0, peaks.1)?;
        self.upsert_daily_app_stats(date_str, apps)
    }
    /// Replace several full-day snapshots. Remote backends override this to
    /// batch/concurrently issue the writes instead of one round trip sequence
    /// per date.
    fn upsert_day_snapshots(&self, rows: &[DayRow]) -> Result<(), String> {
        for row in rows {
            self.upsert_day_snapshot(&row.date, &row.counts, row.peaks, &row.apps)?;
        }
        Ok(())
    }
    /// Read several full-day snapshots. Remote backends override this to use
    /// range queries instead of one remote round trip sequence per date.
    fn read_day_rows(&self, dates: &[String]) -> Result<Vec<DayRow>, String> {
        let mut rows = Vec::with_capacity(dates.len());
        for date in dates {
            let counts = self.get_stats_for_day(date)?;
            let peaks = self.get_daily_summary(date)?.unwrap_or((0, 0));
            let apps = self.get_daily_app_stats_range(date, date)?;
            rows.push(DayRow {
                date: date.clone(),
                counts,
                peaks,
                apps,
            });
        }
        Ok(rows)
    }
    fn merge_incremental_stats(
        &self,
        date_str: &str,
        data: &HashMap<String, u64>,
    ) -> Result<(), String>;
    /// Persist the daily peak keys-per-second and clicks-per-second for a
    /// date. Peak values are monotonic per day, so this replaces (not adds).
    fn upsert_daily_summary(
        &self,
        date_str: &str,
        peak_kps: u64,
        peak_cps: u64,
    ) -> Result<(), String>;
    /// Exact replacement of a day's peak summary (used by Overwrite import so
    /// restoring an older backup can lower a stored peak).
    fn replace_daily_summary(
        &self,
        _date_str: &str,
        _peak_kps: u64,
        _peak_cps: u64,
    ) -> Result<(), String> {
        Err("replace_daily_summary is not implemented for this backend".to_string())
    }
    /// Apply imported peaks with mode semantics: Overwrite replaces exactly,
    /// Merge keeps the per-component maximum (peaks cannot be added).
    fn import_daily_summary(
        &self,
        date_str: &str,
        peak_kps: u64,
        peak_cps: u64,
        mode: ImportMode,
    ) -> Result<(), String> {
        match mode {
            ImportMode::Overwrite => self.replace_daily_summary(date_str, peak_kps, peak_cps),
            ImportMode::Merge => {
                let (existing_kps, existing_cps) =
                    self.get_daily_summary(date_str)?.unwrap_or((0, 0));
                self.upsert_daily_summary(
                    date_str,
                    existing_kps.max(peak_kps),
                    existing_cps.max(peak_cps),
                )
            }
        }
    }
    /// Load the daily peak (kps, cps) for a date, if recorded.
    ///
    /// No default: silently returning `None` would hide a missing
    /// implementation behind "no peaks recorded". Every backend must implement.
    fn get_daily_summary(&self, _date_str: &str) -> Result<Option<(u64, u64)>, String> {
        panic!("DatabaseBackend::get_daily_summary not implemented for this backend");
    }
    /// Per-day peak KPS/CPS for a date range, sorted ascending by date.
    /// Used by the stats page. Returns `(date, peak_kps, peak_cps)`.
    fn get_daily_summary_range(
        &self,
        _start_date: &str,
        _end_date: &str,
    ) -> Result<Vec<(String, u64, u64)>, String> {
        panic!("DatabaseBackend::get_daily_summary_range not implemented for this backend");
    }
    /// Persist the per-app (keys, clicks) cumulative for a date. The map is
    /// the full-day value (not a delta), so backends replace rather than add.
    ///
    /// No default: silently succeeding would drop every app attribution on
    /// backends that skip this. Every backend must implement.
    fn upsert_daily_app_stats(
        &self,
        _date_str: &str,
        _app_stats: &HashMap<String, (u64, u64)>,
    ) -> Result<(), String> {
        panic!("DatabaseBackend::upsert_daily_app_stats not implemented for this backend");
    }
    /// Aggregate per-app (keys, clicks) across a date range, summed per app.
    /// Used by the stats page "top apps" ranking.
    fn get_daily_app_stats_range(
        &self,
        _start_date: &str,
        _end_date: &str,
    ) -> Result<HashMap<String, (u64, u64)>, String> {
        panic!("DatabaseBackend::get_daily_app_stats_range not implemented for this backend");
    }
    /// Per-app totals persisted by this device itself for one date (the base
    /// for a full-day snapshot, analogous to `get_local_stats_for_day`).
    fn get_local_daily_app_stats(
        &self,
        date_str: &str,
    ) -> Result<HashMap<String, (u64, u64)>, String> {
        self.get_daily_app_stats_range(date_str, date_str)
    }
    /// Apply imported per-app totals for one date with logical-day semantics:
    /// `Overwrite` replaces the date's app totals, `Merge` adds to them.
    fn import_daily_app_stats(
        &self,
        date_str: &str,
        app_stats: &HashMap<String, (u64, u64)>,
        mode: ImportMode,
    ) -> Result<(), String> {
        match mode {
            ImportMode::Overwrite => self.upsert_daily_app_stats(date_str, app_stats),
            ImportMode::Merge => {
                let mut merged = self.get_daily_app_stats_range(date_str, date_str)?;
                checked_merge_app_stats(&mut merged, app_stats, date_str)?;
                self.upsert_daily_app_stats(date_str, &merged)
            }
        }
    }
    /// Idempotent variant of [`Self::import_daily_app_stats`] keyed by a
    /// durable `op_id`. Backends whose Merge is read-modify-write override
    /// this so replaying a write that already applied (but returned an error)
    /// cannot add the imported totals twice.
    fn import_daily_app_stats_with_op(
        &self,
        date_str: &str,
        app_stats: &HashMap<String, (u64, u64)>,
        mode: ImportMode,
        _op_id: &str,
    ) -> Result<(), String> {
        self.import_daily_app_stats(date_str, app_stats, mode)
    }
    /// Per-day per-app stats in one call (see `get_stats_by_day`).
    fn get_daily_app_stats_by_day(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<HashMap<String, HashMap<String, (u64, u64)>>, String> {
        let mut out = HashMap::new();
        for date in self.get_dates()? {
            if date.as_str() >= start_date && date.as_str() <= end_date {
                let mut m = HashMap::new();
                for (app, counts) in self.get_daily_app_stats_range(&date, &date)? {
                    m.insert(app, counts);
                }
                out.insert(date, m);
            }
        }
        Ok(out)
    }
    fn export_to_json(
        &self,
        format: &str,
        start_date: Option<&str>,
        end_date: Option<&str>,
        progress: &ExportProgress,
    ) -> Result<String, String>;
    fn import_from_json(
        &mut self,
        json_str: &str,
        mode: ImportMode,
    ) -> Result<(), ImportFailure>;
    fn try_ping(&self) -> Result<(), String>;
    fn backend_type(&self) -> BackendType;
    /// Stable identity of this backend's data target (database/table/device),
    /// used to reject a sync journal written for a different target.
    fn identity(&self) -> String {
        String::new()
    }
    /// Mark a fallback day as a complete import mirror so its stored peak
    /// summary can be trusted as a base when the primary is unavailable.
    fn mark_day_mirrored(&self, _date_str: &str) -> Result<(), String> {
        Ok(())
    }
    fn is_day_mirrored(&self, _date_str: &str) -> Result<bool, String> {
        Ok(false)
    }
    /// Get distinct dates that have data (used for fallback/backup sync).
    ///
    /// No default: an empty date list would make backup sync a silent
    /// no-op. Every backend must implement.
    fn get_dates(&self) -> Result<Vec<String>, String> {
        panic!("DatabaseBackend::get_dates not implemented for this backend");
    }
    /// Delete all data (used after syncing fallback to primary).
    fn clear_all(&self) -> Result<(), String> {
        panic!("DatabaseBackend::clear_all not implemented for this backend");
    }
    /// Delete one day from a local offline fallback buffer after the primary
    /// confirmed that day's replay. Backends that are never used as an
    /// offline buffer may leave this unsupported.
    fn clear_day(&self, _date_str: &str) -> Result<(), String> {
        Err("clear_day is not supported by this backend".to_string())
    }
}

/// One offline write buffered in the local fallback while the remote primary
/// was unavailable. Replayed in order on reconnect; absolute full-day writes
/// keep retries idempotent.
#[derive(Clone, Debug, Serialize, Deserialize)]
enum PendingPrimaryWrite {
    Snapshot {
        date: String,
        data: HashMap<String, u64>,
        peaks: (u64, u64),
        apps: HashMap<String, (u64, u64)>,
    },
    Counts {
        date: String,
        data: HashMap<String, u64>,
    },
    Increment {
        date: String,
        data: HashMap<String, u64>,
    },
    Summary {
        date: String,
        peaks: (u64, u64),
        mode: ImportMode,
    },
    AppStats {
        date: String,
        apps: HashMap<String, (u64, u64)>,
    },
    ImportAppStats {
        date: String,
        apps: HashMap<String, (u64, u64)>,
        mode: ImportMode,
        /// Durable idempotency key generated when the operation is first
        /// attempted. Legacy journal entries may omit it.
        #[serde(default)]
        op_id: Option<String>,
    },
}

/// Generate a unique idempotency key for one buffered remote operation.
fn next_op_id() -> String {
    static NEXT_OP_ID: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = NEXT_OP_ID.fetch_add(1, Ordering::Relaxed);
    format!("{:x}-{:x}-{:x}", std::process::id(), nanos, seq)
}

impl PendingPrimaryWrite {
    fn date(&self) -> &str {
        match self {
            Self::Snapshot { date, .. }
            | Self::Counts { date, .. }
            | Self::Increment { date, .. }
            | Self::Summary { date, .. }
            | Self::AppStats { date, .. }
            | Self::ImportAppStats { date, .. } => date,
        }
    }

    fn replay(&self, primary: &dyn DatabaseBackend) -> Result<(), String> {
        match self {
            Self::Snapshot {
                date,
                data,
                peaks,
                apps,
            } => primary.upsert_day_snapshot(date, data, *peaks, apps),
            Self::Counts { date, data } => primary.upsert_day_stats(date, data),
            Self::Increment { date, data } => primary.merge_incremental_stats(date, data),
            Self::Summary { date, peaks, mode } => {
                primary.import_daily_summary(date, peaks.0, peaks.1, *mode)
            }
            Self::AppStats { date, apps } => primary.upsert_daily_app_stats(date, apps),
            Self::ImportAppStats {
                date,
                apps,
                mode,
                op_id,
            } => match op_id {
                Some(op_id) => primary.import_daily_app_stats_with_op(date, apps, *mode, op_id),
                None => primary.import_daily_app_stats(date, apps, *mode),
            },
        }
    }
}

/// Durable copy of the unsynced state so a restart does not strand fallback
/// writes or backup dirty dates. Persisted beside config/databases whenever a
/// data directory is supplied.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct SyncJournal {
    backend: String,
    /// Target identity of the primary+fallback at the time the journal was
    /// written. Legacy journals omit it and are loaded for compatibility.
    #[serde(default)]
    identity: String,
    dirty_dates: Vec<String>,
    pending_primary: Vec<PendingPrimaryWrite>,
}

/// Circuit breaker for the remote (MongoDB) side of either topology.
/// Consecutive failures open the circuit for an exponentially growing cooldown
/// so a black-holed server cannot block every save/report on its timeout.
struct RemoteHealth {
    failures: u32,
    retry_at: Option<Instant>,
    base_backoff: Duration,
    max_backoff: Duration,
    /// Monotonic counter bumped whenever the circuit state changes, so report
    /// caches computed under an older health state are not reused.
    revision: u64,
}

impl Default for RemoteHealth {
    fn default() -> Self {
        Self {
            failures: 0,
            retry_at: None,
            base_backoff: Duration::from_secs(5),
            max_backoff: Duration::from_secs(60),
            revision: 0,
        }
    }
}

pub struct Database {
    inner: Box<dyn DatabaseBackend>,
    fallback: Option<Box<dyn DatabaseBackend>>,
    disconnected: bool,
    /// MongoDB primary only: the remote primary rejected the last write/ping,
    /// so writes must go to the local fallback until replay succeeds.
    primary_offline: bool,
    /// Dates whose primary data has not yet reached the backup/fallback
    /// mirror. SQLite primary: dates changed while the backup was offline.
    /// MongoDB primary: imported dates whose fallback mirror write failed.
    dirty_dates: HashSet<String>,
    /// MongoDB primary only: offline writes buffered in the local fallback
    /// that must be replayed to the primary, in order.
    pending_primary: Vec<PendingPrimaryWrite>,
    journal_path: Option<PathBuf>,
    /// Error encountered while loading the persisted journal (corrupt JSON or
    /// target identity mismatch). Surfaced by `Database::connect`.
    journal_error: Option<String>,
    /// Set when a checked read had to use the local fallback; cleared by
    /// callers before building a fresh report so degraded data is explicit.
    read_degraded: AtomicBool,
    remote_health: Mutex<RemoteHealth>,
}

/// A checked read falling back to an empty result must not masquerade as a
/// valid zero/empty dataset while the primary is unavailable.
trait ReadEmpty {
    fn read_is_empty(&self) -> bool;
}

impl<K, V, S: std::hash::BuildHasher> ReadEmpty for HashMap<K, V, S> {
    fn read_is_empty(&self) -> bool {
        self.is_empty()
    }
}

impl<T> ReadEmpty for Vec<T> {
    fn read_is_empty(&self) -> bool {
        self.is_empty()
    }
}

impl<T> ReadEmpty for Option<T> {
    fn read_is_empty(&self) -> bool {
        self.is_none()
    }
}

impl ReadEmpty for String {
    fn read_is_empty(&self) -> bool {
        // Export results are a JSON envelope; only an empty `records`
        // object/array means there is no data. Malformed or envelope-less
        // strings are treated as empty so fallback garbage is never served as
        // a valid export.
        match serde_json::from_str::<serde_json::Value>(self.trim()) {
            Ok(value) => match value.get("records") {
                Some(serde_json::Value::Object(records)) => records.is_empty(),
                Some(serde_json::Value::Array(records)) => records.is_empty(),
                _ => true,
            },
            Err(_) => true,
        }
    }
}

/// Persisted counters needed to seed today's in-memory base snapshot.
///
/// Loaded through [`Database::load_day_base_checked`]: a read failure must
/// abort initialization instead of silently yielding an empty base, because
/// the next full-day snapshot write would replace the stored day with only
/// the events recorded since startup.
#[derive(Debug, Default, Clone)]
pub struct DayBase {
    pub counts: HashMap<String, u64>,
    pub peaks: Option<(u64, u64)>,
    pub apps: HashMap<String, (u64, u64)>,
}

impl Database {
    fn backend_name(kind: BackendType) -> &'static str {
        match kind {
            BackendType::Sqlite => "sqlite",
            BackendType::MongoDb => "mongodb",
        }
    }

    fn with_backends(
        inner: Box<dyn DatabaseBackend>,
        fallback: Option<Box<dyn DatabaseBackend>>,
        data_dir: Option<&Path>,
    ) -> Self {
        let mut db = Database {
            inner,
            fallback,
            disconnected: false,
            primary_offline: false,
            dirty_dates: HashSet::new(),
            pending_primary: Vec::new(),
            journal_path: data_dir.map(|dir| dir.join("sync_journal.json")),
            journal_error: None,
            read_degraded: AtomicBool::new(false),
            remote_health: Mutex::new(RemoteHealth::default()),
        };
        if let Err(err) = db.load_sync_journal() {
            db.journal_error = Some(err);
        }
        db
    }

    fn health_guard(&self) -> std::sync::MutexGuard<'_, RemoteHealth> {
        self.remote_health
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn remote_can_attempt(&self) -> bool {
        let health = self.health_guard();
        health.retry_at.map_or(true, |at| Instant::now() >= at)
    }

    fn mark_remote_failure(&self) {
        let mut health = self.health_guard();
        health.failures = health.failures.saturating_add(1);
        let exponent = health.failures.saturating_sub(1).min(16);
        let delay = health
            .base_backoff
            .saturating_mul(1u32 << exponent)
            .min(health.max_backoff);
        health.retry_at = Some(Instant::now() + delay);
        health.revision = health.revision.saturating_add(1);
    }

    fn mark_remote_success(&self) {
        let mut health = self.health_guard();
        if health.failures != 0 || health.retry_at.is_some() {
            health.failures = 0;
            health.retry_at = None;
            health.revision = health.revision.saturating_add(1);
        }
    }

    /// Monotonic revision of the remote circuit-breaker state. Changes whenever
    /// a failure is recorded or a successful call clears backoff, letting
    /// report caches discard results computed under a different health state.
    pub fn health_revision(&self) -> u64 {
        self.health_guard().revision
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn clear_remote_backoff_for_test(&self) {
        self.mark_remote_success();
    }

    fn primary_is_remote(&self) -> bool {
        self.inner.backend_type() == BackendType::MongoDb
    }

    fn backup_is_remote(&self) -> bool {
        self.inner.backend_type() == BackendType::Sqlite
            && self
                .fallback
                .as_ref()
                .is_some_and(|fb| fb.backend_type() == BackendType::MongoDb)
    }

    pub fn new_sqlite(
        cfg: &SqliteConfig,
        mongo_cfg: Option<&MongoConfig>,
        data_dir: Option<&Path>,
    ) -> Self {
        let fallback = cfg
            .backup
            .as_ref()
            .filter(|b| b.enable)
            .and_then(|b| match b.target.to_lowercase().as_str() {
                "mongodb" => mongo_cfg.map(|mc| {
                    let backend: Box<dyn DatabaseBackend> =
                        Box::new(MongoBackend::new(mc, data_dir));
                    Some(backend)
                }),
                other => {
                    twarn!(
                        "database",
                        "Unsupported backup target '{}', skipping backup",
                        other
                    );
                    None
                }
            })
            .flatten();
        Self::with_backends(Box::new(SqliteBackend::new(cfg)), fallback, data_dir)
    }

    fn new_mongodb_with_fallback(
        mongo_cfg: &MongoConfig,
        fallback_cfg: Option<&FallbackConfig>,
        data_dir: Option<&Path>,
    ) -> Self {
        let backend = Box::new(MongoBackend::new(mongo_cfg, data_dir));
        let fallback = fallback_cfg.filter(|f| f.enable).map(|f| {
            let sqlite_cfg = SqliteConfig {
                path: f.path.clone(),
                table: f.table.clone(),
                backup: None,
            };
            let fb: Box<dyn DatabaseBackend> = Box::new(SqliteBackend::new(&sqlite_cfg));
            fb
        });
        Self::with_backends(backend, fallback, data_dir)
    }

    pub fn connect(
        db_cfg: &DatabaseConfig,
        data_dir: Option<&Path>,
    ) -> Result<Self, String> {
        let mut db = match BackendType::from_str(&db_cfg.backend)? {
            BackendType::Sqlite => {
                Self::new_sqlite(&db_cfg.sqlite, Some(&db_cfg.mongodb), data_dir)
            }
            BackendType::MongoDb => Self::new_mongodb_with_fallback(
                &db_cfg.mongodb,
                db_cfg.mongodb.fallback.as_ref(),
                data_dir,
            ),
        };
        if let Some(err) = db.journal_error.take() {
            return Err(err);
        }
        db.maybe_initial_sync(db_cfg);
        db.reconcile_persisted_sync();
        Ok(db)
    }

    #[cfg(test)]
    fn connect_with_backends_for_test(
        inner: Box<dyn DatabaseBackend>,
        fallback: Option<Box<dyn DatabaseBackend>>,
        data_dir: Option<&Path>,
    ) -> Result<Self, String> {
        let mut db = Self::with_backends(inner, fallback, data_dir);
        if let Some(err) = db.journal_error.take() {
            return Err(err);
        }
        db.reconcile_persisted_sync();
        Ok(db)
    }

    /// Identity of the current primary+fallback target pair. Stored in the
    /// sync journal so pending writes are never replayed into a different
    /// database, table or secure device after a config change.
    fn journal_identity(&self) -> String {
        let primary = self.inner.identity();
        let fallback = self
            .fallback
            .as_ref()
            .map(|fb| fb.identity())
            .unwrap_or_default();
        format!("{primary}|{fallback}")
    }

    /// Replay any durable unsynced state loaded from the journal before the
    /// runtime starts reading today's base. A MongoDB primary must replay
    /// before use, but a local SQLite primary is already authoritative and
    /// usable, so its best-effort backup sync is deferred to the save loop to
    /// keep startup off the network.
    fn reconcile_persisted_sync(&mut self) {
        if !self.needs_sync() {
            return;
        }
        if self.inner.backend_type() == BackendType::Sqlite {
            tinfo!(
                "database",
                "Deferring persisted backup sync until the next save cycle"
            );
            return;
        }
        tinfo!("database", "Reconciling persisted sync state on startup...");
        self.try_reconnect();
    }

    fn load_sync_journal(&mut self) -> Result<(), String> {
        let Some(path) = self.journal_path.as_deref() else {
            return Ok(());
        };
        if !path.exists() {
            return Ok(());
        }
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) => {
                let msg = format!("Failed to read sync journal {}: {}", path.display(), e);
                twarn!("database", "{}", msg);
                return Err(msg);
            }
        };
        let journal: SyncJournal = match serde_json::from_str(&text) {
            Ok(journal) => journal,
            Err(e) => {
                let corrupt = path.with_extension("json.corrupt");
                if let Err(rename_err) = std::fs::rename(path, &corrupt) {
                    twarn!(
                        "database",
                        "Failed to preserve corrupt sync journal {}: {}",
                        path.display(),
                        rename_err
                    );
                }
                let msg = format!(
                    "Corrupt sync journal {} (kept as {}): {}",
                    path.display(),
                    corrupt.display(),
                    e
                );
                twarn!("database", "{}", msg);
                return Err(msg);
            }
        };
        if journal.backend != Self::backend_name(self.inner.backend_type()) {
            let msg = format!(
                "Refusing sync journal for backend '{}' (active '{}'); file kept at {}",
                journal.backend,
                Self::backend_name(self.inner.backend_type()),
                path.display()
            );
            twarn!("database", "{}", msg);
            return Err(msg);
        }
        if !journal.identity.is_empty() && journal.identity != self.journal_identity() {
            let msg = format!(
                "Refusing sync journal written for a different target ({}) than the active one ({}); file kept at {}",
                journal.identity,
                self.journal_identity(),
                path.display()
            );
            twarn!("database", "{}", msg);
            return Err(msg);
        }
        if journal.identity.is_empty() {
            twarn!(
                "database",
                "Loading legacy sync journal {} without a target identity",
                path.display()
            );
        }
        self.dirty_dates.extend(journal.dirty_dates);
        self.pending_primary.extend(journal.pending_primary);
        if !self.pending_primary.is_empty() {
            if self.inner.backend_type() == BackendType::MongoDb {
                self.primary_offline = true;
            }
            self.disconnected = true;
        }
        if !self.dirty_dates.is_empty() {
            self.disconnected = true;
        }
        tinfo!(
            "database",
            "Loaded sync journal: {} dirty date(s), {} pending write(s)",
            self.dirty_dates.len(),
            self.pending_primary.len()
        );
        Ok(())
    }

    fn persist_sync_state(&self) -> Result<(), String> {
        let Some(path) = self.journal_path.as_deref() else {
            return Ok(());
        };
        if self.dirty_dates.is_empty() && self.pending_primary.is_empty() {
            return match std::fs::remove_file(path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => {
                    let msg = format!("Failed to remove sync journal {}: {}", path.display(), e);
                    twarn!("database", "{}", msg);
                    Err(msg)
                }
            };
        }
        let mut dirty_dates: Vec<String> = self.dirty_dates.iter().cloned().collect();
        dirty_dates.sort();
        let journal = SyncJournal {
            backend: Self::backend_name(self.inner.backend_type()).to_string(),
            identity: self.journal_identity(),
            dirty_dates,
            pending_primary: self.pending_primary.clone(),
        };
        let text = match serde_json::to_string(&journal) {
            Ok(text) => text,
            Err(e) => {
                let msg = format!("Failed to serialize sync journal: {}", e);
                terror!("database", "{}", msg);
                return Err(msg);
            }
        };
        let tmp = path.with_extension("json.tmp");
        // Write a synced temp file and atomically rename it over the journal.
        // `std::fs::rename` replaces an existing destination on both Unix and
        // Windows, so the old journal is never removed before the new one is
        // committed. On failure the .tmp file is kept for diagnosis.
        let write_result = (|| -> std::io::Result<()> {
            let mut file = std::fs::File::create(&tmp)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            Ok(())
        })();
        if let Err(e) = write_result {
            let msg = format!("Failed to write sync journal {}: {}", tmp.display(), e);
            twarn!("database", "{}", msg);
            return Err(msg);
        }
        if let Err(e) = std::fs::rename(&tmp, path) {
            let msg = format!("Failed to commit sync journal {}: {}", path.display(), e);
            twarn!("database", "{}", msg);
            return Err(msg);
        }
        Ok(())
    }

    /// Persist the journal and keep the database degraded when the write
    /// fails, so a later reconnect retries instead of losing replay state.
    fn persist_sync_state_or_degrade(&mut self, remote_failure: bool) -> bool {
        match self.persist_sync_state() {
            Ok(()) => true,
            Err(_) => {
                self.disconnected = true;
                if remote_failure {
                    self.mark_remote_failure();
                }
                false
            }
        }
    }

    /// Full sync all primary data to backup on startup if `sync_on_start` is enabled.
    /// Used when switching to a new backup instance that already has data.
    fn maybe_initial_sync(&mut self, db_cfg: &DatabaseConfig) {
        // `sqlite.backup` describes the SQLite-primary -> MongoDB backup
        // topology only. A MongoDB primary uses `mongodb.fallback` instead.
        if self.inner.backend_type() != BackendType::Sqlite {
            return;
        }
        let Some(backup) = db_cfg.sqlite.backup.as_ref() else {
            return;
        };
        if !backup.enable || !backup.sync_on_start {
            return;
        }
        if self.fallback.is_none() {
            tinfo!(
                "database",
                "sync_on_start set but no backup configured, skipping"
            );
            return;
        }
        tinfo!(
            "database",
            "Initial sync: pushing all data to backup ({})...",
            backup.target
        );
        let dates = match self.inner.get_dates() {
            Ok(d) => d,
            Err(e) => {
                twarn!("database", "Initial sync: failed to read dates: {}", e);
                return;
            }
        };
        let backup_remote = self.backup_is_remote();
        let ready = match self.fallback.as_ref() {
            Some(fb) => fb.ensure_ready(),
            None => return,
        };
        if let Err(e) = ready {
            twarn!("database", "Initial sync: backup unavailable: {}", e);
            if backup_remote {
                self.mark_remote_failure();
            }
            self.disconnected = true;
            for date in &dates {
                self.dirty_dates.insert(date.clone());
            }
            let _ = self.persist_sync_state();
            return;
        }
        let mut total = 0usize;
        for (index, date) in dates.iter().enumerate() {
            // `sync_date_to` copies the full per-day record (counts, peaks and
            // app attribution). Skipping a partial read here would leave the
            // new backup silently incomplete.
            let result = match self.fallback.as_ref() {
                Some(fb) => Self::sync_date_to(self.inner.as_ref(), fb.as_ref(), date),
                None => unreachable!("checked fallback is_some"),
            };
            match result {
                Ok(n) => total += n,
                Err(e) => {
                    // Fail fast on the first failed date: a black-holed backup
                    // would otherwise turn a 365-day initial sync into hundreds
                    // of serial timeouts and block startup for hours. All
                    // remaining dates are queued for the normal reconnect path.
                    twarn!("database", "Initial sync failed for {}: {}", date, e);
                    if backup_remote {
                        self.mark_remote_failure();
                    }
                    self.disconnected = true;
                    for remaining in &dates[index..] {
                        self.dirty_dates.insert(remaining.clone());
                    }
                    let _ = self.persist_sync_state();
                    twarn!(
                        "database",
                        "Initial sync stopped after {} failure(s); {} date(s) queued",
                        index + 1,
                        dates.len() - index
                    );
                    return;
                }
            }
        }
        tinfo!(
            "database",
            "Initial sync complete: synced {} keys across {} dates",
            total,
            dates.len()
        );
    }

    pub fn new(db_file: &str) -> Self {
        Self::new_sqlite(
            &SqliteConfig {
                path: db_file.to_string(),
                table: "daily_stats".to_string(),
                backup: None,
            },
            None,
            None,
        )
    }

    /// Try primary; on failure write to fallback and mark disconnected.
    /// When SQLite is primary and MongoDB is backup, always writes to both.
    /// `date` records which day was modified so reconnect sync is incremental.
    ///
    /// Semantics: `Ok` means the PRIMARY received the data (backup is
    /// best-effort — its failure only marks dirty/disconnected for a later
    /// sync). `Err` means the primary did NOT receive it, even when the
    /// backup did: the caller must keep the in-memory delta pending and
    /// retry, because the primary is the read source of truth and returning
    /// `Ok` here would let the flush acknowledge (and clear) a delta whose
    /// data never reached the primary.
    /// Buffer one offline write for ordered replay to a MongoDB primary,
    /// coalescing absolute operations that supersede older queued work.
    fn push_pending_primary(&mut self, op: PendingPrimaryWrite) {
        let date = op.date().to_string();
        match &op {
            PendingPrimaryWrite::Snapshot { .. } => {
                // A full snapshot already contains every component of this day.
                self.pending_primary.retain(|p| p.date() != date);
            }
            PendingPrimaryWrite::Counts { .. } => {
                self.pending_primary.retain(|p| {
                    p.date() != date
                        || !matches!(
                            p,
                            PendingPrimaryWrite::Counts { .. }
                                | PendingPrimaryWrite::Increment { .. }
                        )
                });
            }
            PendingPrimaryWrite::Summary { .. } => {
                // Keep earlier summaries: a Merge after an Overwrite (or a
                // later lower peak) must replay in order.
            }
            PendingPrimaryWrite::AppStats { .. } => {
                self.pending_primary.retain(|p| {
                    p.date() != date || !matches!(p, PendingPrimaryWrite::AppStats { .. })
                });
            }
            PendingPrimaryWrite::Increment { .. } | PendingPrimaryWrite::ImportAppStats { .. } => {}
        }
        self.pending_primary.push(op);
        let _ = self.persist_sync_state();
    }

    fn write_to_local_fallback<F>(
        &mut self,
        op_name: &str,
        primary: &F,
        pending: PendingPrimaryWrite,
    ) -> Result<(), String>
    where
        F: Fn(&dyn DatabaseBackend) -> Result<(), String>,
    {
        twarn!("database", "Falling back to local SQLite for {}", op_name);
        let fb_result = match self.fallback.as_ref() {
            Some(fb) => fb.ensure_ready().and_then(|()| primary(fb.as_ref())),
            None => unreachable!("checked fallback is_some"),
        };
        match fb_result {
            Ok(()) => {
                self.push_pending_primary(pending);
                Ok(())
            }
            Err(e2) => {
                terror!("database", "Fallback {} also failed: {}", op_name, e2);
                Err(e2)
            }
        }
    }

    fn write_with_fallback<F, P>(
        &mut self,
        op_name: &str,
        date: &str,
        pending_primary: P,
        primary: F,
    ) -> Result<(), String>
    where
        F: Fn(&dyn DatabaseBackend) -> Result<(), String>,
        P: FnOnce() -> PendingPrimaryWrite,
    {
        let is_backup_mode =
            self.inner.backend_type() == BackendType::Sqlite && self.fallback.is_some();

        if is_backup_mode {
            // Backup mode: SQLite primary + MongoDB backup (best-effort).
            // Per this function's contract, Err means the data reached NO
            // backend. A backup failure alone must NOT be reported as Err:
            // the primary already has the data, so marking dirty/disconnected
            // for a later sync is enough and avoids a false save-error banner.
            let primary_result = primary(self.inner.as_ref());
            if let Err(e) = &primary_result {
                twarn!("database", "Primary {} failed: {}", op_name, e);
            }
            let backup_is_remote = self.backup_is_remote();
            if !self.remote_can_attempt() {
                // Circuit open after recent remote failures: skip the backup
                // network call entirely and mark the date for later replay.
                if backup_is_remote {
                    self.disconnected = true;
                    self.dirty_dates.insert(date.to_string());
                    let _ = self.persist_sync_state();
                }
                return primary_result;
            }
            let fb_result = self.fallback.as_ref().map(|fb| {
                let ready = if backup_is_remote {
                    fb.ensure_ready()
                } else {
                    Ok(())
                };
                ready.and_then(|()| primary(fb.as_ref()))
            });
            match fb_result {
                Some(Ok(())) => {
                    if backup_is_remote {
                        self.mark_remote_success();
                    }
                    if self.disconnected && primary_result.is_ok() {
                        self.on_reconnect();
                    }
                }
                Some(Err(e)) => {
                    if backup_is_remote {
                        self.mark_remote_failure();
                    }
                    if !self.disconnected {
                        self.disconnected = true;
                        twarn!("database", "Backup {} failed: {}", op_name, e);
                    }
                    // Replay is full-day and primary-authoritative, so the
                    // latest primary state repairs whatever this write missed.
                    self.dirty_dates.insert(date.to_string());
                    let _ = self.persist_sync_state();
                }
                None => {}
            }
            primary_result
        } else if self.fallback.is_none() {
            // No fallback configured: primary is the only backend.
            let remote_primary = self.primary_is_remote();
            if remote_primary && !self.remote_can_attempt() {
                return Err("primary circuit open after recent failures".to_string());
            }
            let result = if remote_primary {
                self.inner
                    .ensure_ready()
                    .and_then(|()| primary(self.inner.as_ref()))
            } else {
                primary(self.inner.as_ref())
            };
            if remote_primary {
                if result.is_ok() {
                    self.mark_remote_success();
                } else {
                    self.mark_remote_failure();
                }
            }
            result
        } else {
            // Fallback mode: remote primary + local SQLite offline buffer.
            if self.primary_offline {
                // Probe and drain queued offline writes before sending new
                // data to the primary so replay order matches write order.
                if self.remote_can_attempt() {
                    self.try_reconnect();
                }
                if self.primary_offline {
                    return self.write_to_local_fallback(op_name, &primary, pending_primary());
                }
            } else if self.primary_is_remote() && !self.remote_can_attempt() {
                // A previous read failure opened the circuit; route writes to
                // the local buffer without waiting for another remote timeout.
                self.primary_offline = true;
                self.disconnected = true;
                return self.write_to_local_fallback(op_name, &primary, pending_primary());
            }
            let remote_primary = self.primary_is_remote();
            let primary_result = if remote_primary {
                self.inner
                    .ensure_ready()
                    .and_then(|()| primary(self.inner.as_ref()))
            } else {
                primary(self.inner.as_ref())
            };
            match primary_result {
                Ok(()) => {
                    if remote_primary {
                        self.mark_remote_success();
                    }
                    if !self.dirty_dates.is_empty()
                        || self.disconnected
                        || !self.pending_primary.is_empty()
                    {
                        self.on_reconnect();
                    }
                    Ok(())
                }
                Err(e) => {
                    if remote_primary {
                        self.mark_remote_failure();
                    }
                    if !self.primary_offline {
                        self.primary_offline = true;
                        self.disconnected = true;
                        twarn!("database", "Primary {} failed: {}", op_name, e);
                    }
                    self.write_to_local_fallback(op_name, &primary, pending_primary())
                }
            }
        }
    }

    /// Reset the degraded-read marker before building a fresh report.
    pub fn reset_read_degraded(&self) {
        self.read_degraded.store(false, Ordering::Relaxed);
    }

    pub fn read_degraded(&self) -> bool {
        self.read_degraded.load(Ordering::Relaxed)
    }

    /// Fallible read: errors are never converted into empty defaults. In
    /// fallback mode an empty local result is also refused because it cannot
    /// be distinguished from a missing day while the primary is unreachable.
    /// A remote primary whose circuit is open is skipped entirely so reports
    /// cannot stall on its network timeout.
    fn read_checked<T: ReadEmpty>(
        &self,
        query: impl Fn(&dyn DatabaseBackend) -> Result<T, String>,
    ) -> Result<T, String> {
        if self.inner.backend_type() == BackendType::Sqlite {
            return query(self.inner.as_ref());
        }
        let primary_error = if !self.primary_offline && self.remote_can_attempt() {
            let result = self
                .inner
                .ensure_ready()
                .and_then(|()| query(self.inner.as_ref()));
            match result {
                Ok(value) => {
                    self.mark_remote_success();
                    return Ok(value);
                }
                Err(error) => {
                    self.mark_remote_failure();
                    error
                }
            }
        } else {
            "primary circuit open after recent failures".to_string()
        };
        let Some(fallback) = &self.fallback else {
            return Err(primary_error);
        };
        twarn!(
            "database",
            "Primary read failed ({}), reading from fallback",
            primary_error
        );
        match query(fallback.as_ref()) {
            Ok(value) if !value.read_is_empty() => {
                self.read_degraded.store(true, Ordering::Relaxed);
                Ok(value)
            }
            Ok(_) => Err(format!(
                "Primary: {}; fallback returned no data for this query",
                primary_error
            )),
            Err(fallback_err) => Err(format!(
                "Primary: {}; fallback: {}",
                primary_error, fallback_err
            )),
        }
    }

    /// Checked read that never falls back to the local offline buffer.
    /// Exports must be complete: the fallback only holds offline deltas, so a
    /// primary failure must surface instead of silently exporting a partial
    /// history. The remote circuit breaker still applies.
    fn read_primary_checked<T>(
        &self,
        query: impl Fn(&dyn DatabaseBackend) -> Result<T, String>,
    ) -> Result<T, String> {
        if self.inner.backend_type() == BackendType::Sqlite {
            return query(self.inner.as_ref());
        }
        if self.primary_offline || !self.remote_can_attempt() {
            return Err("primary circuit open after recent failures".to_string());
        }
        let result = self
            .inner
            .ensure_ready()
            .and_then(|()| query(self.inner.as_ref()));
        match result {
            Ok(value) => {
                self.mark_remote_success();
                Ok(value)
            }
            Err(error) => {
                self.mark_remote_failure();
                Err(error)
            }
        }
    }

    /// Load today's persisted counts, peaks and per-app totals or fail.
    /// In MongoDB-primary fallback mode, using the local fallback is allowed
    /// only when it actually holds data for the day; an empty fallback while
    /// the primary read fails must abort startup instead of seeding an empty
    /// base whose next flush would overwrite stored counts.
    pub fn load_day_base_checked(&self, date: &str) -> Result<DayBase, String> {
        let query = |backend: &dyn DatabaseBackend| -> Result<DayBase, String> {
            Ok(DayBase {
                counts: backend.get_local_stats_for_day(date)?,
                peaks: backend.get_daily_summary(date)?,
                apps: backend.get_local_daily_app_stats(date)?,
            })
        };
        match self.inner.backend_type() {
            BackendType::Sqlite => query(self.inner.as_ref()),
            BackendType::MongoDb => {
                // Only a real remote call may feed the circuit breaker; the
                // synthetic "circuit open" error must not extend the backoff.
                let remote_attempted = !self.primary_offline && self.remote_can_attempt();
                let primary_result = if remote_attempted {
                    self.inner
                        .ensure_ready()
                        .and_then(|()| query(self.inner.as_ref()))
                } else {
                    Err("primary circuit open after recent failures".to_string())
                };
                match primary_result {
                    Ok(base) => {
                        self.mark_remote_success();
                        Ok(base)
                    }
                    Err(primary_err) => {
                        if remote_attempted {
                            self.mark_remote_failure();
                        }
                        let Some(fallback) = &self.fallback else {
                            return Err(primary_err);
                        };
                        twarn!(
                            "database",
                            "Primary base read failed ({}), trying fallback",
                            primary_err
                        );
                        let mut base = query(fallback.as_ref()).map_err(|fallback_err| {
                            format!("Primary: {}; fallback: {}", primary_err, fallback_err)
                        })?;
                        // A fallback base without a peak summary is incomplete
                        // (for example a counts-only mirror). Flushing a
                        // snapshot built from it would replace the whole day.
                        if base.peaks.is_none() {
                            return Err(format!(
                                "Primary: {}; fallback has no base summary for {}",
                                primary_err, date
                            ));
                        }
                        // Only trust the fallback summary when this session
                        // queued a summary/snapshot for the date or the day
                        // was mirrored from a complete primary state. Stale
                        // fallback peaks must not be replayed to the primary.
                        let summary_pending = self.pending_primary.iter().any(|p| {
                            p.date() == date
                                && matches!(
                                    p,
                                    PendingPrimaryWrite::Snapshot { .. }
                                        | PendingPrimaryWrite::Summary { .. }
                                )
                        });
                        let mirrored = if self.dirty_dates.contains(date) {
                            false
                        } else {
                            fallback.is_day_mirrored(date).map_err(|fallback_err| {
                                format!("Primary: {}; fallback: {}", primary_err, fallback_err)
                            })?
                        };
                        if !summary_pending && !mirrored {
                            base.peaks = None;
                        }
                        self.read_degraded.store(true, Ordering::Relaxed);
                        Ok(base)
                    }
                }
            }
        }
    }

    pub fn dates_checked(&self) -> Result<Vec<String>, String> {
        self.read_checked(|b| b.get_dates())
    }
    pub fn export_checked(&self) -> Result<String, String> {
        self.read_primary_checked(|b| b.export_to_json("nested", None, None, &ExportProgress::new()))
    }
    pub fn export_range_checked(
        &self,
        format: &str,
        start: Option<&str>,
        end: Option<&str>,
        progress: &ExportProgress,
    ) -> Result<String, String> {
        self.read_primary_checked(|b| b.export_to_json(format, start, end, progress))
    }
    pub fn stats_range_checked(
        &self,
        start: &str,
        end: &str,
    ) -> Result<HashMap<String, u64>, String> {
        self.read_checked(|b| b.get_stats_for_range(start, end))
    }
    pub fn daily_totals_checked(
        &self,
        start: &str,
        end: &str,
    ) -> Result<Vec<(String, u64)>, String> {
        self.read_checked(|b| b.get_daily_totals(start, end))
    }
    pub fn stats_day_checked(&self, date: &str) -> Result<HashMap<String, u64>, String> {
        self.read_checked(|b| b.get_stats_for_day(date))
    }
    pub fn summary_day_checked(&self, date: &str) -> Result<Option<(u64, u64)>, String> {
        self.read_checked(|b| b.get_daily_summary(date))
    }
    pub fn stats_by_day_checked(
        &self,
        start: &str,
        end: &str,
    ) -> Result<HashMap<String, HashMap<String, u64>>, String> {
        self.read_checked(|b| b.get_stats_by_day(start, end))
    }
    pub fn apps_by_day_checked(
        &self,
        start: &str,
        end: &str,
    ) -> Result<HashMap<String, HashMap<String, (u64, u64)>>, String> {
        self.read_checked(|b| b.get_daily_app_stats_by_day(start, end))
    }
    pub fn apps_checked(
        &self,
        start: &str,
        end: &str,
    ) -> Result<HashMap<String, (u64, u64)>, String> {
        self.read_checked(|b| b.get_daily_app_stats_range(start, end))
    }
    pub fn peaks_checked(&self, start: &str, end: &str) -> Result<Vec<(String, u64, u64)>, String> {
        self.read_checked(|b| b.get_daily_summary_range(start, end))
    }
    fn read_with_fallback<F, T>(&self, op_name: &str, primary: F) -> T
    where
        F: Fn(&dyn DatabaseBackend) -> Result<T, String>,
        T: Default,
    {
        let remote_primary = self.primary_is_remote();
        let allowed = !remote_primary || (!self.primary_offline && self.remote_can_attempt());
        let primary_result = if allowed {
            let result = if remote_primary {
                self.inner
                    .ensure_ready()
                    .and_then(|()| primary(self.inner.as_ref()))
            } else {
                primary(self.inner.as_ref())
            };
            if remote_primary {
                if result.is_ok() {
                    self.mark_remote_success();
                } else {
                    self.mark_remote_failure();
                }
            }
            result
        } else {
            Err("primary circuit open".to_string())
        };
        match primary_result {
            Ok(v) => v,
            Err(e) => {
                twarn!("database", "Primary {} failed: {}", op_name, e);
                if let Some(ref fb) = self.fallback {
                    twarn!("database", "Reading from fallback for {}", op_name);
                    primary(fb.as_ref()).unwrap_or_default()
                } else {
                    T::default()
                }
            }
        }
    }

    /// Copy one date's full record (day counts + peak summary + per-app stats)
    /// from `src` to `dst`. All three are full-day values, so replace semantics
    /// are correct and a retried sync cannot double count.
    fn sync_date_to(
        src: &dyn DatabaseBackend,
        dst: &dyn DatabaseBackend,
        date: &str,
    ) -> Result<usize, String> {
        let data = src.get_stats_for_day(date)?;
        dst.upsert_day_stats(date, &data)?;
        if let Some(peaks) = src.get_daily_summary(date)? {
            dst.replace_daily_summary(date, peaks.0, peaks.1)?;
        }
        let apps = src.get_daily_app_stats_range(date, date)?;
        dst.upsert_daily_app_stats(date, &apps)?;
        Ok(data.len())
    }

    /// Overwrite-mirror full-day rows from the primary into the local
    /// fallback. Counts and app attribution are written first and the peak
    /// summary plus mirror marker last, so a partially written day is never
    /// accepted as a complete base by `load_day_base_checked`.
    fn mirror_rows_to_fallback(
        fallback: &dyn DatabaseBackend,
        rows: &[DayRow],
    ) -> Result<(), String> {
        fallback.ensure_ready()?;
        for row in rows {
            fallback.upsert_day_stats(&row.date, &row.counts)?;
        }
        for row in rows {
            fallback.upsert_daily_app_stats(&row.date, &row.apps)?;
        }
        for row in rows {
            fallback.replace_daily_summary(&row.date, row.peaks.0, row.peaks.1)?;
            fallback.mark_day_mirrored(&row.date)?;
        }
        Ok(())
    }

    fn queue_dirty_dates(&mut self, dates: &[String]) {
        for date in dates {
            self.dirty_dates.insert(date.clone());
        }
        self.disconnected = true;
    }

    /// Mirror imported days from a MongoDB primary into the local fallback
    /// using overwrite semantics. Failures queue the dates for the reconnect
    /// compensation pass instead of losing the import on failover.
    fn mirror_dates_to_fallback(&mut self, dates: &[String]) {
        if dates.is_empty() || self.fallback.is_none() {
            return;
        }
        match self.inner.read_day_rows(dates) {
            Ok(rows) => {
                let write_result = match self.fallback.as_deref() {
                    Some(fb) => Self::mirror_rows_to_fallback(fb, &rows),
                    None => Ok(()),
                };
                match write_result {
                    Ok(()) => {
                        for date in dates {
                            self.dirty_dates.remove(date);
                        }
                        if self.disconnected
                            && !self.primary_offline
                            && self.dirty_dates.is_empty()
                            && self.pending_primary.is_empty()
                        {
                            self.disconnected = false;
                        }
                    }
                    Err(e) => {
                        twarn!("database", "Fallback mirror failed: {}", e);
                        self.queue_dirty_dates(dates);
                    }
                }
            }
            Err(e) => {
                twarn!("database", "Fallback mirror read failed: {}", e);
                self.mark_remote_failure();
                self.queue_dirty_dates(dates);
            }
        }
        let _ = self.persist_sync_state_or_degrade(false);
    }

    /// Mirror one day's final primary state into the local fallback after a
    /// metadata import (summary or app totals).
    fn mirror_day_from_primary(&mut self, date_str: &str) {
        if !self.primary_is_remote() || self.fallback.is_none() || self.primary_offline {
            return;
        }
        let dates = [date_str.to_string()];
        self.mirror_dates_to_fallback(&dates);
    }

    fn on_reconnect(&mut self) {
        match self.inner.backend_type() {
            BackendType::Sqlite => {
                if self.dirty_dates.is_empty() {
                    self.disconnected = false;
                    let _ = self.persist_sync_state_or_degrade(false);
                    return;
                }
                tinfo!("database", "Primary reconnected");
                // Both Immediate and Tick must reconcile dirty dates on
                // reconnect. Tick previously returned here and silently
                // dropped every date queued while the backup was offline.
                let mut dirty: Vec<String> = std::mem::take(&mut self.dirty_dates)
                    .into_iter()
                    .collect();
                dirty.sort();
                if self.fallback.is_none() {
                    self.disconnected = false;
                    let _ = self.persist_sync_state_or_degrade(false);
                    return;
                }
                let backup_remote = self.backup_is_remote();
                tinfo!(
                    "database",
                    "Syncing {} dirty dates to backup...",
                    dirty.len()
                );
                if backup_remote {
                    // Read the full-day rows from the local primary, then
                    // hand the whole set to the remote backend as one batch so
                    // reconnect cost does not scale as 6 remote round trips
                    // per dirty date.
                    let batch_result: Result<(usize, usize), String> = self
                        .inner
                        .read_day_rows(&dirty)
                        .and_then(|rows| {
                            let keys: usize = rows.iter().map(|r| r.counts.len()).sum();
                            let count = rows.len();
                            let fb = self
                                .fallback
                                .as_ref()
                                .expect("checked fallback is_some");
                            fb.ensure_ready()
                                .and_then(|()| fb.upsert_day_snapshots(&rows))
                                .map(|()| (keys, count))
                        });
                    match batch_result {
                        Ok((total, count)) => {
                            self.disconnected = false;
                            tinfo!(
                                "database",
                                "Backup sync complete: synced {} keys across {} dates",
                                total,
                                count
                            );
                        }
                        Err(e) => {
                            self.mark_remote_failure();
                            twarn!("database", "Backup batch sync failed: {}", e);
                            self.dirty_dates.extend(dirty);
                            self.disconnected = true;
                            twarn!(
                                "database",
                                "Backup sync incomplete: {} dates still pending",
                                self.dirty_dates.len()
                            );
                        }
                    }
                    let _ = self.persist_sync_state_or_degrade(false);
                    return;
                }
                let mut pending = Vec::new();
                let mut total = 0usize;
                let mut failed = false;
                for date in &dirty {
                    let result = match self.fallback.as_deref() {
                        Some(fb) => Self::sync_date_to(self.inner.as_ref(), fb, date),
                        None => unreachable!("checked fallback is_some"),
                    };
                    match result {
                        Ok(n) => total += n,
                        Err(e) => {
                            twarn!("database", "Backup sync failed for {}: {}", date, e);
                            pending.push(date.clone());
                            failed = true;
                        }
                    }
                }
                self.dirty_dates.extend(pending);
                // Stay degraded until every pending date is confirmed by the
                // backup so try_reconnect keeps retrying the remainder.
                self.disconnected = !self.dirty_dates.is_empty();
                let _ = self.persist_sync_state_or_degrade(false);
                if failed {
                    twarn!(
                        "database",
                        "Backup sync incomplete: {} dates still pending",
                        self.dirty_dates.len()
                    );
                } else {
                    tinfo!(
                        "database",
                        "Backup sync complete: synced {} keys across {} dates",
                        total,
                        dirty.len()
                    );
                }
            }
            BackendType::MongoDb => {
                tinfo!("database", "Primary reconnected");
                // 1. Replay only queued offline writes, in order. A fallback
                //    may contain stale dates from older runs; they must never
                //    be treated as authoritative or copied back over primary.
                //    Replay does not depend on a fallback being configured.
                let mut primary_failed = false;
                let mut journal_failed = false;
                let mut replayed_dates = HashSet::new();
                while !self.pending_primary.is_empty() {
                    let date = self.pending_primary[0].date().to_string();
                    let result = self.pending_primary[0].replay(self.inner.as_ref());
                    match result {
                        Ok(()) => {
                            replayed_dates.insert(date);
                            let op = self.pending_primary.remove(0);
                            // Persist the shortened queue immediately so a
                            // crash cannot replay this operation again from
                            // a stale journal. A failed persist keeps the
                            // operation queued and retries later.
                            if !self.persist_sync_state_or_degrade(true) {
                                journal_failed = true;
                                self.pending_primary.insert(0, op);
                                break;
                            }
                        }
                        Err(e) => {
                            twarn!(
                                "database",
                                "Replay to primary failed for {}: {}",
                                date,
                                e
                            );
                            primary_failed = true;
                            break;
                        }
                    }
                }
                if primary_failed {
                    self.mark_remote_failure();
                }
                self.primary_offline = primary_failed;

                // 2. Clear a fallback day only after the primary confirmed
                //    every queued operation for that date.
                for date in replayed_dates {
                    if self.pending_primary.iter().any(|p| p.date() == date) {
                        continue;
                    }
                    if let Some(fb) = self.fallback.as_deref() {
                        if let Err(e) = fb.clear_day(&date) {
                            twarn!(
                                "database",
                                "Failed to clear replayed fallback day {}: {}",
                                date,
                                e
                            );
                        }
                    }
                }

                // 3. Retry primary -> fallback mirror writes (for example an
                //    import that committed on the primary but failed to mirror).
                if !primary_failed && !self.dirty_dates.is_empty() && self.fallback.is_some() {
                    let mut dates: Vec<String> = std::mem::take(&mut self.dirty_dates)
                        .into_iter()
                        .collect();
                    dates.sort();
                    // One batched read from the remote primary instead of three
                    // round trips per dirty date, then a bulk local write.
                    match self.inner.read_day_rows(&dates) {
                        Ok(rows) => {
                            let total: usize = rows.iter().map(|r| r.counts.len()).sum();
                            let row_count = rows.len();
                            let write_result = match self.fallback.as_deref() {
                                Some(fb) => Self::mirror_rows_to_fallback(fb, &rows),
                                None => unreachable!("checked fallback is_some"),
                            };
                            match write_result {
                                Ok(()) => {
                                    tinfo!(
                                        "database",
                                        "Fallback mirror complete: synced {} keys across {} dates",
                                        total,
                                        row_count
                                    );
                                }
                                Err(e) => {
                                    twarn!("database", "Fallback mirror failed: {}", e);
                                    self.dirty_dates.extend(dates);
                                    twarn!(
                                        "database",
                                        "Fallback mirror incomplete: {} dates still pending",
                                        self.dirty_dates.len()
                                    );
                                }
                            }
                        }
                        Err(e) => {
                            twarn!("database", "Fallback mirror read failed: {}", e);
                            self.mark_remote_failure();
                            self.dirty_dates.extend(dates);
                            twarn!(
                                "database",
                                "Fallback mirror incomplete: {} dates still pending",
                                self.dirty_dates.len()
                            );
                        }
                    }
                }
                self.disconnected = self.primary_offline
                    || journal_failed
                    || !self.pending_primary.is_empty()
                    || !self.dirty_dates.is_empty();
                let _ = self.persist_sync_state_or_degrade(false);
                if !self.disconnected {
                    tinfo!("database", "Primary reconnect sync complete");
                }
            }
        }
    }

    /// True when a backend is degraded or still has unsynced writes.
    pub fn needs_sync(&self) -> bool {
        self.disconnected
            || self.primary_offline
            || !self.pending_primary.is_empty()
            || !self.dirty_dates.is_empty()
    }

    /// Attempt to reconnect the primary/backup and sync data.
    /// Returns true only when every pending write/date reached its target.
    pub fn try_reconnect(&mut self) -> bool {
        if !self.needs_sync() {
            return true;
        }
        if !self.remote_can_attempt() {
            return false;
        }
        match self.inner.backend_type() {
            BackendType::Sqlite => {
                // SQLite primary: reconnect backup (MongoDB)
                if self.fallback.is_none() {
                    self.disconnected = false;
                    return true;
                }
                let ping = match self.fallback.as_ref() {
                    Some(fb) => fb.try_ping(),
                    None => unreachable!("checked fallback is_some"),
                };
                let backup_remote = self.backup_is_remote();
                match ping {
                    Ok(()) => {
                        if backup_remote {
                            self.mark_remote_success();
                        }
                        self.on_reconnect();
                        !self.needs_sync()
                    }
                    Err(e) => {
                        if backup_remote {
                            self.mark_remote_failure();
                        }
                        twarn!("database", "Backup reconnect ping failed: {}", e);
                        self.disconnected = true;
                        false
                    }
                }
            }
            BackendType::MongoDb => {
                // MongoDB primary: reconnect primary and drain buffered writes.
                match self.inner.try_ping() {
                    Ok(()) => {
                        self.mark_remote_success();
                        self.on_reconnect();
                        !self.needs_sync()
                    }
                    Err(e) => {
                        self.mark_remote_failure();
                        twarn!("database", "Reconnect ping failed: {}", e);
                        self.primary_offline = true;
                        self.disconnected = true;
                        false
                    }
                }
            }
        }
    }

    pub fn get_stats_for_day(&self, date_str: &str) -> HashMap<String, u64> {
        self.read_with_fallback("get_stats_for_day", |b| b.get_stats_for_day(date_str))
    }

    pub fn get_stats_for_range(&self, start_date: &str, end_date: &str) -> HashMap<String, u64> {
        self.read_with_fallback("get_stats_for_range", |b| {
            b.get_stats_for_range(start_date, end_date)
        })
    }

    pub fn get_daily_totals(&self, start_date: &str, end_date: &str) -> Vec<(String, u64)> {
        self.read_with_fallback("get_daily_totals", |b| {
            b.get_daily_totals(start_date, end_date)
        })
    }

    pub fn upsert_day_stats(
        &mut self,
        date_str: &str,
        data: &HashMap<String, u64>,
    ) -> Result<(), String> {
        self.write_with_fallback(
            "upsert_day_stats",
            date_str,
            || PendingPrimaryWrite::Counts {
                date: date_str.to_string(),
                data: data.clone(),
            },
            |b| b.upsert_day_stats(date_str, data),
        )
    }

    pub fn upsert_day_snapshot(
        &mut self,
        date_str: &str,
        data: &HashMap<String, u64>,
        peaks: (u64, u64),
        apps: &HashMap<String, (u64, u64)>,
    ) -> Result<(), String> {
        self.write_with_fallback(
            "upsert_day_snapshot",
            date_str,
            || PendingPrimaryWrite::Snapshot {
                date: date_str.to_string(),
                data: data.clone(),
                peaks,
                apps: apps.clone(),
            },
            |b| b.upsert_day_snapshot(date_str, data, peaks, apps),
        )
    }

    pub fn merge_incremental_stats(
        &mut self,
        date_str: &str,
        data: &HashMap<String, u64>,
    ) -> Result<(), String> {
        self.write_with_fallback(
            "merge_incremental_stats",
            date_str,
            || PendingPrimaryWrite::Increment {
                date: date_str.to_string(),
                data: data.clone(),
            },
            |b| b.merge_incremental_stats(date_str, data),
        )
    }

    pub fn upsert_daily_summary(
        &mut self,
        date_str: &str,
        peak_kps: u64,
        peak_cps: u64,
    ) -> Result<(), String> {
        self.write_with_fallback(
            "upsert_daily_summary",
            date_str,
            || PendingPrimaryWrite::Summary {
                date: date_str.to_string(),
                peaks: (peak_kps, peak_cps),
                mode: ImportMode::Merge,
            },
            |b| b.upsert_daily_summary(date_str, peak_kps, peak_cps),
        )
    }

    pub fn import_daily_summary(
        &mut self,
        date_str: &str,
        peak_kps: u64,
        peak_cps: u64,
        mode: ImportMode,
    ) -> Result<(), String> {
        let result = self.write_with_fallback(
            "import_daily_summary",
            date_str,
            || PendingPrimaryWrite::Summary {
                date: date_str.to_string(),
                peaks: (peak_kps, peak_cps),
                mode,
            },
            |b| b.import_daily_summary(date_str, peak_kps, peak_cps, mode),
        );
        if result.is_ok() {
            self.mirror_day_from_primary(date_str);
        }
        result
    }

    pub fn get_daily_summary(&self, date_str: &str) -> Option<(u64, u64)> {
        self.read_with_fallback("get_daily_summary", |b| b.get_daily_summary(date_str))
    }

    pub fn get_daily_summary_range(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Vec<(String, u64, u64)> {
        self.read_with_fallback("get_daily_summary_range", |b| {
            b.get_daily_summary_range(start_date, end_date)
        })
    }

    pub fn upsert_daily_app_stats(
        &mut self,
        date_str: &str,
        app_stats: &HashMap<String, (u64, u64)>,
    ) -> Result<(), String> {
        self.write_with_fallback(
            "upsert_daily_app_stats",
            date_str,
            || PendingPrimaryWrite::AppStats {
                date: date_str.to_string(),
                apps: app_stats.clone(),
            },
            |b| b.upsert_daily_app_stats(date_str, app_stats),
        )
    }

    pub fn import_daily_app_stats(
        &mut self,
        date_str: &str,
        app_stats: &HashMap<String, (u64, u64)>,
        mode: ImportMode,
    ) -> Result<(), String> {
        // Generated once so an offline replay of this Merge can be recognized
        // and applied at most once by the remote primary.
        let op_id = next_op_id();
        let result = self.write_with_fallback(
            "import_daily_app_stats",
            date_str,
            || PendingPrimaryWrite::ImportAppStats {
                date: date_str.to_string(),
                apps: app_stats.clone(),
                mode,
                op_id: Some(op_id.clone()),
            },
            |b| b.import_daily_app_stats_with_op(date_str, app_stats, mode, &op_id),
        );
        if result.is_ok() {
            self.mirror_day_from_primary(date_str);
        }
        result
    }

    pub fn get_daily_app_stats_range(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> HashMap<String, (u64, u64)> {
        self.read_with_fallback("get_daily_app_stats_range", |b| {
            b.get_daily_app_stats_range(start_date, end_date)
        })
    }

    pub fn export_to_json(
        &self,
        format: &str,
        start: Option<&str>,
        end: Option<&str>,
        progress: &ExportProgress,
    ) -> String {
        self.read_with_fallback("export_to_json", |b| {
            b.export_to_json(format, start, end, progress)
        })
    }

    pub fn import_from_json(&mut self, json_str: &str, mode: ImportMode) -> Result<(), String> {
        // Parse once here so callers that already hold a `Value` can pass the
        // dates explicitly and skip this parse entirely.
        let dates = Self::dates_from_import_json(json_str);
        self.import_from_json_with_dates(json_str, mode, dates)
    }

    /// Extract affected dates from import JSON (nested or flat layout).
    pub fn dates_from_import_json(json_str: &str) -> Vec<String> {
        serde_json::from_str::<serde_json::Value>(json_str)
            .ok()
            .and_then(|v| {
                v.get("records").and_then(|r| match r {
                    serde_json::Value::Object(obj) => Some(obj.keys().cloned().collect()),
                    serde_json::Value::Array(arr) => Some(
                        arr.iter()
                            .filter_map(|it| {
                                it.get("date").and_then(|d| d.as_str().map(String::from))
                            })
                            .collect(),
                    ),
                    _ => None,
                })
            })
            .unwrap_or_default()
    }

    pub fn import_from_json_with_dates(
        &mut self,
        json_str: &str,
        mode: ImportMode,
        dates: Vec<String>,
    ) -> Result<(), String> {
        let primary_remote = self.primary_is_remote();
        if primary_remote {
            if self.primary_offline || !self.remote_can_attempt() {
                return Err("primary circuit open after recent failures".to_string());
            }
            // Ensure the lazy remote connection (and secure schema/migration)
            // is ready before the import; the short initial ping bounds the
            // wait when the host is unreachable.
            if let Err(e) = self.inner.ensure_ready() {
                self.mark_remote_failure();
                self.primary_offline = true;
                self.disconnected = true;
                return Err(e);
            }
        }
        if let Err(failure) = self.inner.import_from_json(json_str, mode) {
            // Local validation/parse errors must not extend the remote circuit
            // breaker's backoff; only real remote failures do.
            if primary_remote && failure.remote {
                self.mark_remote_failure();
            }
            return Err(failure.message);
        }
        if primary_remote {
            self.mark_remote_success();
        }

        // Mirror the import into the fallback/backup so a later failover does
        // not silently lose the imported history. The primary is authoritative:
        // a mirror failure queues primary -> fallback compensation and must
        // never be reclassified as a fallback -> primary replay.
        if primary_remote {
            if self.fallback.is_some() {
                // MongoDB primary + local SQLite fallback: mirror the full
                // final day state (counts, app attribution, peaks) for every
                // affected date, not only the counts applied by the backend.
                self.mirror_dates_to_fallback(&dates);
            }
            return Ok(());
        }
        // SQLite primary + optional MongoDB backup.
        let backup_remote = self
            .fallback
            .as_ref()
            .is_some_and(|fb| fb.backend_type() == BackendType::MongoDb);
        if backup_remote && !self.remote_can_attempt() {
            self.disconnected = true;
            for date in dates {
                self.dirty_dates.insert(date);
            }
            let _ = self.persist_sync_state_or_degrade(false);
            return Ok(());
        }
        let fb_result: Option<Result<(), ImportFailure>> = match self.fallback.as_mut() {
            Some(fb) => Some(if backup_remote {
                fb.ensure_ready()
                    .map_err(ImportFailure::remote)
                    .and_then(|()| fb.import_from_json(json_str, mode))
            } else {
                fb.import_from_json(json_str, mode)
            }),
            None => None,
        };
        match fb_result {
            Some(Ok(())) => {
                if backup_remote {
                    self.mark_remote_success();
                }
                for date in &dates {
                    self.dirty_dates.remove(date);
                }
                if self.disconnected
                    && !self.primary_offline
                    && self.dirty_dates.is_empty()
                    && self.pending_primary.is_empty()
                {
                    self.disconnected = false;
                }
            }
            Some(Err(failure)) => {
                if backup_remote && failure.remote {
                    self.mark_remote_failure();
                }
                twarn!("database", "Backup import failed: {}", failure);
                for date in dates {
                    self.dirty_dates.insert(date);
                }
                self.disconnected = true;
            }
            None => {}
        }
        let _ = self.persist_sync_state_or_degrade(false);
        Ok(())
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod tests {
    #![allow(dead_code)]

    use super::*;

    #[test]
    fn backend_type_rejects_unknown_values() {
        assert_eq!(BackendType::from_str("SQLite"), Ok(BackendType::Sqlite));
        assert_eq!(BackendType::from_str("mongo"), Ok(BackendType::MongoDb));
        assert!(BackendType::from_str("MongoDb-legacy").is_err());
    }

    #[test]
    fn import_mode_rejects_unknown_values() {
        assert_eq!(ImportMode::from_str("overwrite"), Ok(ImportMode::Overwrite));
        assert_eq!(
            ImportMode::from_str("\u{53e0}\u{52a0}"),
            Ok(ImportMode::Merge)
        );
        assert_eq!(
            ImportMode::from_str("\u{53e0}\u{52a0}"),
            Ok(ImportMode::Merge)
        );
        // A typo must NOT silently become the destructive Overwrite mode.
        assert!(ImportMode::from_str("mergr").is_err());
        assert!(ImportMode::from_str("").is_err());
    }

    #[test]
    fn checked_merge_counts_rejects_overflow_and_out_of_range() {
        let mut counts = HashMap::from([("a".to_string(), 1u64)]);
        assert!(checked_merge_counts(
            &mut counts,
            &HashMap::from([("a".to_string(), 2)]),
            "2024-01-01"
        )
        .is_ok());
        assert_eq!(counts.get("a"), Some(&3));
        assert!(checked_merge_counts(
            &mut counts,
            &HashMap::from([("a".to_string(), i64::MAX as u64)]),
            "2024-01-01",
        )
        .is_err());
        assert_eq!(counts.get("a"), Some(&3));
    }

    #[test]
    fn import_daily_summary_overwrite_lowers_peaks_and_merge_keeps_max() {
        let mut db = Database::new(":memory:");
        let date = "2026-01-03";
        db.upsert_daily_summary(date, 100, 80).unwrap();
        // Live upsert remains monotonic.
        db.upsert_daily_summary(date, 10, 20).unwrap();
        assert_eq!(db.get_daily_summary(date), Some((100, 80)));
        // Overwrite import replaces exactly, allowing a lower peak backup.
        db.import_daily_summary(date, 20, 10, ImportMode::Overwrite)
            .unwrap();
        assert_eq!(db.get_daily_summary(date), Some((20, 10)));
        // Merge keeps the per-component maximum.
        db.import_daily_summary(date, 30, 5, ImportMode::Merge)
            .unwrap();
        assert_eq!(db.get_daily_summary(date), Some((30, 10)));
    }

    #[test]
    fn import_without_fallback_still_succeeds() {
        let mut db = Database::new(":memory:");
        let json = r#"{"records":{"2024-01-01":{"a":5}}}"#;
        db.import_from_json(json, ImportMode::Overwrite).unwrap();
        assert_eq!(db.get_stats_for_day("2024-01-01").get("a"), Some(&5));
    }

    #[test]
    fn import_daily_app_stats_merge_adds_and_overwrite_replaces() {
        let mut db = Database::new(":memory:");
        let date = "2026-01-02";
        let base = HashMap::from([("code.exe".to_string(), (3u64, 1u64))]);
        db.upsert_daily_app_stats(date, &base).unwrap();
        db.import_daily_app_stats(
            date,
            &HashMap::from([
                ("code.exe".to_string(), (2u64, 4u64)),
                ("browser.exe".to_string(), (1u64, 0u64)),
            ]),
            ImportMode::Merge,
        )
        .unwrap();
        let merged = db.get_daily_app_stats_range(date, date);
        assert_eq!(merged.get("code.exe"), Some(&(5, 5)));
        assert_eq!(merged.get("browser.exe"), Some(&(1, 0)));

        // Overflow is rejected before the stored totals change.
        assert!(db
            .import_daily_app_stats(
                date,
                &HashMap::from([("code.exe".to_string(), (i64::MAX as u64, 0u64))]),
                ImportMode::Merge,
            )
            .is_err());
        assert_eq!(db.get_daily_app_stats_range(date, date), merged);

        db.import_daily_app_stats(
            date,
            &HashMap::from([("code.exe".to_string(), (7u64, 0u64))]),
            ImportMode::Overwrite,
        )
        .unwrap();
        let replaced = db.get_daily_app_stats_range(date, date);
        assert_eq!(replaced.len(), 1);
        assert_eq!(replaced.get("code.exe"), Some(&(7, 0)));
    }

    /// In-memory backend that fails upserts for one configured date, so we can
    /// verify a partially failed reconnect sync keeps the unsynced dates dirty.
    struct FailingBackend {
        fail_date: String,
        data: std::sync::Mutex<HashMap<String, HashMap<String, u64>>>,
    }
    impl DatabaseBackend for FailingBackend {
        fn get_stats_for_day(&self, date: &str) -> Result<HashMap<String, u64>, String> {
            Ok(self
                .data
                .lock()
                .unwrap()
                .get(date)
                .cloned()
                .unwrap_or_default())
        }
        fn get_stats_for_range(&self, _s: &str, _e: &str) -> Result<HashMap<String, u64>, String> {
            Ok(HashMap::new())
        }
        fn upsert_day_stats(&self, date: &str, data: &HashMap<String, u64>) -> Result<(), String> {
            if date == self.fail_date {
                return Err("simulated backup failure".into());
            }
            self.data
                .lock()
                .unwrap()
                .insert(date.to_string(), data.clone());
            Ok(())
        }
        fn merge_incremental_stats(
            &self,
            _d: &str,
            _data: &HashMap<String, u64>,
        ) -> Result<(), String> {
            Ok(())
        }
        fn upsert_daily_summary(&self, _d: &str, _k: u64, _c: u64) -> Result<(), String> {
            Ok(())
        }
        fn replace_daily_summary(&self, _d: &str, _k: u64, _c: u64) -> Result<(), String> {
            Ok(())
        }
        fn upsert_daily_app_stats(
            &self,
            _d: &str,
            _s: &HashMap<String, (u64, u64)>,
        ) -> Result<(), String> {
            Ok(())
        }
        fn export_to_json(
            &self,
            _f: &str,
            _s: Option<&str>,
            _e: Option<&str>,
            _p: &ExportProgress,
        ) -> Result<String, String> {
            Ok("{}".into())
        }
        fn import_from_json(&mut self, _j: &str, _m: ImportMode) -> Result<(), ImportFailure> {
            Ok(())
        }
        fn try_ping(&self) -> Result<(), String> {
            Ok(())
        }
        fn backend_type(&self) -> BackendType {
            BackendType::Sqlite
        }
    }

    #[test]
    fn tick_sync_mode_flushes_dirty_dates_on_reconnect() {
        let inner: Box<dyn DatabaseBackend> = Box::new(SqliteBackend::new(&SqliteConfig {
            path: ":memory:".into(),
            table: "daily_stats".into(),
            backup: None,
        }));
        inner
            .upsert_day_stats("2024-01-01", &HashMap::from([("a".into(), 1)]))
            .unwrap();
        let backup: Box<dyn DatabaseBackend> = Box::new(SqliteBackend::new(&SqliteConfig {
            path: ":memory:".into(),
            table: "daily_stats".into(),
            backup: None,
        }));
        let mut db = Database {
            inner,
            fallback: Some(backup),
            disconnected: true,
            primary_offline: false,
            dirty_dates: HashSet::from(["2024-01-01".into()]),
            pending_primary: Vec::new(),
            journal_path: None,
            journal_error: None,
            read_degraded: AtomicBool::new(false),
            remote_health: Mutex::new(RemoteHealth::default()),
        };
        db.on_reconnect();
        assert!(db.dirty_dates.is_empty());
        assert_eq!(
            db.fallback
                .as_ref()
                .unwrap()
                .get_stats_for_day("2024-01-01")
                .unwrap()
                .get("a"),
            Some(&1)
        );
    }

    #[test]
    fn reconnect_keeps_unsynced_dirty_dates() {
        // Primary has two dirty dates; the backup fails on the second one.
        let inner: Box<dyn DatabaseBackend> = Box::new(SqliteBackend::new(&SqliteConfig {
            path: ":memory:".into(),
            table: "daily_stats".into(),
            backup: None,
        }));
        inner
            .upsert_day_stats("2024-01-01", &HashMap::from([("a".into(), 1)]))
            .unwrap();
        inner
            .upsert_day_stats("2024-01-02", &HashMap::from([("a".into(), 2)]))
            .unwrap();
        let failing: Box<dyn DatabaseBackend> = Box::new(FailingBackend {
            fail_date: "2024-01-02".into(),
            data: std::sync::Mutex::new(HashMap::new()),
        });
        let mut db = Database {
            inner,
            fallback: Some(failing),
            disconnected: true,
            primary_offline: false,
            dirty_dates: HashSet::from(["2024-01-01".into(), "2024-01-02".into()]),
            pending_primary: Vec::new(),
            journal_path: None,
            journal_error: None,
            read_degraded: AtomicBool::new(false),
            remote_health: Mutex::new(RemoteHealth::default()),
        };
        db.on_reconnect();
        // 2024-01-01 synced fine; 2024-01-02 failed and must stay dirty so a
        // later reconnect retries it instead of silently dropping it.
        assert_eq!(
            db.dirty_dates,
            HashSet::from(["2024-01-02".into()]),
            "failed date must remain dirty for a later retry"
        );
        assert!(
            db.disconnected,
            "partial backup sync must keep the connection degraded"
        );
        assert!(
            !db.try_reconnect(),
            "retry must report failure while a dirty date cannot sync"
        );
        assert_eq!(
            db.dirty_dates,
            HashSet::from(["2024-01-02".into()])
        );
    }

    #[derive(Default)]
    struct FakeState {
        days: HashMap<String, HashMap<String, u64>>,
        summaries: HashMap<String, (u64, u64)>,
        apps: HashMap<String, HashMap<String, (u64, u64)>>,
        mirrored_dates: HashSet<String>,
        applied_ops: HashSet<String>,
        fail_writes: HashSet<String>,
        fail_all_writes: bool,
        fail_import: bool,
        fail_import_remote: bool,
        fail_import_app_after_apply: bool,
        fail_reads: bool,
        ping_ok: bool,
        read_calls: usize,
        write_calls: usize,
        ping_calls: usize,
        batch_read_calls: usize,
        batch_write_calls: usize,
    }

    #[derive(Clone)]
    pub struct FakeBackend {
        kind: BackendType,
        identity: String,
        state: std::sync::Arc<std::sync::Mutex<FakeState>>,
    }

    pub fn database_with_fake_backends(
        primary: FakeBackend,
        fallback: FakeBackend,
    ) -> Database {
        Database {
            inner: Box::new(primary),
            fallback: Some(Box::new(fallback)),
            disconnected: false,
            primary_offline: false,
            dirty_dates: HashSet::new(),
            pending_primary: Vec::new(),
            journal_path: None,
            journal_error: None,
            read_degraded: AtomicBool::new(false),
            remote_health: Mutex::new(RemoteHealth::default()),
        }
    }

    impl FakeBackend {
        pub fn new(kind: BackendType) -> Self {
            let state = FakeState {
                ping_ok: true,
                ..Default::default()
            };
            let identity = match kind {
                BackendType::Sqlite => "fake:sqlite".to_string(),
                BackendType::MongoDb => "fake:mongodb".to_string(),
            };
            Self {
                kind,
                identity,
                state: std::sync::Arc::new(std::sync::Mutex::new(state)),
            }
        }
        pub fn seed_day(
            &self,
            date: &str,
            counts: HashMap<String, u64>,
            peaks: Option<(u64, u64)>,
            apps: HashMap<String, HashMap<String, (u64, u64)>>,
        ) {
            let mut s = self.state.lock().unwrap();
            s.days.insert(date.to_string(), counts);
            if let Some(p) = peaks {
                s.summaries.insert(date.to_string(), p);
            }
            if let Some(a) = apps.get(date) {
                s.apps.insert(date.to_string(), a.clone());
            }
        }
        fn set_fail_write(&self, date: &str, fail: bool) {
            let mut s = self.state.lock().unwrap();
            if fail {
                s.fail_writes.insert(date.to_string());
            } else {
                s.fail_writes.remove(date);
            }
        }
        fn set_fail_import(&self, fail: bool) {
            self.state.lock().unwrap().fail_import = fail;
        }
        fn set_fail_import_remote(&self, fail: bool) {
            self.state.lock().unwrap().fail_import_remote = fail;
        }
        fn set_fail_import_app_after_apply(&self, fail: bool) {
            self.state.lock().unwrap().fail_import_app_after_apply = fail;
        }
        fn set_fail_all_writes(&self, fail: bool) {
            self.state.lock().unwrap().fail_all_writes = fail;
        }
        pub fn set_fail_reads(&self, fail: bool) {
            self.state.lock().unwrap().fail_reads = fail;
        }
        fn set_ping_ok(&self, ok: bool) {
            self.state.lock().unwrap().ping_ok = ok;
        }
        fn day(&self, date: &str) -> HashMap<String, u64> {
            self.state
                .lock()
                .unwrap()
                .days
                .get(date)
                .cloned()
                .unwrap_or_default()
        }
        fn has_day(&self, date: &str) -> bool {
            self.state.lock().unwrap().days.contains_key(date)
        }
        fn read_calls(&self) -> usize {
            self.state.lock().unwrap().read_calls
        }
        fn write_calls(&self) -> usize {
            self.state.lock().unwrap().write_calls
        }
        fn ping_calls(&self) -> usize {
            self.state.lock().unwrap().ping_calls
        }
        fn batch_read_calls(&self) -> usize {
            self.state.lock().unwrap().batch_read_calls
        }
        fn batch_write_calls(&self) -> usize {
            self.state.lock().unwrap().batch_write_calls
        }
    }

    impl FakeBackend {
        fn write_allowed(&self, date: &str) -> Result<(), String> {
            let mut s = self.state.lock().unwrap();
            s.write_calls += 1;
            if s.fail_all_writes || s.fail_writes.contains(date) {
                Err(format!("simulated write failure for {date}"))
            } else {
                Ok(())
            }
        }
        fn read_allowed(&self) -> Result<(), String> {
            let mut s = self.state.lock().unwrap();
            s.read_calls += 1;
            if s.fail_reads {
                Err("simulated read failure".into())
            } else {
                Ok(())
            }
        }
    }

    impl DatabaseBackend for FakeBackend {
        fn read_day_rows(&self, dates: &[String]) -> Result<Vec<DayRow>, String> {
            self.state.lock().unwrap().batch_read_calls += 1;
            let mut rows = Vec::with_capacity(dates.len());
            for date in dates {
                rows.push(DayRow {
                    date: date.clone(),
                    counts: self.get_stats_for_day(date)?,
                    peaks: self.get_daily_summary(date)?.unwrap_or((0, 0)),
                    apps: self.get_daily_app_stats_range(date, date)?,
                });
            }
            Ok(rows)
        }
        fn upsert_day_snapshots(&self, rows: &[DayRow]) -> Result<(), String> {
            self.state.lock().unwrap().batch_write_calls += 1;
            for row in rows {
                self.upsert_day_snapshot(&row.date, &row.counts, row.peaks, &row.apps)?;
            }
            Ok(())
        }
        fn get_stats_for_day(&self, date: &str) -> Result<HashMap<String, u64>, String> {
            self.read_allowed()?;
            Ok(self.day(date))
        }
        fn get_stats_for_range(&self, start: &str, end: &str) -> Result<HashMap<String, u64>, String> {
            self.read_allowed()?;
            let s = self.state.lock().unwrap();
            let mut out = HashMap::new();
            for (date, counts) in &s.days {
                if date.as_str() >= start && date.as_str() <= end {
                    for (k, v) in counts {
                        *out.entry(k.clone()).or_insert(0) += *v;
                    }
                }
            }
            Ok(out)
        }
        fn get_daily_totals(&self, start: &str, end: &str) -> Result<Vec<(String, u64)>, String> {
            self.read_allowed()?;
            let s = self.state.lock().unwrap();
            let mut out: Vec<(String, u64)> = s
                .days
                .iter()
                .filter(|(d, _)| d.as_str() >= start && d.as_str() <= end)
                .map(|(d, c)| (d.clone(), c.values().sum()))
                .collect();
            out.sort();
            Ok(out)
        }
        fn get_dates(&self) -> Result<Vec<String>, String> {
            self.read_allowed()?;
            let mut dates: Vec<String> = self.state.lock().unwrap().days.keys().cloned().collect();
            dates.sort();
            Ok(dates)
        }
        fn upsert_day_stats(&self, date: &str, data: &HashMap<String, u64>) -> Result<(), String> {
            self.write_allowed(date)?;
            let mut s = self.state.lock().unwrap();
            if data.is_empty() {
                s.days.remove(date);
            } else {
                s.days.insert(date.to_string(), data.clone());
            }
            Ok(())
        }
        fn upsert_day_snapshot(
            &self,
            date: &str,
            data: &HashMap<String, u64>,
            peaks: (u64, u64),
            apps: &HashMap<String, (u64, u64)>,
        ) -> Result<(), String> {
            self.write_allowed(date)?;
            let mut s = self.state.lock().unwrap();
            if data.is_empty() {
                s.days.remove(date);
            } else {
                s.days.insert(date.to_string(), data.clone());
            }
            s.summaries.insert(date.to_string(), peaks);
            if apps.is_empty() {
                s.apps.remove(date);
            } else {
                s.apps.insert(date.to_string(), apps.clone());
            }
            Ok(())
        }
        fn merge_incremental_stats(
            &self,
            date: &str,
            data: &HashMap<String, u64>,
        ) -> Result<(), String> {
            self.write_allowed(date)?;
            let mut s = self.state.lock().unwrap();
            let entry = s.days.entry(date.to_string()).or_default();
            for (k, v) in data {
                *entry.entry(k.clone()).or_insert(0) += *v;
            }
            Ok(())
        }
        fn upsert_daily_summary(&self, date: &str, kps: u64, cps: u64) -> Result<(), String> {
            self.write_allowed(date)?;
            let mut s = self.state.lock().unwrap();
            let entry = s.summaries.entry(date.to_string()).or_insert((0, 0));
            entry.0 = entry.0.max(kps);
            entry.1 = entry.1.max(cps);
            Ok(())
        }
        fn replace_daily_summary(&self, date: &str, kps: u64, cps: u64) -> Result<(), String> {
            self.write_allowed(date)?;
            self.state
                .lock()
                .unwrap()
                .summaries
                .insert(date.to_string(), (kps, cps));
            Ok(())
        }
        fn get_daily_summary(&self, date: &str) -> Result<Option<(u64, u64)>, String> {
            self.read_allowed()?;
            Ok(self.state.lock().unwrap().summaries.get(date).copied())
        }
        fn get_daily_summary_range(
            &self,
            start: &str,
            end: &str,
        ) -> Result<Vec<(String, u64, u64)>, String> {
            self.read_allowed()?;
            let s = self.state.lock().unwrap();
            let mut out: Vec<(String, u64, u64)> = s
                .summaries
                .iter()
                .filter(|(d, _)| d.as_str() >= start && d.as_str() <= end)
                .map(|(d, (a, b))| (d.clone(), *a, *b))
                .collect();
            out.sort();
            Ok(out)
        }
        fn upsert_daily_app_stats(
            &self,
            date: &str,
            app_stats: &HashMap<String, (u64, u64)>,
        ) -> Result<(), String> {
            self.write_allowed(date)?;
            let mut s = self.state.lock().unwrap();
            if app_stats.is_empty() {
                s.apps.remove(date);
            } else {
                s.apps.insert(date.to_string(), app_stats.clone());
            }
            Ok(())
        }
        fn import_daily_app_stats(
            &self,
            date: &str,
            app_stats: &HashMap<String, (u64, u64)>,
            mode: ImportMode,
        ) -> Result<(), String> {
            match mode {
                ImportMode::Overwrite => self.upsert_daily_app_stats(date, app_stats),
                ImportMode::Merge => {
                    self.write_allowed(date)?;
                    let mut s = self.state.lock().unwrap();
                    let entry = s.apps.entry(date.to_string()).or_default();
                    for (app, &(keys, clicks)) in app_stats {
                        let e = entry.entry(app.clone()).or_insert((0, 0));
                        e.0 += keys;
                        e.1 += clicks;
                    }
                    Ok(())
                }
            }
        }
        fn import_daily_app_stats_with_op(
            &self,
            date: &str,
            app_stats: &HashMap<String, (u64, u64)>,
            mode: ImportMode,
            op_id: &str,
        ) -> Result<(), String> {
            if mode == ImportMode::Overwrite {
                return self.upsert_daily_app_stats(date, app_stats);
            }
            let already_applied = {
                let s = self.state.lock().unwrap();
                s.applied_ops.contains(op_id)
            };
            if already_applied {
                return Ok(());
            }
            self.write_allowed(date)?;
            let ambiguous = self.state.lock().unwrap().fail_import_app_after_apply;
            let mut s = self.state.lock().unwrap();
            let entry = s.apps.entry(date.to_string()).or_default();
            for (app, &(keys, clicks)) in app_stats {
                let e = entry.entry(app.clone()).or_insert((0, 0));
                e.0 += keys;
                e.1 += clicks;
            }
            s.applied_ops.insert(op_id.to_string());
            if ambiguous {
                return Err("simulated ambiguous app stats failure".into());
            }
            Ok(())
        }
        fn get_daily_app_stats_range(
            &self,
            start: &str,
            end: &str,
        ) -> Result<HashMap<String, (u64, u64)>, String> {
            self.read_allowed()?;
            let s = self.state.lock().unwrap();
            let mut out = HashMap::new();
            for (date, apps) in &s.apps {
                if date.as_str() >= start && date.as_str() <= end {
                    for (app, (k, c)) in apps {
                        let e = out.entry(app.clone()).or_insert((0, 0));
                        e.0 += k;
                        e.1 += c;
                    }
                }
            }
            Ok(out)
        }
        fn export_to_json(
            &self,
            _f: &str,
            start: Option<&str>,
            end: Option<&str>,
            _p: &ExportProgress,
        ) -> Result<String, String> {
            self.read_allowed()?;
            let backend = match self.kind {
                BackendType::Sqlite => "sqlite",
                BackendType::MongoDb => "mongodb",
            };
            let s = self.state.lock().unwrap();
            let mut records = serde_json::Map::new();
            for (date, counts) in &s.days {
                if start.is_some_and(|start| date.as_str() < start)
                    || end.is_some_and(|end| date.as_str() > end)
                {
                    continue;
                }
                records.insert(
                    date.clone(),
                    serde_json::to_value(counts).map_err(|e| e.to_string())?,
                );
            }
            Ok(serde_json::json!({
                "backend": backend,
                "exported_at": "1970-01-01T00:00:00",
                "records": records,
            })
            .to_string())
        }
        fn import_from_json(
            &mut self,
            json_str: &str,
            mode: ImportMode,
        ) -> Result<(), ImportFailure> {
            {
                let s = self.state.lock().unwrap();
                if s.fail_import_remote {
                    return Err(ImportFailure::remote("simulated remote import failure"));
                }
                if s.fail_import {
                    return Err(ImportFailure::local("simulated import failure"));
                }
            }
            let value: serde_json::Value = serde_json::from_str(json_str)
                .map_err(|e| ImportFailure::local(e.to_string()))?;
            let records = value
                .get("records")
                .and_then(|r| r.as_object())
                .ok_or_else(|| ImportFailure::local("missing records".to_string()))?;
            for (date, cols) in records {
                self.write_allowed(date).map_err(|e| {
                    if self.kind == BackendType::MongoDb {
                        ImportFailure::remote(e)
                    } else {
                        ImportFailure::local(e)
                    }
                })?;
                let incoming: HashMap<String, u64> = serde_json::from_value(cols.clone())
                    .map_err(|e| ImportFailure::local(e.to_string()))?;
                let mut s = self.state.lock().unwrap();
                match mode {
                    ImportMode::Overwrite => {
                        s.days.insert(date.clone(), incoming);
                    }
                    ImportMode::Merge => {
                        let entry = s.days.entry(date.clone()).or_default();
                        for (k, v) in incoming {
                            *entry.entry(k).or_insert(0) += v;
                        }
                    }
                }
            }
            Ok(())
        }
        fn try_ping(&self) -> Result<(), String> {
            let mut s = self.state.lock().unwrap();
            s.ping_calls += 1;
            if s.ping_ok {
                Ok(())
            } else {
                Err("simulated ping failure".into())
            }
        }
        fn backend_type(&self) -> BackendType {
            self.kind
        }
        fn identity(&self) -> String {
            self.identity.clone()
        }
        fn mark_day_mirrored(&self, date: &str) -> Result<(), String> {
            self.state
                .lock()
                .unwrap()
                .mirrored_dates
                .insert(date.to_string());
            Ok(())
        }
        fn is_day_mirrored(&self, date: &str) -> Result<bool, String> {
            Ok(self.state.lock().unwrap().mirrored_dates.contains(date))
        }
        fn clear_all(&self) -> Result<(), String> {
            let mut s = self.state.lock().unwrap();
            s.days.clear();
            s.summaries.clear();
            s.apps.clear();
            s.mirrored_dates.clear();
            s.applied_ops.clear();
            Ok(())
        }
        fn clear_day(&self, date: &str) -> Result<(), String> {
            let mut s = self.state.lock().unwrap();
            s.days.remove(date);
            s.summaries.remove(date);
            s.apps.remove(date);
            s.mirrored_dates.remove(date);
            Ok(())
        }
    }

    #[test]
    fn mongo_reconnect_does_not_overwrite_primary_with_stale_fallback() {
        let primary = FakeBackend::new(BackendType::MongoDb);
        primary.seed_day(
            "2024-01-01",
            HashMap::from([("a".into(), 100)]),
            Some((5, 5)),
            HashMap::new(),
        );
        let fallback = FakeBackend::new(BackendType::Sqlite);
        fallback.seed_day(
            "2024-01-01",
            HashMap::from([("a".into(), 50)]),
            Some((1, 1)),
            HashMap::new(),
        );
        let mut db = Database {
            inner: Box::new(primary.clone()),
            fallback: Some(Box::new(fallback.clone())),
            disconnected: true,
            primary_offline: false,
            dirty_dates: HashSet::new(),
            pending_primary: Vec::new(),
            journal_path: None,
            journal_error: None,
            read_degraded: AtomicBool::new(false),
            remote_health: Mutex::new(RemoteHealth::default()),
        };
        db.on_reconnect();
        assert_eq!(
            primary.day("2024-01-01").get("a"),
            Some(&100),
            "stale fallback must not lower primary data"
        );
        assert_eq!(
            fallback.day("2024-01-01").get("a"),
            Some(&50),
            "fallback must not be cleared when it was not replayed"
        );
    }

    #[test]
    fn import_with_failing_fallback_does_not_let_stale_fallback_overwrite_primary() {
        let primary = FakeBackend::new(BackendType::MongoDb);
        let fallback = FakeBackend::new(BackendType::Sqlite);
        fallback.seed_day(
            "2024-01-02",
            HashMap::from([("a".into(), 50)]),
            Some((1, 1)),
            HashMap::new(),
        );
        fallback.set_fail_import(true);
        fallback.set_fail_write("2024-01-02", true);
        let mut db = Database {
            inner: Box::new(primary.clone()),
            fallback: Some(Box::new(fallback.clone())),
            disconnected: false,
            primary_offline: false,
            dirty_dates: HashSet::new(),
            pending_primary: Vec::new(),
            journal_path: None,
            journal_error: None,
            read_degraded: AtomicBool::new(false),
            remote_health: Mutex::new(RemoteHealth::default()),
        };
        db.import_from_json_with_dates(
            r#"{"records":{"2024-01-02":{"a":200}}}"#,
            ImportMode::Overwrite,
            vec!["2024-01-02".into()],
        )
        .unwrap();
        assert_eq!(primary.day("2024-01-02").get("a"), Some(&200));
        // A later successful primary write used to trigger a reconnect that
        // replayed every stale fallback date over the freshly imported data.
        db.upsert_day_snapshot(
            "2024-01-03",
            &HashMap::from([("b".into(), 1)]),
            (2, 2),
            &HashMap::new(),
        )
        .unwrap();
        assert_eq!(
            primary.day("2024-01-02").get("a"),
            Some(&200),
            "imported primary value must not be overwritten by stale fallback"
        );
        assert_eq!(
            fallback.day("2024-01-02").get("a"),
            Some(&50),
            "stale fallback data must not be cleared while compensation is pending"
        );
        assert_eq!(
            db.dirty_dates,
            HashSet::from(["2024-01-02".into()]),
            "pending compensation must remain queued"
        );
    }

    #[test]
    fn reconnect_retries_dirty_backup_dates_until_all_succeed() {
        let primary = FakeBackend::new(BackendType::Sqlite);
        primary.seed_day(
            "2024-01-01",
            HashMap::from([("a".into(), 1)]),
            None,
            HashMap::new(),
        );
        primary.seed_day(
            "2024-01-02",
            HashMap::from([("a".into(), 2)]),
            None,
            HashMap::new(),
        );
        let fallback = FakeBackend::new(BackendType::Sqlite);
        fallback.set_fail_write("2024-01-02", true);
        let mut db = Database {
            inner: Box::new(primary.clone()),
            fallback: Some(Box::new(fallback.clone())),
            disconnected: true,
            primary_offline: false,
            dirty_dates: HashSet::from(["2024-01-01".into(), "2024-01-02".into()]),
            pending_primary: Vec::new(),
            journal_path: None,
            journal_error: None,
            read_degraded: AtomicBool::new(false),
            remote_health: Mutex::new(RemoteHealth::default()),
        };
        db.on_reconnect();
        assert!(db.disconnected, "partial sync must stay degraded");
        assert_eq!(db.dirty_dates, HashSet::from(["2024-01-02".into()]));
        assert_eq!(fallback.day("2024-01-01").get("a"), Some(&1));
        assert!(!fallback.has_day("2024-01-02"));
        assert!(
            !db.try_reconnect(),
            "retry must report false while a dirty date still fails"
        );
        assert!(db.disconnected);
        fallback.set_fail_write("2024-01-02", false);
        assert!(
            db.try_reconnect(),
            "retry that syncs every date must succeed"
        );
        assert!(!db.disconnected);
        assert!(db.dirty_dates.is_empty());
        assert_eq!(fallback.day("2024-01-02").get("a"), Some(&2));
    }

    #[test]
    fn import_mirror_failure_is_compensated_primary_to_backup() {
        let primary = FakeBackend::new(BackendType::Sqlite);
        let fallback = FakeBackend::new(BackendType::Sqlite);
        fallback.set_fail_import(true);
        let mut db = Database {
            inner: Box::new(primary.clone()),
            fallback: Some(Box::new(fallback.clone())),
            disconnected: false,
            primary_offline: false,
            dirty_dates: HashSet::new(),
            pending_primary: Vec::new(),
            journal_path: None,
            journal_error: None,
            read_degraded: AtomicBool::new(false),
            remote_health: Mutex::new(RemoteHealth::default()),
        };
        db.import_from_json_with_dates(
            r#"{"records":{"2024-03-01":{"a":200}}}"#,
            ImportMode::Overwrite,
            vec!["2024-03-01".into()],
        )
        .unwrap();
        assert_eq!(primary.day("2024-03-01").get("a"), Some(&200));
        assert!(db.disconnected);
        assert_eq!(db.dirty_dates, HashSet::from(["2024-03-01".into()]));
        assert!(
            db.pending_primary.is_empty(),
            "primary-authoritative import must never queue reverse replay"
        );
        fallback.set_fail_import(false);
        assert!(db.try_reconnect());
        assert!(!db.disconnected);
        assert!(db.dirty_dates.is_empty());
        assert_eq!(
            fallback.day("2024-03-01").get("a"),
            Some(&200),
            "backup must receive the imported value"
        );
        assert_eq!(primary.day("2024-03-01").get("a"), Some(&200));
    }

    #[test]
    fn mongo_fallback_buffers_offline_writes_and_replays_them_on_reconnect() {
        let primary = FakeBackend::new(BackendType::MongoDb);
        primary.set_fail_all_writes(true);
        primary.set_ping_ok(false);
        let fallback = FakeBackend::new(BackendType::Sqlite);
        let mut db = Database {
            inner: Box::new(primary.clone()),
            fallback: Some(Box::new(fallback.clone())),
            disconnected: false,
            primary_offline: false,
            dirty_dates: HashSet::new(),
            pending_primary: Vec::new(),
            journal_path: None,
            journal_error: None,
            read_degraded: AtomicBool::new(false),
            remote_health: Mutex::new(RemoteHealth::default()),
        };
        let apps = HashMap::from([("code.exe".to_string(), (7u64, 1u64))]);
        db.upsert_day_snapshot(
            "2024-02-01",
            &HashMap::from([("a".into(), 7)]),
            (3, 4),
            &apps,
        )
        .unwrap();
        assert!(db.primary_offline);
        assert!(db.disconnected);
        assert!(!primary.has_day("2024-02-01"));
        assert_eq!(fallback.day("2024-02-01").get("a"), Some(&7));
        // A newer full snapshot for the same date supersedes the queued one.
        db.upsert_day_snapshot(
            "2024-02-01",
            &HashMap::from([("a".into(), 9)]),
            (3, 4),
            &HashMap::from([("code.exe".to_string(), (9u64, 1u64))]),
        )
        .unwrap();
        db.upsert_day_stats("2024-02-02", &HashMap::from([("b".into(), 2)]))
            .unwrap();
        assert_eq!(db.pending_primary.len(), 2);
        assert!(!db.try_reconnect());
        assert!(db.primary_offline);

        primary.set_fail_all_writes(false);
        primary.set_ping_ok(true);
        db.clear_remote_backoff_for_test();
        db.upsert_day_snapshot(
            "2024-02-01",
            &HashMap::from([("a".into(), 12)]),
            (4, 4),
            &HashMap::from([("code.exe".to_string(), (12u64, 1u64))]),
        )
        .unwrap();
        assert!(!db.disconnected);
        assert!(!db.primary_offline);
        assert!(db.pending_primary.is_empty());
        assert_eq!(
            primary.day("2024-02-01").get("a"),
            Some(&12),
            "buffered snapshot replays before the new primary write"
        );
        assert_eq!(primary.day("2024-02-02").get("b"), Some(&2));
        assert!(
            !fallback.has_day("2024-02-01") && !fallback.has_day("2024-02-02"),
            "fallback days are cleared only after primary confirmation"
        );
    }

    fn temp_data_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "flowdesk-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn mongo_fallback_writes_survive_restart_and_replay_before_use() {
        let dir = temp_data_dir("sync-journal-mongo");
        let primary = FakeBackend::new(BackendType::MongoDb);
        primary.set_fail_all_writes(true);
        primary.set_ping_ok(false);
        let fallback = FakeBackend::new(BackendType::Sqlite);
        {
            let mut db = Database::with_backends(
                Box::new(primary.clone()),
                Some(Box::new(fallback.clone())),
                Some(&dir),
            );
            db.upsert_day_stats(
                "2024-03-01",
                &HashMap::from([("a".to_string(), 7u64)]),
            )
            .unwrap();
            db.upsert_daily_summary("2024-03-01", 50, 40).unwrap();
            assert!(!primary.has_day("2024-03-01"));
            assert_eq!(fallback.day("2024-03-01").get("a"), Some(&7));
            assert!(dir.join("sync_journal.json").exists());
        }

        // Simulate a restart: primary is reachable again, no in-memory state.
        primary.set_fail_all_writes(false);
        primary.set_ping_ok(true);
        let db = Database::connect_with_backends_for_test(
            Box::new(primary.clone()),
            Some(Box::new(fallback.clone())),
            Some(&dir),
        )
        .unwrap();
        assert_eq!(primary.day("2024-03-01").get("a"), Some(&7));
        assert_eq!(db.get_daily_summary("2024-03-01"), Some((50, 40)));
        assert!(
            !fallback.has_day("2024-03-01"),
            "fallback day clears only after primary confirmed the replay"
        );
        assert!(!db.needs_sync());
        assert!(!dir.join("sync_journal.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sqlite_backup_dirty_journal_survives_until_backup_sync_succeeds() {
        let dir = temp_data_dir("sync-journal-sqlite");
        let primary = FakeBackend::new(BackendType::Sqlite);
        primary.seed_day(
            "2024-04-01",
            HashMap::from([("a".into(), 9)]),
            None,
            HashMap::new(),
        );
        let fallback = FakeBackend::new(BackendType::MongoDb);
        fallback.set_fail_all_writes(true);
        {
            let mut db = Database::with_backends(
                Box::new(primary.clone()),
                Some(Box::new(fallback.clone())),
                Some(&dir),
            );
            db.upsert_day_stats(
                "2024-04-01",
                &HashMap::from([("a".to_string(), 10u64)]),
            )
            .unwrap();
            assert_eq!(db.dirty_dates, HashSet::from(["2024-04-01".into()]));
            assert!(dir.join("sync_journal.json").exists());
        }

        // Restart while the backup is still failing: dirty state stays durable.
        let mut db = Database::connect_with_backends_for_test(
            Box::new(primary.clone()),
            Some(Box::new(fallback.clone())),
            Some(&dir),
        )
        .unwrap();
        assert_eq!(db.dirty_dates, HashSet::from(["2024-04-01".into()]));
        assert!(db.needs_sync());
        assert!(dir.join("sync_journal.json").exists());
        assert!(!fallback.has_day("2024-04-01"));

        // Backup recovers: the next retry syncs and clears the journal.
        fallback.set_fail_all_writes(false);
        db.clear_remote_backoff_for_test();
        assert!(db.try_reconnect());
        assert_eq!(fallback.day("2024-04-01").get("a"), Some(&10));
        assert!(!db.needs_sync());
        assert!(!dir.join("sync_journal.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_fallback_reads_fail_instead_of_returning_zero() {
        let primary = FakeBackend::new(BackendType::MongoDb);
        primary.seed_day(
            "2024-05-01",
            HashMap::from([("a".into(), 10)]),
            Some((2, 3)),
            HashMap::from([(
                "2024-05-01".to_string(),
                HashMap::from([("app.exe".to_string(), (5u64, 2u64))]),
            )]),
        );
        primary.set_fail_reads(true);
        let fallback = FakeBackend::new(BackendType::Sqlite);
        let db = Database {
            inner: Box::new(primary.clone()),
            fallback: Some(Box::new(fallback.clone())),
            disconnected: false,
            primary_offline: false,
            dirty_dates: HashSet::new(),
            pending_primary: Vec::new(),
            journal_path: None,
            journal_error: None,
            read_degraded: AtomicBool::new(false),
            remote_health: Mutex::new(RemoteHealth::default()),
        };
        assert!(db.load_day_base_checked("2024-05-01").is_err());
        assert!(db
            .stats_by_day_checked("2024-05-01", "2024-05-01")
            .is_err());
        assert!(db
            .apps_by_day_checked("2024-05-01", "2024-05-01")
            .is_err());
        assert!(db.peaks_checked("2024-05-01", "2024-05-01").is_err());
        assert!(db
            .stats_range_checked("2024-05-01", "2024-05-01")
            .is_err());
        assert!(db
            .daily_totals_checked("2024-05-01", "2024-05-01")
            .is_err());
        assert!(db
            .export_range_checked("nested", None, None, &ExportProgress::new())
            .is_err());
        assert!(!db.read_degraded());
    }

    #[test]
    fn degraded_export_refuses_partial_fallback() {
        let primary = FakeBackend::new(BackendType::MongoDb);
        primary.seed_day(
            "2024-05-01",
            HashMap::from([("a".into(), 10)]),
            Some((2, 3)),
            HashMap::new(),
        );
        primary.set_fail_reads(true);
        let fallback = FakeBackend::new(BackendType::Sqlite);
        fallback.seed_day(
            "2024-05-01",
            HashMap::from([("a".into(), 7)]),
            Some((1, 2)),
            HashMap::new(),
        );
        let db = Database::with_backends(
            Box::new(primary.clone()),
            Some(Box::new(fallback.clone())),
            None,
        );
        let err = db
            .export_checked()
            .expect_err("primary failure must not export fallback");
        assert!(err.contains("simulated read failure"), "{err}");
        assert!(db
            .export_range_checked("nested", None, None, &ExportProgress::new())
            .is_err());
        assert!(db
            .export_range_checked("flat", None, None, &ExportProgress::new())
            .is_err());
        assert!(!db.read_degraded());

        // Once the primary recovers, export returns the real wrapper envelope.
        primary.set_fail_reads(false);
        db.clear_remote_backoff_for_test();
        let exported = db.export_checked().unwrap();
        let value: serde_json::Value = serde_json::from_str(&exported).unwrap();
        assert_eq!(value["backend"], "mongodb");
        assert_eq!(value["records"]["2024-05-01"]["a"], 10);
        assert!(!db.read_degraded());
    }

    #[test]
    fn export_string_empty_check_uses_records_field() {
        assert!("{}".to_string().read_is_empty());
        assert!("".to_string().read_is_empty());
        assert!("not json".to_string().read_is_empty());
        assert!(r#"{"backend":"sqlite","records":{}}"#.to_string().read_is_empty());
        assert!(r#"{"backend":"sqlite","records":[]}"#.to_string().read_is_empty());
        assert!(
            !r#"{"backend":"sqlite","records":{"2024-05-01":{"a":1}}}"#
                .to_string()
                .read_is_empty()
        );
        assert!(
            !r#"{"backend":"sqlite","records":[{"date":"2024-05-01"}]}"#
                .to_string()
                .read_is_empty()
        );
    }

    #[test]
    fn fallback_with_data_is_read_but_marked_degraded() {
        let primary = FakeBackend::new(BackendType::MongoDb);
        primary.seed_day(
            "2024-05-01",
            HashMap::from([("a".into(), 10)]),
            Some((2, 3)),
            HashMap::from([(
                "2024-05-01".to_string(),
                HashMap::from([("app.exe".to_string(), (5u64, 2u64))]),
            )]),
        );
        primary.set_fail_reads(true);
        let fallback = FakeBackend::new(BackendType::Sqlite);
        fallback.seed_day(
            "2024-05-01",
            HashMap::from([("a".into(), 7)]),
            Some((1, 2)),
            HashMap::from([(
                "2024-05-01".to_string(),
                HashMap::from([("app.exe".to_string(), (3u64, 1u64))]),
            )]),
        );
        fallback.mark_day_mirrored("2024-05-01").unwrap();
        let db = Database {
            inner: Box::new(primary.clone()),
            fallback: Some(Box::new(fallback.clone())),
            disconnected: false,
            primary_offline: false,
            dirty_dates: HashSet::new(),
            pending_primary: Vec::new(),
            journal_path: None,
            journal_error: None,
            read_degraded: AtomicBool::new(false),
            remote_health: Mutex::new(RemoteHealth::default()),
        };
        let base = db.load_day_base_checked("2024-05-01").unwrap();
        assert_eq!(base.counts.get("a"), Some(&7));
        assert_eq!(base.peaks, Some((1, 2)));
        assert_eq!(base.apps.get("app.exe"), Some(&(3, 1)));
        assert!(db.read_degraded());
        db.reset_read_degraded();
        assert!(!db.read_degraded());
        let stats = db
            .stats_by_day_checked("2024-05-01", "2024-05-01")
            .unwrap();
        assert_eq!(stats["2024-05-01"]["a"], 7);
        assert!(db.read_degraded());
    }

    #[test]
    fn sqlite_primary_read_failure_does_not_use_empty_backup() {
        let primary = FakeBackend::new(BackendType::Sqlite);
        primary.seed_day(
            "2024-05-01",
            HashMap::from([("a".into(), 10)]),
            Some((2, 3)),
            HashMap::new(),
        );
        primary.set_fail_reads(true);
        let backup = FakeBackend::new(BackendType::MongoDb);
        let db = Database {
            inner: Box::new(primary.clone()),
            fallback: Some(Box::new(backup.clone())),
            disconnected: false,
            primary_offline: false,
            dirty_dates: HashSet::new(),
            pending_primary: Vec::new(),
            journal_path: None,
            journal_error: None,
            read_degraded: AtomicBool::new(false),
            remote_health: Mutex::new(RemoteHealth::default()),
        };
        assert!(db.load_day_base_checked("2024-05-01").is_err());
        assert!(db
            .stats_by_day_checked("2024-05-01", "2024-05-01")
            .is_err());
    }

    #[test]
    fn mongo_replay_failure_keeps_remaining_writes_and_fallback_day() {
        let primary = FakeBackend::new(BackendType::MongoDb);
        primary.set_fail_all_writes(true);
        primary.set_ping_ok(false);
        let fallback = FakeBackend::new(BackendType::Sqlite);
        let mut db = Database {
            inner: Box::new(primary.clone()),
            fallback: Some(Box::new(fallback.clone())),
            disconnected: false,
            primary_offline: false,
            dirty_dates: HashSet::new(),
            pending_primary: Vec::new(),
            journal_path: None,
            journal_error: None,
            read_degraded: AtomicBool::new(false),
            remote_health: Mutex::new(RemoteHealth::default()),
        };
        db.upsert_day_stats("2024-02-01", &HashMap::from([("a".into(), 1)]))
            .unwrap();
        db.upsert_day_stats("2024-02-02", &HashMap::from([("b".into(), 2)]))
            .unwrap();
        // Primary accepts the first date but rejects the second during replay.
        primary.set_fail_all_writes(false);
        primary.set_fail_write("2024-02-02", true);
        primary.set_ping_ok(true);
        db.clear_remote_backoff_for_test();
        assert!(!db.try_reconnect());
        assert!(db.primary_offline);
        assert!(db.disconnected);
        assert_eq!(primary.day("2024-02-01").get("a"), Some(&1));
        assert!(!primary.has_day("2024-02-02"));
        assert!(!fallback.has_day("2024-02-01"));
        assert_eq!(fallback.day("2024-02-02").get("b"), Some(&2));
        assert_eq!(db.pending_primary.len(), 1);
        assert_eq!(db.pending_primary[0].date(), "2024-02-02");

        primary.set_fail_write("2024-02-02", false);
        db.clear_remote_backoff_for_test();
        assert!(db.try_reconnect());
        assert!(!db.disconnected);
        assert!(!db.primary_offline);
        assert!(db.pending_primary.is_empty());
        assert_eq!(primary.day("2024-02-02").get("b"), Some(&2));
        assert!(!fallback.has_day("2024-02-02"));
    }

    #[test]
    fn backup_circuit_breaker_skips_remote_during_cooldown_and_batches_recovery() {
        let primary = FakeBackend::new(BackendType::Sqlite);
        let backup = FakeBackend::new(BackendType::MongoDb);
        backup.set_fail_all_writes(true);
        let mut db = Database::with_backends(
            Box::new(primary.clone()),
            Some(Box::new(backup.clone())),
            None,
        );

        db.upsert_day_stats("2024-06-01", &HashMap::from([("a".into(), 1)]))
            .unwrap();
        assert!(db.disconnected);
        assert_eq!(db.dirty_dates, HashSet::from(["2024-06-01".into()]));
        let writes_after_first = backup.write_calls();
        assert!(writes_after_first >= 1);

        // Circuit open: the next primary write must not touch the remote at all.
        db.upsert_day_snapshot(
            "2024-06-02",
            &HashMap::from([("a".into(), 2)]),
            (1, 1),
            &HashMap::new(),
        )
        .unwrap();
        assert_eq!(
            backup.write_calls(),
            writes_after_first,
            "remote write must be skipped during backoff cooldown"
        );
        assert_eq!(primary.day("2024-06-02").get("a"), Some(&2));
        assert_eq!(
            db.dirty_dates,
            HashSet::from(["2024-06-01".into(), "2024-06-02".into()])
        );

        let pings_before = backup.ping_calls();
        assert!(!db.try_reconnect());
        assert_eq!(
            backup.ping_calls(),
            pings_before,
            "cooldown must also suppress reconnect pings"
        );

        // Cooldown expires and remote recovers: every dirty day is replayed in
        // one batch call, not three round trips per date.
        backup.set_fail_all_writes(false);
        db.clear_remote_backoff_for_test();
        assert!(db.try_reconnect());
        assert!(!db.disconnected);
        assert!(db.dirty_dates.is_empty());
        assert_eq!(backup.batch_write_calls(), 1);
        assert_eq!(backup.day("2024-06-01").get("a"), Some(&1));
        assert_eq!(backup.day("2024-06-02").get("a"), Some(&2));
    }

    #[test]
    fn mongo_primary_circuit_breaker_routes_reads_and_writes_to_fallback() {
        let primary = FakeBackend::new(BackendType::MongoDb);
        primary.seed_day(
            "2024-06-01",
            HashMap::from([("a".into(), 10)]),
            Some((2, 3)),
            HashMap::new(),
        );
        primary.set_fail_reads(true);
        primary.set_fail_all_writes(true);
        primary.set_ping_ok(false);
        let fallback = FakeBackend::new(BackendType::Sqlite);
        fallback.seed_day(
            "2024-06-01",
            HashMap::from([("a".into(), 7)]),
            Some((1, 2)),
            HashMap::new(),
        );
        let mut db = Database::with_backends(
            Box::new(primary.clone()),
            Some(Box::new(fallback.clone())),
            None,
        );

        let base = db.load_day_base_checked("2024-06-01").unwrap();
        assert_eq!(base.counts.get("a"), Some(&7));
        assert!(db.read_degraded());
        let reads_after_failure = primary.read_calls();
        assert!(reads_after_failure >= 1);

        // Subsequent reads while the circuit is open skip the primary and use
        // the fallback immediately.
        let stats = db
            .stats_by_day_checked("2024-06-01", "2024-06-01")
            .unwrap();
        assert_eq!(stats["2024-06-01"]["a"], 7);
        assert_eq!(
            primary.read_calls(),
            reads_after_failure,
            "circuit-open read must not touch the primary"
        );

        // Writes go straight to the local fallback and buffer for replay.
        let writes_before = primary.write_calls();
        db.upsert_day_snapshot(
            "2024-06-02",
            &HashMap::from([("a".into(), 3)]),
            (1, 1),
            &HashMap::new(),
        )
        .unwrap();
        assert_eq!(
            primary.write_calls(),
            writes_before,
            "circuit-open write must not touch the primary"
        );
        assert!(db.pending_primary.iter().any(|p| p.date() == "2024-06-02"));
        assert_eq!(fallback.day("2024-06-02").get("a"), Some(&3));

        let pings_before = primary.ping_calls();
        assert!(!db.try_reconnect());
        assert_eq!(
            primary.ping_calls(),
            pings_before,
            "ping probe must respect backoff cooldown"
        );

        // Recovery replays buffered writes and clears the fallback day.
        primary.set_fail_reads(false);
        primary.set_fail_all_writes(false);
        primary.set_ping_ok(true);
        db.clear_remote_backoff_for_test();
        assert!(db.try_reconnect());
        assert!(!db.primary_offline);
        assert!(!db.disconnected);
        assert!(db.pending_primary.is_empty());
        assert_eq!(primary.day("2024-06-02").get("a"), Some(&3));
        assert!(!fallback.has_day("2024-06-02"));
    }

    #[test]
    fn mongo_primary_fallback_mirror_reads_dirty_dates_in_one_batch() {
        let primary = FakeBackend::new(BackendType::MongoDb);
        let fallback = FakeBackend::new(BackendType::Sqlite);
        let dates = [
            "2024-07-01",
            "2024-07-02",
            "2024-07-03",
            "2024-07-04",
            "2024-07-05",
        ];
        for (i, date) in dates.iter().enumerate() {
            primary.seed_day(
                date,
                HashMap::from([("a".into(), (i + 1) as u64)]),
                Some((1, 1)),
                HashMap::new(),
            );
        }
        let mut db = Database::with_backends(
            Box::new(primary.clone()),
            Some(Box::new(fallback.clone())),
            None,
        );
        db.dirty_dates = dates.iter().map(|d| (*d).to_string()).collect();
        db.disconnected = true;

        db.on_reconnect();
        assert_eq!(
            primary.batch_read_calls(),
            1,
            "dirty mirror must read all remote dates in one batch"
        );
        assert!(db.dirty_dates.is_empty());
        assert!(!db.disconnected);
        for (i, date) in dates.iter().enumerate() {
            assert_eq!(
                fallback.day(date).get("a"),
                Some(&((i + 1) as u64)),
                "fallback mirror missing {date}"
            );
        }
    }

    #[test]
    fn lazy_mongo_backup_startup_and_first_remote_write_are_bounded() {
        use flowdesk_common::config::BackupConfig;
        let mongo = MongoConfig {
            database: "input_circuit_test".into(),
            hosts: Some(vec!["192.0.2.1:27017".into()]),
            ssl: false,
            connect_timeout_ms: 30_000,
            server_selection_timeout_ms: 30_000,
            ..MongoConfig::default()
        };
        let sqlite = SqliteConfig {
            path: ":memory:".into(),
            table: "daily_stats".into(),
            backup: Some(BackupConfig {
                enable: true,
                target: "mongodb".into(),
                sync_on_start: false,
                sync_mode: Default::default(),
            }),
        };
        let start = Instant::now();
        let mut db = Database::new_sqlite(&sqlite, Some(&mongo), None);
        assert!(
            start.elapsed() < Duration::from_secs(1),
            "constructing the runtime must not wait on remote MongoDB"
        );

        let start = Instant::now();
        db.upsert_day_stats("2024-08-01", &HashMap::from([("a".to_string(), 1)]))
            .unwrap();
        let first = start.elapsed();
        assert!(
            first < Duration::from_secs(3),
            "first remote attempt should be bounded by the short probe timeout, took {first:?}"
        );
        assert!(db.disconnected);
        assert!(db.dirty_dates.contains("2024-08-01"));

        let start = Instant::now();
        db.upsert_day_stats("2024-08-02", &HashMap::from([("a".to_string(), 2)]))
            .unwrap();
        let second = start.elapsed();
        assert!(
            second < Duration::from_millis(250),
            "cooldown write should skip remote immediately, took {second:?}"
        );
        assert_eq!(db.dirty_dates.len(), 2);
    }

    #[test]
    fn sync_on_start_stops_on_first_failure_and_queues_dates() {
        use flowdesk_common::config::BackupConfig;
        let dir = temp_data_dir("sync-start");
        let db_path = dir.join("monitor.sqlite");
        let path_str = db_path.to_string_lossy().to_string();
        {
            let mut seed = Database::new(&path_str);
            for day in 1..=6 {
                seed.upsert_day_snapshot(
                    &format!("2024-09-0{day}"),
                    &HashMap::from([("a".into(), day)]),
                    (1, 1),
                    &HashMap::new(),
                )
                .unwrap();
            }
        }
        let cfg = DatabaseConfig {
            backend: "sqlite".into(),
            sqlite: SqliteConfig {
                path: path_str,
                table: "daily_stats".into(),
                backup: Some(BackupConfig {
                    enable: true,
                    target: "mongodb".into(),
                    sync_on_start: true,
                    sync_mode: Default::default(),
                }),
            },
            mongodb: MongoConfig {
                database: "input_sync_start_test".into(),
                hosts: Some(vec!["127.0.0.1:1".into()]),
                ssl: false,
                connect_timeout_ms: 30_000,
                server_selection_timeout_ms: 30_000,
                ..MongoConfig::default()
            },
        };
        let start = Instant::now();
        let db = Database::connect(&cfg, None).unwrap();
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "initial sync must fail fast instead of timing out per date"
        );
        assert!(db.disconnected);
        for day in 1..=6 {
            assert!(
                db.dirty_dates.contains(&format!("2024-09-0{day}")),
                "remaining initial-sync day {day} must be queued"
            );
        }
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sync_date_to_replaces_lowered_peak() {
        let src = FakeBackend::new(BackendType::Sqlite);
        src.seed_day(
            "2024-01-01",
            HashMap::from([("a".into(), 5)]),
            Some((100, 80)),
            HashMap::new(),
        );
        let dst = FakeBackend::new(BackendType::MongoDb);
        dst.seed_day(
            "2024-01-01",
            HashMap::from([("a".into(), 5)]),
            Some((500, 400)),
            HashMap::new(),
        );
        let src_box: Box<dyn DatabaseBackend> = Box::new(src);
        let dst_box: Box<dyn DatabaseBackend> = Box::new(dst.clone());
        Database::sync_date_to(src_box.as_ref(), dst_box.as_ref(), "2024-01-01").unwrap();
        assert_eq!(
            dst.get_daily_summary("2024-01-01").unwrap(),
            Some((100, 80)),
            "full-day sync must overwrite stale destination peaks"
        );
    }

    #[test]
    fn stale_fallback_peak_is_not_replayed_to_primary() {
        let primary = FakeBackend::new(BackendType::MongoDb);
        primary.seed_day(
            "2024-11-01",
            HashMap::from([("a".into(), 10)]),
            Some((100, 80)),
            HashMap::from([(
                "2024-11-01".to_string(),
                HashMap::from([("code.exe".to_string(), (4u64, 2u64))]),
            )]),
        );
        let fallback = FakeBackend::new(BackendType::Sqlite);
        fallback.seed_day(
            "2024-11-01",
            HashMap::from([("a".into(), 10)]),
            Some((500, 400)),
            HashMap::from([(
                "2024-11-01".to_string(),
                HashMap::from([("code.exe".to_string(), (4u64, 2u64))]),
            )]),
        );
        primary.set_fail_reads(true);
        let mut db = Database::with_backends(
            Box::new(primary.clone()),
            Some(Box::new(fallback.clone())),
            None,
        );
        let base = db.load_day_base_checked("2024-11-01").unwrap();
        assert_eq!(base.counts.get("a"), Some(&10));
        assert_eq!(base.apps.get("code.exe"), Some(&(4, 2)));
        assert_eq!(
            base.peaks, None,
            "unmirrored fallback peaks must not become the in-memory base"
        );

        let mut counts = base.counts.clone();
        counts.insert("b".into(), 3);
        let mut apps = base.apps.clone();
        apps.insert("code.exe".into(), (6, 2));
        db.upsert_day_snapshot("2024-11-01", &counts, (120, 90), &apps)
            .unwrap();
        assert!(db.primary_offline);
        assert!(db.pending_primary.iter().any(|p| matches!(
            p,
            PendingPrimaryWrite::Snapshot { date, .. } if date == "2024-11-01"
        )));

        primary.set_fail_reads(false);
        primary.set_fail_all_writes(false);
        db.clear_remote_backoff_for_test();
        assert!(db.try_reconnect());
        assert_eq!(
            primary.get_daily_summary("2024-11-01").unwrap(),
            Some((120, 90)),
            "stale fallback peak must not raise the primary peak"
        );
        assert_eq!(primary.day("2024-11-01").get("b"), Some(&3));
    }

    #[test]
    fn fallback_counts_only_base_is_rejected() {
        let primary = FakeBackend::new(BackendType::MongoDb);
        primary.seed_day(
            "2024-05-01",
            HashMap::from([("a".into(), 10)]),
            Some((2, 3)),
            HashMap::from([(
                "2024-05-01".to_string(),
                HashMap::from([("app.exe".to_string(), (5u64, 2u64))]),
            )]),
        );
        primary.set_fail_reads(true);
        let fallback = FakeBackend::new(BackendType::Sqlite);
        fallback.seed_day(
            "2024-05-01",
            HashMap::from([("a".into(), 7)]),
            None,
            HashMap::new(),
        );
        let db = Database::with_backends(
            Box::new(primary.clone()),
            Some(Box::new(fallback.clone())),
            None,
        );
        let err = db
            .load_day_base_checked("2024-05-01")
            .expect_err("counts-only fallback base must be rejected");
        assert!(err.contains("no base summary"), "{err}");
    }

    #[test]
    fn import_metadata_mirrors_to_fallback_and_survives_offline_flush() {
        let date = "2024-12-01";
        let primary = FakeBackend::new(BackendType::MongoDb);
        let fallback = FakeBackend::new(BackendType::Sqlite);
        let mut db = Database::with_backends(
            Box::new(primary.clone()),
            Some(Box::new(fallback.clone())),
            None,
        );
        db.import_from_json_with_dates(
            r#"{"records":{"2024-12-01":{"a":5}}}"#,
            ImportMode::Overwrite,
            vec![date.into()],
        )
        .unwrap();
        db.import_daily_summary(date, 50, 40, ImportMode::Overwrite)
            .unwrap();
        db.import_daily_app_stats(
            date,
            &HashMap::from([("code.exe".to_string(), (7u64, 2u64))]),
            ImportMode::Overwrite,
        )
        .unwrap();

        assert_eq!(fallback.day(date).get("a"), Some(&5));
        assert_eq!(
            fallback.get_daily_summary(date).unwrap(),
            Some((50, 40)),
            "summary import must be mirrored to fallback"
        );
        assert_eq!(
            fallback
                .get_daily_app_stats_range(date, date)
                .unwrap()
                .get("code.exe"),
            Some(&(7, 2)),
            "app attribution import must be mirrored to fallback"
        );
        assert!(fallback.is_day_mirrored(date).unwrap());

        // Primary becomes unreachable: the base comes from the mirrored
        // fallback and must carry the imported apps and summary.
        primary.set_fail_reads(true);
        primary.set_fail_all_writes(true);
        let base = db.load_day_base_checked(date).unwrap();
        assert_eq!(base.counts.get("a"), Some(&5));
        assert_eq!(base.peaks, Some((50, 40)));
        assert_eq!(base.apps.get("code.exe"), Some(&(7, 2)));

        // Overlay a new local event and flush offline as a full-day snapshot.
        let mut counts = base.counts.clone();
        counts.insert("b".into(), 3);
        let mut apps = base.apps.clone();
        apps.insert("code.exe".into(), (9, 2));
        db.upsert_day_snapshot(date, &counts, (60, 45), &apps)
            .unwrap();
        assert!(db.primary_offline);
        assert!(db.pending_primary.iter().any(|p| matches!(
            p,
            PendingPrimaryWrite::Snapshot { date: d, .. } if d == date
        )));

        primary.set_fail_reads(false);
        primary.set_fail_all_writes(false);
        db.clear_remote_backoff_for_test();
        assert!(db.try_reconnect());
        assert_eq!(primary.day(date).get("a"), Some(&5));
        assert_eq!(primary.day(date).get("b"), Some(&3));
        assert_eq!(
            primary
                .get_daily_app_stats_range(date, date)
                .unwrap()
                .get("code.exe"),
            Some(&(9, 2)),
            "replayed snapshot must keep imported apps plus new local keys"
        );
        assert_eq!(primary.get_daily_summary(date).unwrap(), Some((60, 45)));
    }

    #[test]
    fn circuit_open_base_read_does_not_extend_backoff() {
        let primary = FakeBackend::new(BackendType::MongoDb);
        primary.seed_day(
            "2024-06-01",
            HashMap::from([("a".into(), 10)]),
            Some((2, 3)),
            HashMap::new(),
        );
        primary.set_fail_reads(true);
        let fallback = FakeBackend::new(BackendType::Sqlite);
        fallback.seed_day(
            "2024-06-01",
            HashMap::from([("a".into(), 7)]),
            Some((1, 2)),
            HashMap::new(),
        );
        fallback.mark_day_mirrored("2024-06-01").unwrap();
        let db = Database::with_backends(
            Box::new(primary.clone()),
            Some(Box::new(fallback.clone())),
            None,
        );
        assert!(db.load_day_base_checked("2024-06-01").is_ok());
        let failures = db.health_guard().failures;
        let retry_at = db.health_guard().retry_at;
        assert_eq!(failures, 1);
        assert!(retry_at.is_some());
        let reads_after_first = primary.read_calls();

        // Circuit is open: the synthetic error must not count as another
        // remote failure or push the retry deadline out.
        assert!(db.load_day_base_checked("2024-06-01").is_ok());
        assert_eq!(primary.read_calls(), reads_after_first);
        assert_eq!(db.health_guard().failures, failures);
        assert_eq!(db.health_guard().retry_at, retry_at);
    }

    #[test]
    fn local_import_failure_does_not_open_remote_circuit() {
        let primary = FakeBackend::new(BackendType::MongoDb);
        let mut db = Database::with_backends(Box::new(primary.clone()), None, None);
        primary.set_fail_import(true);
        let err = db
            .import_from_json(
                r#"{"records":{"2024-01-01":{"a":1}}}"#,
                ImportMode::Overwrite,
            )
            .expect_err("local failure must surface");
        assert_eq!(err, "simulated import failure");
        assert!(db.remote_can_attempt());
        assert_eq!(db.health_guard().failures, 0);
        assert!(db.health_guard().retry_at.is_none());

        primary.set_fail_import(false);
        primary.set_fail_import_remote(true);
        let err = db
            .import_from_json(
                r#"{"records":{"2024-01-01":{"a":1}}}"#,
                ImportMode::Overwrite,
            )
            .expect_err("remote failure must surface");
        assert_eq!(err, "simulated remote import failure");
        assert!(!db.remote_can_attempt());
        assert_eq!(db.health_guard().failures, 1);
        assert!(db.health_guard().retry_at.is_some());
    }

    #[test]
    fn mongo_replay_without_fallback_keeps_pending_writes() {
        let dir = temp_data_dir("sync-journal-no-fallback");
        let primary = FakeBackend::new(BackendType::MongoDb);
        let journal = SyncJournal {
            backend: "mongodb".into(),
            identity: format!("{}|", primary.identity()),
            dirty_dates: Vec::new(),
            pending_primary: vec![
                PendingPrimaryWrite::Counts {
                    date: "2024-10-01".into(),
                    data: HashMap::from([("a".into(), 1)]),
                },
                PendingPrimaryWrite::Snapshot {
                    date: "2024-10-02".into(),
                    data: HashMap::from([("b".into(), 2)]),
                    peaks: (3, 4),
                    apps: HashMap::new(),
                },
            ],
        };
        std::fs::write(
            dir.join("sync_journal.json"),
            serde_json::to_string(&journal).unwrap(),
        )
        .unwrap();
        let db = Database::connect_with_backends_for_test(
            Box::new(primary.clone()),
            None,
            Some(&dir),
        )
        .unwrap();
        assert_eq!(primary.day("2024-10-01").get("a"), Some(&1));
        assert_eq!(primary.day("2024-10-02").get("b"), Some(&2));
        assert_eq!(
            primary.get_daily_summary("2024-10-02").unwrap(),
            Some((3, 4))
        );
        assert!(db.pending_primary.is_empty());
        assert!(!db.disconnected);
        assert!(!dir.join("sync_journal.json").exists());
        let _ = std::fs::remove_dir_all(&dir);

        // A failing primary keeps the queued operations and the journal.
        let dir = temp_data_dir("sync-journal-no-fallback-fail");
        let primary = FakeBackend::new(BackendType::MongoDb);
        primary.set_fail_all_writes(true);
        let journal = SyncJournal {
            backend: "mongodb".into(),
            identity: format!("{}|", primary.identity()),
            dirty_dates: Vec::new(),
            pending_primary: vec![PendingPrimaryWrite::Counts {
                date: "2024-10-03".into(),
                data: HashMap::from([("c".into(), 3)]),
            }],
        };
        std::fs::write(
            dir.join("sync_journal.json"),
            serde_json::to_string(&journal).unwrap(),
        )
        .unwrap();
        let db = Database::connect_with_backends_for_test(
            Box::new(primary.clone()),
            None,
            Some(&dir),
        )
        .unwrap();
        assert!(!primary.has_day("2024-10-03"));
        assert_eq!(db.pending_primary.len(), 1);
        assert_eq!(db.pending_primary[0].date(), "2024-10-03");
        assert!(db.needs_sync());
        assert!(dir.join("sync_journal.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_app_stats_merge_replay_is_idempotent_after_ambiguous_failure() {
        let primary = FakeBackend::new(BackendType::MongoDb);
        let fallback = FakeBackend::new(BackendType::Sqlite);
        let mut db = Database::with_backends(
            Box::new(primary.clone()),
            Some(Box::new(fallback.clone())),
            None,
        );
        let date = "2024-03-01";
        let incoming = HashMap::from([("code.exe".to_string(), (2u64, 4u64))]);
        primary.set_fail_all_writes(true);
        primary.set_ping_ok(false);
        db.import_daily_app_stats(date, &incoming, ImportMode::Merge)
            .unwrap();
        assert!(db.primary_offline);
        assert_eq!(db.pending_primary.len(), 1);
        assert!(matches!(
            &db.pending_primary[0],
            PendingPrimaryWrite::ImportAppStats {
                mode,
                op_id: Some(_),
                ..
            } if *mode == ImportMode::Merge
        ));

        // Primary applies the merge and records the op id, but the response
        // is lost (ambiguous failure).
        primary.set_fail_all_writes(false);
        primary.set_ping_ok(true);
        primary.set_fail_import_app_after_apply(true);
        db.clear_remote_backoff_for_test();
        assert!(!db.try_reconnect());
        assert_eq!(
            primary
                .get_daily_app_stats_range(date, date)
                .unwrap()
                .get("code.exe"),
            Some(&(2, 4))
        );
        assert_eq!(db.pending_primary.len(), 1);

        // Replaying the same op must not add the totals a second time.
        primary.set_fail_import_app_after_apply(false);
        db.clear_remote_backoff_for_test();
        assert!(db.try_reconnect());
        assert_eq!(
            primary
                .get_daily_app_stats_range(date, date)
                .unwrap()
                .get("code.exe"),
            Some(&(2, 4)),
            "replayed Merge must be applied at most once"
        );
        assert!(db.pending_primary.is_empty());
        assert!(!db.needs_sync());
        assert!(fallback
            .get_daily_app_stats_range(date, date)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn sync_journal_persist_failure_keeps_pending_and_recovers() {
        let dir = temp_data_dir("sync-journal-persist-fail");
        let primary = FakeBackend::new(BackendType::MongoDb);
        let fallback = FakeBackend::new(BackendType::Sqlite);
        let mut db = Database::with_backends(
            Box::new(primary.clone()),
            Some(Box::new(fallback.clone())),
            Some(&dir),
        );
        primary.set_fail_all_writes(true);
        primary.set_ping_ok(false);
        db.upsert_day_stats("2024-01-01", &HashMap::from([("a".into(), 1)]))
            .unwrap();
        db.upsert_day_stats("2024-01-02", &HashMap::from([("a".into(), 2)]))
            .unwrap();
        assert_eq!(db.pending_primary.len(), 2);
        let journal_path = dir.join("sync_journal.json");
        assert!(journal_path.exists());

        // Block the temp file path with a directory so the journal write fails.
        let blocker = dir.join("sync_journal.json.tmp");
        std::fs::create_dir(&blocker).unwrap();
        primary.set_fail_all_writes(false);
        primary.set_ping_ok(true);
        db.clear_remote_backoff_for_test();
        assert!(!db.try_reconnect());
        assert!(db.disconnected);
        assert_eq!(db.pending_primary.len(), 2);
        assert_eq!(primary.day("2024-01-01").get("a"), Some(&1));
        assert!(!primary.has_day("2024-01-02"));
        assert!(journal_path.exists());

        // Once the journal path is writable again the retry drains the queue
        // and removes the journal.
        std::fs::remove_dir(&blocker).unwrap();
        db.clear_remote_backoff_for_test();
        assert!(db.try_reconnect());
        assert!(!db.disconnected);
        assert!(db.pending_primary.is_empty());
        assert_eq!(primary.day("2024-01-02").get("a"), Some(&2));
        assert!(!journal_path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_sync_journal_is_preserved_and_reported() {
        let dir = temp_data_dir("sync-journal-corrupt");
        let path = dir.join("sync_journal.json");
        let corrupt = "{\"backend\":\"mongodb\",\"dirty_dates\":[";
        std::fs::write(&path, corrupt).unwrap();

        let db = Database::with_backends(
            Box::new(FakeBackend::new(BackendType::MongoDb)),
            None,
            Some(&dir),
        );
        let err = db.journal_error.clone().expect("corrupt journal error");
        assert!(err.contains("Corrupt sync journal"), "{err}");
        assert!(db.pending_primary.is_empty());
        assert!(db.dirty_dates.is_empty());
        let preserved = dir.join("sync_journal.json.corrupt");
        assert!(!path.exists(), "corrupt journal must be moved aside");
        assert_eq!(std::fs::read_to_string(&preserved).unwrap(), corrupt);

        // connect must surface the corrupt-journal error explicitly.
        std::fs::write(&path, corrupt).unwrap();
        let result = Database::connect_with_backends_for_test(
            Box::new(FakeBackend::new(BackendType::MongoDb)),
            None,
            Some(&dir),
        );
        let err = result.err().expect("connect must fail on corrupt journal");
        assert!(err.contains("Corrupt sync journal"), "{err}");
        assert!(preserved.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sync_journal_identity_mismatch_is_refused_without_replay() {
        let dir = temp_data_dir("sync-journal-identity");
        let primary = FakeBackend::new(BackendType::MongoDb);
        let journal = SyncJournal {
            backend: "mongodb".into(),
            identity: "fake:mongodb-other|".into(),
            dirty_dates: vec!["2024-10-01".into()],
            pending_primary: vec![PendingPrimaryWrite::Counts {
                date: "2024-10-01".into(),
                data: HashMap::from([("a".into(), 1)]),
            }],
        };
        let text = serde_json::to_string(&journal).unwrap();
        let path = dir.join("sync_journal.json");
        std::fs::write(&path, &text).unwrap();

        let db = Database::with_backends(
            Box::new(primary.clone()),
            None,
            Some(&dir),
        );
        let err = db.journal_error.clone().expect("identity mismatch error");
        assert!(err.contains("different target"), "{err}");
        assert!(db.pending_primary.is_empty());
        assert!(db.dirty_dates.is_empty());
        assert!(!primary.has_day("2024-10-01"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);

        let result = Database::connect_with_backends_for_test(
            Box::new(primary.clone()),
            None,
            Some(&dir),
        );
        let err = result
            .err()
            .expect("connect must refuse mismatched journal");
        assert!(err.contains("different target"), "{err}");
        assert!(!primary.has_day("2024-10-01"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_sync_journal_without_identity_is_loaded() {
        let dir = temp_data_dir("sync-journal-legacy");
        let primary = FakeBackend::new(BackendType::MongoDb);
        let legacy = r#"{"backend":"mongodb","dirty_dates":[],"pending_primary":[{"Counts":{"date":"2024-10-02","data":{"a":2}}}]}"#;
        std::fs::write(dir.join("sync_journal.json"), legacy).unwrap();
        let db = Database::connect_with_backends_for_test(
            Box::new(primary.clone()),
            None,
            Some(&dir),
        )
        .unwrap();
        assert_eq!(primary.day("2024-10-02").get("a"), Some(&2));
        assert!(db.pending_primary.is_empty());
        assert!(!db.needs_sync());
        assert!(!dir.join("sync_journal.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
