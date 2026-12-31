use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use futures::TryStreamExt;
use mongodb::bson::{doc, oid::ObjectId, Document};


use serde::{Deserialize, Serialize};
use tokio::runtime::Runtime;

use flowdesk_common::config::MongoConfig;
use flowdesk_log::{tdebug, tinfo, twarn};
use flowdesk_common::crypto;
use flowdesk_common::database::{build_uri, redact_credentials};
use flowdesk_common::slots::{column_to_label, is_data_column, label_to_column};

use super::{
    checked_merge_app_stats, checked_merge_counts, update_export_progress, validate_import_count,
    validate_import_date, write_json_str, BackendType, DatabaseBackend, DayRow, ExportProgress,
    ImportFailure, ImportMode,
};

mod model;
mod vault;
mod index;
mod import;
mod lifecycle;
mod migration;
mod backend;
mod transfer;
mod secure_read;
mod secure_write;
mod secure_transfer;
#[cfg(test)]
mod tests;

#[allow(unused_imports)]
use model::*;
#[allow(unused_imports)]
use vault::*;
#[allow(unused_imports)]
use index::*;
#[allow(unused_imports)]
use import::*;
#[allow(unused_imports)]
use lifecycle::*;
#[allow(unused_imports)]
use migration::*;
#[allow(unused_imports)]
use backend::*;
#[allow(unused_imports)]
use transfer::*;
#[allow(unused_imports)]
use secure_read::*;
#[allow(unused_imports)]
use secure_write::*;
#[allow(unused_imports)]
use secure_transfer::*;

pub struct MongoBackend {
    rt: Runtime,
    /// `None` when the configured URI could not be parsed. `client_error`
    /// keeps the parse error so readiness checks surface the configuration
    /// error instead of dialing a dummy host.
    client: Option<mongodb::Client>,
    client_error: Option<String>,
    db_name: String,
    collection_name: String,
    /// When `Some`, per-key and per-app backups are encrypted (AES-256-GCM)
    /// per-device and only their ciphertext is stored remotely; the daily peak
    /// summary (`{collection}_summary`) stays plaintext by design. When
    /// `None`, the legacy plaintext flat storage is used.
    sync: Option<SyncState>,
    /// Connection initialization (ping, secure index/migration) runs lazily on
    /// the first backend operation, never while constructing the runtime, so
    /// an unreachable remote cannot block application startup.
    initialized: AtomicBool,
}

/// E2E-encrypted MongoDB operations, isolated from the plaintext data path.
/// `MongoBackend` delegates to this when `sync` is configured, so the
/// encryption storage strategy stays out of the data-access trait.
struct SecureOps<'a> {
    sync: &'a SyncState,
    client: &'a mongodb::Client,
    rt: &'a Runtime,
    db_name: &'a str,
    collection_name: &'a str,
}
