pub use flowdesk_common::config::{
    DatabaseConfig, FallbackConfig, FallbackSyncMode, MongoConfig, SqliteConfig,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub database: DatabaseConfig,
    /// Bind address. Defaults to loopback: the API exposes sensitive
    /// keystroke statistics, so it must not be reachable from other machines
    /// unless explicitly opted in (set `api_token` when binding a non-loopback
    /// address).
    #[serde(default = "default_host")]
    pub host: String,
    pub port: u16,
    pub listener: String,
    #[serde(default = "default_save_interval")]
    pub save_interval_secs: u64,
    /// Optional shared secret required on sensitive API routes (import,
    /// export, progress, key counts, history, daily statistics, network and
    /// live events). When unset, requests are only accepted from loopback /
    /// same-origin browser contexts.
    #[serde(default)]
    pub api_token: Option<String>,
    #[serde(default)]
    pub log: LogConfig,
    #[serde(default)]
    pub activity_archive: ActivityArchiveConfig,
    /// Aggregate daily upload/download traffic counters sampled from the OS
    /// network interface counters. Independent of the input journal.
    #[serde(default)]
    pub network: NetworkConfig,
    // Historical configs may still carry an `update_mode` key; it has had no
    // effect since saves became idempotent full-day replaces. Serde ignores
    // unknown fields by default, so no compat alias is needed here.
}

/// Optional lossless compression of complete old UTC days of minute detail.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ActivityArchiveConfig {
    pub enabled: bool,
    pub keep_days: u64,
}
impl Default for ActivityArchiveConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            keep_days: 180,
        }
    }
}

/// Network traffic sampler toggle. The selected adapter is a local user
/// preference kept separately in the data directory, not in config.json.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkConfig {
    pub enabled: bool,
}
impl Default for NetworkConfig {
    fn default() -> Self {
        Self { enabled: true }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogConfig {
    #[serde(default = "default_log_level")]
    pub level: String,
    #[serde(default = "default_log_file")]
    pub file: String,
    #[serde(default = "default_log_rotation")]
    pub rotation: String,
    #[serde(default = "default_log_console")]
    pub console: bool,
    /// Keep at most this many local calendar days of this application's logs.
    #[serde(default = "default_log_retention_days")]
    pub retention_days: u64,
    /// Rotate between complete events once a file reaches this byte budget.
    #[serde(default = "default_log_max_file_bytes")]
    pub max_file_bytes: u64,
    /// Remove the oldest owned log files when their combined size exceeds this.
    #[serde(default = "default_log_max_total_bytes")]
    pub max_total_bytes: u64,
}

fn default_log_level() -> String {
    "info".to_string()
}
fn default_log_file() -> String {
    "logs/monitor.log".to_string()
}
fn default_log_rotation() -> String {
    "daily".to_string()
}
fn default_log_console() -> bool {
    true
}
fn default_log_retention_days() -> u64 {
    30
}
fn default_log_max_file_bytes() -> u64 {
    10 * 1024 * 1024
}
fn default_log_max_total_bytes() -> u64 {
    50 * 1024 * 1024
}

impl Default for LogConfig {
    fn default() -> Self {
        Self {
            level: default_log_level(),
            file: default_log_file(),
            rotation: default_log_rotation(),
            console: default_log_console(),
            retention_days: default_log_retention_days(),
            max_file_bytes: default_log_max_file_bytes(),
            max_total_bytes: default_log_max_total_bytes(),
        }
    }
}

fn default_save_interval() -> u64 {
    60
}

fn default_host() -> String {
    "127.0.0.1".to_string()
}

impl Default for Config {
    fn default() -> Self {
        Self {
            database: DatabaseConfig::default(),
            host: default_host(),
            port: 5000,
            #[cfg(windows)]
            listener: "rawinput".to_string(),
            #[cfg(not(windows))]
            listener: "rdev".to_string(),
            save_interval_secs: default_save_interval(),
            api_token: None,
            log: LogConfig::default(),
            activity_archive: ActivityArchiveConfig::default(),
            network: NetworkConfig::default(),
        }
    }
}

// Loading lives in runtime.rs `load_config` (portable layout + legacy
// migration); a duplicate `Config::load` drifted away from it and was removed.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_is_opt_in_and_partial_configuration_preserves_defaults() {
        let old = serde_json::to_value(Config::default()).unwrap();
        let mut old = old.as_object().unwrap().clone();
        old.remove("activity_archive");
        let config: Config = serde_json::from_value(serde_json::Value::Object(old)).unwrap();
        assert!(!config.activity_archive.enabled);
        assert_eq!(config.activity_archive.keep_days, 180);
        let selected: ActivityArchiveConfig = serde_json::from_str(r#"{"enabled":true}"#).unwrap();
        assert!(selected.enabled);
        assert_eq!(selected.keep_days, 180);
    }

    #[test]
    fn network_is_enabled_by_default_and_can_be_disabled() {
        let old = serde_json::to_value(Config::default()).unwrap();
        let mut old = old.as_object().unwrap().clone();
        old.remove("network");
        let config: Config = serde_json::from_value(serde_json::Value::Object(old)).unwrap();
        assert!(config.network.enabled);
        let disabled: NetworkConfig = serde_json::from_str(r#"{"enabled":false}"#).unwrap();
        assert!(!disabled.enabled);
        let empty: NetworkConfig = serde_json::from_str("{}").unwrap();
        assert!(empty.enabled);
    }

    #[test]
    fn old_log_configuration_receives_capacity_defaults() {
        let config: LogConfig = serde_json::from_str(
            r#"{"level":"warn","file":"logs/custom.log","rotation":"hourly","console":false}"#,
        )
        .unwrap();
        assert_eq!(config.retention_days, 30);
        assert_eq!(config.max_file_bytes, 10 * 1024 * 1024);
        assert_eq!(config.max_total_bytes, 50 * 1024 * 1024);
        assert_eq!(config.level, "warn");
        assert_eq!(config.file, "logs/custom.log");
        assert!(!config.console);
    }

    #[test]
    fn partial_config_objects_receive_container_defaults() {
        let config: Config =
            serde_json::from_str(r#"{"port":5001,"log":{"level":"debug"}}"#).unwrap();
        assert_eq!(config.port, 5001);
        assert_eq!(config.host, "127.0.0.1");
        assert_eq!(config.listener, Config::default().listener);
        assert_eq!(config.save_interval_secs, 60);
        assert!(config.api_token.is_none());
        assert_eq!(config.log.level, "debug");
        assert_eq!(config.database.backend, "sqlite");
        assert_eq!(config.database.sqlite.path, "monitor.sqlite");
        assert_eq!(config.database.sqlite.table, "daily_stats");
        assert_eq!(config.database.mongodb.database, "input_core");
        assert_eq!(config.database.mongodb.collection, "daily_stats");

        let partial: Config = serde_json::from_str(
            r#"{"database":{"backend":"sqlite","sqlite":{"path":"custom.sqlite"}}}"#,
        )
        .unwrap();
        assert_eq!(partial.database.sqlite.path, "custom.sqlite");
        assert_eq!(partial.database.sqlite.table, "daily_stats");
        assert_eq!(partial.database.mongodb.protocol, "mongodb");
        assert_eq!(partial.database.mongodb.database, "input_core");
        assert_eq!(partial.database.mongodb.auth_source, "admin");
        assert!(partial.database.mongodb.ssl);

        let with_token: Config =
            serde_json::from_str(r#"{"api_token":"s3cret"}"#).unwrap();
        assert_eq!(with_token.api_token.as_deref(), Some("s3cret"));
        assert_eq!(with_token.port, 5000);
    }
}
