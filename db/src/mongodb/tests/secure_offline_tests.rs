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
fn secure_snapshot_write_waves_are_concurrent_but_bounded() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let active = std::sync::Arc::new(AtomicUsize::new(0));
    let max_active = std::sync::Arc::new(AtomicUsize::new(0));
    let completed = std::sync::Arc::new(AtomicUsize::new(0));
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let total = SNAPSHOT_WRITE_CONCURRENCY * 3;
    rt.block_on(run_bounded_writes(
        (0..total).collect::<Vec<_>>(),
        SNAPSHOT_WRITE_CONCURRENCY,
        |_| {
            let active = active.clone();
            let max_active = max_active.clone();
            let completed = completed.clone();
            async move {
                let now = active.fetch_add(1, Ordering::SeqCst) + 1;
                max_active.fetch_max(now, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(2)).await;
                active.fetch_sub(1, Ordering::SeqCst);
                completed.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }
        },
    ))
    .unwrap();
    assert_eq!(completed.load(Ordering::SeqCst), total);
    assert_eq!(active.load(Ordering::SeqCst), 0);
    assert!(
        max_active.load(Ordering::SeqCst) > 1,
        "snapshot writes must overlap instead of running serially"
    );
    assert!(
        max_active.load(Ordering::SeqCst) <= SNAPSHOT_WRITE_CONCURRENCY,
        "snapshot write fan-out must stay bounded"
    );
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
