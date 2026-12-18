use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use futures::TryStreamExt;
use mongodb::bson::{doc, Document};


use serde::{Deserialize, Serialize};
use tokio::runtime::Runtime;

use crate::{config::MongoConfig, tdebug, tinfo, twarn};
use flowdesk_common::crypto;
use flowdesk_common::database::{build_uri, redact_credentials};
use flowdesk_common::slots::{column_to_label, is_data_column, label_to_column};

use super::{
    checked_merge_app_stats, checked_merge_counts, update_export_progress, validate_import_count,
    validate_import_date, write_json_str, BackendType, DatabaseBackend, DayRow, ExportProgress,
    ImportMode,
};

/// Plaintext MongoDB storage uses a *wide* document per day:
/// `{ _id: "<date>", stats: { "c1": <count>, "m1": <count>, ... } }`
/// where each key is the column name from `flowdesk_common::slots`
/// (keyboard `c{n}`, mouse `m{n}`, separate enum spaces). Unknown / dynamic
/// keys get their own column (option C), never merged into a single "other"
/// bucket. This mirrors the SQLite wide-table backend.
fn wide_doc_to_map(doc: &Document) -> HashMap<String, u64> {
    let mut map = HashMap::new();
    if let Ok(stats) = doc.get_document("stats") {
        for (col, val) in stats.iter() {
            if !is_data_column(col) {
                continue;
            }
            if let Some(v) = val.as_i64().filter(|v| *v > 0) {
                if let Some(label) = column_to_label(col) {
                    map.insert(label, v as u64);
                }
            }
        }
    }
    map
}

/// Per-day peak keys/clicks-per-second summary. Stored in plaintext (it is a
/// low-sensitivity aggregate, like keyStats' device/vault metadata) even when
/// the per-key `FlatStat`/`SecureStat` backups are encrypted.
#[derive(Debug, Serialize, Deserialize)]
struct FlatSummary {
    date: String,
    peak_kps: u64,
    peak_cps: u64,
}

/// Per-day, per-app cumulative (keys, clicks). Stored in plaintext in the
/// non-secure (legacy) mode, like the per-key `FlatStat` / `FlatSummary`
/// aggregates (low-sensitivity, and the app granularity matches keyStats'
/// process-level attribution).  In E2E secure mode this data is NOT written
/// here — see `SecureAppStat` (an encrypted blob) instead, so app usage never
/// lands on the server in clear text.
#[derive(Debug, Serialize, Deserialize)]
struct AppStatDoc {
    date: String,
    app: String,
    keys: u64,
    clicks: u64,
}

/// Encrypted, per-device per-day per-app snapshot used by the E2E sync mode.
/// Mirrors `SecureStat` but carries the per-app `(keys, clicks)` map instead
/// of the per-key map, so app-usage data is encrypted on the server exactly
/// like the per-key data.  The plaintext `AppStatDoc` collection is only used
/// in non-secure mode.
#[derive(Debug, Serialize, Deserialize)]
struct SecureAppStat {
    #[serde(rename = "_id", skip_serializing_if = "Option::is_none")]
    id: Option<mongodb::bson::oid::ObjectId>,
    device_id: String,
    date: String,
    blob: String,
    updated_at: i64,
    #[serde(default)]
    revision: i64,
}

/// A single encrypted, per-device daily snapshot used by the E2E sync mode.
/// The server only ever stores opaque `blob` ciphertext; the passphrase never
/// leaves the local machine.
///
/// `revision` is a per-`(device_id, date)` monotonic counter. It prevents
/// concurrent multi-device edits from silently overwriting each other (the
/// previous `(device_id, date)` upsert was last-write-wins). See the
/// `upsert_day_stats_secure` / merge guards.
#[derive(Debug, Serialize, Deserialize)]
struct SecureStat {
    #[serde(rename = "_id", skip_serializing_if = "Option::is_none")]
    id: Option<mongodb::bson::oid::ObjectId>,
    device_id: String,
    date: String,
    blob: String,
    updated_at: i64,
    #[serde(default)]
    revision: i64,
}

/// Resolved end-to-end encryption + device identity for the secure backup mode.
struct SyncState {
    passphrase: String,
    device_id: String,
    /// AES-256 key derived ONCE from `passphrase` (cached). All records reuse
    /// it via the v2 wire format, avoiding a PBKDF2 call per record.
    key: [u8; 32],
}

pub struct MongoBackend {
    rt: Runtime,
    client: mongodb::Client,
    db_name: String,
    collection_name: String,
    /// When `Some`, backups are encrypted (AES-256-GCM) per-device and the
    /// cloud only stores ciphertext. When `None`, the legacy plaintext flat
    /// storage is used.
    sync: Option<SyncState>,
    /// Connection initialization (ping, secure index/migration) runs lazily on
    /// the first backend operation, never while constructing the runtime, so
    /// an unreachable remote cannot block application startup.
    initialized: AtomicBool,
}

/// Initial remote ping is capped independently of the user-configured driver
/// timeout so a black-holed host cannot block startup/flush for tens of secs.
const INITIAL_PING_TIMEOUT: Duration = Duration::from_millis(800);
const PROBE_PING_TIMEOUT: Duration = Duration::from_millis(1500);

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

fn now_secs() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Parse the `records` field of an export (nested date object or flat array)
/// into a date -> key-count map, validating every count and date up front.
fn parse_import_records(
    value: &serde_json::Value,
) -> Result<HashMap<String, HashMap<String, u64>>, String> {
    let map = match value.get("records") {
        Some(serde_json::Value::Object(obj)) => {
            let mut map = HashMap::new();
            for (date, data_value) in obj {
                let data: HashMap<String, u64> = serde_json::from_value(data_value.clone())
                    .map_err(|e| format!("Invalid counts for '{}': {}", date, e))?;
                for count in data.values() {
                    validate_import_count(*count)?;
                }
                map.insert(date.clone(), data);
            }
            map
        }
        Some(serde_json::Value::Array(arr)) => {
            let mut map: HashMap<String, HashMap<String, u64>> = HashMap::new();
            for item in arr {
                let key = item["key"].as_str().map(String::from);
                let raw_count = item["count"].as_u64().ok_or_else(|| {
                    format!("Invalid count for '{:?}': expected a non-negative integer", key)
                })?;
                let count = validate_import_count(raw_count)?;
                let date = item["date"].as_str().map(String::from);
                if let (Some(date), Some(key)) = (date, key) {
                    map.entry(date).or_default().insert(key, count);
                }
            }
            map
        }
        _ => {
            return Err(
                "Import JSON 'records' must be an object (nested) or array (flat)".to_string(),
            );
        }
    };
    for date in map.keys() {
        validate_import_date(date)?;
    }
    Ok(map)
}

/// Build the full set of plaintext day documents for an import. All counts
/// are validated/merged here, before any network mutation, so a failure can
/// never leave previously stored days deleted.
fn build_plaintext_import_docs(
    records_map: &HashMap<String, HashMap<String, u64>>,
    mut existing_map: HashMap<String, HashMap<String, u64>>,
    mode: ImportMode,
) -> Result<Vec<(String, Document)>, String> {
    let mut docs = Vec::with_capacity(records_map.len());
    for (date, incoming) in records_map {
        let merged = match mode {
            ImportMode::Overwrite => incoming.clone(),
            ImportMode::Merge => {
                let mut merged = existing_map.remove(date.as_str()).unwrap_or_default();
                checked_merge_counts(&mut merged, incoming, date)?;
                merged
            }
        };
        let mut stats = Document::new();
        for (label, count) in merged {
            if let Some(col) = label_to_column(&label) {
                stats.insert(col.into_owned(), count as i64);
            }
        }
        docs.push((date.clone(), doc! { "_id": date, "stats": stats }));
    }
    Ok(docs)
}

/// Additional authenticated data binding a secure blob to its storage context.
fn secure_blob_aad(collection_name: &str, kind: &str, device_id: &str, date: &str) -> Vec<u8> {
    format!("{collection_name}\0{kind}\0{device_id}\0{date}").into_bytes()
}

/// Decrypt a secure document blob: v3 envelopes verify the AAD context, while
/// legacy v2 blobs (not yet migrated) carry no AAD and still decrypt.
fn decrypt_secure_blob(blob: &str, key: &[u8; 32], aad: &[u8]) -> Result<Vec<u8>, String> {
    let version = crypto::base64_decode_public(blob)
        .ok()
        .and_then(|b| b.first().copied());
    if version == Some(0x03) {
        crypto::decrypt_v3_public(blob, key, aad)
    } else {
        crypto::decrypt_v2_public(blob, key)
    }
}

/// Upsert one device's encrypted snapshot document with a monotonic revision.
async fn upsert_secure_doc(
    col: &mongodb::Collection<Document>,
    device_id: &str,
    date: &str,
    blob: &str,
) -> Result<(), String> {
    let filter = doc! {
        "device_id": device_id,
        "date": date,
        "$or": [
            { "revision": { "$exists": false } },
            { "revision": { "$lt": i64::MAX } },
        ],
    };
    let update = doc! {
        "$set": {
            "device_id": device_id,
            "date": date,
            "blob": blob,
            "updated_at": now_secs(),
        },
        "$inc": { "revision": 1i64 },
    };
    col.update_one(filter, update)
        .upsert(true)
        .await
        .map_err(|e| format!("upsert secure doc for {date}: {e}"))?;
    Ok(())
}

impl MongoBackend {
    /// `data_dir` is where the stable device id is persisted for E2E backups.
    pub fn new(cfg: &MongoConfig, data_dir: Option<&std::path::Path>) -> Self {
        let uri = build_uri(cfg);
        tinfo!("mongodb", "URI: {}", redact_credentials(&uri));

        // Resolve E2E sync settings (passphrase + stable device id). Startup
        // validates configured E2E before opening any backend, so failures here
        // are unexpected invariants; panicking is still safer than proceeding
        // with an unencrypted sync state.
        let sync = match cfg.sync.as_ref() {
            Some(s) if s.passphrase.as_ref().is_some_and(|p| !p.trim().is_empty()) => {
                if !crypto::is_supported() {
                    panic!("sync.passphrase configured but E2E encryption is unavailable");
                }
                let passphrase = s.passphrase.as_deref().unwrap();
                let device_id = crypto::load_or_create_device_id(s.device_id.as_deref(), data_dir)
                    .unwrap_or_else(|e| panic!("E2E device identity unavailable: {e}"));
                let key = crypto::derive_key_v2(passphrase)
                    .unwrap_or_else(|e| panic!("E2E key derivation failed: {e}"));
                tinfo!("mongodb", "E2E sync enabled (device_id={})", device_id);
                Some(SyncState {
                    passphrase: passphrase.to_string(),
                    device_id,
                    key,
                })
            }
            _ => None,
        };

        let rt = Runtime::new().expect("Failed to create tokio runtime for MongoDB");

        let client = match rt.block_on(async { mongodb::Client::with_uri_str(&uri).await }) {
            Ok(c) => c,
            Err(e) => {
                let err = format!("{e}");
                twarn!("mongodb", "\n⚠ Failed to create MongoDB client: {err}");
                twarn!("mongodb", "The application will retry on each data save.");
                let client = rt
                    .block_on(async {
                        mongodb::Client::with_uri_str(
                            "mongodb://127.0.0.1:1/?serverSelectionTimeoutMS=1",
                        )
                        .await
                    })
                    .expect("placeholder URI is valid");
                return Self {
                    rt,
                    client,
                    db_name: cfg.database.clone(),
                    collection_name: cfg.collection.clone(),
                    sync,
                    initialized: AtomicBool::new(false),
                };
            }
        };

        let db_name = cfg.database.clone();
        let collection_name = cfg.collection.clone();
        Self {
            rt,
            client,
            db_name,
            collection_name,
            sync,
            initialized: AtomicBool::new(false),
        }
    }

    fn ping_with_timeout(&self, timeout: Duration) -> Result<(), String> {
        let db = self.client.database(&self.db_name);
        self.rt.block_on(async {
            match tokio::time::timeout(timeout, db.run_command(doc! { "ping": 1 })).await {
                Ok(Ok(_)) => Ok(()),
                Ok(Err(e)) => Err(format!("{e}")),
                Err(_) => Err(format!(
                    "MongoDB ping timed out after {}ms",
                    timeout.as_millis()
                )),
            }
        })
    }

    fn ensure_initialized(&self) -> Result<(), String> {
        if self.initialized.load(Ordering::Acquire) {
            return Ok(());
        }
        self.init_db()?;
        self.initialized.store(true, Ordering::Release);
        Ok(())
    }

    fn init_db(&self) -> Result<(), String> {
        tinfo!("mongodb", "Connecting to MongoDB...");
        let ping_result = self.ping_with_timeout(INITIAL_PING_TIMEOUT);
        match ping_result {
            Ok(_) => {
                tinfo!("mongodb", "Connection established.");
                if self.sync.is_some() {
                    let collection = self.secure_collection();
                    let index = mongodb::IndexModel::builder()
                        .keys(doc! { "device_id": 1, "date": 1 })
                        .options(
                            mongodb::options::IndexOptions::builder()
                                .unique(true)
                                .build(),
                        )
                        .build();
                    let _ = self
                        .rt
                        .block_on(async { collection.create_index(index).await });
                    // One-time: rewrite legacy v1 (per-record PBKDF2) blobs to
                    // the cached-key v2 envelope, and seed `revision` for docs
                    // that predate it.
                    self.migrate_secure_blobs();
                    tinfo!("mongodb", "E2E secure collection initialized.");
                } else {
                    tinfo!("mongodb", "Database initialization complete.");
                }
                Ok(())
            }
            Err(e) => {
                twarn!("mongodb", "\n⚠ MongoDB connection failed:");
                twarn!("mongodb", "  {e}");
                twarn!("mongodb", "  \nPossible causes:");
                twarn!(
                    "mongodb",
                    "    • Network/firewall blocking Atlas (check your VPN/proxy)"
                );
                twarn!("mongodb", "    • IP not whitelisted in Atlas console");
                twarn!("mongodb", "    • Wrong credentials in config.json");
                twarn!(
                    "mongodb",
                    "  \nThe application will retry on each data save.\n"
                );
                Err(e)
            }
        }
    }

    fn raw_collection(&self) -> mongodb::Collection<Document> {
        self.client
            .database(&self.db_name)
            .collection(&self.collection_name)
    }

    fn secure_collection(&self) -> mongodb::Collection<SecureStat> {
        self.client
            .database(&self.db_name)
            .collection(&self.collection_name)
    }

    /// Per-day peak-summary companion collection (always plaintext).
    fn summary_collection(&self) -> mongodb::Collection<FlatSummary> {
        self.client
            .database(&self.db_name)
            .collection(&format!("{}_summary", self.collection_name))
    }

    /// Per-day, per-app companion collection (plaintext, non-secure mode only).
    fn app_stats_collection(&self) -> mongodb::Collection<AppStatDoc> {
        self.client
            .database(&self.db_name)
            .collection(&format!("{}_app", self.collection_name))
    }

    /// Delegate to the encrypted path when E2E sync is configured.
    fn secure_ops(&self) -> Option<SecureOps<'_>> {
        self.sync.as_ref().map(|sync| SecureOps {
            sync,
            client: &self.client,
            rt: &self.rt,
            db_name: &self.db_name,
            collection_name: &self.collection_name,
        })
    }

    /// One-time migration: rewrite legacy v1 (random-salt, per-record PBKDF2)
    /// and v2 blobs into v3 envelopes whose AAD binds each ciphertext to its
    /// collection, record kind, device_id and date; seed `revision` for docs
    /// that lack it. Runs once at init; idempotent.
    fn migrate_secure_blobs(&self) {
        let Some(sync) = self.sync.as_ref() else {
            return;
        };
        let meta = self
            .client
            .database(&self.db_name)
            .collection::<mongodb::bson::Document>(&format!("{}_meta", self.collection_name));
        let marker = "secure_v3_migrated";
        let already_done: bool = self.rt.block_on(async {
            meta.find_one(doc! { "_id": marker })
                .await
                .map(|o| o.is_some())
                .unwrap_or(false)
        });
        if already_done {
            return;
        }
        let collections = [
            (self.collection_name.clone(), "stats"),
            (format!("{}_app_secure", self.collection_name), "apps"),
        ];
        self.rt.block_on(async {
            let mut completed = true;
            for (collection_name, kind) in &collections {
                let col = self
                    .client
                    .database(&self.db_name)
                    .collection::<Document>(collection_name);
                let mut cursor = match col.find(doc! {}).await {
                    Ok(c) => c,
                    Err(e) => {
                        twarn!(
                            "mongodb",
                            "secure migration find failed for {}: {}",
                            collection_name,
                            e
                        );
                        completed = false;
                        continue;
                    }
                };
                let mut migrated = 0usize;
                loop {
                    let doc = match cursor.try_next().await {
                        Ok(Some(doc)) => doc,
                        Ok(None) => break,
                        Err(e) => {
                            // Migration is best-effort; stop loudly rather than
                            // silently treating a network error as EOF.
                            twarn!("mongodb", "secure migration cursor failed: {}", e);
                            completed = false;
                            break;
                        }
                    };
                    let blob = match doc.get_str("blob") {
                        Ok(blob) => blob.to_string(),
                        Err(_) => continue,
                    };
                    let revision = doc.get_i64("revision").unwrap_or(0);
                    let version = crypto::base64_decode_public(&blob)
                        .ok()
                        .and_then(|b| b.first().copied());
                    if version == Some(0x03) {
                        if revision == 0 {
                            if let Some(id) = doc.get("_id").cloned() {
                                if col
                                    .update_one(
                                        doc! { "_id": id },
                                        doc! { "$set": { "revision": 1i64 } },
                                    )
                                    .await
                                    .is_ok()
                                {
                                    migrated += 1;
                                }
                            }
                        }
                        continue;
                    }
                    let device_id = doc.get_str("device_id").unwrap_or("").to_string();
                    let date = doc.get_str("date").unwrap_or("").to_string();
                    // Decrypt with the legacy/v2 auto path, then re-encrypt v3.
                    let plaintext = match crypto::decrypt(&blob, &sync.passphrase) {
                        Ok(p) => p,
                        Err(e) => {
                            twarn!("mongodb", "skip migrate (decrypt failed): {}", e);
                            continue;
                        }
                    };
                    let aad = secure_blob_aad(
                        &self.collection_name,
                        kind,
                        &device_id,
                        &date,
                    );
                    let new_blob = match crypto::encrypt_v3_public(&plaintext, &sync.key, &aad) {
                        Ok(b) => b,
                        Err(e) => {
                            twarn!("mongodb", "skip migrate (encrypt failed): {}", e);
                            continue;
                        }
                    };
                    let Some(id) = doc.get("_id").cloned() else {
                        continue;
                    };
                    let rev = if revision == 0 { 1 } else { revision };
                    let update = doc! {
                        "$set": {
                            "blob": new_blob,
                            "revision": rev as i64,
                            "updated_at": now_secs(),
                        }
                    };
                    match col.update_one(doc! { "_id": id }, update).await {
                        Ok(_) => migrated += 1,
                        Err(e) => {
                            twarn!("mongodb", "secure migration update failed: {}", e);
                            completed = false;
                            break;
                        }
                    }
                }
                if migrated > 0 {
                    tinfo!(
                        "mongodb",
                        "Migrated {} legacy secure {} records to v3 (AAD-bound).",
                        migrated,
                        kind
                    );
                }
            }
            if completed {
                // Record completion so steady-state boots skip the scan.
                let _ = meta
                    .insert_one(doc! { "_id": marker, "migrated_at": now_secs() })
                    .await;
            }
        });
    }
}
impl DatabaseBackend for MongoBackend {
    fn backend_type(&self) -> BackendType {
        BackendType::MongoDb
    }

    fn ensure_ready(&self) -> Result<(), String> {
        self.ensure_initialized()
    }

    fn try_ping(&self) -> Result<(), String> {
        if !self.initialized.load(Ordering::Acquire) {
            return self.ensure_initialized();
        }
        self.ping_with_timeout(PROBE_PING_TIMEOUT)
    }

    fn read_day_rows(&self, dates: &[String]) -> Result<Vec<DayRow>, String> {
        if dates.is_empty() {
            return Ok(Vec::new());
        }
        if self.secure_ops().is_some() {
            let mut rows = Vec::with_capacity(dates.len());
            for date in dates {
                rows.push(DayRow {
                    date: date.clone(),
                    counts: self.get_stats_for_day(date)?,
                    peaks: self.get_daily_summary(date)?.unwrap_or((0, 0)),
                    apps: self.get_daily_app_stats_range(date, date)?,
                });
            }
            return Ok(rows);
        }
        let mut sorted = dates.to_vec();
        sorted.sort();
        let start = sorted.first().expect("non-empty dates").clone();
        let end = sorted.last().expect("non-empty dates").clone();
        // Three range queries total regardless of how many dirty dates exist.
        let counts_by_day = self.get_stats_by_day(&start, &end)?;
        let peaks_by_day: HashMap<String, (u64, u64)> = self
            .get_daily_summary_range(&start, &end)?
            .into_iter()
            .map(|(date, kps, cps)| (date, (kps, cps)))
            .collect();
        let apps_by_day = self.get_daily_app_stats_by_day(&start, &end)?;
        let mut rows = Vec::with_capacity(sorted.len());
        for date in sorted {
            rows.push(DayRow {
                counts: counts_by_day.get(&date).cloned().unwrap_or_default(),
                peaks: peaks_by_day.get(&date).copied().unwrap_or((0, 0)),
                apps: apps_by_day.get(&date).cloned().unwrap_or_default(),
                date,
            });
        }
        Ok(rows)
    }

    fn upsert_day_snapshots(&self, rows: &[DayRow]) -> Result<(), String> {
        if rows.is_empty() {
            return Ok(());
        }
        if self.secure_ops().is_some() {
            for row in rows {
                self.upsert_day_snapshot(
                    &row.date,
                    &row.counts,
                    row.peaks,
                    &row.apps,
                )?;
            }
            return Ok(());
        }
        let raw = self.raw_collection();
        let summary = self.summary_collection();
        let apps_col = self.app_stats_collection();
        self.rt.block_on(async {
            // Bounded concurrent waves: 3 waves total (counts, summaries,
            // apps) instead of 3 sequential round trips per dirty date.
            for chunk in rows.chunks(16) {
                let mut futures = Vec::with_capacity(chunk.len());
                for row in chunk {
                    let raw = raw.clone();
                    let date = row.date.clone();
                    let data = row.counts.clone();
                    futures.push(async move {
                        let mut stats = Document::new();
                        let mut any = false;
                        for (label, count) in &data {
                            if let Some(col) = label_to_column(label) {
                                stats.insert(col.into_owned(), *count as i64);
                                any = true;
                            }
                        }
                        if data.is_empty() || !any {
                            raw.delete_one(doc! { "_id": &date })
                                .await
                                .map(|_| ())
                                .map_err(|e| format!("delete day stats {date}: {e}"))
                        } else {
                            raw.replace_one(
                                doc! { "_id": &date },
                                doc! { "_id": &date, "stats": stats },
                            )
                            .upsert(true)
                            .await
                            .map(|_| ())
                            .map_err(|e| format!("upsert day stats {date}: {e}"))
                        }
                    });
                }
                futures::future::try_join_all(futures).await?;
            }
            for chunk in rows.chunks(16) {
                let mut futures = Vec::with_capacity(chunk.len());
                for row in chunk {
                    let summary = summary.clone();
                    let date = row.date.clone();
                    let (peak_kps, peak_cps) = row.peaks;
                    futures.push(async move {
                        summary
                            .update_one(
                                doc! { "date": &date },
                                doc! {
                                    "$max": {
                                        "peak_kps": peak_kps as i64,
                                        "peak_cps": peak_cps as i64,
                                    }
                                },
                            )
                            .upsert(true)
                            .await
                            .map(|_| ())
                            .map_err(|e| format!("upsert daily summary {date}: {e}"))
                    });
                }
                futures::future::try_join_all(futures).await?;
            }
            for chunk in rows.chunks(16) {
                let mut futures = Vec::with_capacity(chunk.len());
                for row in chunk {
                    let col = apps_col.clone();
                    let date = row.date.clone();
                    let documents: Vec<AppStatDoc> = row
                        .apps
                        .iter()
                        .map(|(app, (keys, clicks))| AppStatDoc {
                            date: row.date.clone(),
                            app: app.clone(),
                            keys: *keys,
                            clicks: *clicks,
                        })
                        .collect();
                    futures.push(async move {
                        col.delete_many(doc! { "date": &date })
                            .await
                            .map_err(|e| format!("delete app stats {date}: {e}"))?;
                        if !documents.is_empty() {
                            col.insert_many(documents)
                                .await
                                .map_err(|e| format!("insert app stats {date}: {e}"))?;
                        }
                        Ok::<(), String>(())
                    });
                }
                futures::future::try_join_all(futures).await?;
            }
            Ok::<(), String>(())
        })
    }

    fn get_stats_for_day(&self, date_str: &str) -> Result<HashMap<String, u64>, String> {
        if let Some(ops) = self.secure_ops() {
            return ops.get_stats_for_day(date_str);
        }
        let collection = self.raw_collection();
        self.rt.block_on(async {
            match collection
                .find_one(doc! { "_id": date_str })
                .await
                .map_err(|e| format!("query day stats: {e}"))?
            {
                Some(doc) => Ok(wide_doc_to_map(&doc)),
                None => Ok(HashMap::new()),
            }
        })
    }

    fn get_local_stats_for_day(&self, date_str: &str) -> Result<HashMap<String, u64>, String> {
        if let Some(ops) = self.secure_ops() {
            return ops.get_local_stats_for_day(date_str);
        }
        self.get_stats_for_day(date_str)
    }

    fn get_stats_for_range(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<HashMap<String, u64>, String> {
        if let Some(ops) = self.secure_ops() {
            return ops.get_stats_for_range(start_date, end_date);
        }
        let raw = self.raw_collection();
        let pipeline = vec![
            doc! { "$match": { "_id": { "$gte": start_date, "$lte": end_date } } },
            doc! { "$project": { "pairs": { "$objectToArray": "$stats" } } },
            doc! { "$unwind": "$pairs" },
            doc! { "$group": { "_id": "$pairs.k", "total": { "$sum": "$pairs.v" } } },
        ];
        self.rt.block_on(async {
            let t0 = Instant::now();
            let mut cursor = raw
                .aggregate(pipeline)
                .await
                .map_err(|e| format!("aggregate range: {e}"))?;
            let t1 = Instant::now();

            let mut aggregated = HashMap::new();
            let mut count = 0u64;
            let mut network_total = Duration::ZERO;
            let mut process_total = Duration::ZERO;
            loop {
                let fetch_start = Instant::now();
                let result = cursor
                    .try_next()
                    .await
                    .map_err(|e| format!("cursor: {e}"))?;
                network_total += fetch_start.elapsed();

                let Some(doc) = result else { break };
                count += 1;

                let proc_start = Instant::now();
                if let (Some(col), Some(value)) = (
                    doc.get_str("_id").ok(),
                    doc.get_i64("total").ok().map(|v| v as u64),
                ) {
                    if is_data_column(col) {
                        if let Some(label) = column_to_label(col) {
                            aggregated.insert(label, value);
                        }
                    }
                }
                process_total += proc_start.elapsed();
            }
            let t2 = Instant::now();

            tdebug!(
                "mongodb",
                "get_stats_for_range(start={}, end={}): \
                 aggregate(server)={:?}, iterate(network)={:?}, \
                 iterate(process)={:?} ({} docs), total={:?}",
                start_date,
                end_date,
                t1 - t0,
                network_total,
                process_total,
                count,
                t2 - t0,
            );
            Ok(aggregated)
        })
    }
    fn get_daily_totals(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<Vec<(String, u64)>, String> {
        if let Some(ops) = self.secure_ops() {
            return ops.get_daily_totals(start_date, end_date);
        }
        let raw = self.raw_collection();
        let pipeline = vec![
            doc! { "$match": { "_id": { "$gte": start_date, "$lte": end_date } } },
            doc! { "$project": { "pairs": { "$objectToArray": "$stats" } } },
            doc! { "$unwind": "$pairs" },
            doc! { "$group": { "_id": "$_id", "total": { "$sum": "$pairs.v" } } },
            doc! { "$sort": { "_id": 1 } },
        ];
        self.rt.block_on(async {
            let mut cursor = raw
                .aggregate(pipeline)
                .await
                .map_err(|e| format!("aggregate daily totals: {e}"))?;
            let mut out = Vec::new();
            while let Some(doc) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor: {e}"))?
            {
                if let (Some(date), Some(total)) = (
                    doc.get_str("_id").ok(),
                    doc.get_i64("total").ok().map(|v| v as u64),
                ) {
                    out.push((date.to_string(), total));
                }
            }
            Ok(out)
        })
    }

    fn get_stats_by_day(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<HashMap<String, HashMap<String, u64>>, String> {
        if let Some(ops) = self.secure_ops() {
            return ops.get_stats_by_day(start_date, end_date);
        }
        let raw = self.raw_collection();
        // One cursor over the whole range instead of the trait default's
        // per-date loop (an N+1 of round trips on every Hindsight report).
        self.rt.block_on(async {
            let mut cursor = raw
                .find(doc! { "_id": { "$gte": start_date, "$lte": end_date } })
                .await
                .map_err(|e| format!("query stats by day: {e}"))?;
            let mut out = HashMap::new();
            while let Some(doc) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor stats by day: {e}"))?
            {
                let Some(date) = doc
                    .get("_id")
                    .and_then(|v| v.as_str())
                    .map(String::from)
                else {
                    continue;
                };
                out.insert(date, wide_doc_to_map(&doc));
            }
            Ok(out)
        })
    }

    fn upsert_day_stats(&self, date_str: &str, data: &HashMap<String, u64>) -> Result<(), String> {
        if let Some(ops) = self.secure_ops() {
            return ops.upsert_day_stats(date_str, data);
        }
        let raw = self.raw_collection();
        let t0 = Instant::now();
        let key_count = data.len();
        let is_empty = data.is_empty();
        self.rt.block_on(async {
            if data.is_empty() {
                raw.delete_one(doc! { "_id": date_str })
                    .await
                    .map_err(|e| format!("delete day stats: {e}"))?;
            } else {
                let mut stats = Document::new();
                let mut any = false;
                for (label, count) in data.iter() {
                    if let Some(col) = label_to_column(label) {
                        stats.insert(col.into_owned(), *count as i64);
                        any = true;
                    }
                }
                if any {
                    raw.replace_one(
                        doc! { "_id": date_str },
                        doc! { "_id": date_str, "stats": stats },
                    )
                    .upsert(true)
                    .await
                    .map_err(|e| format!("upsert day stats: {e}"))?;
                } else {
                    raw.delete_one(doc! { "_id": date_str })
                        .await
                        .map_err(|e| format!("delete unmappable: {e}"))?;
                }
            }
            let t1 = Instant::now();
            tdebug!(
                "mongodb",
                "upsert_day_stats({}): {:?} ({} keys{})",
                date_str,
                t1 - t0,
                key_count,
                if is_empty { ", empty" } else { "" },
            );
            Ok(())
        })
    }

    fn merge_incremental_stats(
        &self,
        date_str: &str,
        data: &HashMap<String, u64>,
    ) -> Result<(), String> {
        if let Some(ops) = self.secure_ops() {
            return ops.merge_incremental_stats(date_str, data);
        }
        let raw = self.raw_collection();
        let t0 = Instant::now();
        let key_count = data.len();

        if data.is_empty() {
            tdebug!(
                "mongodb",
                "merge_incremental_stats({}): empty, nothing to do",
                date_str
            );
            return Ok(());
        }

        self.rt.block_on(async {
            let mut inc = Document::new();
            for (label, count) in data.iter() {
                if let Some(col) = label_to_column(label) {
                    inc.insert(format!("stats.{}", col), *count as i64);
                }
            }
            if inc.is_empty() {
                return Ok(());
            }
            raw.update_one(
                doc! { "_id": date_str },
                doc! { "$inc": inc },
            )
            .upsert(true)
            .await
            .map_err(|e| format!("merge inc stats: {e}"))?;
            let t1 = Instant::now();
            tdebug!(
                "mongodb",
                "merge_incremental_stats({}): update={:?} ({} keys)",
                date_str,
                t1 - t0,
                key_count,
            );
            Ok(())
        })
    }

    fn upsert_daily_summary(
        &self,
        date_str: &str,
        peak_kps: u64,
        peak_cps: u64,
    ) -> Result<(), String> {
        self.rt.block_on(async {
            let col = self.summary_collection();
            let filter = doc! { "date": date_str };
            // `$max` keeps the stored peak monotonic AND creates the fields on
            // insert when the filter misses. Adding `$set` on the same paths
            // makes MongoDB reject the update with ConflictingUpdateOperators
            // (code 40), so `$max` alone is both sufficient and correct.
            let update = doc! {
                "$max": {
                    "peak_kps": peak_kps as i64,
                    "peak_cps": peak_cps as i64,
                }
            };
            col.update_one(filter, update)
                .upsert(true)
                .await
                .map_err(|e| format!("upsert daily summary: {e}"))?;
            Ok(())
        })
    }

    fn replace_daily_summary(
        &self,
        date_str: &str,
        peak_kps: u64,
        peak_cps: u64,
    ) -> Result<(), String> {
        self.rt.block_on(async {
            let col = self.summary_collection();
            let filter = doc! { "date": date_str };
            let update = doc! {
                "$set": {
                    "peak_kps": peak_kps as i64,
                    "peak_cps": peak_cps as i64,
                }
            };
            col.update_one(filter, update)
                .upsert(true)
                .await
                .map_err(|e| format!("replace daily summary: {e}"))?;
            Ok(())
        })
    }

    fn get_daily_summary(&self, date_str: &str) -> Result<Option<(u64, u64)>, String> {
        self.rt.block_on(async {
            let col = self.summary_collection();
            let filter = doc! { "date": date_str };
            match col.find_one(filter).await {
                Ok(Some(doc)) => Ok(Some((doc.peak_kps, doc.peak_cps))),
                Ok(None) => Ok(None),
                Err(e) => Err(format!("get daily summary: {e}")),
            }
        })
    }

    fn get_daily_summary_range(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<Vec<(String, u64, u64)>, String> {
        self.rt.block_on(async {
            let col = self.summary_collection();
            let filter = doc! { "date": { "$gte": start_date, "$lte": end_date } };
            let mut cursor = col
                .find(filter)
                .sort(doc! { "date": 1i32 })
                .await
                .map_err(|e| format!("summary range find: {e}"))?;
            let mut out = Vec::new();
            while let Some(doc) = cursor
                .try_next()
                .await
                .map_err(|e| format!("summary range cursor: {e}"))?
            {
                out.push((doc.date, doc.peak_kps, doc.peak_cps));
            }
            Ok(out)
        })
    }

    fn upsert_daily_app_stats(
        &self,
        date_str: &str,
        app_stats: &HashMap<String, (u64, u64)>,
    ) -> Result<(), String> {
        if let Some(ops) = self.secure_ops() {
            return ops.upsert_daily_app_stats(date_str, app_stats);
        }
        // The map is the full-day cumulative; replace (not add) it.
        let col = self.app_stats_collection();
        self.rt.block_on(async {
            if app_stats.is_empty() {
                col.delete_many(doc! { "date": date_str })
                    .await
                    .map_err(|e| format!("delete app stats: {e}"))?;
                return Ok(());
            }
            let documents: Vec<AppStatDoc> = app_stats
                .iter()
                .map(|(app, (keys, clicks))| AppStatDoc {
                    date: date_str.to_string(),
                    app: app.clone(),
                    keys: *keys,
                    clicks: *clicks,
                })
                .collect();
            // A mixed DeleteManyModel+InsertOneModel bulk_write requires
            // MongoDB 8.0+; on older servers it fails with "the bulk write
            // feature is only supported on MongoDB 8.0+". delete_many +
            // insert_many keeps this path portable across server versions.
            col.delete_many(doc! { "date": date_str })
                .await
                .map_err(|e| format!("delete app stats: {e}"))?;
            if !documents.is_empty() {
                col.insert_many(documents)
                    .await
                    .map_err(|e| format!("insert app stats: {e}"))?;
            }
            Ok::<(), String>(())
        })
    }

    fn get_daily_app_stats_range(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<HashMap<String, (u64, u64)>, String> {
        if let Some(ops) = self.secure_ops() {
            return ops.get_daily_app_stats_range(start_date, end_date);
        }
        let col = self.app_stats_collection();
        let pipeline = vec![
            doc! { "$match": { "date": { "$gte": start_date, "$lte": end_date } } },
            doc! { "$group": { "_id": "$app", "keys": { "$sum": "$keys" }, "clicks": { "$sum": "$clicks" } } },
        ];
        self.rt.block_on(async {
            let mut cursor = col
                .aggregate(pipeline)
                .await
                .map_err(|e| format!("aggregate app stats: {e}"))?;
            let mut out = HashMap::new();
            // A cursor error is NOT end-of-stream: returning a partial map as
            // Ok would silently under-report the top-apps ranking. Propagate.
            while let Some(doc) = cursor
                .try_next()
                .await
                .map_err(|e| format!("aggregate app stats cursor: {e}"))?
            {
                if let (Some(app), Some(keys), Some(clicks)) = (
                    doc.get_str("_id").ok().map(String::from),
                    doc.get_i64("keys").ok().map(|v| v as u64),
                    doc.get_i64("clicks").ok().map(|v| v as u64),
                ) {
                    out.insert(app, (keys, clicks));
                }
            }
            Ok(out)
        })
    }

    fn get_local_daily_app_stats(
        &self,
        date_str: &str,
    ) -> Result<HashMap<String, (u64, u64)>, String> {
        if let Some(ops) = self.secure_ops() {
            return ops.get_local_daily_app_stats(date_str);
        }
        self.get_daily_app_stats_range(date_str, date_str)
    }

    fn import_daily_app_stats(
        &self,
        date_str: &str,
        app_stats: &HashMap<String, (u64, u64)>,
        mode: ImportMode,
    ) -> Result<(), String> {
        if let Some(ops) = self.secure_ops() {
            return ops.import_daily_app_stats(date_str, app_stats, mode);
        }
        match mode {
            ImportMode::Overwrite => self.upsert_daily_app_stats(date_str, app_stats),
            ImportMode::Merge => {
                let mut merged = self.get_daily_app_stats_range(date_str, date_str)?;
                checked_merge_app_stats(&mut merged, app_stats, date_str)?;
                self.upsert_daily_app_stats(date_str, &merged)
            }
        }
    }

    fn get_daily_app_stats_by_day(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<HashMap<String, HashMap<String, (u64, u64)>>, String> {
        if let Some(ops) = self.secure_ops() {
            return ops.get_daily_app_stats_by_day(start_date, end_date);
        }
        let col = self.app_stats_collection();
        // One cursor over the range instead of the trait default's per-date
        // loop (an N+1 of round trips on every Hindsight report).
        self.rt.block_on(async {
            let mut cursor = col
                .find(doc! { "date": { "$gte": start_date, "$lte": end_date } })
                .await
                .map_err(|e| format!("query app stats by day: {e}"))?;
            let mut out: HashMap<String, HashMap<String, (u64, u64)>> = HashMap::new();
            while let Some(doc) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor app stats by day: {e}"))?
            {
                let entry = out.entry(doc.date.clone()).or_default();
                let e = entry.entry(doc.app.clone()).or_insert((0, 0));
                e.0 += doc.keys;
                e.1 += doc.clicks;
            }
            Ok(out)
        })
    }

    fn export_to_json(
        &self,
        format: &str,
        start_date: Option<&str>,
        end_date: Option<&str>,
        progress: &ExportProgress,
    ) -> Result<String, String> {
        if let Some(ops) = self.secure_ops() {
            return ops.export_to_json(format, start_date, end_date, progress);
        }
        let raw = self.raw_collection();

        let mut filter = doc! {};
        if let (Some(s), Some(e)) = (start_date, end_date) {
            filter = doc! { "_id": { "$gte": s, "$lte": e } };
        }

        self.rt.block_on(async {
            let total = raw
                .count_documents(filter.clone())
                .await
                .map_err(|e| format!("count: {e}"))?;
            progress.set_total(total);

            let mut cursor = raw
                .find(filter)
                .sort(doc! { "_id": 1i32 })
                .await
                .map_err(|e| format!("query export: {e}"))?;

            let mut out = String::with_capacity((total as usize).saturating_mul(80));
            let exported_at = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();

            out.push('{');
            write_json_str(&mut out, "backend");
            out.push_str(":\"mongodb\",");
            write_json_str(&mut out, "exported_at");
            out.push(':');
            write_json_str(&mut out, &exported_at);
            out.push_str(",\"records\":");

            let processed = match format {
                "flat" => {
                    out.push('[');
                    let mut first = true;
                    let mut current = 0u64;
                    let mut last_pct = -1i32;
                    while let Some(doc) = cursor
                        .try_next()
                        .await
                        .map_err(|e| format!("cursor: {e}"))?
                    {
                        current += 1;
                        let _pct = update_export_progress(progress, current, total, &mut last_pct);
                        let date = doc.get_str("_id").unwrap_or("").to_string();
                        if let Ok(stats) = doc.get_document("stats") {
                            for (col, val) in stats.iter() {
                                let cnt = val.as_i64().unwrap_or(0);
                                if cnt <= 0 {
                                    continue;
                                }
                                let Some(label) = column_to_label(col) else {
                                    continue;
                                };
                                if first {
                                    first = false;
                                } else {
                                    out.push(',');
                                }
                                out.push_str("{\"date\":");
                                write_json_str(&mut out, &date);
                                out.push_str(",\"key\":");
                                write_json_str(&mut out, &label);
                                out.push_str(",\"count\":");
                                out.push_str(&cnt.to_string());
                                out.push('}');
                            }
                        }
                    }
                    out.push(']');
                    current
                }
                _ => {
                    out.push('{');
                    let mut first_date = true;
                    let mut current = 0u64;
                    let mut last_pct = -1i32;
                    while let Some(doc) = cursor
                        .try_next()
                        .await
                        .map_err(|e| format!("cursor: {e}"))?
                    {
                        current += 1;
                        let _pct = update_export_progress(progress, current, total, &mut last_pct);
                        let date = doc.get_str("_id").unwrap_or("").to_string();
                        if !first_date {
                            out.push(',');
                        }
                        first_date = false;
                        write_json_str(&mut out, &date);
                        out.push_str(":{");
                        let mut first_key = true;
                        if let Ok(stats) = doc.get_document("stats") {
                            for (col, val) in stats.iter() {
                                let cnt = val.as_i64().unwrap_or(0);
                                if cnt <= 0 {
                                    continue;
                                }
                                let Some(label) = column_to_label(col) else {
                                    continue;
                                };
                                if first_key {
                                    first_key = false;
                                } else {
                                    out.push(',');
                                }
                                write_json_str(&mut out, &label);
                                out.push(':');
                                out.push_str(&cnt.to_string());
                            }
                        }
                        out.push('}');
                    }
                    out.push('}');
                    current
                }
            };
            tdebug!(
                "mongodb",
                "export cursor exhausted: processed={}, expected={}",
                processed,
                total
            );
            out.push('}');
            Ok(out)
        })
    }
    fn import_from_json(&mut self, json_str: &str, mode: ImportMode) -> Result<(), String> {
        if let Some(ops) = self.secure_ops() {
            return ops.import_from_json(json_str, mode);
        }
        let value: serde_json::Value =
            serde_json::from_str(json_str).map_err(|e| format!("parse json: {e}"))?;
        let records_map = parse_import_records(&value)?;
        if records_map.is_empty() {
            twarn!("mongodb", "Import JSON contains 0 records, skipping.");
            return Ok(());
        }

        let total = records_map.len();
        let raw = self.raw_collection();
        let existing_map = if mode == ImportMode::Merge {
            let dates: Vec<String> = records_map.keys().cloned().collect();
            self.rt.block_on(async {
                let filter = doc! { "_id": { "$in": &dates } };
                let mut existing: HashMap<String, HashMap<String, u64>> = HashMap::new();
                let mut cursor = raw
                    .find(filter)
                    .await
                    .map_err(|e| format!("query for merge: {e}"))?;
                while let Some(d) = cursor
                    .try_next()
                    .await
                    .map_err(|e| format!("cursor: {e}"))?
                {
                    if let Some(date) = d.get_str("_id").ok().map(String::from) {
                        existing.insert(date, wide_doc_to_map(&d));
                    }
                }
                Ok::<_, String>(existing)
            })?
        } else {
            HashMap::new()
        };

        // Build and validate every document BEFORE touching the collection.
        // The old delete_many-then-insert flow permanently lost existing days
        // when a later overflow check or insert failed; per-date upserts are
        // atomic and make retries idempotent.
        let docs = build_plaintext_import_docs(&records_map, existing_map, mode)?;
        self.rt.block_on(async {
            for (date, document) in docs {
                raw.replace_one(doc! { "_id": &date }, document)
                    .upsert(true)
                    .await
                    .map_err(|e| format!("replace imported day {date}: {e}"))?;
            }
            Ok::<(), String>(())
        })?;

        tinfo!(
            "mongodb",
            "Imported {} date records from JSON (mode: {:?}).",
            total,
            mode
        );
        Ok(())
    }

    fn get_dates(&self) -> Result<Vec<String>, String> {
        if let Some(ops) = self.secure_ops() {
            return ops.get_dates();
        }
        let raw = self.raw_collection();
        let dates = self.rt.block_on(async {
            let cursor = raw
                .distinct("_id", doc! {})
                .await
                .map_err(|e| format!("distinct dates: {e}"))?;
            let mut out: Vec<String> = cursor
                .into_iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect();
            out.sort();
            Ok::<Vec<String>, String>(out)
        })?;
        Ok(dates)
    }

    fn clear_all(&self) -> Result<(), String> {
        if let Some(ops) = self.secure_ops() {
            return ops.clear_all();
        }
        let raw = self.raw_collection();
        let summary = self.summary_collection();
        let apps = self.app_stats_collection();
        self.rt.block_on(async {
            // Clear main + companion collections; leaving stale peak/app docs
            // would desync reports after a fallback-to-primary failover.
            raw.delete_many(doc! {})
                .await
                .map_err(|e| format!("clear all: {e}"))?;
            summary
                .delete_many(doc! {})
                .await
                .map_err(|e| format!("clear summary: {e}"))?;
            apps.delete_many(doc! {})
                .await
                .map_err(|e| format!("clear app stats: {e}"))?;
            Ok::<(), String>(())
        })?;
        Ok(())
    }
}

impl<'a> SecureOps<'a> {
    fn secure_collection(&self) -> mongodb::Collection<SecureStat> {
        self.client
            .database(self.db_name)
            .collection(self.collection_name)
    }

    fn secure_app_collection(&self) -> mongodb::Collection<SecureAppStat> {
        self.client
            .database(self.db_name)
            .collection(&format!("{}_app_secure", self.collection_name))
    }

    fn summary_collection(&self) -> mongodb::Collection<FlatSummary> {
        self.client
            .database(self.db_name)
            .collection(&format!("{}_summary", self.collection_name))
    }

    fn encrypt_map_for(
        &self,
        device_id: &str,
        date: &str,
        data: &HashMap<String, u64>,
    ) -> Result<String, String> {
        let json = serde_json::to_string(data).map_err(|e| format!("serialize day: {e}"))?;
        let aad = secure_blob_aad(self.collection_name, "stats", device_id, date);
        crypto::encrypt_v3_public(json.as_bytes(), &self.sync.key, &aad)
    }

    fn decrypt_blob_for(
        &self,
        blob: &str,
        device_id: &str,
        date: &str,
    ) -> Result<HashMap<String, u64>, String> {
        let aad = secure_blob_aad(self.collection_name, "stats", device_id, date);
        let bytes = decrypt_secure_blob(blob, &self.sync.key, &aad)?;
        serde_json::from_slice(&bytes).map_err(|e| format!("parse decrypted day: {e}"))
    }

    fn encrypt_app_map_for(
        &self,
        device_id: &str,
        date: &str,
        data: &HashMap<String, (u64, u64)>,
    ) -> Result<String, String> {
        let json = serde_json::to_string(data).map_err(|e| format!("serialize app day: {e}"))?;
        let aad = secure_blob_aad(self.collection_name, "apps", device_id, date);
        crypto::encrypt_v3_public(json.as_bytes(), &self.sync.key, &aad)
    }

    fn decrypt_app_blob_for(
        &self,
        blob: &str,
        device_id: &str,
        date: &str,
    ) -> Result<HashMap<String, (u64, u64)>, String> {
        let aad = secure_blob_aad(self.collection_name, "apps", device_id, date);
        let bytes = decrypt_secure_blob(blob, &self.sync.key, &aad)?;
        serde_json::from_slice(&bytes).map_err(|e| format!("parse decrypted app day: {e}"))
    }

    fn secure_collection_raw(&self) -> mongodb::Collection<Document> {
        self.client.database(self.db_name).collection(self.collection_name)
    }

    fn secure_app_collection_raw(&self) -> mongodb::Collection<Document> {
        self.client
            .database(self.db_name)
            .collection(&format!("{}_app_secure", self.collection_name))
    }

    /// Read this device's own snapshot for `date_str` (never other devices').
    fn get_local_stats_for_day(&self, date_str: &str) -> Result<HashMap<String, u64>, String> {
        let col = self.secure_collection();
        let device_id = self.sync.device_id.clone();
        let doc = self.rt.block_on(async {
            col.find_one(doc! { "device_id": &device_id, "date": date_str })
                .await
                .map_err(|e| format!("query local secure day: {e}"))
        })?;
        match doc {
            Some(d) => self.decrypt_blob_for(&d.blob, &d.device_id, &d.date),
            None => Ok(HashMap::new()),
        }
    }

    /// Read this device's own per-app snapshot for `date_str`.
    fn get_local_daily_app_stats(
        &self,
        date_str: &str,
    ) -> Result<HashMap<String, (u64, u64)>, String> {
        let col = self.secure_app_collection();
        let device_id = self.sync.device_id.clone();
        let doc = self.rt.block_on(async {
            col.find_one(doc! { "device_id": &device_id, "date": date_str })
                .await
                .map_err(|e| format!("query local secure app stats: {e}"))
        })?;
        match doc {
            Some(d) => self.decrypt_app_blob_for(&d.blob, &d.device_id, &d.date),
            None => Ok(HashMap::new()),
        }
    }

    /// Logical-day app-stats import: Overwrite replaces every device's app
    /// snapshot for the date with this device's copy; Merge adds to this
    /// device's snapshot (so the aggregate grows by the incoming values).
    fn import_daily_app_stats(
        &self,
        date_str: &str,
        app_stats: &HashMap<String, (u64, u64)>,
        mode: ImportMode,
    ) -> Result<(), String> {
        let device_id = self.sync.device_id.clone();
        let col = self.secure_app_collection_raw();
        match mode {
            ImportMode::Overwrite => {
                if app_stats.is_empty() {
                    self.rt.block_on(async {
                        col.delete_many(doc! { "date": date_str })
                            .await
                            .map_err(|e| format!("delete overwritten app stats: {e}"))?;
                        Ok::<(), String>(())
                    })?;
                } else {
                    let blob = self.encrypt_app_map_for(&device_id, date_str, app_stats)?;
                    self.rt.block_on(async {
                        upsert_secure_doc(&col, &device_id, date_str, &blob).await?;
                        col.delete_many(doc! {
                            "date": date_str,
                            "device_id": { "$ne": &device_id },
                        })
                        .await
                        .map_err(|e| format!("delete other devices' app stats: {e}"))?;
                        Ok::<(), String>(())
                    })?;
                }
            }
            ImportMode::Merge => {
                let existing = self.rt.block_on(async {
                    self.secure_app_collection()
                        .find_one(doc! { "device_id": &device_id, "date": date_str })
                        .await
                        .map_err(|e| format!("find local secure app stats: {e}"))
                })?;
                let mut merged = match existing {
                    Some(d) => self.decrypt_app_blob_for(&d.blob, &d.device_id, &d.date)?,
                    None => HashMap::new(),
                };
                checked_merge_app_stats(&mut merged, app_stats, date_str)?;
                let blob = self.encrypt_app_map_for(&device_id, date_str, &merged)?;
                self.rt.block_on(async {
                    upsert_secure_doc(&col, &device_id, date_str, &blob).await?;
                    Ok::<(), String>(())
                })?;
            }
        }
        Ok(())
    }

    fn get_stats_by_day(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<HashMap<String, HashMap<String, u64>>, String> {
        let col = self.secure_collection();
        self.rt.block_on(async {
            let mut cursor = col
                .find(doc! { "date": { "$gte": start_date, "$lte": end_date } })
                .await
                .map_err(|e| format!("query secure stats by day: {e}"))?;
            // One document per (device, date): sum each device's snapshot into
            // the day's map, mirroring get_stats_for_day_secure per day.
            let mut out: HashMap<String, HashMap<String, u64>> = HashMap::new();
            while let Some(d) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor secure stats by day: {e}"))?
            {
                let map = self.decrypt_blob_for(&d.blob, &d.device_id, &d.date)?;
                let entry = out.entry(d.date.clone()).or_default();
                for (k, v) in map {
                    *entry.entry(k).or_insert(0) += v;
                }
            }
            Ok(out)
        })
    }

    fn get_daily_app_stats_by_day(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<HashMap<String, HashMap<String, (u64, u64)>>, String> {
        let col = self.secure_app_collection();
        self.rt.block_on(async {
            let mut cursor = col
                .find(doc! { "date": { "$gte": start_date, "$lte": end_date } })
                .await
                .map_err(|e| format!("query secure app stats by day: {e}"))?;
            // One document per (device, date): sum each device's snapshot into
            // the day's per-app map, mirroring get_daily_app_stats_range_secure.
            let mut out: HashMap<String, HashMap<String, (u64, u64)>> = HashMap::new();
            while let Some(d) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor secure app stats by day: {e}"))?
            {
                let map = self.decrypt_app_blob_for(&d.blob, &d.device_id, &d.date)?;
                let entry = out.entry(d.date.clone()).or_default();
                for (app, (keys, clicks)) in map {
                    let e = entry.entry(app).or_insert((0, 0));
                    e.0 += keys;
                    e.1 += clicks;
                }
            }
            Ok(out)
        })
    }

    fn get_stats_for_day(&self, date_str: &str) -> Result<HashMap<String, u64>, String> {
        // Stream the cursor: a day can have one document per device, and we
        // must not hold all encrypted blobs + decrypted maps in memory at once.
        let col = self.secure_collection();
        self.rt.block_on(async {
            let mut cursor = col
                .find(doc! { "date": date_str })
                .await
                .map_err(|e| format!("query secure day: {e}"))?;
            let mut out = HashMap::new();
            while let Some(d) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor secure day: {e}"))?
            {
                let map = self.decrypt_blob_for(&d.blob, &d.device_id, &d.date)?;
                for (k, v) in map {
                    *out.entry(k).or_insert(0) += v;
                }
            }
            Ok(out)
        })
    }

    fn get_stats_for_range(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<HashMap<String, u64>, String> {
        let col = self.secure_collection();
        self.rt.block_on(async {
            let mut cursor = col
                .find(doc! { "date": { "$gte": start_date, "$lte": end_date } })
                .await
                .map_err(|e| format!("query secure range: {e}"))?;
            let mut out = HashMap::new();
            while let Some(d) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor secure range: {e}"))?
            {
                let map = self.decrypt_blob_for(&d.blob, &d.device_id, &d.date)?;
                for (k, v) in map {
                    *out.entry(k).or_insert(0) += v;
                }
            }
            Ok(out)
        })
    }

    fn get_daily_totals(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<Vec<(String, u64)>, String> {
        let col = self.secure_collection();
        self.rt.block_on(async {
            let mut cursor = col
                .find(doc! { "date": { "$gte": start_date, "$lte": end_date } })
                .await
                .map_err(|e| format!("query secure totals: {e}"))?;
            // Per-date total = sum of that day's counts across all device snapshots.
            // Streaming keeps memory bounded to the number of distinct dates.
            let mut totals: HashMap<String, u64> = HashMap::new();
            while let Some(d) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor secure totals: {e}"))?
            {
                let map = self.decrypt_blob_for(&d.blob, &d.device_id, &d.date)?;
                let day_total: u64 = map.values().sum();
                *totals.entry(d.date.clone()).or_insert(0) += day_total;
            }
            let mut out: Vec<(String, u64)> = totals.into_iter().collect();
            out.sort_by(|a, b| a.0.cmp(&b.0));
            Ok(out)
        })
    }

    fn upsert_day_stats(
        &self,
        date_str: &str,
        data: &HashMap<String, u64>,
    ) -> Result<(), String> {
        let device_id = self.sync.device_id.clone();
        let blob = self.encrypt_map_for(&device_id, date_str, data)?;
        let col = self.secure_collection();
        self.rt.block_on(async {
            // Monotonic revision: every accepted write increments it, so the
            // stored revision always reflects how many writes landed. It does
            // NOT reject concurrent multi-device writes (last-write-wins still
            // applies); its purpose is to keep the counter ordered, not to
            // serialize writers.
            let filter = doc! {
                "device_id": &device_id,
                "date": date_str,
                "$or": [
                    { "revision": { "$exists": false } },
                    { "revision": { "$lt": i64::MAX } },
                ],
            };
            let update = doc! {
                "$set": {
                    "device_id": &device_id,
                    "date": date_str,
                    "blob": blob,
                    "updated_at": now_secs(),
                },
                "$inc": { "revision": 1i64 },
            };
            col.update_one(filter, update)
                .upsert(true)
                .await
                .map_err(|e| format!("upsert secure day: {e}"))?;
            Ok::<(), String>(())
        })?;
        Ok(())
    }

    fn merge_incremental_stats(
        &self,
        date_str: &str,
        data: &HashMap<String, u64>,
    ) -> Result<(), String> {
        let device_id = self.sync.device_id.clone();
        let col = self.secure_collection();
        // Read this device's existing snapshot for the day, merge, re-encrypt.
        let existing: Option<SecureStat> = self.rt.block_on(async {
            col.find_one(doc! { "device_id": &device_id, "date": date_str })
                .await
                .map_err(|e| format!("find secure day: {e}"))
        })?;
        let mut merged = match existing {
            Some(d) => self.decrypt_blob_for(&d.blob, &d.device_id, &d.date)?,
            None => HashMap::new(),
        };
        for (k, v) in data {
            *merged.entry(k.clone()).or_insert(0) += *v;
        }
        let blob = self.encrypt_map_for(&device_id, date_str, &merged)?;
        self.rt.block_on(async {
            let filter = doc! {
                "device_id": &device_id,
                "date": date_str,
                "$or": [
                    { "revision": { "$exists": false } },
                    { "revision": { "$lt": i64::MAX } },
                ],
            };
            let update = doc! {
                "$set": {
                    "device_id": &device_id,
                    "date": date_str,
                    "blob": blob,
                    "updated_at": now_secs(),
                },
                "$inc": { "revision": 1i64 },
            };
            col.update_one(filter, update)
                .upsert(true)
                .await
                .map_err(|e| format!("merge secure day: {e}"))?;
            Ok::<(), String>(())
        })?;
        Ok(())
    }

    fn upsert_daily_app_stats(
        &self,
        date_str: &str,
        app_stats: &HashMap<String, (u64, u64)>,
    ) -> Result<(), String> {
        let device_id = self.sync.device_id.clone();
        let blob = self.encrypt_app_map_for(&device_id, date_str, app_stats)?;
        let col = self.secure_app_collection();
        self.rt.block_on(async {
            // Same monotonic-revision guard as the per-key secure upsert: it
            // keeps the counter ordered, but does not serialize writers.
            let filter = doc! {
                "device_id": &device_id,
                "date": date_str,
                "$or": [
                    { "revision": { "$exists": false } },
                    { "revision": { "$lt": i64::MAX } },
                ],
            };
            let update = doc! {
                "$set": {
                    "device_id": &device_id,
                    "date": date_str,
                    "blob": blob,
                    "updated_at": now_secs(),
                },
                "$inc": { "revision": 1i64 },
            };
            col.update_one(filter, update)
                .upsert(true)
                .await
                .map_err(|e| format!("upsert secure app stats: {e}"))?;
            Ok::<(), String>(())
        })?;
        Ok(())
    }

    fn get_daily_app_stats_range(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<HashMap<String, (u64, u64)>, String> {
        let col = self.secure_app_collection();
        self.rt.block_on(async {
            let mut cursor = col
                .find(doc! { "date": { "$gte": start_date, "$lte": end_date } })
                .await
                .map_err(|e| format!("query secure app range: {e}"))?;
            // Sum per-app (keys, clicks) across all device-day snapshots,
            // streaming the cursor to keep memory bounded.
            let mut out = HashMap::new();
            while let Some(d) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor secure app range: {e}"))?
            {
                let map = self.decrypt_app_blob_for(&d.blob, &d.device_id, &d.date)?;
                for (app, (keys, clicks)) in map {
                    let entry = out.entry(app).or_insert((0u64, 0u64));
                    entry.0 += keys;
                    entry.1 += clicks;
                }
            }
            Ok(out)
        })
    }

    fn export_to_json(
        &self,
        format: &str,
        start_date: Option<&str>,
        end_date: Option<&str>,
        progress: &ExportProgress,
    ) -> Result<String, String> {
        let col = self.secure_collection();
        let mut filter = doc! {};
        if let (Some(s), Some(e)) = (start_date, end_date) {
            filter = doc! { "date": { "$gte": s, "$lte": e } };
        }
        // Count first so progress has a total, then stream the cursor
        // straight into the per-date merge: materializing every encrypted
        // document (Vec<SecureStat>) would hold the whole collection twice.
        let total: u64 = self.rt.block_on(async {
            col.count_documents(filter.clone())
                .await
                .map_err(|e| format!("count secure export: {e}"))
        })?;
        progress.set_total(total);
        let exported_at = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();
        let mut out = String::with_capacity(total.saturating_mul(200) as usize);
        out.push('{');
        write_json_str(&mut out, "backend");
        out.push_str(":\"mongodb-secure\",");
        write_json_str(&mut out, "exported_at");
        out.push(':');
        write_json_str(&mut out, &exported_at);
        out.push_str(",\"records\":");

        // Secure mode stores one document per (device, date). Merge every
        // device's snapshot per date BEFORE emitting: writing one object per
        // document would produce duplicate JSON keys for a day seen by
        // multiple devices (parsers keep the last, silently dropping the
        // others), and flat records would repeat the same (date, key).
        let mut by_date: BTreeMap<String, HashMap<String, u64>> = BTreeMap::new();
        let mut current = 0u64;
        self.rt.block_on(async {
            let mut cursor = col
                .find(filter)
                .await
                .map_err(|e| format!("query secure export: {e}"))?;
            while let Some(d) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor secure export: {e}"))?
            {
                let map = self.decrypt_blob_for(&d.blob, &d.device_id, &d.date)?;
                current += 1;
                progress.update_current(current);
                let entry = by_date.entry(d.date.clone()).or_default();
                for (k, v) in map {
                    *entry.entry(k).or_insert(0) += v;
                }
            }
            Ok::<(), String>(())
        })?;

        if format == "flat" {
            out.push('[');
            let mut first = true;
            for (date, map) in &by_date {
                for (k, v) in map {
                    if first {
                        first = false;
                    } else {
                        out.push(',');
                    }
                    out.push_str("{\"date\":");
                    write_json_str(&mut out, date);
                    out.push_str(",\"key\":");
                    write_json_str(&mut out, k);
                    out.push_str(",\"count\":");
                    out.push_str(&v.to_string());
                    out.push('}');
                }
            }
            out.push(']');
        } else {
            // Nested format: { "YYYY-MM-DD": { "key": count, ... }, ... }
            out.push('{');
            let mut first_date = true;
            for (date, map) in &by_date {
                if first_date {
                    first_date = false;
                } else {
                    out.push(',');
                }
                write_json_str(&mut out, date);
                out.push_str(":{");
                let mut first_key = true;
                for (k, v) in map {
                    if first_key {
                        first_key = false;
                    } else {
                        out.push(',');
                    }
                    write_json_str(&mut out, k);
                    out.push(':');
                    out.push_str(&v.to_string());
                }
                out.push('}');
            }
            out.push('}');
        }
        out.push('}');
        Ok(out)
    }

    fn import_from_json(&self, json_str: &str, mode: ImportMode) -> Result<(), String> {
        let value: serde_json::Value =
            serde_json::from_str(json_str).map_err(|e| format!("parse json: {e}"))?;
        let records_map = parse_import_records(&value)?;
        if records_map.is_empty() {
            twarn!("mongodb", "Import JSON contains 0 records, skipping.");
            return Ok(());
        }
        let device_id = self.sync.device_id.clone();
        let col_raw = self.secure_collection_raw();

        // Import semantics are logical-day based: reads/reports aggregate
        // every device's snapshot for a date, so imports must leave that
        // aggregate equal to the imported values (Overwrite) or equal to the
        // previous aggregate plus the incoming values (Merge).
        match mode {
            ImportMode::Overwrite => {
                // Encrypt everything before mutating any document so a
                // serialization/encryption failure cannot leave a partial day.
                let mut encrypted: Vec<(&str, Option<String>)> =
                    Vec::with_capacity(records_map.len());
                for (date, incoming) in &records_map {
                    let blob = if incoming.is_empty() {
                        None
                    } else {
                        Some(self.encrypt_map_for(&device_id, date, incoming)?)
                    };
                    encrypted.push((date.as_str(), blob));
                }
                self.rt.block_on(async {
                    for (date, blob) in encrypted {
                        match blob {
                            Some(blob) => {
                                // Write this device's snapshot first, then drop
                                // every other device's document for the date.
                                // A crash in between can only leave extra
                                // counts, and retrying Overwrite converges.
                                upsert_secure_doc(&col_raw, &device_id, date, &blob).await?;
                                col_raw
                                    .delete_many(doc! {
                                        "date": date,
                                        "device_id": { "$ne": &device_id },
                                    })
                                    .await
                                    .map_err(|e| {
                                        format!("delete other devices for {date}: {e}")
                                    })?;
                            }
                            None => {
                                col_raw
                                    .delete_many(doc! { "date": date })
                                    .await
                                    .map_err(|e| format!("delete overwritten day {date}: {e}"))?;
                            }
                        }
                    }
                    Ok::<(), String>(())
                })?;
            }
            ImportMode::Merge => {
                // Merge into this device's own snapshot: the logical-day
                // aggregate then grows by the incoming values exactly once.
                // Validate and encrypt every date before writing any of them.
                let col = self.secure_collection();
                let dates: Vec<&str> = records_map.keys().map(String::as_str).collect();
                let existing_map: HashMap<String, SecureStat> = self.rt.block_on(async {
                    let mut cursor = col
                        .find(doc! {
                            "device_id": &device_id,
                            "date": { "$in": &dates },
                        })
                        .await
                        .map_err(|e| format!("find secure import days: {e}"))?;
                    let mut map = HashMap::new();
                    while let Some(d) = cursor
                        .try_next()
                        .await
                        .map_err(|e| format!("cursor secure import days: {e}"))?
                    {
                        map.insert(d.date.clone(), d);
                    }
                    Ok::<_, String>(map)
                })?;
                let mut to_write: Vec<(&str, String)> = Vec::with_capacity(records_map.len());
                for (date, incoming) in &records_map {
                    if incoming.is_empty() {
                        continue;
                    }
                    let mut merged = match existing_map.get(date) {
                        Some(d) => self.decrypt_blob_for(&d.blob, &d.device_id, &d.date)?,
                        None => HashMap::new(),
                    };
                    checked_merge_counts(&mut merged, incoming, date)?;
                    to_write.push((
                        date.as_str(),
                        self.encrypt_map_for(&device_id, date, &merged)?,
                    ));
                }
                // Sequential upserts instead of one bulk_write: older MongoDB
                // servers reject bulk_write, and per-date upserts are the same
                // operation one at a time.
                self.rt.block_on(async {
                    for (date, blob) in to_write {
                        upsert_secure_doc(&col_raw, &device_id, date, &blob).await?;
                    }
                    Ok::<(), String>(())
                })?;
            }
        }
        tinfo!(
            "mongodb",
            "Secure-imported {} date records (mode: {:?}).",
            records_map.len(),
            mode
        );
        Ok(())
    }

    fn get_dates(&self) -> Result<Vec<String>, String> {
        let col = self.secure_collection();
        let dates: Vec<String> = self.rt.block_on(async {
            let mut cursor = col
                .distinct("date", doc! {})
                .await
                .map_err(|e| format!("distinct secure dates: {e}"))?
                .into_iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect::<Vec<_>>();
            cursor.sort();
            Ok::<Vec<String>, String>(cursor)
        })?;
        Ok(dates)
    }

    fn clear_all(&self) -> Result<(), String> {
        let col = self.secure_collection();
        let apps = self.secure_app_collection();
        // The plain summary collection is written in secure mode too
        // (`upsert_daily_summary` has no sync-mode branch), so it must be
        // cleared as well — leftover peaks would survive a failover.
        let summary = self.summary_collection();
        self.rt.block_on(async {
            col.delete_many(doc! {})
                .await
                .map_err(|e| format!("clear secure all: {e}"))?;
            apps.delete_many(doc! {})
                .await
                .map_err(|e| format!("clear secure app stats: {e}"))?;
            summary
                .delete_many(doc! {})
                .await
                .map_err(|e| format!("clear secure summary: {e}"))?;
            Ok::<(), String>(())
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod import_validation_tests {
    //! Offline validation tests: MongoBackend::new does not need a live server;
    //! import_from_json validates JSON before touching the collection.
    use super::*;
    use crate::config::MongoConfig;

    fn cfg() -> MongoConfig {
        MongoConfig {
            database: "input_validation_test".into(),
            hosts: Some(vec!["127.0.0.1:1".into()]),
            server_selection_timeout_ms: 50,
            ..MongoConfig::default()
        }
    }

    #[test]
    fn plaintext_import_rejects_invalid_nested_and_flat_counts() {
        let mut backend = MongoBackend::new(&cfg(), None);
        for json in [
            r#"{"records":{"2024-01-01":{"a":-1}}}"#,
            r#"{"records":{"2024-01-01":{"a":9223372036854775808}}}"#,
            r#"{"records":{"2024-1-1":{"a":1}}}"#,
        ] {
            assert!(backend.import_from_json(json, ImportMode::Overwrite).is_err(), "{json}");
        }
        let flat = format!(
            r#"{{"records":[{{"date":"2024-01-01","key":"a","count":{}}}]}}"#,
            i64::MAX as u64 + 1
        );
        assert!(backend.import_from_json(&flat, ImportMode::Overwrite).is_err());
    }

    #[test]
    fn plaintext_import_plan_validates_merge_before_any_write() {
        let mut incoming = HashMap::new();
        incoming.insert(
            "2024-01-01".to_string(),
            HashMap::from([("a".to_string(), i64::MAX as u64)]),
        );
        let existing = HashMap::from([(
            "2024-01-01".to_string(),
            HashMap::from([("a".to_string(), 10u64)]),
        )]);
        assert!(
            build_plaintext_import_docs(&incoming, existing.clone(), ImportMode::Merge).is_err(),
            "overflow must fail before any document mutation"
        );

        // Overwrite replaces exactly and ignores the stored value.
        let docs =
            build_plaintext_import_docs(&incoming, existing.clone(), ImportMode::Overwrite)
                .unwrap();
        assert_eq!(docs.len(), 1);
        assert_eq!(
            wide_doc_to_map(&docs[0].1).get("a"),
            Some(&(i64::MAX as u64))
        );

        // Merge adds incoming counts to existing labels and keeps the rest.
        let mut small = HashMap::new();
        small.insert(
            "2024-01-01".to_string(),
            HashMap::from([("b".to_string(), 3u64)]),
        );
        let docs = build_plaintext_import_docs(&small, existing, ImportMode::Merge).unwrap();
        let map = wide_doc_to_map(&docs[0].1);
        assert_eq!(map.get("a"), Some(&10));
        assert_eq!(map.get("b"), Some(&3));
    }

    #[test]
    fn import_records_parser_supports_nested_and_flat_exports() {
        let nested: serde_json::Value =
            serde_json::from_str(r#"{"records":{"2024-01-01":{"a":2,"b":3}}}"#).unwrap();
        let map = parse_import_records(&nested).unwrap();
        assert_eq!(map["2024-01-01"]["a"], 2);
        assert_eq!(map["2024-01-01"]["b"], 3);

        let flat: serde_json::Value = serde_json::from_str(
            r#"{"records":[{"date":"2024-01-02","key":"a","count":4}]}"#,
        )
        .unwrap();
        let map = parse_import_records(&flat).unwrap();
        assert_eq!(map["2024-01-02"]["a"], 4);

        let bad_date: serde_json::Value =
            serde_json::from_str(r#"{"records":{"2024-1-1":{"a":1}}}"#).unwrap();
        assert!(parse_import_records(&bad_date).is_err());
        let missing_records = serde_json::json!({});
        assert!(parse_import_records(&missing_records).is_err());
    }
}

#[cfg(test)]
mod integration_tests {
    //! Live-server tests for the MongoDB backend. Skipped unless
    //! MONGO_TEST_URI is set (e.g. a locally started mongod):
    //!   MONGO_TEST_URI=mongodb://127.0.0.1:27017 cargo test --lib mongo_integration -- --ignored
    //! Validates the by-day query overrides and the secure-mode export
    //! aggregation against a real server, including the multi-device case
    //! (one document per device per date) that unit tests cannot cover.
    use super::*;
    use crate::config::MongoConfig;

    fn live_uri() -> Option<String> {
        match std::env::var("MONGO_TEST_URI") {
            Ok(u) if !u.is_empty() => Some(u),
            _ => None,
        }
    }

    fn cfg(database: &str, device_id: Option<&str>, passphrase: Option<&str>) -> MongoConfig {
        // Derive the host from the same URI the test was gated on, so a
        // remote MONGO_TEST_URI works too.
        let host = live_uri()
            .and_then(|u| {
                u.strip_prefix("mongodb://")
                    .and_then(|rest| rest.split('/').next())
                    .filter(|h| !h.is_empty())
                    .map(|h| h.to_string())
            })
            .unwrap_or_else(|| "127.0.0.1:27017".to_string());
        MongoConfig {
            database: database.to_string(),
            hosts: Some(vec![host]),
            ssl: false,
            server_selection_timeout_ms: 2000,
            sync: match (device_id, passphrase) {
                (Some(d), Some(p)) => Some(flowdesk_common::config::MongoSyncConfig {
                    passphrase: Some(p.to_string()),
                    device_id: Some(d.to_string()),
                }),
                _ => None,
            },
            ..MongoConfig::default()
        }
    }

    #[test]
    #[ignore = "needs a live MongoDB server (set MONGO_TEST_URI)"]
    fn plaintext_by_day_queries_and_export_roundtrip() {
        let Some(_uri) = live_uri() else {
            eprintln!("MONGO_TEST_URI not set; skipping");
            return;
        };
        let db_name = format!("input_it_plain_{}", std::process::id());
        let mut backend = MongoBackend::new(&cfg(&db_name, None, None), None);
        let day1: HashMap<String, u64> =
            HashMap::from([("a".to_string(), 10), ("b".to_string(), 5)]);
        let day2: HashMap<String, u64> = HashMap::from([("a".to_string(), 3)]);
        backend.upsert_day_stats("2026-12-01", &day1).unwrap();
        backend.upsert_day_stats("2026-12-02", &day2).unwrap();

        // One query over the whole range (trait override), not per-date.
        let by_day = DatabaseBackend::get_stats_by_day(&backend, "2026-12-01", "2026-12-02").unwrap();
        assert_eq!(by_day.get("2026-12-01").and_then(|m| m.get("a")), Some(&10));
        assert_eq!(by_day.get("2026-12-01").and_then(|m| m.get("b")), Some(&5));
        assert_eq!(by_day.get("2026-12-02").and_then(|m| m.get("a")), Some(&3));

        let apps: HashMap<String, (u64, u64)> = HashMap::from([
            ("code.exe".to_string(), (10, 2)),
            ("explorer.exe".to_string(), (0, 3)),
        ]);
        backend
            .upsert_daily_app_stats("2026-12-01", &apps)
            .unwrap();
        let apps_by_day = DatabaseBackend::get_daily_app_stats_by_day(&backend, "2026-12-01", "2026-12-02").unwrap();
        assert_eq!(
            apps_by_day.get("2026-12-01").and_then(|m| m.get("code.exe")),
            Some(&(10, 2))
        );
        assert_eq!(
            apps_by_day.get("2026-12-01").and_then(|m| m.get("explorer.exe")),
            Some(&(0, 3))
        );
        assert!(apps_by_day.get("2026-12-02").is_none());

        let progress = ExportProgress::with_sink(None);
        let nested = backend.export_to_json("nested", None, None, &progress).unwrap();
        let value: serde_json::Value = serde_json::from_str(&nested).unwrap();
        let records = value["records"].as_object().unwrap();
        assert_eq!(records.get("2026-12-01").and_then(|d| d["a"].as_u64()), Some(10));
        assert_eq!(records.get("2026-12-01").and_then(|d| d["b"].as_u64()), Some(5));
        assert_eq!(records.get("2026-12-02").and_then(|d| d["a"].as_u64()), Some(3));

        // Flat export + overwrite import round trip.
        let flat = backend.export_to_json("flat", None, None, &ExportProgress::with_sink(None)).unwrap();
        let flat_value: serde_json::Value = serde_json::from_str(&flat).unwrap();
        let entries = flat_value["records"].as_array().unwrap();
        assert_eq!(entries.len(), 3, "one flat record per (date, key)");
        let mut pairs: Vec<(String, String)> = entries
            .iter()
            .map(|e| {
                (
                    e["date"].as_str().unwrap().to_string(),
                    e["key"].as_str().unwrap().to_string(),
                )
            })
            .collect();
        pairs.sort();
        let unique = {
            let mut s: Vec<(String, String)> = pairs.clone();
            s.dedup();
            s.len()
        };
        assert_eq!(unique, 3, "flat export must not repeat (date, key)");
        backend
            .import_from_json(&nested, ImportMode::Overwrite)
            .unwrap();
        let reread = DatabaseBackend::get_stats_for_day(&backend, "2026-12-01").unwrap();
        assert_eq!(reread.get("a"), Some(&10));
        assert_eq!(reread.get("b"), Some(&5));
    }

    #[test]
    #[ignore = "needs a live MongoDB server (set MONGO_TEST_URI)"]
    fn secure_multi_device_by_day_sums_and_export_has_no_duplicate_dates() {
        let Some(_uri) = live_uri() else {
            eprintln!("MONGO_TEST_URI not set; skipping");
            return;
        };
        let db_name = format!("input_it_secure_{}", std::process::id());
        let backend_a = MongoBackend::new(&cfg(&db_name, Some("dev-a"), Some("test-passphrase")), None);
        // Secure mode silently falls back to plaintext when the platform
        // crypto is unavailable; multi-device per-date documents then do not
        // exist, so there is nothing to validate here. Skip loudly instead
        // of asserting plaintext semantics under a secure-mode name.
        if backend_a.sync.is_none() {
            eprintln!(
                "E2E crypto unavailable on this machine (CNG PBKDF2 failure?); secure multi-device test skipped"
            );
            return;
        }
        // A second device writes to the SAME collection: secure mode stores
        // one document per (device, date).
        let backend_b = MongoBackend::new(&cfg(&db_name, Some("dev-b"), Some("test-passphrase")), None);

        backend_a
            .upsert_day_stats("2026-12-03", &HashMap::from([("a".to_string(), 7)]))
            .unwrap();
        backend_b
            .upsert_day_stats(
                "2026-12-03",
                &HashMap::from([("a".to_string(), 5), ("c".to_string(), 2)]),
            )
            .unwrap();

        // By-day must sum every device's snapshot for the day.
        let by_day = DatabaseBackend::get_stats_by_day(&backend_a, "2026-12-03", "2026-12-03").unwrap();
        assert_eq!(by_day.get("2026-12-03").and_then(|m| m.get("a")), Some(&12));
        assert_eq!(by_day.get("2026-12-03").and_then(|m| m.get("c")), Some(&2));

        // Nested export: one merged object per date, never duplicate keys.
        let progress = ExportProgress::with_sink(None);
        let nested = backend_a.export_to_json("nested", None, None, &progress).unwrap();
        let value: serde_json::Value = serde_json::from_str(&nested).unwrap();
        let records = value["records"].as_object().unwrap();
        assert_eq!(
            records.get("2026-12-03").and_then(|d| d["a"].as_u64()),
            Some(12),
            "devices must be summed before export"
        );
        assert_eq!(records.len(), 1, "one key per date, not one per device");
        assert_eq!(
            records.get("2026-12-03").and_then(|d| d["c"].as_u64()),
            Some(2)
        );

        // Flat export: no repeated (date, key) pairs across devices.
        let flat = backend_a.export_to_json("flat", None, None, &ExportProgress::with_sink(None)).unwrap();
        let flat_value: serde_json::Value = serde_json::from_str(&flat).unwrap();
        let entries = flat_value["records"].as_array().unwrap();
        assert_eq!(entries.len(), 2, "a:12 + c:2, one entry each");
        let mut pairs: Vec<(String, String)> = entries
            .iter()
            .map(|e| {
                (
                    e["date"].as_str().unwrap().to_string(),
                    e["key"].as_str().unwrap().to_string(),
                )
            })
            .collect();
        pairs.sort();
        assert_eq!(pairs.len(), {
            let mut s: Vec<(String, String)> = pairs.clone();
            s.dedup();
            s.len()
        });

        // Local-device reads isolate each device's own snapshot: this is the
        // base a full-day flush writes back, so it must never include the
        // other device's counts (otherwise B's next save bakes A's 7 into B's
        // doc and the aggregate inflates to 19).
        let local_a = DatabaseBackend::get_local_stats_for_day(&backend_a, "2026-12-03").unwrap();
        assert_eq!(local_a.get("a"), Some(&7));
        assert_eq!(local_a.get("c"), None);
        let local_b = DatabaseBackend::get_local_stats_for_day(&backend_b, "2026-12-03").unwrap();
        assert_eq!(local_b.get("a"), Some(&5));
        assert_eq!(local_b.get("c"), Some(&2));

        // B's next full-day save (base = its own snapshot) and a simulated
        // restart must not change the aggregate: 7 + 5 stays 12.
        backend_b.upsert_day_stats("2026-12-03", &local_b).unwrap();
        let reread = DatabaseBackend::get_stats_for_day(&backend_a, "2026-12-03").unwrap();
        assert_eq!(reread.get("a"), Some(&12));
        assert_eq!(reread.get("c"), Some(&2));
        let backend_b_restarted =
            MongoBackend::new(&cfg(&db_name, Some("dev-b"), Some("test-passphrase")), None);
        assert_eq!(
            DatabaseBackend::get_local_stats_for_day(&backend_b_restarted, "2026-12-03")
                .unwrap()
                .get("a"),
            Some(&5)
        );

        // Per-app totals follow the same local/aggregate split.
        backend_a
            .upsert_daily_app_stats(
                "2026-12-03",
                &HashMap::from([("code.exe".to_string(), (7u64, 1u64))]),
            )
            .unwrap();
        backend_b
            .upsert_daily_app_stats(
                "2026-12-03",
                &HashMap::from([
                    ("code.exe".to_string(), (5u64, 2u64)),
                    ("browser.exe".to_string(), (1u64, 0u64)),
                ]),
            )
            .unwrap();
        let local_apps_b =
            DatabaseBackend::get_local_daily_app_stats(&backend_b, "2026-12-03").unwrap();
        assert_eq!(local_apps_b.get("code.exe"), Some(&(5, 2)));
        assert_eq!(local_apps_b.get("browser.exe"), Some(&(1, 0)));
        let all_apps =
            DatabaseBackend::get_daily_app_stats_range(&backend_a, "2026-12-03", "2026-12-03")
                .unwrap();
        assert_eq!(all_apps.get("code.exe"), Some(&(12, 3)));
        assert_eq!(all_apps.get("browser.exe"), Some(&(1, 0)));

        // Overwrite import replaces the LOGICAL day in an existing collection:
        // aggregate stays 12 / 2 (not 7+5+12 = 24), and retrying is idempotent.
        let mut backend_c =
            MongoBackend::new(&cfg(&db_name, Some("dev-c"), Some("test-passphrase")), None);
        backend_c
            .import_from_json(&nested, ImportMode::Overwrite)
            .unwrap();
        let reread = DatabaseBackend::get_stats_for_day(&backend_c, "2026-12-03").unwrap();
        assert_eq!(reread.get("a"), Some(&12));
        assert_eq!(reread.get("c"), Some(&2));
        backend_c
            .import_from_json(&nested, ImportMode::Overwrite)
            .unwrap();
        let reread = DatabaseBackend::get_stats_for_day(&backend_c, "2026-12-03").unwrap();
        assert_eq!(reread.get("a"), Some(&12));
        assert_eq!(reread.get("c"), Some(&2));

        // Overwrite app stats replaces the logical day too.
        backend_c
            .import_daily_app_stats("2026-12-03", &all_apps, ImportMode::Overwrite)
            .unwrap();
        let all_apps =
            DatabaseBackend::get_daily_app_stats_range(&backend_a, "2026-12-03", "2026-12-03")
                .unwrap();
        assert_eq!(all_apps.get("code.exe"), Some(&(12, 3)));
        assert_eq!(all_apps.get("browser.exe"), Some(&(1, 0)));

        // Importing the same export into a fresh collection yields the same
        // aggregate day for both nested and flat formats.
        let fresh_db = format!("{db_name}_fresh");
        let mut fresh =
            MongoBackend::new(&cfg(&fresh_db, Some("dev-fresh"), Some("test-passphrase")), None);
        fresh
            .import_from_json(&nested, ImportMode::Overwrite)
            .unwrap();
        let fresh_read = DatabaseBackend::get_stats_for_day(&fresh, "2026-12-03").unwrap();
        assert_eq!(fresh_read.get("a"), Some(&12));
        assert_eq!(fresh_read.get("c"), Some(&2));

        let flat_db = format!("{db_name}_flat");
        let mut flat_backend =
            MongoBackend::new(&cfg(&flat_db, Some("dev-flat"), Some("test-passphrase")), None);
        flat_backend
            .import_from_json(&flat, ImportMode::Overwrite)
            .unwrap();
        let flat_read = DatabaseBackend::get_stats_for_day(&flat_backend, "2026-12-03").unwrap();
        assert_eq!(flat_read.get("a"), Some(&12));
        assert_eq!(flat_read.get("c"), Some(&2));
    }
}
