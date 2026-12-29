use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use chrono::{Local, NaiveDate};
use tracing_subscriber::fmt;
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::time::FormatTime;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::Layer;
use tracing_subscriber::Registry;
use serde::{Deserialize, Serialize};

mod rolling;
mod init;
mod panic;
#[cfg(test)]
mod tests;

use rolling::*;

pub use rolling::flush_logs;
pub use init::init_logger;
pub use panic::CRASH_LOG_MAX_BYTES;
pub use panic::format_panic_record;
pub use panic::install_panic_logger;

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

/// Record a runtime error through the library tracing pipeline. Exposed so the
/// desktop binary can log without depending on `tracing` directly.
pub fn log_error(module: &str, message: &str) {
    crate::terror!(module, "{}", message);
}

/// Record a runtime warning through the library tracing pipeline.
pub fn log_warn(module: &str, message: &str) {
    crate::twarn!(module, "{}", message);
}

#[macro_export]
macro_rules! tinfo {
    ($module:expr, $($arg:tt)*) => {
        ::tracing::info!("[{}] {}", $module, format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! terror {
    ($module:expr, $($arg:tt)*) => {
        ::tracing::error!("[{}] {}", $module, format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! twarn {
    ($module:expr, $($arg:tt)*) => {
        ::tracing::warn!("[{}] {}", $module, format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! tdebug {
    ($module:expr, $($arg:tt)*) => {
        ::tracing::debug!("[{}] {}", $module, format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! ttrace {
    ($module:expr, $($arg:tt)*) => {
        ::tracing::trace!("[{}] {}", $module, format_args!($($arg)*))
    };
}
