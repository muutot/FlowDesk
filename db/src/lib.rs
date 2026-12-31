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

mod model;
mod export;
mod validate;
mod backend;
mod orchestrator;
#[cfg(any(test, feature = "test-support"))]
pub mod tests;

#[allow(unused_imports)]
use model::*;
#[allow(unused_imports)]
use export::*;
#[allow(unused_imports)]
use validate::*;
#[allow(unused_imports)]
use backend::*;
#[allow(unused_imports)]
use orchestrator::*;

pub use model::DayRow;
pub use model::ImportFailure;
pub use model::BackendType;
pub use model::ImportMode;
pub use model::DayBase;
pub use export::ExportProgress;
pub use backend::DatabaseBackend;
pub use sqlite::validate_table_name;

pub(crate) use export::{update_export_progress, write_json_str, EXPORT_CANCELLED};
pub(crate) use validate::{
    checked_merge_app_stats, checked_merge_counts, validate_import_count, validate_import_date,
};
#[allow(unused_imports)]
pub(crate) use orchestrator::health::RemoteHealth;
#[allow(unused_imports)]
pub(crate) use orchestrator::journal::{PendingPrimaryWrite, SyncJournal};
#[allow(unused_imports)]
pub(crate) use orchestrator::read::ReadEmpty;
pub use orchestrator::read::CheckedRead;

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
