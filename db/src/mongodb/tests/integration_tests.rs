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

    // Fallback mirroring reads through `read_day_rows`; in secure mode it
    // must also stay local to this device, never the cross-device aggregate.
    let rows_a =
        DatabaseBackend::read_day_rows(&backend_a, &["2026-12-03".to_string()]).unwrap();
    assert_eq!(rows_a[0].counts.get("a"), Some(&7));
    assert_eq!(rows_a[0].counts.get("c"), None);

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
    let rows_b =
        DatabaseBackend::read_day_rows(&backend_b, &["2026-12-03".to_string()]).unwrap();
    assert_eq!(rows_b[0].apps.get("code.exe"), Some(&(5, 2)));
    assert_eq!(rows_b[0].apps.get("browser.exe"), Some(&(1, 0)));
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
        .collection_client()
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
        .collection_client()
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
