use super::*;

/// Local cache file for the per-vault PBKDF2 salt inside the data directory.
pub(super) const VAULT_SALT_FILE: &str = ".vault_salt";

/// `{collection}_meta` document id that shares the vault salt across devices.
pub(super) const VAULT_SALT_META_ID: &str = "vault_salt";

/// One-time marker: legacy v2 blobs were rewritten to v3 (AAD-bound).
pub(super) const SECURE_V3_MARKER: &str = "secure_v3_migrated";

/// One-time marker: legacy blobs were rewritten to v4 vault-key envelopes.
pub(super) const SECURE_V4_MARKER: &str = "secure_v4_migrated";

/// Shared per-vault salt + KDF iteration count, stored in
/// `{collection}_meta` and cached locally in `.vault_salt`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct VaultSalt {
    pub(super) salt: [u8; 16],
    pub(super) iterations: u32,
}

/// Vault key material: the random per-vault salt, its iteration count and the
/// derived AES-256 key. Derived ONCE during `init_db` and reused via the v4
/// envelope for every record.
#[derive(Debug, Clone, Copy)]
pub(super) struct VaultKey {
    pub(super) salt: [u8; 16],
    pub(super) iterations: u32,
    pub(super) key: [u8; 32],
}

/// Resolved end-to-end encryption + device identity for the secure backup mode.
pub(super) struct SyncState {
    pub(super) passphrase: String,
    pub(super) device_id: String,
    /// Vault salt + key derived ONCE from `passphrase` + the random per-vault
    /// salt. Filled in `init_db`; all records reuse it via the v4 envelope.
    pub(super) vault: OnceLock<VaultKey>,
    /// Legacy fixed-salt key (v2/v3), derived lazily only for migration or
    /// reading pre-v4 blobs.
    pub(super) legacy_key: OnceLock<[u8; 32]>,
    /// Local `.vault_salt` cache/fallback path (when a data dir is known).
    pub(super) vault_salt_path: Option<PathBuf>,
    /// Set once the v3 AAD migration has completed (marker read or written).
    /// From then on legacy v2 blobs are refused instead of silently accepted.
    pub(super) v3_only: AtomicBool,
    /// Set once the v4 vault-key migration has completed (marker read or
    /// written). From then on legacy v2/v3 blobs are refused.
    pub(super) v4_only: AtomicBool,
}

pub(super) fn encode_vault_salt(salt: &[u8; 16]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(salt.len() * 2);
    for &byte in salt {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

pub(super) fn decode_vault_salt(text: &str) -> Option<[u8; 16]> {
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

pub(super) fn parse_local_vault_salt(text: &str) -> Option<VaultSalt> {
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

pub(super) fn parse_meta_vault_salt(doc: &Document) -> Option<VaultSalt> {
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
pub(super) fn choose_vault_salt(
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
pub(super)     fn legacy_key(&self) -> Result<[u8; 32], String> {
        if let Some(key) = self.legacy_key.get() {
            return Ok(*key);
        }
        let key = crypto::derive_key_v2(&self.passphrase)?;
        let _ = self.legacy_key.set(key);
        Ok(key)
    }

pub(super)     fn vault_key(&self) -> Result<VaultKey, String> {
        self.vault
            .get()
            .copied()
            .ok_or_else(|| "E2E vault key not initialized".to_string())
    }

pub(super)     fn encrypt_for(&self, plaintext: &[u8], aad: &[u8]) -> Result<String, String> {
        let vault = self.vault_key()?;
        crypto::encrypt_v4_with_key(plaintext, &vault.key, &vault.salt, vault.iterations, aad)
    }

pub(super)     fn read_local_vault_salt(&self) -> Option<VaultSalt> {
        let path = self.vault_salt_path.as_ref()?;
        let text = std::fs::read_to_string(path).ok()?;
        parse_local_vault_salt(&text)
    }

    /// Derive the v4 vault key once (cached in `OnceLock`) and cache the chosen
    /// salt locally for offline/fallback resolution.
pub(super)     fn install_vault_key(&self, chosen: VaultSalt) -> Result<VaultKey, String> {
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

/// Additional authenticated data binding a secure blob to its storage context.
pub(super) fn secure_blob_aad(collection_name: &str, kind: &str, device_id: &str, date: &str) -> Vec<u8> {
    format!("{collection_name}\0{kind}\0{device_id}\0{date}").into_bytes()
}

/// Envelope version byte (first decoded byte), or `None` when not base64.
pub(super) fn blob_version(blob: &str) -> Option<u8> {
    crypto::base64_decode_public(blob)
        .ok()
        .and_then(|b| b.first().copied())
}

/// Decrypt a legacy v1/v2/v3 blob with the legacy/derived keys and re-encrypt
/// it as a v4 envelope sealed with the vault key and bound to `aad`. Extracted
/// so the migration can be tested offline.
pub(super) fn migrate_legacy_blob(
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
pub(super) fn should_write_migration_marker(completed: bool, failures: usize) -> bool {
    completed && failures == 0
}

/// Validate that a document returned for a local read belongs to the expected
/// device and date before decrypting it with the expected AAD context.
pub(super) fn validate_local_secure_doc(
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
pub(super) fn accept_secure_agg_doc(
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
pub(super) fn encode_app_entries(apps: &HashMap<String, (u64, u64)>) -> Vec<mongodb::bson::Bson> {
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
pub(super) fn decode_app_entries(entries: &[mongodb::bson::Bson]) -> HashMap<String, (u64, u64)> {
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
pub(super) fn decrypt_secure_blob(blob: &str, sync: &SyncState, aad: &[u8]) -> Result<Vec<u8>, String> {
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
