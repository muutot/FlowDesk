//! Local read-only MCP stdio server over existing FlowDesk data.
//!
//! The entry point is `flowdesk-desktop --mcp-stdio [--data-dir <path>]`,
//! handled in `main()` before Tauri, single-instance, windows, tray or
//! notification initialization. It reads a consistent temporary snapshot of
//! the SQLite stores (never opening the source databases with SQLite) and
//! validated JSON documents, serves five read-only tools and exits on EOF.
//! It never listens on a port, creates a WebView, starts timers, writes into
//! the data directory or accesses the network.

mod protocol;
mod snapshot;
mod tools;

#[cfg(test)]
mod tests;

use std::fmt;
use std::path::{Path, PathBuf};

pub use protocol::run_stdio;

/// Maximum inclusive date span accepted by `get_range_summary`.
pub const MAX_RANGE_DAYS: i64 = 92;
/// Hard cap for the compact JSON payload of one tool result.
pub const MAX_RESPONSE_BYTES: usize = 64 * 1024;
/// Maximum `top_n` accepted by tools that rank apps/categories.
pub const MAX_TOP_N: usize = 20;

/// Machine-readable error used by tool results and protocol errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpError {
    pub code: &'static str,
    pub message: String,
}

impl McpError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn invalid_params(message: impl Into<String>) -> Self {
        Self::new("invalid_params", message)
    }
}

impl fmt::Display for McpError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for McpError {}

/// Resolve `--data-dir <path>` / `--data-dir=<path>` for the MCP entry point.
/// No flag means the portable data root beside the executable, matching the
/// desktop layout (`<root>/db/*.sqlite` and `<root>/*.json`). Unknown flags
/// are ignored for forward compatibility, like the desktop launch parser.
pub fn mcp_data_root(args: &[String], exe_dir: &Path) -> Result<PathBuf, String> {
    let mut root: Option<PathBuf> = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--data-dir" {
            let Some(value) = iter.next() else {
                return Err("--data-dir 缺少目录参数".to_string());
            };
            if value.trim().is_empty() {
                return Err("--data-dir 缺少目录参数".to_string());
            }
            root = Some(PathBuf::from(value));
        } else if let Some(value) = arg.strip_prefix("--data-dir=") {
            if value.trim().is_empty() {
                return Err("--data-dir 缺少目录参数".to_string());
            }
            root = Some(PathBuf::from(value));
        }
    }
    Ok(root.unwrap_or_else(|| exe_dir.to_path_buf()))
}

#[cfg(test)]
mod arg_tests {
    use super::*;

    #[test]
    fn data_root_defaults_to_exe_dir_and_reads_both_flag_forms() {
        let exe = Path::new("C:/portable/FlowDesk");
        let args = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            mcp_data_root(&args(&["flowdesk-desktop.exe", "--mcp-stdio"]), exe).unwrap(),
            exe.to_path_buf()
        );
        assert_eq!(
            mcp_data_root(
                &args(&["flowdesk-desktop.exe", "--mcp-stdio", "--data-dir", "D:/data"]),
                exe
            )
            .unwrap(),
            PathBuf::from("D:/data")
        );
        assert_eq!(
            mcp_data_root(
                &args(&["flowdesk-desktop.exe", "--data-dir=E:/isolated", "--mcp-stdio"]),
                exe
            )
            .unwrap(),
            PathBuf::from("E:/isolated")
        );
        assert!(mcp_data_root(&args(&["flowdesk-desktop.exe", "--mcp-stdio", "--data-dir"]), exe).is_err());
        assert!(mcp_data_root(
            &args(&["flowdesk-desktop.exe", "--mcp-stdio", "--data-dir="]),
            exe
        )
        .is_err());
    }
}
