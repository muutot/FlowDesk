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
