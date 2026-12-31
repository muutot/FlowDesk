use super::*;
use flowdesk_common::config::SqliteConfig;

fn test_cfg(path: &str) -> SqliteConfig {
    SqliteConfig {
        path: path.to_string(),
        table: "daily_stats".to_string(),
        backup: None,
    }
}

#[test]
fn day_snapshot_skips_unchanged_rows_and_replaces_lowered_peaks() {
    let backend = SqliteBackend::new(&test_cfg(":memory:"));
    let date = "2026-12-14";
    let counts = HashMap::from([("a".into(), 10)]);
    let mut apps = HashMap::from([
        ("editor.exe".into(), (8, 0)),
        ("browser.exe".into(), (2, 1)),
    ]);
    backend
        .upsert_day_snapshot(date, &counts, (3, 2), &apps)
        .unwrap();
    let saved = backend.conn.total_changes();
    backend
        .upsert_day_snapshot(date, &counts, (3, 2), &apps)
        .unwrap();
    assert_eq!(
        backend.conn.total_changes(),
        saved,
        "an identical snapshot must perform no row writes"
    );
    backend
        .upsert_day_snapshot(date, &counts, (1, 0), &apps)
        .unwrap();
    assert_eq!(
        backend.conn.total_changes(),
        saved + 1,
        "a lowered peak replaces the stored summary row exactly once"
    );
    assert_eq!(backend.get_daily_summary(date).unwrap(), Some((1, 0)));
    let saved = backend.conn.total_changes();

    apps.insert("editor.exe".into(), (9, 0));
    backend
        .upsert_day_snapshot(date, &counts, (1, 0), &apps)
        .unwrap();
    assert_eq!(
        backend.conn.total_changes() - saved,
        1,
        "only the changed app row should be written"
    );
    assert_eq!(backend.get_daily_app_stats_range(date, date).unwrap(), apps);
}

#[test]
fn day_snapshot_replaces_omitted_keys_and_removed_apps() {
    let backend = SqliteBackend::new(&test_cfg(":memory:"));
    let date = "2026-12-14";
    let original = HashMap::from([("a".into(), 10), ("b".into(), 8), ("unknown_42".into(), 5)]);
    let apps = HashMap::from([
        ("editor.exe".into(), (10, 0)),
        ("removed.exe".into(), (8, 0)),
    ]);
    backend
        .upsert_day_snapshot(date, &original, (3, 0), &apps)
        .unwrap();
    let replacement = HashMap::from([("a".into(), 4)]);
    let remaining = HashMap::from([("editor.exe".into(), (4, 0))]);
    backend
        .upsert_day_snapshot(date, &replacement, (3, 0), &remaining)
        .unwrap();
    assert_eq!(backend.get_stats_for_day(date).unwrap(), replacement);
    assert_eq!(
        backend.get_daily_app_stats_range(date, date).unwrap(),
        remaining
    );
    let saved = backend.conn.total_changes();
    backend
        .upsert_day_snapshot(date, &replacement, (3, 0), &remaining)
        .unwrap();
    assert_eq!(backend.conn.total_changes(), saved);

    backend
        .upsert_day_snapshot(date, &HashMap::new(), (3, 0), &HashMap::new())
        .unwrap();
    assert!(backend.get_stats_for_day(date).unwrap().is_empty());
    assert!(backend
        .get_daily_app_stats_range(date, date)
        .unwrap()
        .is_empty());
    assert!(!backend.get_dates().unwrap().iter().any(|d| d == date));
}

#[test]
fn day_snapshot_failure_rolls_back_all_tables_and_retry_is_absolute() {
    let backend = SqliteBackend::new(&test_cfg(":memory:"));
    let date = "2026-12-14";
    let original = HashMap::from([("a".into(), 2)]);
    let original_apps = HashMap::from([("old.exe".into(), (2, 0))]);
    backend
        .upsert_day_snapshot(date, &original, (2, 0), &original_apps)
        .unwrap();
    backend.conn.execute_batch(
        "CREATE TRIGGER reject_app_snapshot BEFORE INSERT ON daily_stats_app \
         WHEN NEW.app = 'fail.exe' BEGIN SELECT RAISE(ABORT, 'injected app save failure'); END;"
    ).unwrap();
    let updated = HashMap::from([("a".into(), 5)]);
    let updated_apps = HashMap::from([("fail.exe".into(), (5, 1))]);
    assert!(backend
        .upsert_day_snapshot(date, &updated, (5, 1), &updated_apps)
        .is_err());
    assert_eq!(backend.get_stats_for_day(date).unwrap(), original);
    assert_eq!(backend.get_daily_summary(date).unwrap(), Some((2, 0)));
    assert_eq!(
        backend.get_daily_app_stats_range(date, date).unwrap(),
        original_apps
    );
    assert!(
        backend.conn.is_autocommit(),
        "the failed snapshot must release its transaction"
    );

    backend
        .conn
        .execute_batch("DROP TRIGGER reject_app_snapshot")
        .unwrap();
    backend
        .upsert_day_snapshot(date, &updated, (5, 1), &updated_apps)
        .unwrap();
    assert_eq!(backend.get_stats_for_day(date).unwrap(), updated);
    assert_eq!(backend.get_daily_summary(date).unwrap(), Some((5, 1)));
    assert_eq!(
        backend.get_daily_app_stats_range(date, date).unwrap(),
        updated_apps
    );
    let saved = backend.conn.total_changes();
    backend
        .upsert_day_snapshot(date, &updated, (5, 1), &updated_apps)
        .unwrap();
    assert_eq!(backend.conn.total_changes(), saved);
}

#[test]
fn day_snapshot_works_with_existing_nullable_wide_schema() {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "flowdesk-snapshot-wide-{}-{unique}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("existing.sqlite");
    let b_column = label_to_column("b").unwrap();
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(&format!(
        "CREATE TABLE daily_stats (date TEXT PRIMARY KEY, c41 INTEGER, {b_column} INTEGER DEFAULT 0); \
         INSERT INTO daily_stats VALUES ('2026-12-14', NULL, 7); \
         INSERT INTO daily_stats VALUES ('2026-12-13', 9, 1);"
    )).unwrap();
    drop(conn);
    let backend = SqliteBackend::new(&test_cfg(path.to_str().unwrap()));
    let date = "2026-12-14";
    let counts = HashMap::from([("a".into(), 3), ("unknown_42".into(), 2)]);
    backend
        .upsert_day_snapshot(date, &counts, (2, 0), &HashMap::new())
        .unwrap();
    assert_eq!(backend.get_stats_for_day(date).unwrap(), counts);
    assert_eq!(
        backend.get_stats_for_day("2026-12-13").unwrap(),
        HashMap::from([("a".into(), 9), ("b".into(), 1)])
    );
    let saved = backend.conn.total_changes();
    backend
        .upsert_day_snapshot(date, &counts, (2, 0), &HashMap::new())
        .unwrap();
    assert_eq!(backend.conn.total_changes(), saved);
    drop(backend);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn day_snapshot_supports_more_than_a_thousand_known_columns() {
    let backend = SqliteBackend::new(&test_cfg(":memory:"));
    let definitions = (111..1116)
        .map(|n| format!("c{n} INTEGER NOT NULL DEFAULT 0"))
        .collect::<Vec<_>>()
        .join(", ");
    backend.conn.execute_batch(&format!(
        "DROP TABLE daily_stats; CREATE TABLE daily_stats (date TEXT PRIMARY KEY, {definitions});"
    )).unwrap();
    backend.load_known_columns();
    let counts = HashMap::from([("unknown_0".into(), 3)]);
    backend
        .upsert_day_snapshot("2026-12-14", &counts, (0, 0), &HashMap::new())
        .unwrap();
    assert_eq!(backend.get_stats_for_day("2026-12-14").unwrap(), counts);
    let saved = backend.conn.total_changes();
    backend
        .upsert_day_snapshot("2026-12-14", &counts, (0, 0), &HashMap::new())
        .unwrap();
    assert_eq!(backend.conn.total_changes(), saved);
}

#[test]
fn legacy_long_format_table_migrates_and_stays_writable() {
    let dir = std::env::temp_dir().join(format!(
        "km-legacy-migrate-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("legacy.sqlite");
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        "CREATE TABLE daily_stats (date TEXT PRIMARY KEY, data TEXT NOT NULL); \
         INSERT INTO daily_stats VALUES ('2024-01-01', '{\"a\":10,\"enter\":5}'); \
         INSERT INTO daily_stats VALUES ('2024-01-02', '{\"a\":3}'); \
         INSERT INTO daily_stats VALUES ('2024-01-03', '{}');",
    )
    .unwrap();
    drop(conn);

    let mut backend = SqliteBackend::new(&test_cfg(path.to_str().unwrap()));
    let day1 = backend.get_stats_for_day("2024-01-01").unwrap();
    assert_eq!(day1.get("a"), Some(&10));
    assert_eq!(day1.get("enter"), Some(&5));
    assert_eq!(
        backend.get_stats_for_day("2024-01-02").unwrap().get("a"),
        Some(&3)
    );
    assert!(backend
        .get_stats_for_day("2024-01-03")
        .unwrap()
        .is_empty());

    // The original table is kept as a backup with its legacy blobs intact.
    let conn = Connection::open(&path).unwrap();
    let backup_rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM daily_stats_legacy_backup",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(backup_rows, 3);
    let backup_blob: String = conn
        .query_row(
            "SELECT data FROM daily_stats_legacy_backup WHERE date='2024-01-01'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(backup_blob, "{\"a\":10,\"enter\":5}");
    let main_cols: Vec<String> = conn
        .prepare("PRAGMA table_info(daily_stats)")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(1))
        .unwrap()
        .filter_map(|r| r.ok())
        .collect();
    assert!(
        !main_cols.iter().any(|c| c.eq_ignore_ascii_case("data")),
        "migrated table must not retain the NOT NULL data column"
    );
    drop(conn);

    // Live saves and JSON imports both work on the migrated schema.
    backend
        .upsert_day_stats(
            "2024-01-01",
            &HashMap::from([("a".to_string(), 12u64)]),
        )
        .unwrap();
    assert_eq!(
        backend.get_stats_for_day("2024-01-01").unwrap().get("a"),
        Some(&12)
    );
    backend
        .import_from_json(
            r#"{"records":{"2024-02-01":{"a":2}}}"#,
            ImportMode::Overwrite,
        )
        .unwrap();
    assert_eq!(
        backend.get_stats_for_day("2024-02-01").unwrap().get("a"),
        Some(&2)
    );
    backend
        .import_from_json(
            r#"{"records":{"2024-02-01":{"a":3}}}"#,
            ImportMode::Merge,
        )
        .unwrap();
    assert_eq!(
        backend.get_stats_for_day("2024-02-01").unwrap().get("a"),
        Some(&5)
    );
    drop(backend);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn legacy_long_format_invalid_json_fails_and_keeps_original_table() {
    let dir = std::env::temp_dir().join(format!(
        "km-legacy-invalid-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("legacy.sqlite");
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        "CREATE TABLE daily_stats (date TEXT PRIMARY KEY, data TEXT NOT NULL); \
         INSERT INTO daily_stats VALUES ('2024-01-01', 'not-json');",
    )
    .unwrap();
    drop(conn);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = SqliteBackend::new(&test_cfg(path.to_str().unwrap()));
    }));
    assert!(result.is_err(), "invalid legacy data must fail startup");
    let conn = Connection::open(&path).unwrap();
    let blob: String = conn
        .query_row(
            "SELECT data FROM daily_stats WHERE date='2024-01-01'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(blob, "not-json", "rolled-back migration must keep rows");
    let backup_exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='daily_stats_legacy_backup'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(backup_exists, 0);
    drop(conn);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn legacy_table_drop_column_failure_uses_transactional_rebuild() {
    let dir = std::env::temp_dir().join(format!(
        "km-legacy-drop-fail-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("legacy.sqlite");
    let a_col = label_to_column("a").unwrap().into_owned();
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(&format!(
        "CREATE TABLE daily_stats (date TEXT PRIMARY KEY, {a_col} INTEGER NOT NULL DEFAULT 0, data TEXT NOT NULL); \
         CREATE INDEX idx_legacy_data ON daily_stats(data); \
         INSERT INTO daily_stats VALUES ('2024-01-01', 7, '{{\"a\":10,\"enter\":5}}');"
    ))
    .unwrap();
    drop(conn);
    let backend = SqliteBackend::new(&test_cfg(path.to_str().unwrap()));
    let stats = backend.get_stats_for_day("2024-01-01").unwrap();
    assert_eq!(stats.get("a"), Some(&10));
    assert_eq!(stats.get("enter"), Some(&5));
    let conn = Connection::open(&path).unwrap();
    let backup_rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM daily_stats_legacy_backup",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(backup_rows, 1);
    drop(conn);
    drop(backend);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn legacy_hybrid_table_without_index_still_rebuilds_and_merges_data() {
    let dir = std::env::temp_dir().join(format!(
        "km-legacy-hybrid-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("legacy.sqlite");
    let a_col = label_to_column("a").unwrap().into_owned();
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(&format!(
        "CREATE TABLE daily_stats (date TEXT PRIMARY KEY, {a_col} INTEGER NOT NULL DEFAULT 0, data TEXT NOT NULL); \
         INSERT INTO daily_stats VALUES ('2024-01-01', 7, '{{\"a\":10,\"enter\":5}}');"
    ))
    .unwrap();
    drop(conn);
    let backend = SqliteBackend::new(&test_cfg(path.to_str().unwrap()));
    let stats = backend.get_stats_for_day("2024-01-01").unwrap();
    assert_eq!(stats.get("a"), Some(&10), "JSON count must win over stale wide column");
    assert_eq!(stats.get("enter"), Some(&5));
    let conn = Connection::open(&path).unwrap();
    let has_data: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM pragma_table_info('daily_stats') WHERE name='data'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(has_data, 0);
    let backup_rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM daily_stats_legacy_backup",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(backup_rows, 1);
    let backup_data: String = conn
        .query_row(
            "SELECT data FROM daily_stats_legacy_backup WHERE date='2024-01-01'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(backup_data, "{\"a\":10,\"enter\":5}");
    drop(conn);
    drop(backend);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn legacy_flat_v2_table_migrates_and_stays_writable() {
    let dir = std::env::temp_dir().join(format!(
        "km-legacy-flat-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("legacy.sqlite");
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        "CREATE TABLE daily_stats (date TEXT, key TEXT, count INTEGER, \
         PRIMARY KEY (date, key)); \
         INSERT INTO daily_stats VALUES ('2024-01-01', 'a', 10); \
         INSERT INTO daily_stats VALUES ('2024-01-01', 'enter', 5); \
         INSERT INTO daily_stats VALUES ('2024-01-01', 'cmd_r', 3); \
         INSERT INTO daily_stats VALUES ('2024-01-01', 'meta_r', 4); \
         INSERT INTO daily_stats VALUES ('2024-01-02', 'a', 2);",
    )
    .unwrap();
    drop(conn);

    let backend = SqliteBackend::new(&test_cfg(path.to_str().unwrap()));
    let day1 = backend.get_stats_for_day("2024-01-01").unwrap();
    assert_eq!(day1.get("a"), Some(&10));
    assert_eq!(day1.get("enter"), Some(&5));
    assert_eq!(
        day1.get("meta_r"),
        Some(&7),
        "cmd_r and meta_r must aggregate into one column"
    );
    assert!(!day1.contains_key("cmd_r"));
    assert_eq!(
        backend.get_stats_for_day("2024-01-02").unwrap().get("a"),
        Some(&2)
    );
    assert_eq!(
        backend.get_dates().unwrap(),
        vec!["2024-01-01".to_string(), "2024-01-02".to_string()]
    );

    // Wide-table snapshots with new columns must work after migration.
    let snapshot = HashMap::from([("a".to_string(), 12u64), ("b".to_string(), 1u64)]);
    backend
        .upsert_day_snapshot("2024-01-01", &snapshot, (4, 1), &HashMap::new())
        .unwrap();
    assert_eq!(backend.get_stats_for_day("2024-01-01").unwrap(), snapshot);
    drop(backend);

    // Original flat rows are preserved in the backup table and the main
    // table no longer has the flat schema.
    let conn = Connection::open(&path).unwrap();
    let backup_rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM daily_stats_legacy_backup",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(backup_rows, 5);
    let backup_cmd: i64 = conn
        .query_row(
            "SELECT \"count\" FROM daily_stats_legacy_backup \
             WHERE date='2024-01-01' AND \"key\"='cmd_r'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(backup_cmd, 3);
    let main_cols: Vec<String> = conn
        .prepare("PRAGMA table_info(daily_stats)")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(1))
        .unwrap()
        .filter_map(|r| r.ok())
        .collect();
    assert!(main_cols.iter().any(|c| c.eq_ignore_ascii_case("date")));
    assert!(
        !main_cols.iter().any(|c| c.eq_ignore_ascii_case("key")),
        "migrated table must not keep the flat key column"
    );
    drop(conn);

    // Re-opening the migrated database is a no-op (idempotent migration).
    let reopened = SqliteBackend::new(&test_cfg(path.to_str().unwrap()));
    assert_eq!(reopened.get_stats_for_day("2024-01-01").unwrap(), snapshot);
    assert_eq!(
        reopened.get_stats_for_day("2024-01-02").unwrap().get("a"),
        Some(&2)
    );
    drop(reopened);
    let _ = std::fs::remove_dir_all(&dir);
}

fn assert_flat_legacy_migration_fails(
    case: &str,
    inserts: &str,
    expected_rows: &[(&str, &str, i64)],
    expected_error: &str,
) {
    let dir = std::env::temp_dir().join(format!(
        "km-legacy-flat-{}-{}-{}",
        case,
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("legacy.sqlite");
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(&format!(
        "CREATE TABLE daily_stats (date TEXT, key TEXT, count INTEGER, \
         PRIMARY KEY (date, key)); {inserts}"
    ))
    .unwrap();
    drop(conn);

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = SqliteBackend::new(&test_cfg(path.to_str().unwrap()));
    }));
    let payload = result
        .err()
        .expect("invalid legacy flat table must fail startup");
    let message = payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied())
        .unwrap_or("");
    assert!(
        message.contains(expected_error),
        "unexpected startup error: {message}"
    );

    let conn = Connection::open(&path).unwrap();
    let rows: Vec<(String, String, i64)> = conn
        .prepare("SELECT date, \"key\", \"count\" FROM daily_stats ORDER BY date, \"key\"")
        .unwrap()
        .query_map([], |row| -> rusqlite::Result<(String, String, i64)> {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let expected: Vec<(String, String, i64)> = expected_rows
        .iter()
        .map(|(date, key, count)| (date.to_string(), key.to_string(), *count))
        .collect();
    assert_eq!(rows, expected, "failed migration must keep original rows");
    let backup_exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master \
             WHERE type='table' AND name='daily_stats_legacy_backup'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(backup_exists, 0, "no backup table may be left behind");
    drop(conn);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn legacy_flat_invalid_count_fails_and_keeps_original_table() {
    assert_flat_legacy_migration_fails(
        "bad-count",
        "INSERT INTO daily_stats VALUES ('2024-01-01', 'a', 10); \
         INSERT INTO daily_stats VALUES ('2024-01-02', 'a', -5);",
        &[("2024-01-01", "a", 10), ("2024-01-02", "a", -5)],
        "计数无效",
    );
}

#[test]
fn legacy_flat_unmappable_label_fails_and_keeps_original_table() {
    assert_flat_legacy_migration_fails(
        "bad-label",
        "INSERT INTO daily_stats VALUES ('2024-01-01', 'a', 10); \
         INSERT INTO daily_stats VALUES ('2024-01-01', 'bogus_key', 3);",
        &[("2024-01-01", "a", 10), ("2024-01-01", "bogus_key", 3)],
        "无法映射到宽表列",
    );
}

#[test]
fn legacy_flat_aggregate_overflow_fails_and_keeps_original_table() {
    assert_flat_legacy_migration_fails(
        "overflow",
        "INSERT INTO daily_stats VALUES ('2024-01-02', 'cmd_r', 9223372036854775807); \
         INSERT INTO daily_stats VALUES ('2024-01-02', 'meta_r', 1);",
        &[
            ("2024-01-02", "cmd_r", i64::MAX),
            ("2024-01-02", "meta_r", 1),
        ],
        "聚合失败",
    );
}

#[test]
fn import_rejects_counts_outside_supported_range() {
    let mut backend = SqliteBackend::new(&test_cfg(":memory:"));
    let nested = format!(
        "{{\"records\":{{\"2024-01-01\":{{\"a\":{}}}}}}}",
        i64::MAX as u64 + 1
    );
    assert!(backend
        .import_from_json(&nested, ImportMode::Overwrite)
        .is_err());
    let flat = format!(
        "{{\"records\":[{{\"date\":\"2024-01-01\",\"key\":\"a\",\"count\":{}}}]}}",
        i64::MAX as u64 + 1
    );
    assert!(backend
        .import_from_json(&flat, ImportMode::Overwrite)
        .is_err());
    assert!(backend.get_stats_for_day("2024-01-01").unwrap().is_empty());
}

#[test]
fn import_merge_rejects_overflow_without_committing() {
    let mut backend = SqliteBackend::new(&test_cfg(":memory:"));
    backend
        .import_from_json(
            &format!(
                "{{\"records\":{{\"2024-01-01\":{{\"a\":{}}}}}}}",
                i64::MAX as u64 - 1
            ),
            ImportMode::Overwrite,
        )
        .unwrap();
    let err = backend
        .import_from_json(
            "{\"records\":{\"2024-01-01\":{\"a\":2}}}",
            ImportMode::Merge,
        )
        .unwrap_err();
    assert!(
        err.message.contains("overflow") || err.message.contains("maximum supported"),
        "{err}"
    );
    assert_eq!(
        backend.get_stats_for_day("2024-01-01").unwrap().get("a"),
        Some(&(i64::MAX as u64 - 1))
    );
}

#[test]
fn merge_import_propagates_read_row_error() {
    let mut backend = SqliteBackend::new(&test_cfg(":memory:"));
    let date = "2024-01-01";
    let a_col = label_to_column("a").unwrap().into_owned();
    let b_col = label_to_column("b").unwrap().into_owned();
    backend
        .upsert_day_stats(
            date,
            &HashMap::from([("a".to_string(), 10u64), ("b".to_string(), 4u64)]),
        )
        .unwrap();
    // Store TEXT in a data column so `read_wide_row` fails with a type error.
    backend
        .conn
        .execute_batch(&format!(
            "UPDATE daily_stats SET {a_col} = 'not-an-integer' WHERE date = '{date}'"
        ))
        .unwrap();

    let err = backend
        .import_from_json(
            &format!("{{\"records\":{{\"{date}\":{{\"b\":7}}}}}}"),
            ImportMode::Merge,
        )
        .unwrap_err();
    assert!(
        err.message.starts_with("row:"),
        "unexpected merge error: {err}"
    );

    // A failed Merge read must neither delete nor partially rewrite the row.
    let (a_raw, b_raw): (String, i64) = backend
        .conn
        .query_row(
            &format!("SELECT {a_col}, {b_col} FROM daily_stats WHERE date = ?1"),
            [date],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
        )
        .unwrap();
    assert_eq!(a_raw, "not-an-integer");
    assert_eq!(b_raw, 4);
}

#[test]
fn clear_all_removes_all_companion_tables() {
    let backend = SqliteBackend::new(&test_cfg(":memory:"));
    let mut data = HashMap::new();
    data.insert("a".to_string(), 10);
    backend.upsert_day_stats("2024-01-01", &data).unwrap();
    backend.upsert_daily_summary("2024-01-01", 3, 4).unwrap();
    let mut apps = HashMap::new();
    apps.insert("app.exe".to_string(), (5, 6));
    backend.upsert_daily_app_stats("2024-01-01", &apps).unwrap();
    backend.clear_all().unwrap();
    assert!(backend.get_stats_for_day("2024-01-01").unwrap().is_empty());
    assert_eq!(backend.get_daily_summary("2024-01-01").unwrap(), None);
    assert!(backend
        .get_daily_app_stats_range("2024-01-01", "2024-01-01")
        .unwrap()
        .is_empty());
}

#[test]
fn wide_roundtrip() {
    let cfg = test_cfg(":memory:");
    let backend = SqliteBackend::new(&cfg);
    let mut data = HashMap::new();
    data.insert("a".to_string(), 10);
    data.insert("enter".to_string(), 5);
    data.insert("unknown_42".to_string(), 3);
    data.insert("m_unknown_7".to_string(), 2);
    backend.upsert_day_stats("2024-01-01", &data).unwrap();
    let got = backend.get_stats_for_day("2024-01-01").unwrap();
    assert_eq!(got.get("a"), Some(&10));
    assert_eq!(got.get("enter"), Some(&5));
    assert_eq!(got.get("unknown_42"), Some(&3));
    assert_eq!(got.get("m_unknown_7"), Some(&2));
}

#[test]
fn unknown_keys_get_distinct_columns() {
    let cfg = test_cfg(":memory:");
    let backend = SqliteBackend::new(&cfg);
    let mut d1 = HashMap::new();
    d1.insert("unknown_42".to_string(), 1);
    d1.insert("unknown_99".to_string(), 2);
    backend.upsert_day_stats("2024-01-01", &d1).unwrap();
    let got = backend.get_stats_for_day("2024-01-01").unwrap();
    // Each unknown key keeps its own value (not merged into one bucket).
    assert_eq!(got.get("unknown_42"), Some(&1));
    assert_eq!(got.get("unknown_99"), Some(&2));
}

#[test]
fn range_aggregation() {
    let cfg = test_cfg(":memory:");
    let backend = SqliteBackend::new(&cfg);
    let mut d1 = HashMap::new();
    d1.insert("a".to_string(), 10);
    let mut d2 = HashMap::new();
    d2.insert("a".to_string(), 5);
    d2.insert("b".to_string(), 2);
    backend.upsert_day_stats("2024-01-01", &d1).unwrap();
    backend.upsert_day_stats("2024-01-02", &d2).unwrap();
    let range = backend
        .get_stats_for_range("2024-01-01", "2024-01-02")
        .unwrap();
    assert_eq!(range.get("a"), Some(&15));
    assert_eq!(range.get("b"), Some(&2));
}

#[test]
fn daily_totals() {
    let cfg = test_cfg(":memory:");
    let backend = SqliteBackend::new(&cfg);
    let mut d1 = HashMap::new();
    d1.insert("a".to_string(), 10);
    d1.insert("b".to_string(), 5);
    backend.upsert_day_stats("2024-01-01", &d1).unwrap();
    let totals = backend
        .get_daily_totals("2024-01-01", "2024-01-01")
        .unwrap();
    assert_eq!(totals, vec![("2024-01-01".to_string(), 15)]);
}

#[test]
fn merge_adds_to_existing() {
    let cfg = test_cfg(":memory:");
    let backend = SqliteBackend::new(&cfg);
    let mut d1 = HashMap::new();
    d1.insert("a".to_string(), 10);
    backend.upsert_day_stats("2024-01-01", &d1).unwrap();
    let mut inc = HashMap::new();
    inc.insert("a".to_string(), 5);
    inc.insert("b".to_string(), 3);
    backend.merge_incremental_stats("2024-01-01", &inc).unwrap();
    let got = backend.get_stats_for_day("2024-01-01").unwrap();
    assert_eq!(got.get("a"), Some(&15));
    assert_eq!(got.get("b"), Some(&3));
}

#[test]
fn upsert_day_snapshot_lowers_peak() {
    let cfg = test_cfg(":memory:");
    let backend = SqliteBackend::new(&cfg);
    backend.upsert_daily_summary("2024-01-01", 500, 400).unwrap();
    // Incremental summary upserts stay monotonic.
    backend.upsert_daily_summary("2024-01-01", 100, 80).unwrap();
    assert_eq!(
        backend.get_daily_summary("2024-01-01").unwrap(),
        Some((500, 400))
    );
    // A full-day snapshot replaces the stored peak, matching Overwrite
    // import semantics so an old high peak cannot come back.
    backend
        .upsert_day_snapshot(
            "2024-01-01",
            &HashMap::from([("a".to_string(), 10u64)]),
            (100, 80),
            &HashMap::new(),
        )
        .unwrap();
    assert_eq!(
        backend.get_daily_summary("2024-01-01").unwrap(),
        Some((100, 80))
    );
}

#[test]
fn validate_table_name_rejects_reserved_keywords_and_sqlite_prefix() {
    assert!(validate_table_name("daily_stats").is_ok());
    for name in [
        "order",
        "ORDER",
        "select",
        "group",
        "table",
        "returning",
        "sqlite_stats",
        "SQLITE_stats",
    ] {
        assert!(
            validate_table_name(name).is_err(),
            "{name} must be rejected before SQLite schema creation"
        );
    }
    // Names that only look reserved still work in unquoted CREATE TABLE.
    assert!(validate_table_name("key").is_ok());
    assert!(validate_table_name("temp").is_ok());
    assert!(validate_table_name("bad-name").is_err());
}
