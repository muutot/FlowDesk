use super::*;

use crate::runtime::tests::*;

#[test]
fn portable_config_persists_relative_db_paths_and_follows_moved_directory() {
    let root = config_test_dir("portable-config");
    let portable = root.join("portable");
    std::fs::create_dir_all(&portable).unwrap();

    let cfg = load_config_with(&portable, None, None).unwrap();
    assert_eq!(cfg.database.sqlite.path, "monitor.sqlite");
    let written: Value = serde_json::from_str(
        &std::fs::read_to_string(portable.join("config.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(written["database"]["sqlite"]["path"], "monitor.sqlite");

    let (prepared, db_dir, log_dir) =
        prepare_runtime_config(&portable, RuntimeMode::DesktopPortable).unwrap();
    assert_eq!(db_dir, portable.join("db"));
    assert_eq!(
        PathBuf::from(&prepared.database.sqlite.path),
        db_dir.join("monitor.sqlite")
    );
    assert_eq!(PathBuf::from(&prepared.log.file), log_dir.join("monitor.log"));

    let moved = root.join("moved");
    std::fs::rename(&portable, &moved).unwrap();
    let (moved_cfg, moved_db, _) =
        prepare_runtime_config(&moved, RuntimeMode::DesktopPortable).unwrap();
    assert_eq!(moved_db, moved.join("db"));
    assert_eq!(
        PathBuf::from(&moved_cfg.database.sqlite.path),
        moved_db.join("monitor.sqlite")
    );
    assert_eq!(
        PathBuf::from(&moved_cfg.log.file),
        moved.join("logs").join("monitor.log")
    );
    assert!(!PathBuf::from(&moved_cfg.database.sqlite.path).starts_with(&portable));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn relative_log_configs_resolve_once_under_logs_directory() {
    let dir = config_test_dir("log-paths");
    let write_cfg = |file: &str| {
        let mut cfg = Config::default();
        cfg.log.file = file.to_string();
        std::fs::write(
            dir.join("config.json"),
            serde_json::to_string_pretty(&cfg).unwrap(),
        )
        .unwrap();
    };

    // Legacy/default prefixed relative path is not nested under logs twice.
    write_cfg("logs/monitor.log");
    let (prepared, _, log_dir) =
        prepare_runtime_config(&dir, RuntimeMode::DesktopPortable).unwrap();
    assert_eq!(PathBuf::from(&prepared.log.file), log_dir.join("monitor.log"));

    write_cfg("logs/custom.log");
    let (prepared, _, log_dir) =
        prepare_runtime_config(&dir, RuntimeMode::DesktopPortable).unwrap();
    assert_eq!(PathBuf::from(&prepared.log.file), log_dir.join("custom.log"));

    write_cfg("custom.log");
    let (prepared, _, log_dir) =
        prepare_runtime_config(&dir, RuntimeMode::DesktopPortable).unwrap();
    assert_eq!(PathBuf::from(&prepared.log.file), log_dir.join("custom.log"));

    // Absolute operator paths keep their location.
    let absolute = dir.join("explicit.log");
    let absolute_text = absolute.to_string_lossy().to_string();
    write_cfg(&absolute_text);
    let (prepared, _, _) =
        prepare_runtime_config(&dir, RuntimeMode::DesktopPortable).unwrap();
    assert_eq!(prepared.log.file, absolute_text);

    // Paths escaping the logs directory are rejected.
    write_cfg("../outside.log");
    assert!(prepare_runtime_config(&dir, RuntimeMode::DesktopPortable).is_err());
    write_cfg("logs");
    assert!(prepare_runtime_config(&dir, RuntimeMode::DesktopPortable).is_err());

    // status() reports the resolved path.
    write_cfg("logs/custom.log");
    let (prepared, _, _) =
        prepare_runtime_config(&dir, RuntimeMode::DesktopPortable).unwrap();
    let mut rt = runtime();
    rt.config = prepared;
    assert_eq!(rt.status()["log_path"], rt.config.log.file.as_str());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn config_rejects_relative_db_paths_escaping_db_directory() {
    let dir = config_test_dir("escape-config");
    let mut cfg = Config::default();
    cfg.database.sqlite.path = "../outside.sqlite".into();
    std::fs::write(
        dir.join("config.json"),
        serde_json::to_string_pretty(&cfg).unwrap(),
    )
    .unwrap();
    let err = load_config_with(&dir, None, None).unwrap_err();
    assert!(err.contains("逃出"), "{err}");

    let mut cfg = Config::default();
    cfg.database.mongodb.fallback = Some(crate::config::FallbackConfig {
        path: "nested/../../outside.sqlite".into(),
        ..Default::default()
    });
    std::fs::write(
        dir.join("config.json"),
        serde_json::to_string_pretty(&cfg).unwrap(),
    )
    .unwrap();
    let err = load_config_with(&dir, None, None).unwrap_err();
    assert!(err.contains("逃出"), "{err}");

    let db_dir = dir.join("db");
    let mut path = "sub/../../outside.sqlite".to_string();
    assert!(resolve_db_path(&mut path, &db_dir).is_err());
    let mut path = String::new();
    assert!(resolve_db_path(&mut path, &db_dir).is_err());
    let mut path = "   ".to_string();
    assert!(resolve_db_path(&mut path, &db_dir).is_err());
    let mut path = ":memory:".to_string();
    resolve_db_path(&mut path, &db_dir).unwrap();
    assert_eq!(path, ":memory:");
    let absolute = dir.join("explicit.sqlite").to_string_lossy().to_string();
    let mut path = absolute.clone();
    resolve_db_path(&mut path, &db_dir).unwrap();
    assert_eq!(path, absolute);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn config_rejects_whitespace_only_sync_passphrase_and_keeps_empty_plaintext() {
    let dir = config_test_dir("sync-passphrase-config");
    let write_cfg = |target: &Path, passphrase: Option<&str>| {
        let mut cfg = Config::default();
        cfg.database.mongodb.sync = Some(flowdesk_common::config::MongoSyncConfig {
            passphrase: passphrase.map(str::to_string),
            device_id: None,
        });
        std::fs::write(
            target.join("config.json"),
            serde_json::to_string_pretty(&cfg).unwrap(),
        )
        .unwrap();
    };

    write_cfg(&dir, Some("   "));
    let err = load_config_with(&dir, None, None).unwrap_err();
    assert!(err.contains("空白"), "{err}");
    let err = prepare_runtime_config(&dir, RuntimeMode::CompatService).unwrap_err();
    assert!(err.contains("空白"), "{err}");

    // An inherited config with a whitespace-only passphrase must fail
    // before it is copied into the new data directory.
    let exe = dir.join("exe");
    let data = dir.join("data");
    std::fs::create_dir_all(&exe).unwrap();
    std::fs::create_dir_all(&data).unwrap();
    write_cfg(&exe, Some(" \t "));
    let err = load_config_with(&data, Some(&exe), None).unwrap_err();
    assert!(err.contains("空白"), "{err}");
    assert!(!data.join("config.json").exists());

    // `""` remains an explicit plaintext choice; a real passphrase loads.
    write_cfg(&dir, Some(""));
    let cfg = load_config_with(&dir, None, None).unwrap();
    let sync = cfg.database.mongodb.sync.as_ref().unwrap();
    assert_eq!(sync.validate_passphrase().unwrap(), None);

    write_cfg(&dir, Some("real-passphrase"));
    let cfg = load_config_with(&dir, None, None).unwrap();
    let sync = cfg.database.mongodb.sync.as_ref().unwrap();
    assert_eq!(
        sync.validate_passphrase().unwrap(),
        Some("real-passphrase")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn isolated_mode_ignores_existing_user_config_and_uses_temp_roots() {
    let dir = config_test_dir("isolated-config");
    let sentinel = dir.join("sentinel.sqlite");
    let mut user_cfg = Config::default();
    user_cfg.database.sqlite.path = sentinel.to_string_lossy().to_string();
    let existing = serde_json::to_string_pretty(&user_cfg).unwrap();
    std::fs::write(dir.join("config.json"), &existing).unwrap();
    let bare_db = dir.join("monitor.sqlite");
    std::fs::write(&bare_db, b"sentinel").unwrap();

    let (cfg, db_dir, log_dir) =
        prepare_runtime_config(&dir, RuntimeMode::TestIsolated).unwrap();
    assert_eq!(db_dir, dir.join("db"));
    assert_eq!(log_dir, dir.join("logs"));
    assert_eq!(
        PathBuf::from(&cfg.database.sqlite.path),
        db_dir.join("monitor.sqlite")
    );
    assert_eq!(PathBuf::from(&cfg.log.file), log_dir.join("monitor.log"));
    assert_eq!(
        std::fs::read_to_string(dir.join("config.json")).unwrap(),
        existing
    );
    assert!(!sentinel.exists());
    assert_eq!(std::fs::read(&bare_db).unwrap(), b"sentinel");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn legacy_config_and_bare_database_fallbacks_require_explicit_desktop_paths() {
    let root = config_test_dir("legacy-config");
    let exe = root.join("old-exe");
    let data = root.join("portable");
    let cwd = root.join("launch");
    let empty_exe = root.join("empty-exe");
    for dir in [&exe, &data, &cwd, &empty_exe] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let mut legacy_cfg = Config::default();
    legacy_cfg.database.sqlite.path = "legacy.sqlite".into();
    std::fs::write(
        exe.join("config.json"),
        serde_json::to_string_pretty(&legacy_cfg).unwrap(),
    )
    .unwrap();
    std::fs::write(cwd.join("monitor.sqlite"), b"bare").unwrap();

    // Without explicit desktop fallbacks a new root gets default relative paths.
    let plain = load_config_with(&data, None, None).unwrap();
    assert_eq!(plain.database.sqlite.path, "monitor.sqlite");

    // Removing the generated config and passing the exe dir adopts the old
    // config while keeping its relative path portable.
    std::fs::remove_file(data.join("config.json")).unwrap();
    let inherited = load_config_with(&data, Some(&exe), None).unwrap();
    assert_eq!(inherited.database.sqlite.path, "legacy.sqlite");

    // A bare working-directory monitor.sqlite is only adopted when the cwd
    // fallback is explicitly supplied (DesktopPortable).
    let adopted_data = root.join("portable-adopted");
    std::fs::create_dir_all(&adopted_data).unwrap();
    let adopted = load_config_with(&adopted_data, Some(&empty_exe), Some(&cwd)).unwrap();
    assert_eq!(
        PathBuf::from(&adopted.database.sqlite.path),
        cwd.join("monitor.sqlite")
    );
    let plain_data = root.join("portable-plain");
    std::fs::create_dir_all(&plain_data).unwrap();
    let plain = load_config_with(&plain_data, None, None).unwrap();
    assert_eq!(plain.database.sqlite.path, "monitor.sqlite");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn compat_service_adopts_bare_working_directory_database() {
    let dir = config_test_dir("compat-bare-db");
    let bare = dir.join("monitor.sqlite");
    std::fs::write(&bare, b"bare").unwrap();
    let cfg = load_config(&dir, RuntimeMode::CompatService).unwrap();
    assert_eq!(PathBuf::from(&cfg.database.sqlite.path), bare);
    let written: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join("config.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        written["database"]["sqlite"]["path"],
        bare.to_string_lossy().as_ref()
    );
    let (prepared, _db_dir, _log_dir) =
        prepare_runtime_config(&dir, RuntimeMode::CompatService).unwrap();
    assert_eq!(PathBuf::from(&prepared.database.sqlite.path), bare);

    let dir2 = config_test_dir("compat-config-db");
    let mut cfg = Config::default();
    cfg.database.sqlite.path = "custom.sqlite".into();
    std::fs::write(
        dir2.join("config.json"),
        serde_json::to_string_pretty(&cfg).unwrap(),
    )
    .unwrap();
    std::fs::write(dir2.join("monitor.sqlite"), b"bare").unwrap();
    let cfg = load_config(&dir2, RuntimeMode::CompatService).unwrap();
    assert_eq!(cfg.database.sqlite.path, "custom.sqlite");
    let (prepared, db_dir, _log_dir) =
        prepare_runtime_config(&dir2, RuntimeMode::CompatService).unwrap();
    assert_eq!(
        PathBuf::from(&prepared.database.sqlite.path),
        db_dir.join("custom.sqlite")
    );
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&dir2);
}

#[cfg(windows)]
#[test]
fn portable_prepare_restricts_config_db_and_log_directories() {
    struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let dir = std::env::temp_dir().join(format!(
        "flowdesk-portable-acl-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let _cleanup = Cleanup(dir.clone());
    let (_config, db_dir, log_dir) =
        prepare_runtime_config(&dir, RuntimeMode::DesktopPortable).unwrap();
    assert_eq!(db_dir, dir.join("db"));
    assert_eq!(log_dir, dir.join("logs"));
    assert!(
        crate::security::has_private_dacl(&dir.join("config.json")),
        "newly created config.json must have a private DACL"
    );
    assert!(crate::security::has_private_dacl(&db_dir));
    assert!(crate::security::has_private_dacl(&log_dir));
}

#[test]
fn persisted_config_round_trips_relative_paths_and_writes_atomically() {
    let dir = config_test_dir("persist-config");
    std::fs::create_dir_all(dir.join("db")).unwrap();
    let mut cfg = Config::default();
    cfg.port = 5001;
    cfg.listener = "native".into();
    cfg.save_interval_secs = 30;
    cfg.api_token = Some("token".into());
    cfg.log.level = "debug".into();
    cfg.log.file = "custom.log".into();
    cfg.database.sqlite.path = "custom.sqlite".into();
    cfg.database.mongodb.fallback = Some(crate::config::FallbackConfig {
        path: "fallback.sqlite".into(),
        ..Default::default()
    });
    cfg.database.mongodb.sync = Some(flowdesk_common::config::MongoSyncConfig {
        passphrase: Some("secret".into()),
        device_id: Some("dev-1".into()),
    });
    let saved = write_persisted_config(&dir, RuntimeMode::DesktopPortable, &cfg).unwrap();
    assert_eq!(
        serde_json::to_value(&saved).unwrap(),
        serde_json::to_value(&cfg).unwrap()
    );
    // Relative paths stay relative on disk (not the resolved runtime snapshot).
    let raw: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("config.json")).unwrap()).unwrap();
    assert_eq!(raw["database"]["sqlite"]["path"], "custom.sqlite");
    assert_eq!(
        raw["database"]["mongodb"]["fallback"]["path"],
        "fallback.sqlite"
    );
    assert_eq!(raw["log"]["file"], "custom.log");
    assert!(!dir.join("config.json.tmp").exists());

    let reread = read_persisted_config(&dir).unwrap();
    assert_eq!(
        serde_json::to_value(&reread).unwrap(),
        serde_json::to_value(&cfg).unwrap()
    );
    // Startup accepts what the editor wrote and resolves the relative paths.
    let (prepared, db_dir, log_dir) =
        prepare_runtime_config(&dir, RuntimeMode::DesktopPortable).unwrap();
    assert_eq!(
        PathBuf::from(&prepared.database.sqlite.path),
        db_dir.join("custom.sqlite")
    );
    assert_eq!(PathBuf::from(&prepared.log.file), log_dir.join("custom.log"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn persisted_config_save_keeps_old_file_when_validation_fails() {
    let dir = config_test_dir("persist-invalid");
    std::fs::create_dir_all(dir.join("db")).unwrap();
    let cfg = Config::default();
    write_persisted_config(&dir, RuntimeMode::TestIsolated, &cfg).unwrap();
    let before = std::fs::read_to_string(dir.join("config.json")).unwrap();

    let mut bad = cfg.clone();
    bad.database.sqlite.table = "bad table".into();
    let err = write_persisted_config(&dir, RuntimeMode::TestIsolated, &bad).unwrap_err();
    assert!(err.contains("database.sqlite.table"), "{err}");
    assert_eq!(
        std::fs::read_to_string(dir.join("config.json")).unwrap(),
        before
    );
    assert!(!dir.join("config.json.tmp").exists());

    // A missing file reads as defaults; a malformed file is reported instead of
    // being silently replaced by defaults.
    let empty = config_test_dir("persist-missing");
    assert_eq!(
        serde_json::to_value(read_persisted_config(&empty).unwrap()).unwrap(),
        serde_json::to_value(Config::default()).unwrap()
    );
    std::fs::write(empty.join("config.json"), "{ not json").unwrap();
    let err = read_persisted_config(&empty).unwrap_err();
    assert!(err.contains("config.json 无效"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&empty);
}

#[test]
fn config_validation_rejects_invalid_values() {
    use crate::config::FallbackConfig;
    use flowdesk_common::config::BackupConfig;
    let dir = config_test_dir("validate-config");
    std::fs::create_dir_all(dir.join("db")).unwrap();
    assert!(validate_config(&dir, &Config::default()).is_ok());

    let cases: Vec<(&str, Box<dyn Fn(&mut Config)>)> = vec![
        (
            "database.backend",
            Box::new(|c| c.database.backend = "postgres".into()),
        ),
        (
            "database.sqlite.path",
            Box::new(|c| c.database.sqlite.path = "../escape.sqlite".into()),
        ),
        (
            "database.sqlite.path",
            Box::new(|c| c.database.sqlite.path = String::new()),
        ),
        (
            "database.sqlite.path",
            Box::new(|c| c.database.sqlite.path = "   ".into()),
        ),
        (
            "database.sqlite.path",
            Box::new(|c| c.database.sqlite.path = "bad?.sqlite".into()),
        ),
        (
            "database.sqlite.table",
            Box::new(|c| c.database.sqlite.table = "1bad".into()),
        ),
        (
            "database.sqlite.table",
            Box::new(|c| c.database.sqlite.table = "bad-name".into()),
        ),
        (
            "database.sqlite.table",
            Box::new(|c| c.database.sqlite.table = String::new()),
        ),
        (
            "database.sqlite.table",
            Box::new(|c| c.database.sqlite.table = "order".into()),
        ),
        (
            "database.sqlite.table",
            Box::new(|c| c.database.sqlite.table = "sqlite_stats".into()),
        ),
        (
            "database.sqlite.backup.target",
            Box::new(|c| {
                c.database.sqlite.backup = Some(BackupConfig {
                    enable: true,
                    target: "s3".into(),
                    sync_on_start: false,
                    sync_mode: FallbackSyncMode::Immediate,
                });
            }),
        ),
        (
            "database.mongodb.fallback.path",
            Box::new(|c| {
                c.database.mongodb.fallback = Some(FallbackConfig {
                    path: "../fallback.sqlite".into(),
                    ..Default::default()
                });
            }),
        ),
        (
            "database.mongodb.fallback.table",
            Box::new(|c| {
                c.database.backend = "mongodb".into();
                c.database.mongodb.fallback = Some(FallbackConfig {
                    table: "bad name".into(),
                    ..Default::default()
                });
            }),
        ),
        (
            "database.mongodb.fallback.path",
            Box::new(|c| {
                c.database.backend = "mongodb".into();
                c.database.mongodb.fallback = Some(FallbackConfig {
                    path: "missing-dir/fallback.sqlite".into(),
                    ..Default::default()
                });
            }),
        ),
        (
            "database.mongodb.protocol",
            Box::new(|c| {
                c.database.backend = "mongodb".into();
                c.database.mongodb.protocol = "http".into();
            }),
        ),
        (
            "database.mongodb.database",
            Box::new(|c| {
                c.database.backend = "mongodb".into();
                c.database.mongodb.database = " ".into();
            }),
        ),
        (
            "database.mongodb.database",
            Box::new(|c| {
                c.database.backend = "mongodb".into();
                c.database.mongodb.database = "bad&db".into();
            }),
        ),
        (
            "database.mongodb.collection",
            Box::new(|c| {
                c.database.backend = "mongodb".into();
                c.database.mongodb.collection = String::new();
            }),
        ),
        (
            "database.mongodb.hosts",
            Box::new(|c| {
                c.database.backend = "mongodb".into();
                c.database.mongodb.hosts = Some(vec!["a b".into()]);
            }),
        ),
        (
            "database.mongodb.hosts",
            Box::new(|c| {
                c.database.backend = "mongodb".into();
                c.database.mongodb.hosts = Some(vec![String::new()]);
            }),
        ),
        (
            "database.mongodb.sync",
            Box::new(|c| {
                c.database.mongodb.sync = Some(flowdesk_common::config::MongoSyncConfig {
                    passphrase: Some("   ".into()),
                    device_id: None,
                });
            }),
        ),
        ("host", Box::new(|c| c.host = String::new())),
        ("host", Box::new(|c| c.host = "127.0.0.1 x".into())),
        ("port", Box::new(|c| c.port = 0)),
        (
            "listener",
            Box::new(|c| c.listener = "weird".into()),
        ),
        ("save_interval_secs", Box::new(|c| c.save_interval_secs = 0)),
        (
            "save_interval_secs",
            Box::new(|c| c.save_interval_secs = 301),
        ),
        (
            "log.file",
            Box::new(|c| c.log.file = "../outside.log".into()),
        ),
        ("log.file", Box::new(|c| c.log.file = String::new())),
        ("log.file", Box::new(|c| c.log.file = "logs".into())),
        (
            "log.level",
            Box::new(|c| c.log.level = "verbose".into()),
        ),
        (
            "log.rotation",
            Box::new(|c| c.log.rotation = "weekly".into()),
        ),
        ("log.retention_days", Box::new(|c| c.log.retention_days = 0)),
        (
            "log.retention_days",
            Box::new(|c| c.log.retention_days = 36_501),
        ),
        (
            "log.max_file_bytes",
            Box::new(|c| c.log.max_file_bytes = 0),
        ),
        (
            "log.max_file_bytes",
            Box::new(|c| c.log.max_file_bytes = c.log.max_total_bytes + 1),
        ),
        (
            "log.max_total_bytes",
            Box::new(|c| c.log.max_total_bytes = 0),
        ),
        (
            "activity_archive.keep_days",
            Box::new(|c| c.activity_archive.keep_days = 0),
        ),
        (
            "activity_archive.keep_days",
            Box::new(|c| c.activity_archive.keep_days = 36_501),
        ),
        (
            "foreground_segments.keep_days",
            Box::new(|c| c.foreground_segments.keep_days = 0),
        ),
        (
            "foreground_segments.keep_days",
            Box::new(|c| c.foreground_segments.keep_days = 36_501),
        ),
        (
            "api_token",
            Box::new(|c| c.api_token = Some("   ".into())),
        ),
    ];
    for (field, mutate) in cases {
        let mut cfg = Config::default();
        mutate(&mut cfg);
        let err = validate_config(&dir, &cfg).expect_err(field);
        assert!(err.contains(field), "{field}: {err}");
    }

    // A disabled backup keeps ignoring its target, matching startup behavior.
    let mut disabled_backup = Config::default();
    disabled_backup.database.sqlite.backup = Some(BackupConfig {
        enable: false,
        target: "s3".into(),
        sync_on_start: false,
        sync_mode: FallbackSyncMode::Immediate,
    });
    assert!(validate_config(&dir, &disabled_backup).is_ok());

    // Inactive topology fields are ignored like startup ignores them: a MongoDB
    // primary does not open the SQLite path/table, and a SQLite primary with
    // backup disabled does not construct a MongoDB backend.
    let mut mongo_ignores_sqlite = Config::default();
    mongo_ignores_sqlite.database.backend = "mongodb".into();
    mongo_ignores_sqlite.database.sqlite.path = "missing-dir/main.sqlite".into();
    mongo_ignores_sqlite.database.sqlite.table = "bad name".into();
    mongo_ignores_sqlite.database.sqlite.backup = Some(BackupConfig {
        enable: true,
        target: "s3".into(),
        sync_on_start: false,
        sync_mode: FallbackSyncMode::Immediate,
    });
    assert!(validate_config(&dir, &mongo_ignores_sqlite).is_ok());

    let mut sqlite_ignores_mongo = Config::default();
    sqlite_ignores_mongo.database.mongodb.protocol = "http".into();
    sqlite_ignores_mongo.database.mongodb.database = String::new();
    sqlite_ignores_mongo.database.mongodb.collection = String::new();
    sqlite_ignores_mongo.database.mongodb.auth_source = "admin&ssl=false".into();
    sqlite_ignores_mongo.database.mongodb.replica_set = Some("rs 1".into());
    sqlite_ignores_mongo.database.mongodb.hosts = Some(vec!["a b".into()]);
    assert!(validate_config(&dir, &sqlite_ignores_mongo).is_ok());

    // A disabled MongoDB fallback is not opened and its path details are
    // ignored; enabling it validates parent and table again.
    let mut disabled_fallback = Config::default();
    disabled_fallback.database.backend = "mongodb".into();
    disabled_fallback.database.mongodb.fallback = Some(FallbackConfig {
        enable: false,
        path: "missing-dir/fallback.sqlite".into(),
        table: "bad name".into(),
        ..Default::default()
    });
    assert!(validate_config(&dir, &disabled_fallback).is_ok());
    disabled_fallback
        .database
        .mongodb
        .fallback
        .as_mut()
        .unwrap()
        .enable = true;
    let err = validate_config(&dir, &disabled_fallback).unwrap_err();
    assert!(err.contains("database.mongodb.fallback.path"), "{err}");

    // Empty authSource and empty hosts are valid URI-building choices;
    // replicaSet/authSource/appName are percent-encoded by build_uri, so
    // spaces, non-ASCII and URI punctuation are accepted there too.
    let mut empty_mongo_fields = Config::default();
    empty_mongo_fields.database.backend = "mongodb".into();
    empty_mongo_fields.database.mongodb.auth_source = String::new();
    empty_mongo_fields.database.mongodb.hosts = Some(Vec::new());
    empty_mongo_fields.database.mongodb.replica_set = Some(String::new());
    empty_mongo_fields.database.mongodb.app_name = Some(String::new());
    assert!(validate_config(&dir, &empty_mongo_fields).is_ok());
    empty_mongo_fields.database.mongodb.auth_source = "a/b".into();
    empty_mongo_fields.database.mongodb.replica_set = Some("rs 1&x".into());
    empty_mongo_fields.database.mongodb.app_name =
        Some("FlowDesk 桌面 & connectTimeoutMS=1".into());
    assert!(validate_config(&dir, &empty_mongo_fields).is_ok());

    // Invalid database targets are rejected explicitly: a parent that is a
    // file, or a SQLite path that points at an existing directory.
    let mut parent_is_file = Config::default();
    let parent_file = dir.join("db").join("not_a_dir");
    std::fs::write(&parent_file, b"x").unwrap();
    parent_is_file.database.sqlite.path = "not_a_dir/main.sqlite".into();
    let err = validate_config(&dir, &parent_is_file).unwrap_err();
    assert!(err.contains("不是目录"), "{err}");
    let mut target_is_dir = Config::default();
    let target_dir = dir.join("db").join("folder.sqlite");
    std::fs::create_dir_all(&target_dir).unwrap();
    target_is_dir.database.sqlite.path = "folder.sqlite".into();
    let err = validate_config(&dir, &target_is_dir).unwrap_err();
    assert!(err.contains("指向目录"), "{err}");

    // A full valid configuration (MongoDB primary, fallback, E2E sync, custom
    // log) is accepted.
    let mut full = Config::default();
    full.database.backend = "mongodb".into();
    full.database.mongodb.protocol = "mongodb+srv".into();
    full.database.mongodb.hosts = Some(vec![
        "cluster0.example.net".into(),
        "cluster1.example.net:27017".into(),
    ]);
    full.database.mongodb.replica_set = Some("rs0".into());
    full.database.mongodb.app_name = Some("FlowDesk".into());
    full.database.mongodb.fallback = Some(FallbackConfig {
        path: "fallback.sqlite".into(),
        table: "daily_stats".into(),
        ..Default::default()
    });
    full.database.mongodb.sync = Some(flowdesk_common::config::MongoSyncConfig {
        passphrase: Some("secret".into()),
        device_id: None,
    });
    full.log.file = "logs/app.log".into();
    full.listener = "native".into();
    full.save_interval_secs = 300;
    assert!(validate_config(&dir, &full).is_ok());

    // `:memory:` and existing absolute database paths stay allowed.
    let mut memory = Config::default();
    memory.database.sqlite.path = ":memory:".into();
    assert!(validate_config(&dir, &memory).is_ok());
    memory.database.sqlite.path = dir.join("custom.sqlite").to_string_lossy().to_string();
    assert!(validate_config(&dir, &memory).is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn persisted_config_save_is_blocked_when_sync_journal_target_changes() {
    let dir = config_test_dir("journal-config");
    std::fs::create_dir_all(dir.join("db")).unwrap();
    let cfg = Config::default();
    write_persisted_config(&dir, RuntimeMode::TestIsolated, &cfg).unwrap();
    std::fs::write(dir.join("sync_journal.json"), "{}").unwrap();

    let mut moved_table = cfg.clone();
    moved_table.database.sqlite.table = "other_stats".into();
    let err = write_persisted_config(&dir, RuntimeMode::TestIsolated, &moved_table).unwrap_err();
    assert!(err.contains("sync_journal.json"), "{err}");
    let mut moved_backend = cfg.clone();
    moved_backend.database.backend = "mongodb".into();
    let err = write_persisted_config(&dir, RuntimeMode::TestIsolated, &moved_backend).unwrap_err();
    assert!(err.contains("sync_journal.json"), "{err}");

    // Preferences that do not change the sync target stay editable.
    let mut edited = cfg.clone();
    edited.host = "127.0.0.2".into();
    edited.save_interval_secs = 90;
    assert!(write_persisted_config(&dir, RuntimeMode::TestIsolated, &edited).is_ok());

    std::fs::remove_file(dir.join("sync_journal.json")).unwrap();
    assert!(write_persisted_config(&dir, RuntimeMode::TestIsolated, &moved_table).is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn persisted_config_save_blocks_enabling_e2e_sync_while_journal_pending() {
    let dir = config_test_dir("journal-sync");
    std::fs::create_dir_all(dir.join("db")).unwrap();
    let mut cfg = Config::default();
    cfg.database.backend = "mongodb".into();
    write_persisted_config(&dir, RuntimeMode::TestIsolated, &cfg).unwrap();
    std::fs::write(dir.join("sync_journal.json"), "{}").unwrap();

    // Enabling E2E changes the MongoDB backend identity from device "" to the
    // generated/`.device_id` device even when `sync.device_id` stays unset.
    std::fs::write(dir.join(".device_id"), "dev-from-file").unwrap();
    let mut enabled = cfg.clone();
    enabled.database.mongodb.sync = Some(flowdesk_common::config::MongoSyncConfig {
        passphrase: Some("pass phrase".into()),
        device_id: None,
    });
    let err = write_persisted_config(&dir, RuntimeMode::TestIsolated, &enabled).unwrap_err();
    assert!(err.contains("sync_journal.json"), "{err}");

    let mut explicit_device = enabled.clone();
    explicit_device.database.mongodb.sync.as_mut().unwrap().device_id = Some("dev-other".into());
    let err =
        write_persisted_config(&dir, RuntimeMode::TestIsolated, &explicit_device).unwrap_err();
    assert!(err.contains("sync_journal.json"), "{err}");

    // The same active sync + device keeps the identity when only the
    // passphrase changes; the pending journal does not block that edit.
    std::fs::remove_file(dir.join("sync_journal.json")).unwrap();
    write_persisted_config(&dir, RuntimeMode::TestIsolated, &explicit_device).unwrap();
    std::fs::write(dir.join("sync_journal.json"), "{}").unwrap();
    let mut same_target = explicit_device.clone();
    same_target.database.mongodb.sync.as_mut().unwrap().passphrase =
        Some("another passphrase".into());
    assert!(write_persisted_config(&dir, RuntimeMode::TestIsolated, &same_target).is_ok());

    // Without a readable current config the pending journal's target cannot be
    // confirmed, so saving is refused instead of overwriting it blindly.
    std::fs::write(dir.join("config.json"), "not json").unwrap();
    let err = write_persisted_config(&dir, RuntimeMode::TestIsolated, &same_target).unwrap_err();
    assert!(err.contains("无法读取当前 config.json"), "{err}");
    std::fs::remove_file(dir.join("config.json")).unwrap();
    let err = write_persisted_config(&dir, RuntimeMode::TestIsolated, &same_target).unwrap_err();
    assert!(err.contains("找不到当前 config.json"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn persisted_config_journal_guard_uses_stored_identity_and_ignores_inactive_fields() {
    let dir = config_test_dir("journal-identity");
    std::fs::create_dir_all(dir.join("db")).unwrap();
    let mut cfg = Config::default();
    cfg.database.backend = "mongodb".into();
    write_persisted_config(&dir, RuntimeMode::TestIsolated, &cfg).unwrap();
    let identity = target_identity(&dir, &cfg).identity().unwrap();
    std::fs::write(
        dir.join("sync_journal.json"),
        serde_json::json!({ "identity": identity }).to_string(),
    )
    .unwrap();

    // Editing inactive SQLite fields does not change the MongoDB target.
    let mut inactive_edit = cfg.clone();
    inactive_edit.database.sqlite.table = "other_stats".into();
    inactive_edit.database.sqlite.path = "other.sqlite".into();
    assert!(write_persisted_config(&dir, RuntimeMode::TestIsolated, &inactive_edit).is_ok());

    // Editing the active target is rejected while the journal is pending.
    let mut active_edit = inactive_edit.clone();
    active_edit.database.mongodb.collection = "other_daily".into();
    let err = write_persisted_config(&dir, RuntimeMode::TestIsolated, &active_edit).unwrap_err();
    assert!(err.contains("sync_journal.json"), "{err}");

    // Even a config identical to the on-disk file is refused when that file
    // already differs from the journal's stored target identity.
    std::fs::write(
        dir.join("config.json"),
        serde_json::to_string_pretty(&active_edit).unwrap(),
    )
    .unwrap();
    let err = write_persisted_config(&dir, RuntimeMode::TestIsolated, &active_edit).unwrap_err();
    assert!(err.contains("sync_journal.json"), "{err}");

    // A legacy journal without identity falls back to comparing the old and
    // new persisted targets.
    std::fs::write(dir.join("sync_journal.json"), "{}").unwrap();
    let mut legacy_ok = active_edit.clone();
    legacy_ok.host = "127.0.0.3".into();
    assert!(write_persisted_config(&dir, RuntimeMode::TestIsolated, &legacy_ok).is_ok());
    let mut legacy_blocked = legacy_ok.clone();
    legacy_blocked.database.mongodb.database = "other_db".into();
    let err = write_persisted_config(&dir, RuntimeMode::TestIsolated, &legacy_blocked).unwrap_err();
    assert!(err.contains("sync_journal.json"), "{err}");

    // A journal that cannot be parsed cannot confirm the target either.
    std::fs::write(dir.join("sync_journal.json"), "not json").unwrap();
    let err = write_persisted_config(&dir, RuntimeMode::TestIsolated, &legacy_ok).unwrap_err();
    assert!(err.contains("无法解析当前同步目标"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn target_identity_mirrors_database_journal_identity_shape() {
    use crate::config::FallbackConfig;
    use flowdesk_common::config::{BackupConfig, MongoSyncConfig};

    let dir = config_test_dir("target-identity");
    std::fs::create_dir_all(dir.join("db")).unwrap();
    let sqlite_db = dir
        .join("db")
        .join("monitor.sqlite")
        .to_string_lossy()
        .to_string();
    let fallback_db = dir
        .join("db")
        .join("fallback.sqlite")
        .to_string_lossy()
        .to_string();

    let mut cfg = Config::default();
    assert_eq!(
        target_identity(&dir, &cfg).identity().unwrap(),
        format!("sqlite:{sqlite_db}:daily_stats|")
    );

    cfg.database.backend = "mongodb".into();
    cfg.database.mongodb.fallback = Some(FallbackConfig {
        enable: true,
        path: "fallback.sqlite".into(),
        table: "fb_stats".into(),
        ..Default::default()
    });
    assert_eq!(
        target_identity(&dir, &cfg).identity().unwrap(),
        format!("mongodb:input_core/daily_stats:|sqlite:{fallback_db}:fb_stats")
    );

    // Enabling sync without any device id file produces an unknown identity
    // (startup generates a fresh id), then an existing file supplies it.
    cfg.database.mongodb.sync = Some(MongoSyncConfig {
        passphrase: Some("secret".into()),
        device_id: None,
    });
    assert_eq!(target_identity(&dir, &cfg).identity(), None);
    std::fs::write(dir.join(".device_id"), "  dev-from-file\n").unwrap();
    assert_eq!(
        target_identity(&dir, &cfg).identity().unwrap(),
        format!("mongodb:input_core/daily_stats:dev-from-file|sqlite:{fallback_db}:fb_stats")
    );
    cfg.database.mongodb.sync.as_mut().unwrap().device_id = Some("  dev-explicit ".into());
    assert_eq!(
        target_identity(&dir, &cfg).identity().unwrap(),
        format!("mongodb:input_core/daily_stats:dev-explicit|sqlite:{fallback_db}:fb_stats")
    );

    // A plaintext sync passphrase (`""`) keeps the empty device suffix.
    cfg.database.mongodb.sync.as_mut().unwrap().passphrase = Some(String::new());
    assert_eq!(
        target_identity(&dir, &cfg).identity().unwrap(),
        format!("mongodb:input_core/daily_stats:|sqlite:{fallback_db}:fb_stats")
    );

    // A SQLite primary with an enabled MongoDB backup mirrors the fallback
    // MongoBackend built by `Database::new_sqlite`.
    let mut sqlite_backup = Config::default();
    sqlite_backup.database.sqlite.backup = Some(BackupConfig {
        enable: true,
        target: "MongoDB".into(),
        sync_on_start: false,
        sync_mode: FallbackSyncMode::Immediate,
    });
    sqlite_backup.database.mongodb.sync = Some(MongoSyncConfig {
        passphrase: Some("secret".into()),
        device_id: Some("dev-explicit".into()),
    });
    assert_eq!(
        target_identity(&dir, &sqlite_backup).identity().unwrap(),
        format!("sqlite:{sqlite_db}:daily_stats|mongodb:input_core/daily_stats:dev-explicit")
    );
    // Disabled backup has no fallback target.
    sqlite_backup
        .database
        .sqlite
        .backup
        .as_mut()
        .unwrap()
        .enable = false;
    assert_eq!(
        target_identity(&dir, &sqlite_backup).identity().unwrap(),
        format!("sqlite:{sqlite_db}:daily_stats|")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn runtime_save_marker_and_startup_reconcile_preserve_late_old_target_journal() {
    let dir = config_test_dir("runtime-target-marker");
    std::fs::create_dir_all(dir.join("db")).unwrap();
    let mut rt = runtime();
    rt.data_dir = dir.clone();
    rt.mode = RuntimeMode::DesktopPortable;

    let cfg_a = Config::default();
    let mut cfg_b = cfg_a.clone();
    cfg_b.database.sqlite.table = "other_stats".into();
    let identity_a = target_identity(&dir, &cfg_a).identity().unwrap();
    let identity_b = target_identity(&dir, &cfg_b).identity().unwrap();
    assert_ne!(identity_a, identity_b);
    let marker_path = running_target_marker_path(&dir);

    // Unrelated saves never leave a marker.
    let mut same_target = cfg_a.clone();
    same_target.host = "127.0.0.2".into();
    rt.save_persisted_config(&same_target).unwrap();
    assert!(!marker_path.exists());

    // Saving a target change records the still-running target.
    rt.save_persisted_config(&cfg_b).unwrap();
    let marker: RunningTargetMarker =
        serde_json::from_str(&std::fs::read_to_string(&marker_path).unwrap()).unwrap();
    assert_eq!(marker.running_target, identity_a);

    // The old process later writes a journal for its old target. Startup keeps
    // that journal as a backup instead of refusing the new target.
    let late_journal = serde_json::json!({
        "backend": "sqlite",
        "identity": identity_a,
        "dirty_dates": ["2026-12-31"],
        "pending_primary": [],
    })
    .to_string();
    std::fs::write(dir.join("sync_journal.json"), &late_journal).unwrap();
    reconcile_pending_target_change(&dir, &cfg_b);
    assert!(!marker_path.exists());
    assert!(!dir.join("sync_journal.json").exists());
    let backup = dir.join("sync_journal.previous-target.json");
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), late_journal);

    // A later target change never overwrites an existing backup.
    let mut cfg_c = cfg_b.clone();
    cfg_c.database.sqlite.table = "third_stats".into();
    rt.save_persisted_config(&cfg_c).unwrap();
    let identity_c = target_identity(&dir, &cfg_c).identity().unwrap();
    assert_ne!(identity_c, identity_b);
    assert_eq!(
        std::fs::read_to_string(&marker_path)
            .ok()
            .and_then(|text| serde_json::from_str::<RunningTargetMarker>(&text).ok())
            .map(|marker| marker.running_target),
        Some(identity_a)
    );
    std::fs::write(dir.join("sync_journal.json"), &late_journal).unwrap();
    reconcile_pending_target_change(&dir, &cfg_c);
    assert!(!marker_path.exists());
    assert!(!dir.join("sync_journal.json").exists());
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), late_journal);
    assert_eq!(
        std::fs::read_to_string(dir.join("sync_journal.previous-target.1.json")).unwrap(),
        late_journal
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn startup_reconcile_keeps_matching_or_unrelated_journals_and_clears_stale_markers() {
    fn write_marker(dir: &Path, identity: &str) {
        std::fs::write(
            running_target_marker_path(dir),
            serde_json::to_string(&RunningTargetMarker {
                running_target: identity.to_string(),
            })
            .unwrap(),
        )
        .unwrap();
    }

    // Reverting the config to the journal target keeps the journal.
    let dir = config_test_dir("reconcile-revert");
    std::fs::create_dir_all(dir.join("db")).unwrap();
    let cfg_a = Config::default();
    let mut cfg_b = cfg_a.clone();
    cfg_b.database.sqlite.table = "other_stats".into();
    let identity_a = target_identity(&dir, &cfg_a).identity().unwrap();
    write_marker(&dir, &identity_a);
    std::fs::write(
        dir.join("sync_journal.json"),
        serde_json::json!({ "identity": identity_a }).to_string(),
    )
    .unwrap();
    reconcile_pending_target_change(&dir, &cfg_a);
    assert!(!running_target_marker_path(&dir).exists());
    assert!(dir.join("sync_journal.json").exists());

    // A journal for an unrelated target is left for the database guard.
    let mut cfg_c = cfg_a.clone();
    cfg_c.database.sqlite.table = "third_stats".into();
    let identity_c = target_identity(&dir, &cfg_c).identity().unwrap();
    std::fs::write(dir.join("sync_journal.json"), serde_json::json!({ "identity": identity_c }).to_string()).unwrap();
    write_marker(&dir, &identity_a);
    reconcile_pending_target_change(&dir, &cfg_b);
    assert!(!running_target_marker_path(&dir).exists());
    assert!(dir.join("sync_journal.json").exists());

    // An unparseable journal retains the marker for a later retry.
    std::fs::write(dir.join("sync_journal.json"), "not json").unwrap();
    write_marker(&dir, &identity_a);
    reconcile_pending_target_change(&dir, &cfg_b);
    assert!(running_target_marker_path(&dir).exists());
    assert!(dir.join("sync_journal.json").exists());

    // No journal clears the marker.
    std::fs::remove_file(dir.join("sync_journal.json")).unwrap();
    reconcile_pending_target_change(&dir, &cfg_b);
    assert!(!running_target_marker_path(&dir).exists());

    // Saving back to the running target removes any marker.
    let mut rt = runtime();
    rt.data_dir = dir.clone();
    rt.save_persisted_config(&cfg_b).unwrap();
    assert!(running_target_marker_path(&dir).exists());
    rt.save_persisted_config(&cfg_a).unwrap();
    assert!(!running_target_marker_path(&dir).exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn runtime_config_editor_methods_read_and_save_the_persisted_file() {
    let dir = config_test_dir("runtime-config");
    std::fs::create_dir_all(dir.join("db")).unwrap();
    let mut rt = runtime();
    rt.data_dir = dir.clone();
    rt.mode = RuntimeMode::DesktopPortable;
    assert_eq!(rt.config_file(), dir.join("config.json"));
    let defaults = rt.persisted_config().unwrap();
    assert_eq!(defaults.database.sqlite.path, "monitor.sqlite");

    let mut edited = defaults.clone();
    edited.save_interval_secs = 45;
    edited.log.max_file_bytes = 2 * 1024 * 1024;
    let saved = rt.save_persisted_config(&edited).unwrap();
    assert_eq!(saved.save_interval_secs, 45);
    assert_eq!(rt.persisted_config().unwrap().save_interval_secs, 45);
    // The running runtime keeps its startup snapshot until the next launch.
    assert_eq!(rt.config.save_interval_secs, 60);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(windows)]
#[test]
fn portable_config_save_restricts_config_file_permissions() {
    let dir = config_test_dir("persist-acl");
    std::fs::create_dir_all(dir.join("db")).unwrap();
    write_persisted_config(&dir, RuntimeMode::DesktopPortable, &Config::default()).unwrap();
    assert!(
        crate::security::has_private_dacl(&dir.join("config.json")),
        "saved config.json must keep the private DACL"
    );
    assert!(!dir.join("config.json.tmp").exists());
    let _ = std::fs::remove_dir_all(&dir);
}
