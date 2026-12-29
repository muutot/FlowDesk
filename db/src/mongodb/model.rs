use super::*;

/// Plaintext MongoDB storage uses a *wide* document per day:
/// `{ _id: "<date>", stats: { "c1": <count>, "m1": <count>, ... } }`
/// where each key is the column name from `flowdesk_common::slots`
/// (keyboard `c{n}`, mouse `m{n}`, separate enum spaces). Unknown / dynamic
/// keys get their own column (option C), never merged into a single "other"
/// bucket. This mirrors the SQLite wide-table backend.
pub(super) fn wide_doc_to_map(doc: &Document) -> HashMap<String, u64> {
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
pub(super) struct FlatSummary {
    #[serde(rename = "_id", skip_serializing_if = "Option::is_none")]
    pub(super) id: Option<mongodb::bson::oid::ObjectId>,
    pub(super) date: String,
    pub(super) peak_kps: u64,
    pub(super) peak_cps: u64,
}

/// Per-day, per-app cumulative (keys, clicks). Stored in plaintext in the
/// non-secure (legacy) mode, like the per-key `FlatStat` / `FlatSummary`
/// aggregates (low-sensitivity, and the app granularity matches keyStats'
/// process-level attribution).  In E2E secure mode this data is NOT written
/// here — see `SecureAppStat` (an encrypted blob) instead, so app usage never
/// lands on the server in clear text.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct AppStatDoc {
    pub(super) date: String,
    pub(super) app: String,
    pub(super) keys: u64,
    pub(super) clicks: u64,
}

/// Encrypted, per-device per-day per-app snapshot used by the E2E sync mode.
/// Mirrors `SecureStat` but carries the per-app `(keys, clicks)` map instead
/// of the per-key map, so app-usage data is encrypted on the server exactly
/// like the per-key data.  The plaintext `AppStatDoc` collection is only used
/// in non-secure mode.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct SecureAppStat {
    #[serde(rename = "_id", skip_serializing_if = "Option::is_none")]
    pub(super) id: Option<mongodb::bson::oid::ObjectId>,
    pub(super) device_id: String,
    pub(super) date: String,
    pub(super) blob: String,
    pub(super) updated_at: i64,
    #[serde(default)]
    pub(super) revision: i64,
    /// Idempotency keys of Merge imports already folded into `blob`.
    #[serde(default)]
    pub(super) applied_ops: Vec<String>,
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
pub(super) struct SecureStat {
    #[serde(rename = "_id", skip_serializing_if = "Option::is_none")]
    pub(super) id: Option<mongodb::bson::oid::ObjectId>,
    pub(super) device_id: String,
    pub(super) date: String,
    pub(super) blob: String,
    pub(super) updated_at: i64,
    #[serde(default)]
    pub(super) revision: i64,
}

pub(super) fn now_secs() -> i64 {
    chrono::Utc::now().timestamp()
}
