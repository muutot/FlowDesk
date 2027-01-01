//! Desktop collector lifecycle: no HTTP listener is started in this mode.
use crate::{
    analytics::{self, ActivityStore},
    app_monitor::AppMonitor,
    collection::{CollectionGate, PauseFlags, SessionEvent},
    config::{Config, FallbackSyncMode},
    data::MonitorData,
    database::{Database, ImportMode},
    listener, terror, tinfo, twarn,
};
use chrono::{Duration, Local, Utc};
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    io::Write,
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};
use tokio::sync::watch;

mod config;
mod startup;
mod lifecycle;
mod report;
mod backup;
mod import_journal;
mod import;
mod foreground;
mod network;
mod privacy;
mod archive;
mod sessions_api;
mod timeline_api;
mod reports;
#[cfg(test)]
pub(crate) mod tests;

#[allow(unused_imports)]
use config::*;
#[allow(unused_imports)]
use startup::*;
#[allow(unused_imports)]
use lifecycle::*;
#[allow(unused_imports)]
use report::*;
#[allow(unused_imports)]
use backup::*;
#[allow(unused_imports)]
use import_journal::*;
#[allow(unused_imports)]
use import::*;
#[allow(unused_imports)]
use foreground::*;
#[allow(unused_imports)]
use network::*;
#[allow(unused_imports)]
use archive::*;
#[allow(unused_imports)]
use sessions_api::*;
#[allow(unused_imports)]
use timeline_api::*;
#[allow(unused_imports)]
use reports::*;

pub use config::RuntimeMode;
pub use archive::{
    preview_archive, ArchiveDateRange, ArchiveModulePreview, ArchivePreview,
    ArchiveRestoreModuleResult, ArchiveRestoreResult, RestorePointInfo, ARCHIVE_FORMAT,
    ARCHIVE_FORMAT_VERSION, MAX_ARCHIVE_BYTES, RESTORE_POINTS_KEEP,
};
pub use privacy::PrivacySettings;
pub use report::{ReportResponse, Totals};
pub use report::classify;
pub use import::MAX_IMPORT_BYTES;

pub type PauseObserver = Arc<dyn Fn(PauseFlags) + Send + Sync>;

pub struct Runtime {
    operation: Mutex<()>,
    /// Unified pause/ignore gate shared with the input listener and samplers.
    gate: Arc<CollectionGate>,
    /// Serializes gate transitions with the mirrored `data.paused` flag and
    /// the foreground sampler's pause/resume boundary.
    pause_lock: Mutex<()>,
    /// Tray/overlay observer invoked after pause state changes.
    pause_observer: Mutex<Option<PauseObserver>>,
    /// Serializes `privacy-settings.json` writes.
    privacy_save: Mutex<()>,
    /// Serializes `reports.json` snapshot and weekly-review writes.
    report_store: Mutex<()>,
    pub change_tx: watch::Sender<()>,
    /// Bumped after task-session mutations so the opt-in break reminder can
    /// re-evaluate its optional task-session suppression without polling.
    session_changes: watch::Sender<u64>,
    pub input_feedback: Arc<listener::InputFeedback>,
    pub client_count: Arc<AtomicUsize>,
    pub data: Arc<RwLock<MonitorData>>,
    pub db: Arc<Mutex<Database>>,
    activity: Mutex<ActivityStore>,
    /// Task timing sessions (independent SQLite database, schema v1).
    sessions: Mutex<crate::sessions::SessionStore>,
    pub app_monitor: Arc<AppMonitor>,
    /// Foreground app usage-time sampler (independent SQLite store).
    foreground: Arc<crate::foreground_time::Sampler>,
    fg_stop: Mutex<Option<Arc<std::sync::atomic::AtomicBool>>>,
    /// Aggregate daily network traffic sampler (independent SQLite store).
    pub network: Arc<crate::network_monitor::NetworkMonitor>,
    network_stop: Mutex<Option<Arc<std::sync::atomic::AtomicBool>>>,
    pub config: Config,
    pub data_dir: PathBuf,
    /// How this runtime resolves its data root; the config editor uses it to
    /// keep isolated verification runs from hardening temp paths.
    mode: RuntimeMode,
    /// Serializes preferences-editor saves of `config.json`.
    config_save: Mutex<()>,
    /// Pending import checkpoint, mirrored to `data_dir/import_journal.json`
    /// when `data_dir` is available so a retry after restart is also safe.
    import_journal: Mutex<Option<ImportJournal>>,
    pub last_save_error: Mutex<Option<String>>,
    pub last_saved: Mutex<Option<String>>,
    archive_status: Mutex<ArchiveStatus>,
    shutdown: watch::Sender<bool>,
    timer: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// Last computed report. Keyed by (start, end, data revision, remote
    /// health revision, needs-sync), so the two expensive `period()` query
    /// batches are skipped when nothing relevant changed between refreshes
    /// (e.g. focus/visibility events), and results computed under an older
    /// connection health state are not reused after recovery/failure.
    /// The value is an `Arc`: a cache hit during UI refresh (every ~1.2s
    /// while input is active) must not deep-clone the whole report tree.
    report_cache: Mutex<Option<((String, String, u64, u64, bool), Arc<ReportResponse>)>>,
    /// The "previous period" is historical data that does not change while
    /// the user types. Cache it separately, keyed only on the persist
    /// revision, so an active-typing report miss only recomputes the current
    /// period instead of both (halving DB query batches).
    previous_cache: Mutex<Option<((String, String, u64), Arc<Value>)>>,
    /// Persisted aggregates for a report range, valid for one persist
    /// revision. Live input events only add the tiny in-memory overlay, so
    /// typing never rescans summary tables, archives or raw minute rows.
    history_cache: Mutex<Vec<HistoryCacheEntry>>,
    /// Per-day persisted stats/apps/peaks used to patch a cached history
    /// range when a save writes only a few days.
    persisted_day_cache: Mutex<HashMap<String, PersistedDayStats>>,
    /// Local date -> persist revision of the last write. History and previous
    /// caches consult this instead of invalidating every range on any flush.
    persisted_day_changes: Mutex<HashMap<String, u64>>,
    /// Persisted effective-start inputs per report range and persisted state.
    /// Live-only revisions reuse the persisted dates/activity coverage and
    /// rescan only the small in-memory delta instead of repeating DB distinct
    /// and archive-header queries while typing.
    effective_start_cache: Mutex<Vec<EffectiveStartEntry>>,
    #[cfg(test)]
    day_base_load_hook: Mutex<Option<Arc<dyn Fn(&str) + Send + Sync>>>,
    #[cfg(test)]
    journal_completion_failure: Mutex<Option<String>>,
}
