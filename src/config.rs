pub use flowdesk_common::config::{
    DatabaseConfig, FallbackConfig, FallbackSyncMode, MongoConfig, SqliteConfig,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    pub database: DatabaseConfig,
    /// Bind address. Defaults to loopback: the API exposes sensitive
    /// keystroke statistics and has no authentication, so it must not be
    /// reachable from other machines unless explicitly opted in.
    #[serde(default = "default_host")]
    pub host: String,
    pub port: u16,
    pub listener: String,
    #[serde(default = "default_save_interval")]
    pub save_interval_secs: u64,
    #[serde(default)]
    pub log: LogConfig,
    // Historical configs may still carry an `update_mode` key; it has had no
    // effect since saves became idempotent full-day replaces. Serde ignores
    // unknown fields by default, so no compat alias is needed here.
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
            log: LogConfig::default(),
        }
    }
}

// Loading lives in runtime.rs `load_config` (portable layout + legacy
// migration); a duplicate `Config::load` drifted away from it and was removed.

#[cfg(test)]
mod tests {
    use super::*;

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
}
