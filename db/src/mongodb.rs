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
    #[serde(rename = "_id", skip_serializing_if = "Option::is_none")]
    id: Option<mongodb::bson::oid::ObjectId>,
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
    /// Idempotency keys of Merge imports already folded into `blob`.
    #[serde(default)]
    applied_ops: Vec<String>,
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

/// Local cache file for the per-vault PBKDF2 salt inside the data directory.
const VAULT_SALT_FILE: &str = ".vault_salt";
/// `{collection}_meta` document id that shares the vault salt across devices.
const VAULT_SALT_META_ID: &str = "vault_salt";
/// One-time marker: legacy v2 blobs were rewritten to v3 (AAD-bound).
const SECURE_V3_MARKER: &str = "secure_v3_migrated";
/// One-time marker: legacy blobs were rewritten to v4 vault-key envelopes.
const SECURE_V4_MARKER: &str = "secure_v4_migrated";

/// Shared per-vault salt + KDF iteration count, stored in
/// `{collection}_meta` and cached locally in `.vault_salt`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct VaultSalt {
    salt: [u8; 16],
    iterations: u32,
}

/// Vault key material: the random per-vault salt, its iteration count and the
/// derived AES-256 key. Derived ONCE during `init_db` and reused via the v4
/// envelope for every record.
#[derive(Debug, Clone, Copy)]
struct VaultKey {
    salt: [u8; 16],
    iterations: u32,
    key: [u8; 32],
}

/// Resolved end-to-end encryption + device identity for the secure backup mode.
struct SyncState {
    passphrase: String,
    device_id: String,
    /// Vault salt + key derived ONCE from `passphrase` + the random per-vault
    /// salt. Filled in `init_db`; all records reuse it via the v4 envelope.
    vault: OnceLock<VaultKey>,
    /// Legacy fixed-salt key (v2/v3), derived lazily only for migration or
    /// reading pre-v4 blobs.
    legacy_key: OnceLock<[u8; 32]>,
    /// Local `.vault_salt` cache/fallback path (when a data dir is known).
    vault_salt_path: Option<PathBuf>,
    /// Set once the v3 AAD migration has completed (marker read or written).
    /// From then on legacy v2 blobs are refused instead of silently accepted.
    v3_only: AtomicBool,
    /// Set once the v4 vault-key migration has completed (marker read or
    /// written). From then on legacy v2/v3 blobs are refused.
    v4_only: AtomicBool,
}

fn encode_vault_salt(salt: &[u8; 16]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(salt.len() * 2);
    for &byte in salt {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn decode_vault_salt(text: &str) -> Option<[u8; 16]> {
    let text = text.trim();
    if text.len() != 32 {
        return None;
    }
    let mut salt = [0u8; 16];
    for (index, chunk) in text.as_bytes().chunks_exact(2).enumerate() {
        let hi = (chunk[0] as char).to_digit(16)?;
        let lo = (chunk[1] as char).to_digit(16)?;
        salt[index] = ((hi << 4) | lo) as u8;
    }
    Some(salt)
}

fn parse_local_vault_salt(text: &str) -> Option<VaultSalt> {
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let salt = decode_vault_salt(lines.next()?)?;
    let iterations = match lines.next() {
        Some(line) => line.parse::<u32>().ok()?,
        None => crypto::DEFAULT_V4_ITERATIONS,
    };
    if !crypto::is_valid_v4_iterations(iterations) {
        return None;
    }
    Some(VaultSalt { salt, iterations })
}

fn parse_meta_vault_salt(doc: &Document) -> Option<VaultSalt> {
    let salt = decode_vault_salt(doc.get_str("salt").ok()?)?;
    let iterations = match doc.get("iterations") {
        Some(value) => {
            let raw = value.as_i64().or_else(|| value.as_i32().map(i64::from))?;
            u32::try_from(raw).ok()?
        }
        None => crypto::DEFAULT_V4_ITERATIONS,
    };
    if !crypto::is_valid_v4_iterations(iterations) {
        return None;
    }
    Some(VaultSalt { salt, iterations })
}

/// Pick the authoritative vault salt: the shared meta document wins; a local
/// `.vault_salt` cache is used as fallback and published to meta; if neither
/// exists, generate a fresh random salt. The bool is `true` when the chosen
/// salt must be written to `{collection}_meta`.
fn choose_vault_salt(
    meta: Option<VaultSalt>,
    local: Option<VaultSalt>,
) -> Result<(VaultSalt, bool), String> {
    match (meta, local) {
        (Some(meta), _) => Ok((meta, false)),
        (None, Some(local)) => Ok((local, true)),
        (None, None) => {
            let salt = crypto::generate_salt()
                .map_err(|e| format!("generate E2E vault salt failed: {e}"))?;
            Ok((
                VaultSalt {
                    salt,
                    iterations: crypto::DEFAULT_V4_ITERATIONS,
                },
                true,
            ))
        }
    }
}

impl SyncState {
    fn legacy_key(&self) -> Result<[u8; 32], String> {
        if let Some(key) = self.legacy_key.get() {
            return Ok(*key);
        }
        let key = crypto::derive_key_v2(&self.passphrase)?;
        let _ = self.legacy_key.set(key);
        Ok(key)
    }

    fn vault_key(&self) -> Result<VaultKey, String> {
        self.vault
            .get()
            .copied()
            .ok_or_else(|| "E2E vault key not initialized".to_string())
    }

    fn encrypt_for(&self, plaintext: &[u8], aad: &[u8]) -> Result<String, String> {
        let vault = self.vault_key()?;
        crypto::encrypt_v4_with_key(plaintext, &vault.key, &vault.salt, vault.iterations, aad)
    }

    fn read_local_vault_salt(&self) -> Option<VaultSalt> {
        let path = self.vault_salt_path.as_ref()?;
        let text = std::fs::read_to_string(path).ok()?;
        parse_local_vault_salt(&text)
    }

    /// Derive the v4 vault key once (cached in `OnceLock`) and cache the chosen
    /// salt locally for offline/fallback resolution.
    fn install_vault_key(&self, chosen: VaultSalt) -> Result<VaultKey, String> {
        if let Some(existing) = self.vault.get() {
            return Ok(*existing);
        }
        let key = crypto::derive_key_v4(&self.passphrase, &chosen.salt, chosen.iterations)
            .map_err(|e| format!("derive E2E vault key failed: {e}"))?;
        if let Some(path) = self.vault_salt_path.as_ref() {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let content = format!(
                "{}\n{}\n",
                encode_vault_salt(&chosen.salt),
                chosen.iterations
            );
            if let Err(e) = std::fs::write(path, content) {
                twarn!(
                    "mongodb",
                    "failed to persist vault salt {}: {}",
                    path.display(),
                    e
                );
            }
        }
        let material = VaultKey {
            salt: chosen.salt,
            iterations: chosen.iterations,
            key,
        };
        let _ = self.vault.set(material);
        Ok(material)
    }
}

pub struct MongoBackend {
    rt: Runtime,
    client: mongodb::Client,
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

/// Build the date-range filter for exports. Single-sided ranges must still
/// filter: the previous both-some check silently exported the whole database
/// when only `start` or only `end` was provided.
fn export_date_filter(field: &str, start_date: Option<&str>, end_date: Option<&str>) -> Document {
    let mut range = Document::new();
    if let Some(start) = start_date {
        range.insert("$gte", start);
    }
    if let Some(end) = end_date {
        range.insert("$lte", end);
    }
    if range.is_empty() {
        return Document::new();
    }
    let mut filter = Document::new();
    filter.insert(field, range);
    filter
}

/// Index specifications required by the backend: `(collection, keys, unique)`.
/// Pure data so offline tests can assert every collection and uniqueness flag.
fn required_index_specs(collection_name: &str, secure: bool) -> Vec<(String, Document, bool)> {
    let mut specs = vec![
        (
            format!("{}_summary", collection_name),
            doc! { "date": 1 },
            true,
        ),
        (
            format!("{}_app", collection_name),
            doc! { "date": 1, "app": 1 },
            true,
        ),
        (
            format!("{}_app_secure", collection_name),
            doc! { "device_id": 1, "date": 1 },
            true,
        ),
        (
            format!("{}_app_secure", collection_name),
            doc! { "date": 1 },
            false,
        ),
    ];
    if secure {
        specs.push((
            collection_name.to_string(),
            doc! { "device_id": 1, "date": 1 },
            true,
        ));
        specs.push((collection_name.to_string(), doc! { "date": 1 }, false));
    }
    specs
}

/// Merge duplicate summary rows (same `date`, different `_id`) by per-component
/// maximum before creating the unique date index. Returns the surviving rows
/// that had duplicates (with their merged values) to update, and the duplicate
/// ids to delete.
fn merge_duplicate_summary_rows(
    entries: Vec<(ObjectId, String, u64, u64)>,
) -> (Vec<(ObjectId, u64, u64)>, Vec<ObjectId>) {
    let mut order: Vec<String> = Vec::new();
    let mut merged: HashMap<String, (ObjectId, u64, u64)> = HashMap::new();
    let mut duplicate_dates: HashSet<String> = HashSet::new();
    let mut duplicates: Vec<ObjectId> = Vec::new();
    for (id, date, kps, cps) in entries {
        match merged.get_mut(&date) {
            Some((_, kept_kps, kept_cps)) => {
                *kept_kps = (*kept_kps).max(kps);
                *kept_cps = (*kept_cps).max(cps);
                duplicate_dates.insert(date.clone());
                duplicates.push(id);
            }
            None => {
                order.push(date.clone());
                merged.insert(date, (id, kps, cps));
            }
        }
    }
    let mut updated = Vec::with_capacity(duplicate_dates.len());
    for date in order {
        if let Some((id, kps, cps)) = merged.remove(&date) {
            if duplicate_dates.contains(&date) {
                updated.push((id, kps, cps));
            }
        }
    }
    (updated, duplicates)
}

/// Update document that replaces a day's peak summary (no MAX), used by
/// full-day batch sync/compensation so a lowered peak is preserved.
fn summary_replace_update(peaks: (u64, u64)) -> Document {
    doc! {
        "$set": {
            "peak_kps": peaks.0 as i64,
            "peak_cps": peaks.1 as i64,
        }
    }
}

/// Envelope version byte (first decoded byte), or `None` when not base64.
fn blob_version(blob: &str) -> Option<u8> {
    crypto::base64_decode_public(blob)
        .ok()
        .and_then(|b| b.first().copied())
}

/// Decrypt a legacy v1/v2/v3 blob with the legacy/derived keys and re-encrypt
/// it as a v4 envelope sealed with the vault key and bound to `aad`. Extracted
/// so the migration can be tested offline.
fn migrate_legacy_blob(
    blob: &str,
    passphrase: &str,
    legacy_key: &[u8; 32],
    vault: &VaultKey,
    aad: &[u8],
) -> Result<String, String> {
    let plaintext = match blob_version(blob) {
        Some(0x03) => match crypto::decrypt_v3_public(blob, legacy_key, aad) {
            Ok(plaintext) => plaintext,
            Err(e) => crypto::decrypt(blob, passphrase).map_err(|legacy| {
                format!("v3 decrypt failed ({e}); legacy decrypt failed ({legacy})")
            })?,
        },
        Some(0x02) => match crypto::decrypt_v2_public(blob, legacy_key) {
            Ok(plaintext) => plaintext,
            Err(e) => crypto::decrypt(blob, passphrase).map_err(|legacy| {
                format!("v2 decrypt failed ({e}); legacy decrypt failed ({legacy})")
            })?,
        },
        _ => crypto::decrypt(blob, passphrase)?,
    };
    crypto::encrypt_v4_with_key(
        &plaintext,
        &vault.key,
        &vault.salt,
        vault.iterations,
        aad,
    )
}

/// A migration may only record its completion marker when every collection
/// was scanned and no record failed migration.
fn should_write_migration_marker(completed: bool, failures: usize) -> bool {
    completed && failures == 0
}

/// Validate that a document returned for a local read belongs to the expected
/// device and date before decrypting it with the expected AAD context.
fn validate_local_secure_doc(
    expected_device: &str,
    expected_date: &str,
    actual_device: &str,
    actual_date: &str,
) -> Result<(), String> {
    if actual_device != expected_device || actual_date != expected_date {
        return Err(format!(
            "secure document context mismatch: expected ({}, {}), got ({}, {})",
            expected_device, expected_date, actual_device, actual_date
        ));
    }
    Ok(())
}

/// Validate and de-duplicate a document returned for an aggregate read.
/// Out-of-range dates are rejected; duplicate `(device_id, date)` documents
/// return `Ok(false)` so the caller skips them instead of double counting.
fn accept_secure_agg_doc(
    seen: &mut HashSet<(String, String)>,
    start: Option<&str>,
    end: Option<&str>,
    device_id: &str,
    date: &str,
) -> Result<bool, String> {
    if device_id.is_empty() || date.is_empty() {
        return Err("secure document missing device_id or date".to_string());
    }
    if start.is_some_and(|s| date < s) || end.is_some_and(|e| date > e) {
        return Err(format!(
            "secure document date '{}' outside requested range",
            date
        ));
    }
    Ok(seen.insert((device_id.to_string(), date.to_string())))
}

/// Encode an app map for the plaintext `applied_ops` marker document.
fn encode_app_entries(apps: &HashMap<String, (u64, u64)>) -> Vec<mongodb::bson::Bson> {
    let mut entries: Vec<(&String, &(u64, u64))> = apps.iter().collect();
    entries.sort_by(|a, b| a.0.cmp(b.0));
    entries
        .into_iter()
        .map(|(app, &(keys, clicks))| {
            mongodb::bson::Bson::Document(doc! {
                "app": app,
                "keys": keys as i64,
                "clicks": clicks as i64,
            })
        })
        .collect()
}

/// Decode an app map stored in a plaintext `applied_ops` marker document.
fn decode_app_entries(entries: &[mongodb::bson::Bson]) -> HashMap<String, (u64, u64)> {
    let mut out = HashMap::new();
    for entry in entries {
        let Some(doc) = entry.as_document() else {
            continue;
        };
        let Some(app) = doc.get_str("app").ok() else {
            continue;
        };
        let keys = doc.get_i64("keys").unwrap_or(0).max(0) as u64;
        let clicks = doc.get_i64("clicks").unwrap_or(0).max(0) as u64;
        out.insert(app.to_string(), (keys, clicks));
    }
    out
}

/// Decrypt a secure document blob: v4 envelopes are sealed with the cached
/// vault key and bind the AAD context, while legacy v3 (AAD-bound, fixed-salt)
/// and v2 blobs still decrypt under the legacy key until the migration
/// completed. Once the v3/v4 markers exist, legacy blobs are refused loudly.
fn decrypt_secure_blob(blob: &str, sync: &SyncState, aad: &[u8]) -> Result<Vec<u8>, String> {
    match blob_version(blob) {
        Some(0x04) => {
            let vault = sync.vault_key()?;
            crypto::decrypt_v4_with_key(blob, &vault.key, aad)
        }
        Some(0x03) => {
            if sync.v4_only.load(Ordering::Acquire) {
                let msg = "refusing legacy v3 secure blob after v4 migration".to_string();
                twarn!("mongodb", "{}", msg);
                return Err(msg);
            }
            let legacy = sync.legacy_key()?;
            crypto::decrypt_v3_public(blob, &legacy, aad)
        }
        Some(0x02) => {
            if sync.v3_only.load(Ordering::Acquire) || sync.v4_only.load(Ordering::Acquire) {
                let msg = "refusing legacy v2 secure blob after migration".to_string();
                twarn!("mongodb", "{}", msg);
                return Err(msg);
            }
            let legacy = sync.legacy_key()?;
            crypto::decrypt_v2_public(blob, &legacy)
        }
        _ => {
            if sync.v3_only.load(Ordering::Acquire) || sync.v4_only.load(Ordering::Acquire) {
                let msg = "refusing legacy secure blob after migration".to_string();
                twarn!("mongodb", "{}", msg);
                return Err(msg);
            }
            Err("unsupported secure blob envelope".to_string())
        }
    }
}

/// Upsert one device's encrypted snapshot document with a monotonic revision.
/// When `applied_op` is set, the idempotency key is recorded atomically with
/// the ciphertext so an ambiguous retry can be recognized.
async fn upsert_secure_doc(
    col: &mongodb::Collection<Document>,
    device_id: &str,
    date: &str,
    blob: &str,
    applied_op: Option<&str>,
) -> Result<(), String> {
    let filter = doc! {
        "device_id": device_id,
        "date": date,
        "$or": [
            { "revision": { "$exists": false } },
            { "revision": { "$lt": i64::MAX } },
        ],
    };
    let mut update = doc! {
        "$set": {
            "device_id": device_id,
            "date": date,
            "blob": blob,
            "updated_at": now_secs(),
        },
        "$inc": { "revision": 1i64 },
    };
    if let Some(op_id) = applied_op {
        update.insert("$addToSet", doc! { "applied_ops": op_id });
    }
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

        // Resolve E2E sync settings (passphrase + stable device id). A
        // whitespace-only passphrase is a configuration error, never a silent
        // downgrade to plaintext; runtime config loading rejects it earlier.
        // The vault key itself is derived once in `init_db` after the shared
        // vault salt is resolved. Failures here are unexpected invariants;
        // panicking is still safer than proceeding unencrypted.
        let sync = match cfg.sync.as_ref() {
            Some(s) => match s.validate_passphrase() {
                Ok(Some(passphrase)) => {
                    if !crypto::is_supported() {
                        panic!("sync.passphrase configured but E2E encryption is unavailable");
                    }
                    let device_id =
                        crypto::load_or_create_device_id(s.device_id.as_deref(), data_dir)
                            .unwrap_or_else(|e| panic!("E2E device identity unavailable: {e}"));
                    tinfo!("mongodb", "E2E sync enabled (device_id={})", device_id);
                    Some(SyncState {
                        passphrase: passphrase.to_string(),
                        device_id,
                        vault: OnceLock::new(),
                        legacy_key: OnceLock::new(),
                        vault_salt_path: data_dir.map(|d| d.join(VAULT_SALT_FILE)),
                        v3_only: AtomicBool::new(false),
                        v4_only: AtomicBool::new(false),
                    })
                }
                Ok(None) => None,
                Err(e) => panic!("invalid sync.passphrase: {e}"),
            },
            None => None,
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
                // Merge legacy duplicate summary rows before the unique date
                // index is created, otherwise create_index would fail.
                if let Err(e) = self.cleanup_duplicate_summaries() {
                    twarn!("mongodb", "summary duplicate cleanup failed: {}", e);
                }
                self.ensure_indexes(self.sync.is_some());
                if self.sync.is_some() {
                    // Resolve the shared vault salt and derive/cache the v4
                    // key exactly once before any read/write can use it. A
                    // failure here fails closed (no plaintext fallback).
                    self.initialize_secure_vault()?;
                    // One-time: rewrite legacy v1/v2/v3 blobs into the v4
                    // vault-key envelope bound to each record's context, and
                    // seed `revision` for docs that predate it.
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

    /// Create the indexes required by summary/app/secure collections. Errors
    /// are logged explicitly per index instead of being silently discarded.
    fn ensure_indexes(&self, secure: bool) {
        let db = self.client.database(&self.db_name);
        for (collection_name, keys, unique) in
            required_index_specs(&self.collection_name, secure)
        {
            let collection = db.collection::<Document>(&collection_name);
            let index = mongodb::IndexModel::builder()
                .keys(keys)
                .options(
                    mongodb::options::IndexOptions::builder()
                        .unique(unique)
                        .build(),
                )
                .build();
            if let Err(e) = self
                .rt
                .block_on(async { collection.create_index(index).await })
            {
                twarn!(
                    "mongodb",
                    "create index on {} failed: {}",
                    collection_name,
                    e
                );
            }
        }
    }

    /// Merge legacy duplicate summary documents (same `date`) using per-field
    /// MAX and delete the extras so the unique date index can be created.
    fn cleanup_duplicate_summaries(&self) -> Result<(), String> {
        let col = self.summary_collection();
        let entries: Vec<(ObjectId, String, u64, u64)> = self.rt.block_on(async {
            let mut cursor = col
                .find(doc! {})
                .sort(doc! { "date": 1i32, "_id": 1i32 })
                .await
                .map_err(|e| format!("find summaries for dedup: {e}"))?;
            let mut entries = Vec::new();
            while let Some(doc) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor summaries for dedup: {e}"))?
            {
                if let Some(id) = doc.id {
                    entries.push((id, doc.date, doc.peak_kps, doc.peak_cps));
                }
            }
            Ok::<_, String>(entries)
        })?;
        let (updated, duplicates) = merge_duplicate_summary_rows(entries);
        if duplicates.is_empty() {
            return Ok(());
        }
        self.rt.block_on(async {
            for (id, peak_kps, peak_cps) in updated {
                col.update_one(
                    doc! { "_id": id },
                    summary_replace_update((peak_kps, peak_cps)),
                )
                .await
                .map_err(|e| format!("update merged summary: {e}"))?;
            }
            col.delete_many(doc! { "_id": { "$in": duplicates } })
                .await
                .map_err(|e| format!("delete duplicate summaries: {e}"))?;
            Ok::<(), String>(())
        })
    }

    fn raw_collection(&self) -> mongodb::Collection<Document> {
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

    /// Idempotency markers for Merge app-stats imports (plaintext mode).
    fn applied_ops_collection(&self) -> mongodb::Collection<Document> {
        self.client
            .database(&self.db_name)
            .collection(&format!("{}_applied_ops", self.collection_name))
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

    /// Resolve the shared vault salt (from `{collection}_meta`, falling back
    /// to the local `.vault_salt` cache or a newly generated random salt),
    /// derive the v4 key exactly once and cache it on `SyncState`. Fails
    /// closed so a passphrase-protected backup can never continue without its
    /// key.
    fn initialize_secure_vault(&self) -> Result<(), String> {
        let Some(sync) = self.sync.as_ref() else {
            return Ok(());
        };
        if sync.vault.get().is_some() {
            return Ok(());
        }
        let meta = self
            .client
            .database(&self.db_name)
            .collection::<Document>(&format!("{}_meta", self.collection_name));
        let meta_doc = self.rt.block_on(async {
            meta.find_one(doc! { "_id": VAULT_SALT_META_ID })
                .await
                .map_err(|e| format!("read vault salt metadata: {e}"))
        })?;
        let meta_salt = match meta_doc {
            Some(doc) => Some(parse_meta_vault_salt(&doc).ok_or_else(|| {
                format!(
                    "invalid vault_salt document in {}_meta",
                    self.collection_name
                )
            })?),
            None => None,
        };
        let (chosen, publish) = choose_vault_salt(meta_salt, sync.read_local_vault_salt())?;
        if publish {
            self.rt.block_on(async {
                meta.insert_one(doc! {
                    "_id": VAULT_SALT_META_ID,
                    "salt": encode_vault_salt(&chosen.salt),
                    "iterations": i64::from(chosen.iterations),
                    "created_at": now_secs(),
                })
                .await
                .map(|_| ())
                .map_err(|e| format!("write vault salt metadata: {e}"))
            })?;
        }
        sync.install_vault_key(chosen)?;
        Ok(())
    }

    /// One-time migration: rewrite legacy v1 (random-salt, per-record PBKDF2),
    /// v2 (fixed-salt cached key) and v3 (fixed-salt + AAD) blobs into v4
    /// envelopes sealed with the per-vault key, whose header carries the random
    /// vault salt/iterations and whose GCM tag also authenticates each record's
    /// collection, kind, device_id and date; seed `revision` for docs that
    /// lack it. Runs once at init; idempotent. The completion marker is only
    /// written when every collection was scanned with zero failures; once read
    /// or written, legacy blobs are refused at read time.
    fn migrate_secure_blobs(&self) {
        let Some(sync) = self.sync.as_ref() else {
            return;
        };
        let meta = self
            .client
            .database(&self.db_name)
            .collection::<mongodb::bson::Document>(&format!("{}_meta", self.collection_name));
        let (v3_done, v4_done) = self.rt.block_on(async {
            let v3 = meta
                .find_one(doc! { "_id": SECURE_V3_MARKER })
                .await
                .map(|o| o.is_some())
                .unwrap_or(false);
            let v4 = meta
                .find_one(doc! { "_id": SECURE_V4_MARKER })
                .await
                .map(|o| o.is_some())
                .unwrap_or(false);
            (v3, v4)
        });
        if v3_done || v4_done {
            sync.v3_only.store(true, Ordering::Release);
        }
        if v4_done {
            sync.v4_only.store(true, Ordering::Release);
            return;
        }
        let collections = [
            (self.collection_name.clone(), "stats"),
            (format!("{}_app_secure", self.collection_name), "apps"),
        ];
        self.rt.block_on(async {
            let mut completed = true;
            let mut failures = 0usize;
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
                        failures += 1;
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
                            failures += 1;
                            break;
                        }
                    };
                    let blob = match doc.get_str("blob") {
                        Ok(blob) => blob.to_string(),
                        Err(_) => continue,
                    };
                    let revision = doc.get_i64("revision").unwrap_or(0);
                    let device_id = doc.get_str("device_id").unwrap_or("").to_string();
                    let date = doc.get_str("date").unwrap_or("").to_string();
                    let aad = secure_blob_aad(&self.collection_name, kind, &device_id, &date);
                    let version = blob_version(&blob);
                    let Some(vault) = sync.vault.get().copied() else {
                        twarn!(
                            "mongodb",
                            "secure migration skipped {} {}/{}: vault key not initialized",
                            kind,
                            device_id,
                            date
                        );
                        completed = false;
                        failures += 1;
                        continue;
                    };
                    if version == Some(0x04) {
                        // Already a v4 envelope: verify it opens with the vault
                        // key before trusting the version byte (a legacy v1
                        // random salt can start with 0x04 too).
                        if crypto::decrypt_v4_with_key(&blob, &vault.key, &aad).is_ok() {
                            if revision == 0 {
                                let Some(id) = doc.get("_id").cloned() else {
                                    twarn!(
                                        "mongodb",
                                        "secure migration skipped v4 {} doc without _id",
                                        kind
                                    );
                                    completed = false;
                                    failures += 1;
                                    continue;
                                };
                                match col
                                    .update_one(
                                        doc! { "_id": id },
                                        doc! { "$set": { "revision": 1i64 } },
                                    )
                                    .await
                                {
                                    Ok(_) => migrated += 1,
                                    Err(e) => {
                                        twarn!(
                                            "mongodb",
                                            "secure migration revision update failed: {}",
                                            e
                                        );
                                        completed = false;
                                        failures += 1;
                                    }
                                }
                            }
                            continue;
                        }
                    }
                    let legacy_key = match sync.legacy_key() {
                        Ok(key) => key,
                        Err(e) => {
                            twarn!("mongodb", "derive legacy E2E key failed: {}", e);
                            completed = false;
                            failures += 1;
                            continue;
                        }
                    };
                    let new_blob = match migrate_legacy_blob(
                        &blob,
                        &sync.passphrase,
                        &legacy_key,
                        &vault,
                        &aad,
                    ) {
                        Ok(b) => b,
                        Err(e) => {
                            twarn!(
                                "mongodb",
                                "skip migrate {} {}/{}: {}",
                                collection_name,
                                device_id,
                                date,
                                e
                            );
                            completed = false;
                            failures += 1;
                            continue;
                        }
                    };
                    let Some(id) = doc.get("_id").cloned() else {
                        twarn!(
                            "mongodb",
                            "secure migration skipped legacy {} doc without _id",
                            kind
                        );
                        completed = false;
                        failures += 1;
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
                            failures += 1;
                            break;
                        }
                    }
                }
                if migrated > 0 {
                    tinfo!(
                        "mongodb",
                        "Migrated {} secure {} records to v4 (vault key).",
                        migrated,
                        kind
                    );
                }
            }
            if should_write_migration_marker(completed, failures) {
                // Record completion so steady-state boots skip the scan and
                // legacy blobs are refused instead of silently accepted.
                match meta
                    .insert_one(doc! { "_id": SECURE_V4_MARKER, "migrated_at": now_secs() })
                    .await
                {
                    Ok(_) => {
                        sync.v3_only.store(true, Ordering::Release);
                        sync.v4_only.store(true, Ordering::Release);
                    }
                    Err(e) => {
                        // A concurrent device may have written the marker.
                        let exists = meta
                            .find_one(doc! { "_id": SECURE_V4_MARKER })
                            .await
                            .map(|o| o.is_some())
                            .unwrap_or(false);
                        if exists {
                            sync.v3_only.store(true, Ordering::Release);
                            sync.v4_only.store(true, Ordering::Release);
                        } else {
                            twarn!(
                                "mongodb",
                                "secure v4 migration completion marker failed: {}",
                                e
                            );
                        }
                    }
                }
            } else {
                twarn!(
                    "mongodb",
                    "secure v4 migration incomplete ({} failures); completion marker not written",
                    failures
                );
            }
        });
    }
}
impl DatabaseBackend for MongoBackend {
    fn backend_type(&self) -> BackendType {
        BackendType::MongoDb
    }

    fn identity(&self) -> String {
        let device = self
            .sync
            .as_ref()
            .map(|s| s.device_id.as_str())
            .unwrap_or("");
        format!(
            "mongodb:{}/{}:{}",
            self.db_name, self.collection_name, device
        )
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
        let mut sorted = dates.to_vec();
        sorted.sort();
        let start = sorted.first().expect("non-empty dates").clone();
        let end = sorted.last().expect("non-empty dates").clone();
        // Three range queries total regardless of how many dirty dates exist.
        // Both plaintext and secure mode use the range overrides (secure mode
        // delegates them to SecureOps), so secure reads are batched too.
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
            // Full-day snapshot sync uses replace semantics for the summary so
            // a lowered peak (e.g. after an Overwrite import) is not kept.
            for row in rows {
                self.upsert_day_stats(&row.date, &row.counts)?;
                self.upsert_daily_app_stats(&row.date, &row.apps)?;
                self.replace_daily_summary(&row.date, row.peaks.0, row.peaks.1)?;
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
                                summary_replace_update((peak_kps, peak_cps)),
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
            col.update_one(filter, summary_replace_update((peak_kps, peak_cps)))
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

    fn import_daily_app_stats_with_op(
        &self,
        date_str: &str,
        app_stats: &HashMap<String, (u64, u64)>,
        mode: ImportMode,
        op_id: &str,
    ) -> Result<(), String> {
        if let Some(ops) = self.secure_ops() {
            return ops.import_daily_app_stats_with_op(date_str, app_stats, mode, op_id);
        }
        match mode {
            ImportMode::Overwrite => self.upsert_daily_app_stats(date_str, app_stats),
            ImportMode::Merge => {
                // The marker records the merged result BEFORE the day is
                // replaced. A retry that finds the marker re-applies the same
                // absolute result instead of merging the incoming values a
                // second time.
                let ops_col = self.applied_ops_collection();
                let existing: Option<Document> = self.rt.block_on(async {
                    ops_col
                        .find_one(doc! { "_id": op_id })
                        .await
                        .map_err(|e| format!("find applied import op: {e}"))
                })?;
                if let Some(marker) = existing {
                    if marker.get_str("date").ok() != Some(date_str) {
                        return Err(format!(
                            "applied import op {} belongs to a different date",
                            op_id
                        ));
                    }
                    let apps = marker
                        .get_array("apps")
                        .map(|arr| decode_app_entries(arr))
                        .map_err(|e| format!("applied import op {} missing apps: {e}", op_id))?;
                    return self.upsert_daily_app_stats(date_str, &apps);
                }
                let mut merged = self.get_daily_app_stats_range(date_str, date_str)?;
                checked_merge_app_stats(&mut merged, app_stats, date_str)?;
                let marker = doc! {
                    "_id": op_id,
                    "date": date_str,
                    "applied_at": now_secs(),
                    "apps": encode_app_entries(&merged),
                };
                self.rt.block_on(async {
                    ops_col
                        .replace_one(doc! { "_id": op_id }, marker)
                        .upsert(true)
                        .await
                        .map_err(|e| format!("record applied import op: {e}"))?;
                    Ok::<(), String>(())
                })?;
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

        let filter = export_date_filter("_id", start_date, end_date);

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
    fn import_from_json(
        &mut self,
        json_str: &str,
        mode: ImportMode,
    ) -> Result<(), ImportFailure> {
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
            self.rt
                .block_on(async {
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
                })
                .map_err(ImportFailure::remote)?
        } else {
            HashMap::new()
        };

        // Build and validate every document BEFORE touching the collection.
        // The old delete_many-then-insert flow permanently lost existing days
        // when a later overflow check or insert failed; per-date upserts are
        // atomic and make retries idempotent.
        let docs = build_plaintext_import_docs(&records_map, existing_map, mode)?;
        self.rt
            .block_on(async {
                for (date, document) in docs {
                    raw.replace_one(doc! { "_id": &date }, document)
                        .upsert(true)
                        .await
                        .map_err(|e| format!("replace imported day {date}: {e}"))?;
                }
                Ok::<(), String>(())
            })
            .map_err(ImportFailure::remote)?;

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
        let applied_ops = self.applied_ops_collection();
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
            applied_ops
                .delete_many(doc! {})
                .await
                .map_err(|e| format!("clear applied ops: {e}"))?;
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
        self.sync.encrypt_for(json.as_bytes(), &aad)
    }

    fn decrypt_blob_for(
        &self,
        blob: &str,
        device_id: &str,
        date: &str,
    ) -> Result<HashMap<String, u64>, String> {
        let aad = secure_blob_aad(self.collection_name, "stats", device_id, date);
        let bytes = decrypt_secure_blob(blob, self.sync, &aad)?;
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
        self.sync.encrypt_for(json.as_bytes(), &aad)
    }

    fn decrypt_app_blob_for(
        &self,
        blob: &str,
        device_id: &str,
        date: &str,
    ) -> Result<HashMap<String, (u64, u64)>, String> {
        let aad = secure_blob_aad(self.collection_name, "apps", device_id, date);
        let bytes = decrypt_secure_blob(blob, self.sync, &aad)?;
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
            Some(d) => {
                validate_local_secure_doc(&device_id, date_str, &d.device_id, &d.date)?;
                self.decrypt_blob_for(&d.blob, &device_id, date_str)
            }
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
            Some(d) => {
                validate_local_secure_doc(&device_id, date_str, &d.device_id, &d.date)?;
                self.decrypt_app_blob_for(&d.blob, &device_id, date_str)
            }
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
                        upsert_secure_doc(&col, &device_id, date_str, &blob, None).await?;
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
                    Some(d) => {
                        validate_local_secure_doc(
                            &device_id,
                            date_str,
                            &d.device_id,
                            &d.date,
                        )?;
                        self.decrypt_app_blob_for(&d.blob, &device_id, date_str)?
                    }
                    None => HashMap::new(),
                };
                checked_merge_app_stats(&mut merged, app_stats, date_str)?;
                let blob = self.encrypt_app_map_for(&device_id, date_str, &merged)?;
                self.rt.block_on(async {
                    upsert_secure_doc(&col, &device_id, date_str, &blob, None).await?;
                    Ok::<(), String>(())
                })?;
            }
        }
        Ok(())
    }

    /// Idempotent Merge app-stats import: the op id is stored atomically with
    /// the new ciphertext (`$addToSet`), so an ambiguous retry sees it and
    /// returns Ok without adding the incoming totals a second time.
    fn import_daily_app_stats_with_op(
        &self,
        date_str: &str,
        app_stats: &HashMap<String, (u64, u64)>,
        mode: ImportMode,
        op_id: &str,
    ) -> Result<(), String> {
        if mode == ImportMode::Overwrite {
            return self.import_daily_app_stats(date_str, app_stats, mode);
        }
        let device_id = self.sync.device_id.clone();
        let col = self.secure_app_collection_raw();
        let existing = self.rt.block_on(async {
            self.secure_app_collection()
                .find_one(doc! { "device_id": &device_id, "date": date_str })
                .await
                .map_err(|e| format!("find local secure app stats: {e}"))
        })?;
        let mut merged = match existing {
            Some(d) => {
                validate_local_secure_doc(&device_id, date_str, &d.device_id, &d.date)?;
                if d.applied_ops.iter().any(|id| id == op_id) {
                    return Ok(());
                }
                self.decrypt_app_blob_for(&d.blob, &device_id, date_str)?
            }
            None => HashMap::new(),
        };
        checked_merge_app_stats(&mut merged, app_stats, date_str)?;
        let blob = self.encrypt_app_map_for(&device_id, date_str, &merged)?;
        self.rt.block_on(async {
            upsert_secure_doc(&col, &device_id, date_str, &blob, Some(op_id)).await?;
            Ok::<(), String>(())
        })?;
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
            let mut seen: HashSet<(String, String)> = HashSet::new();
            while let Some(d) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor secure stats by day: {e}"))?
            {
                if !accept_secure_agg_doc(
                    &mut seen,
                    Some(start_date),
                    Some(end_date),
                    &d.device_id,
                    &d.date,
                )? {
                    continue;
                }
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
            let mut seen: HashSet<(String, String)> = HashSet::new();
            while let Some(d) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor secure app stats by day: {e}"))?
            {
                if !accept_secure_agg_doc(
                    &mut seen,
                    Some(start_date),
                    Some(end_date),
                    &d.device_id,
                    &d.date,
                )? {
                    continue;
                }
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
            let mut seen: HashSet<(String, String)> = HashSet::new();
            while let Some(d) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor secure day: {e}"))?
            {
                if !accept_secure_agg_doc(
                    &mut seen,
                    Some(date_str),
                    Some(date_str),
                    &d.device_id,
                    &d.date,
                )? {
                    continue;
                }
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
            let mut seen: HashSet<(String, String)> = HashSet::new();
            while let Some(d) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor secure range: {e}"))?
            {
                if !accept_secure_agg_doc(
                    &mut seen,
                    Some(start_date),
                    Some(end_date),
                    &d.device_id,
                    &d.date,
                )? {
                    continue;
                }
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
            let mut seen: HashSet<(String, String)> = HashSet::new();
            while let Some(d) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor secure totals: {e}"))?
            {
                if !accept_secure_agg_doc(
                    &mut seen,
                    Some(start_date),
                    Some(end_date),
                    &d.device_id,
                    &d.date,
                )? {
                    continue;
                }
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
            Some(d) => {
                validate_local_secure_doc(&device_id, date_str, &d.device_id, &d.date)?;
                self.decrypt_blob_for(&d.blob, &device_id, date_str)?
            }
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
            let mut seen: HashSet<(String, String)> = HashSet::new();
            while let Some(d) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor secure app range: {e}"))?
            {
                if !accept_secure_agg_doc(
                    &mut seen,
                    Some(start_date),
                    Some(end_date),
                    &d.device_id,
                    &d.date,
                )? {
                    continue;
                }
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
        let filter = export_date_filter("date", start_date, end_date);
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
            let mut seen: HashSet<(String, String)> = HashSet::new();
            while let Some(d) = cursor
                .try_next()
                .await
                .map_err(|e| format!("cursor secure export: {e}"))?
            {
                if !accept_secure_agg_doc(
                    &mut seen,
                    start_date,
                    end_date,
                    &d.device_id,
                    &d.date,
                )? {
                    continue;
                }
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

    fn import_from_json(
        &self,
        json_str: &str,
        mode: ImportMode,
    ) -> Result<(), ImportFailure> {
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
                self.rt
                    .block_on(async {
                        for (date, blob) in encrypted {
                            match blob {
                                Some(blob) => {
                                    // Write this device's snapshot first, then drop
                                    // every other device's document for the date.
                                    // A crash in between can only leave extra
                                    // counts, and retrying Overwrite converges.
                                    upsert_secure_doc(
                                        &col_raw,
                                        &device_id,
                                        date,
                                        &blob,
                                        None,
                                    )
                                    .await?;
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
                                        .map_err(|e| {
                                            format!("delete overwritten day {date}: {e}")
                                        })?;
                                }
                            }
                        }
                        Ok::<(), String>(())
                    })
                    .map_err(ImportFailure::remote)?;
            }
            ImportMode::Merge => {
                // Merge into this device's own snapshot: the logical-day
                // aggregate then grows by the incoming values exactly once.
                // Validate and encrypt every date before writing any of them.
                let col = self.secure_collection();
                let dates: Vec<&str> = records_map.keys().map(String::as_str).collect();
                let existing_map: HashMap<String, SecureStat> = self
                    .rt
                    .block_on(async {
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
                    })
                    .map_err(ImportFailure::remote)?;
                let mut to_write: Vec<(&str, String)> = Vec::with_capacity(records_map.len());
                for (date, incoming) in &records_map {
                    if incoming.is_empty() {
                        continue;
                    }
                    let mut merged = match existing_map.get(date) {
                        Some(d) => {
                            validate_local_secure_doc(
                                &device_id,
                                date,
                                &d.device_id,
                                &d.date,
                            )?;
                            self.decrypt_blob_for(&d.blob, &device_id, date)?
                        }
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
                self.rt
                    .block_on(async {
                        for (date, blob) in to_write {
                            upsert_secure_doc(
                                &col_raw,
                                &device_id,
                                date,
                                &blob,
                                None,
                            )
                            .await?;
                        }
                        Ok::<(), String>(())
                    })
                    .map_err(ImportFailure::remote)?;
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
    use flowdesk_common::config::MongoConfig;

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
mod secure_offline_tests {
    //! Offline tests for secure E2E blob helpers, migration marker
    //! conditions, export date filters, index specs and summary merge logic.
    //! None of these tests connect to a MongoDB server.
    use super::*;

    /// PBKDF2 derivations are counted process-wide; serialize every secure
    /// test that derives a key so the counter assertions are deterministic.
    static DERIVE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn derive_lock() -> std::sync::MutexGuard<'static, ()> {
        DERIVE_TEST_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    const TEST_V4_ITERATIONS: u32 = 100_000;

    fn test_key() -> Option<[u8; 32]> {
        if !crypto::is_supported() {
            eprintln!("E2E crypto unavailable; skipping secure offline test");
            return None;
        }
        Some(crypto::derive_key_v2("test-passphrase").unwrap())
    }

    fn test_sync_state() -> Option<SyncState> {
        let legacy_key = test_key()?;
        let passphrase = "test-passphrase";
        let salt = [0x5au8; 16];
        let key = crypto::derive_key_v4(passphrase, &salt, TEST_V4_ITERATIONS).unwrap();
        let sync = SyncState {
            passphrase: passphrase.to_string(),
            device_id: "dev-a".to_string(),
            vault: OnceLock::new(),
            legacy_key: OnceLock::new(),
            vault_salt_path: None,
            v3_only: AtomicBool::new(false),
            v4_only: AtomicBool::new(false),
        };
        sync.legacy_key.set(legacy_key).unwrap();
        sync.vault
            .set(VaultKey {
                salt,
                iterations: TEST_V4_ITERATIONS,
                key,
            })
            .unwrap();
        Some(sync)
    }

    fn secure_cfg(passphrase: Option<&str>) -> MongoConfig {
        MongoConfig {
            database: "input_offline_secure_test".into(),
            hosts: Some(vec!["127.0.0.1:1".into()]),
            server_selection_timeout_ms: 50,
            sync: passphrase.map(|p| flowdesk_common::config::MongoSyncConfig {
                passphrase: Some(p.to_string()),
                device_id: Some("dev-a".into()),
            }),
            ..MongoConfig::default()
        }
    }

    fn test_temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "flowdesk-mongo-{label}-{}-{}",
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
    fn secure_blob_aad_exact_context() {
        let stats = secure_blob_aad("col", "stats", "dev-a", "2026-01-01");
        assert_eq!(stats, b"col\0stats\0dev-a\02026-01-01".to_vec());
        let apps = secure_blob_aad("col", "apps", "dev-b", "2026-01-02");
        assert_eq!(apps, b"col\0apps\0dev-b\02026-01-02".to_vec());
    }

    #[test]
    fn decrypt_secure_blob_dispatches_v2_v3_v4_and_rejects_wrong_aad() {
        let _guard = derive_lock();
        let Some(sync) = test_sync_state() else {
            return;
        };
        let vault = *sync.vault.get().unwrap();
        let legacy = *sync.legacy_key.get().unwrap();
        let plaintext = b"{\"a\":1}".to_vec();
        let aad = secure_blob_aad("col", "stats", "dev-a", "2026-01-01");

        // Legacy v2 (no AAD) is accepted only before any migration completed.
        let v2 = crypto::encrypt_v2_public(&plaintext, &legacy).unwrap();
        assert_eq!(decrypt_secure_blob(&v2, &sync, &aad).unwrap(), plaintext);
        sync.v3_only.store(true, Ordering::Release);
        assert!(decrypt_secure_blob(&v2, &sync, &aad).is_err());
        sync.v3_only.store(false, Ordering::Release);

        // v3 (legacy fixed-salt, AAD-bound) is accepted until v4 migration and
        // bound to the exact collection/kind/device/date context.
        let v3 = crypto::encrypt_v3_public(&plaintext, &legacy, &aad).unwrap();
        assert_eq!(decrypt_secure_blob(&v3, &sync, &aad).unwrap(), plaintext);
        let wrong_device = secure_blob_aad("col", "stats", "dev-b", "2026-01-01");
        assert!(decrypt_secure_blob(&v3, &sync, &wrong_device).is_err());
        let wrong_date = secure_blob_aad("col", "stats", "dev-a", "2026-01-02");
        assert!(decrypt_secure_blob(&v3, &sync, &wrong_date).is_err());
        let wrong_kind = secure_blob_aad("col", "apps", "dev-a", "2026-01-01");
        assert!(decrypt_secure_blob(&v3, &sync, &wrong_kind).is_err());

        // v4 (vault key, random salt/iterations in header) is AAD-bound too.
        let v4 = crypto::encrypt_v4_with_key(
            &plaintext,
            &vault.key,
            &vault.salt,
            vault.iterations,
            &aad,
        )
        .unwrap();
        assert_eq!(decrypt_secure_blob(&v4, &sync, &aad).unwrap(), plaintext);
        assert!(decrypt_secure_blob(&v4, &sync, &wrong_device).is_err());

        // After the v4 migration marker, legacy v2/v3 blobs are refused.
        sync.v4_only.store(true, Ordering::Release);
        assert!(decrypt_secure_blob(&v3, &sync, &aad).is_err());
        assert!(decrypt_secure_blob(&v2, &sync, &aad).is_err());
        assert_eq!(decrypt_secure_blob(&v4, &sync, &aad).unwrap(), plaintext);
    }

    #[test]
    fn migrate_legacy_blob_output_is_v4_with_aad() {
        let _guard = derive_lock();
        let Some(sync) = test_sync_state() else {
            return;
        };
        let vault = *sync.vault.get().unwrap();
        let legacy = *sync.legacy_key.get().unwrap();
        let plaintext = b"{\"x\":42}".to_vec();
        let aad = secure_blob_aad("col", "stats", "dev-a", "2026-01-01");
        let v2 = crypto::encrypt_v2_public(&plaintext, &legacy).unwrap();
        let migrated =
            migrate_legacy_blob(&v2, "test-passphrase", &legacy, &vault, &aad).unwrap();
        let raw = crypto::base64_decode_public(&migrated).unwrap();
        assert_eq!(raw.first().copied(), Some(0x04));
        assert_eq!(
            crypto::decrypt_v4_with_key(&migrated, &vault.key, &aad).unwrap(),
            plaintext
        );
        let other_aad = secure_blob_aad("col", "apps", "dev-a", "2026-01-01");
        assert!(crypto::decrypt_v4_with_key(&migrated, &vault.key, &other_aad).is_err());

        // v3 (legacy fixed-salt + AAD) blobs are re-encrypted to v4 as well.
        let v3 = crypto::encrypt_v3_public(&plaintext, &legacy, &aad).unwrap();
        let migrated_v3 =
            migrate_legacy_blob(&v3, "test-passphrase", &legacy, &vault, &aad).unwrap();
        assert_eq!(
            crypto::base64_decode_public(&migrated_v3)
                .unwrap()
                .first()
                .copied(),
            Some(0x04)
        );
        assert_eq!(
            crypto::decrypt_v4_with_key(&migrated_v3, &vault.key, &aad).unwrap(),
            plaintext
        );
        assert!(
            migrate_legacy_blob("not-a-blob", "test-passphrase", &legacy, &vault, &aad).is_err()
        );
    }

    #[test]
    fn vault_salt_encoding_precedence_and_local_fallback() {
        let salt = [
            0xab, 0x01, 0x23, 0x45, 0x67, 0x89, 0xcd, 0xef, 0x10, 0x32, 0x54, 0x76, 0x98, 0xba,
            0xdc, 0xfe,
        ];
        let encoded = encode_vault_salt(&salt);
        assert_eq!(decode_vault_salt(&encoded), Some(salt));
        assert_eq!(decode_vault_salt(&encoded.to_uppercase()), Some(salt));
        assert_eq!(decode_vault_salt("abcd"), None);

        let local_salt = VaultSalt {
            salt,
            iterations: 123_456,
        };
        let local_text = format!("{}\n{}\n", encode_vault_salt(&salt), 123_456);
        assert_eq!(parse_local_vault_salt(&local_text), Some(local_salt));
        assert_eq!(
            parse_local_vault_salt(&encode_vault_salt(&salt)),
            Some(VaultSalt {
                salt,
                iterations: crypto::DEFAULT_V4_ITERATIONS
            })
        );

        let meta = VaultSalt {
            salt: [0x11; 16],
            iterations: crypto::DEFAULT_V4_ITERATIONS,
        };
        // The shared meta document wins over the local cache.
        assert_eq!(
            choose_vault_salt(Some(meta), Some(local_salt)).unwrap(),
            (meta, false)
        );
        // A local fallback is used and published to meta when meta is absent.
        assert_eq!(
            choose_vault_salt(None, Some(local_salt)).unwrap(),
            (local_salt, true)
        );
        if crypto::is_supported() {
            let (generated, publish) = choose_vault_salt(None, None).unwrap();
            assert!(publish);
            assert_eq!(generated.iterations, crypto::DEFAULT_V4_ITERATIONS);
            let (again, _) = choose_vault_salt(None, None).unwrap();
            assert_ne!(generated.salt, again.salt, "fresh salts must be random");
        }

        let meta_doc = doc! {
            "_id": VAULT_SALT_META_ID,
            "salt": encode_vault_salt(&salt),
            "iterations": 600_000i64,
        };
        assert_eq!(
            parse_meta_vault_salt(&meta_doc),
            Some(VaultSalt {
                salt,
                iterations: 600_000
            })
        );
        let bad_doc = doc! { "_id": VAULT_SALT_META_ID, "salt": "zz" };
        assert_eq!(parse_meta_vault_salt(&bad_doc), None);
    }

    #[test]
    fn offline_secure_init_derives_user_key_once() {
        let _guard = derive_lock();
        if !crypto::is_supported() {
            return;
        }
        let dir = test_temp_dir("offline-init");
        let cfg = secure_cfg(Some("test-passphrase"));
        let before = crypto::key_derivation_count();
        let backend = MongoBackend::new(&cfg, Some(&dir));
        assert_eq!(
            crypto::key_derivation_count(),
            before,
            "constructing MongoBackend must not derive the user key yet"
        );
        let sync = backend.sync.as_ref().expect("secure sync state");
        assert!(sync.vault.get().is_none());

        let (chosen, publish) = choose_vault_salt(None, sync.read_local_vault_salt()).unwrap();
        assert!(publish);
        let vault = sync.install_vault_key(chosen).unwrap();
        assert_eq!(
            crypto::key_derivation_count() - before,
            1,
            "secure initialization must derive the user key exactly once"
        );
        assert_eq!(vault.salt, chosen.salt);
        assert_eq!(vault.iterations, chosen.iterations);
        assert_eq!(
            vault.key,
            crypto::derive_key_v4("test-passphrase", &chosen.salt, chosen.iterations).unwrap()
        );
        let after_verify = crypto::key_derivation_count() - before;
        // Cached: a repeated install never re-derives.
        let again = sync.install_vault_key(chosen).unwrap();
        assert_eq!(again.key, vault.key);
        assert_eq!(crypto::key_derivation_count() - before, after_verify);
        // The local fallback round-trips the chosen salt for the next startup.
        assert_eq!(
            parse_local_vault_salt(&std::fs::read_to_string(dir.join(VAULT_SALT_FILE)).unwrap()),
            Some(chosen)
        );
        let (restarted, publish) = choose_vault_salt(None, sync.read_local_vault_salt()).unwrap();
        assert_eq!(restarted, chosen);
        assert!(publish);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[should_panic(expected = "sync.passphrase")]
    fn backend_new_rejects_whitespace_only_passphrase() {
        let cfg = MongoConfig {
            database: "input_offline_secure_test".into(),
            sync: Some(flowdesk_common::config::MongoSyncConfig {
                passphrase: Some("   ".into()),
                device_id: None,
            }),
            ..MongoConfig::default()
        };
        let _ = MongoBackend::new(&cfg, None);
    }

    #[test]
    fn backend_new_treats_empty_passphrase_as_explicit_plaintext() {
        let empty = secure_cfg(Some(""));
        let backend = MongoBackend::new(&empty, None);
        assert!(backend.sync.is_none());

        let whitespace = sync_cfg_for_passphrase("   ");
        let err = whitespace.validate_passphrase().unwrap_err();
        assert!(err.contains("空白"), "{err}");
        let normal = sync_cfg_for_passphrase("secret");
        assert_eq!(normal.validate_passphrase().unwrap(), Some("secret"));
    }

    fn sync_cfg_for_passphrase(
        passphrase: &str,
    ) -> flowdesk_common::config::MongoSyncConfig {
        flowdesk_common::config::MongoSyncConfig {
            passphrase: Some(passphrase.to_string()),
            device_id: None,
        }
    }

    #[test]
    fn should_write_migration_marker_requires_completion_and_no_failures() {
        assert!(should_write_migration_marker(true, 0));
        assert!(!should_write_migration_marker(false, 0));
        assert!(!should_write_migration_marker(true, 1));
        assert!(!should_write_migration_marker(false, 2));
    }

    #[test]
    fn local_secure_doc_context_mismatch_is_rejected() {
        assert!(validate_local_secure_doc("dev-a", "2026-01-01", "dev-a", "2026-01-01").is_ok());
        let cross_date =
            validate_local_secure_doc("dev-a", "2026-01-01", "dev-a", "2026-01-02").unwrap_err();
        assert!(cross_date.contains("context mismatch"));
        let cross_device =
            validate_local_secure_doc("dev-a", "2026-01-01", "dev-b", "2026-01-01").unwrap_err();
        assert!(cross_device.contains("context mismatch"));
    }

    #[test]
    fn aggregate_secure_doc_range_and_duplicates_are_enforced() {
        let mut seen = HashSet::new();
        // Two different devices on the same day are both accepted (caller sums).
        assert!(accept_secure_agg_doc(
            &mut seen,
            Some("2026-01-01"),
            Some("2026-01-02"),
            "dev-a",
            "2026-01-01"
        )
        .unwrap());
        assert!(accept_secure_agg_doc(
            &mut seen,
            Some("2026-01-01"),
            Some("2026-01-02"),
            "dev-b",
            "2026-01-01"
        )
        .unwrap());
        // A duplicate (device_id, date) pair is skipped, not double counted.
        assert!(!accept_secure_agg_doc(
            &mut seen,
            Some("2026-01-01"),
            Some("2026-01-02"),
            "dev-a",
            "2026-01-01"
        )
        .unwrap());
        // Dates outside the requested range are rejected.
        assert!(accept_secure_agg_doc(
            &mut seen,
            Some("2026-01-01"),
            Some("2026-01-02"),
            "dev-a",
            "2026-01-03"
        )
        .is_err());
        assert!(accept_secure_agg_doc(
            &mut seen,
            Some("2026-01-01"),
            Some("2026-01-02"),
            "dev-a",
            "2025-12-31"
        )
        .is_err());
        // Missing context is rejected.
        assert!(accept_secure_agg_doc(&mut seen, None, None, "", "2026-01-01").is_err());
        assert!(accept_secure_agg_doc(&mut seen, None, None, "dev-a", "").is_err());

        // Single-day reads reject any other date.
        let mut day_seen = HashSet::new();
        assert!(accept_secure_agg_doc(
            &mut day_seen,
            Some("2026-01-01"),
            Some("2026-01-01"),
            "dev-a",
            "2026-01-01"
        )
        .unwrap());
        assert!(accept_secure_agg_doc(
            &mut day_seen,
            Some("2026-01-01"),
            Some("2026-01-01"),
            "dev-b",
            "2026-01-02"
        )
        .is_err());

        // Single-sided export ranges still enforce the provided bound.
        let mut export_seen = HashSet::new();
        assert!(accept_secure_agg_doc(
            &mut export_seen,
            None,
            Some("2026-01-02"),
            "dev-a",
            "2026-01-02"
        )
        .unwrap());
        assert!(accept_secure_agg_doc(
            &mut export_seen,
            None,
            Some("2026-01-02"),
            "dev-a",
            "2026-01-03"
        )
        .is_err());
        assert!(accept_secure_agg_doc(
            &mut export_seen,
            Some("2026-01-01"),
            None,
            "dev-a",
            "2026-01-03"
        )
        .unwrap());
    }

    #[test]
    fn export_date_filter_covers_single_sided_ranges() {
        assert!(export_date_filter("_id", None, None).is_empty());
        assert_eq!(
            export_date_filter("_id", Some("2026-01-01"), None),
            doc! { "_id": { "$gte": "2026-01-01" } }
        );
        assert_eq!(
            export_date_filter("date", None, Some("2026-01-02")),
            doc! { "date": { "$lte": "2026-01-02" } }
        );
        assert_eq!(
            export_date_filter("date", Some("2026-01-01"), Some("2026-01-02")),
            doc! { "date": { "$gte": "2026-01-01", "$lte": "2026-01-02" } }
        );
    }

    fn has_index(
        specs: &[(String, Document, bool)],
        collection: &str,
        keys: Document,
        unique: bool,
    ) -> bool {
        specs
            .iter()
            .any(|(c, k, u)| c.as_str() == collection && k == &keys && *u == unique)
    }

    #[test]
    fn required_index_specs_cover_summary_apps_and_secure_collections() {
        let plain = required_index_specs("km", false);
        assert!(has_index(
            &plain,
            "km_summary",
            doc! { "date": 1 },
            true
        ));
        assert!(has_index(
            &plain,
            "km_app",
            doc! { "date": 1, "app": 1 },
            true
        ));
        assert!(has_index(
            &plain,
            "km_app_secure",
            doc! { "device_id": 1, "date": 1 },
            true
        ));
        assert!(has_index(
            &plain,
            "km_app_secure",
            doc! { "date": 1 },
            false
        ));
        assert!(!has_index(
            &plain,
            "km",
            doc! { "device_id": 1, "date": 1 },
            true
        ));

        let secure = required_index_specs("km", true);
        assert!(has_index(
            &secure,
            "km",
            doc! { "device_id": 1, "date": 1 },
            true
        ));
        assert!(has_index(&secure, "km", doc! { "date": 1 }, false));
        assert!(has_index(
            &secure,
            "km_summary",
            doc! { "date": 1 },
            true
        ));
    }

    #[test]
    fn merge_duplicate_summary_rows_keeps_max_and_deletes_duplicates() {
        let first = ObjectId::new();
        let second = ObjectId::new();
        let other = ObjectId::new();
        let (updated, duplicates) = merge_duplicate_summary_rows(vec![
            (first, "2026-01-01".to_string(), 100, 80),
            (second, "2026-01-01".to_string(), 50, 120),
            (other, "2026-01-02".to_string(), 10, 20),
        ]);
        assert_eq!(duplicates, vec![second]);
        assert_eq!(updated, vec![(first, 100, 120)]);

        let lone = ObjectId::new();
        let (updated, duplicates) =
            merge_duplicate_summary_rows(vec![(lone, "2026-01-03".to_string(), 7, 9)]);
        assert!(updated.is_empty());
        assert!(duplicates.is_empty());
    }

    #[test]
    fn summary_replace_update_uses_set_not_max() {
        let update = summary_replace_update((100, 80));
        assert_eq!(
            update,
            doc! { "$set": { "peak_kps": 100i64, "peak_cps": 80i64 } }
        );
        assert!(update.get("$max").is_none());
    }

    #[test]
    fn applied_app_entries_roundtrip() {
        let apps = HashMap::from([
            ("code.exe".to_string(), (10u64, 2u64)),
            ("browser.exe".to_string(), (3u64, 0u64)),
        ]);
        let encoded = encode_app_entries(&apps);
        assert_eq!(encoded.len(), 2);
        let first = encoded[0].as_document().unwrap().get_str("app").unwrap();
        assert_eq!(first, "browser.exe", "entries are stored in stable app order");
        let decoded = decode_app_entries(&encoded);
        assert_eq!(decoded, apps);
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
    use flowdesk_common::config::MongoConfig;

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

        // Idempotent Merge import keyed by op_id applies the incoming values
        // once even when the same operation is replayed.
        let incoming_apps: HashMap<String, (u64, u64)> =
            HashMap::from([("code.exe".to_string(), (5u64, 1u64))]);
        backend
            .import_daily_app_stats_with_op(
                "2026-12-01",
                &incoming_apps,
                ImportMode::Merge,
                "live-op-1",
            )
            .unwrap();
        backend
            .import_daily_app_stats_with_op(
                "2026-12-01",
                &incoming_apps,
                ImportMode::Merge,
                "live-op-1",
            )
            .unwrap();
        let merged_apps =
            DatabaseBackend::get_daily_app_stats_range(&backend, "2026-12-01", "2026-12-01")
                .unwrap();
        assert_eq!(merged_apps.get("code.exe"), Some(&(15, 3)));
        assert_eq!(merged_apps.get("explorer.exe"), Some(&(0, 3)));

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

        // Single-sided date bounds must filter too, never export the whole DB.
        let start_only = backend
            .export_to_json(
                "nested",
                Some("2026-12-02"),
                None,
                &ExportProgress::with_sink(None),
            )
            .unwrap();
        let start_value: serde_json::Value = serde_json::from_str(&start_only).unwrap();
        let start_records = start_value["records"].as_object().unwrap();
        assert_eq!(start_records.len(), 1);
        assert!(start_records.contains_key("2026-12-02"));

        let end_only = backend
            .export_to_json(
                "nested",
                None,
                Some("2026-12-01"),
                &ExportProgress::with_sink(None),
            )
            .unwrap();
        let end_value: serde_json::Value = serde_json::from_str(&end_only).unwrap();
        let end_records = end_value["records"].as_object().unwrap();
        assert_eq!(end_records.len(), 1);
        assert!(end_records.contains_key("2026-12-01"));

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
        // The first device publishes the shared vault salt to `_meta`; the
        // second device adopts it during its own initialization.
        backend_a.ensure_ready().unwrap();
        // A second device writes to the SAME collection: secure mode stores
        // one document per (device, date).
        let backend_b = MongoBackend::new(&cfg(&db_name, Some("dev-b"), Some("test-passphrase")), None);
        backend_b.ensure_ready().unwrap();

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
        backend_b_restarted.ensure_ready().unwrap();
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
        backend_c.ensure_ready().unwrap();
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
        fresh.ensure_ready().unwrap();
        fresh
            .import_from_json(&nested, ImportMode::Overwrite)
            .unwrap();
        let fresh_read = DatabaseBackend::get_stats_for_day(&fresh, "2026-12-03").unwrap();
        assert_eq!(fresh_read.get("a"), Some(&12));
        assert_eq!(fresh_read.get("c"), Some(&2));

        let flat_db = format!("{db_name}_flat");
        let mut flat_backend =
            MongoBackend::new(&cfg(&flat_db, Some("dev-flat"), Some("test-passphrase")), None);
        flat_backend.ensure_ready().unwrap();
        flat_backend
            .import_from_json(&flat, ImportMode::Overwrite)
            .unwrap();
        let flat_read = DatabaseBackend::get_stats_for_day(&flat_backend, "2026-12-03").unwrap();
        assert_eq!(flat_read.get("a"), Some(&12));
        assert_eq!(flat_read.get("c"), Some(&2));
    }

    fn assert_index(
        backend: &MongoBackend,
        collection: &str,
        keys: Document,
        unique: bool,
    ) {
        let col = backend
            .client
            .database(&backend.db_name)
            .collection::<Document>(collection);
        let indexes: Vec<(Document, bool)> = backend.rt.block_on(async {
            let mut cursor = col.list_indexes().await.unwrap();
            let mut out = Vec::new();
            while let Some(model) = cursor.try_next().await.unwrap() {
                let is_unique = model
                    .options
                    .as_ref()
                    .and_then(|o| o.unique)
                    .unwrap_or(false);
                out.push((model.keys, is_unique));
            }
            out
        });
        assert!(
            indexes.iter().any(|(k, u)| k == &keys && *u == unique),
            "missing index on {collection}: keys={keys:?} unique={unique}; got {indexes:?}"
        );
    }

    #[test]
    #[ignore = "needs a live MongoDB server (set MONGO_TEST_URI)"]
    fn init_db_creates_required_indexes_and_unique_summary() {
        let Some(_uri) = live_uri() else {
            eprintln!("MONGO_TEST_URI not set; skipping");
            return;
        };
        let db_name = format!("input_it_indexes_{}", std::process::id());
        let backend = MongoBackend::new(&cfg(&db_name, None, None), None);
        let col = backend.collection_name.clone();
        let summary_col = format!("{col}_summary");
        let raw_summary = backend
            .client
            .database(&db_name)
            .collection::<Document>(&summary_col);
        // Seed duplicate summary rows BEFORE init_db runs so the cleanup path
        // must merge them by MAX before the unique index can be created.
        backend.rt.block_on(async {
            raw_summary
                .insert_many(vec![
                    doc! { "date": "2026-12-01", "peak_kps": 100i64, "peak_cps": 80i64 },
                    doc! { "date": "2026-12-01", "peak_kps": 50i64, "peak_cps": 120i64 },
                    doc! { "date": "2026-12-02", "peak_kps": 10i64, "peak_cps": 20i64 },
                ])
                .await
                .unwrap();
        });
        backend.ensure_ready().unwrap();
        assert_eq!(
            backend.get_daily_summary("2026-12-01").unwrap(),
            Some((100, 120))
        );
        assert_eq!(
            backend.get_daily_summary("2026-12-02").unwrap(),
            Some((10, 20))
        );

        assert_index(&backend, &summary_col, doc! { "date": 1 }, true);
        assert_index(
            &backend,
            &format!("{col}_app"),
            doc! { "date": 1, "app": 1 },
            true,
        );
        assert_index(
            &backend,
            &format!("{col}_app_secure"),
            doc! { "device_id": 1, "date": 1 },
            true,
        );
        assert_index(
            &backend,
            &format!("{col}_app_secure"),
            doc! { "date": 1 },
            false,
        );

        // The unique date index must reject a duplicate summary insert.
        let duplicate = backend.rt.block_on(async {
            raw_summary
                .insert_one(doc! {
                    "date": "2026-12-01",
                    "peak_kps": 1i64,
                    "peak_cps": 1i64,
                })
                .await
        });
        assert!(
            duplicate.is_err(),
            "unique summary date index must reject duplicates"
        );

        // Secure mode additionally indexes the main collection by
        // (device_id, date) unique and by date.
        if crypto::is_supported() {
            let secure_db = format!("{db_name}_secure");
            let secure = MongoBackend::new(
                &cfg(&secure_db, Some("dev-a"), Some("test-passphrase")),
                None,
            );
            secure.ensure_ready().unwrap();
            let main_col = secure.collection_name.clone();
            assert_index(
                &secure,
                &main_col,
                doc! { "device_id": 1, "date": 1 },
                true,
            );
            assert_index(&secure, &main_col, doc! { "date": 1 }, false);
        }
    }
}
