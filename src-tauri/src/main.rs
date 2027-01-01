#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod app;
mod app_icons;
mod break_reminders;
mod cli;
mod commands;
mod desktop_actions;
mod init;
mod network_budget;
mod onboarding;
mod paths;
mod placement;
mod quick_capture;
mod reminder_actions;
mod reminders;
mod smoke;
mod startup;
mod state;
mod stats_events;
mod toast_identity;
mod tray;
mod ui_events;
mod update_http;
mod update_manager;
mod windows;

// Existing sibling modules (`desktop_actions.rs`, `ui_events.rs`) reach these
// through `super::...`; re-export them at the crate root so their paths stay
// unchanged.
pub(crate) use state::DesktopState;
pub(crate) use windows::{destroy_ui, show, show_overview_panel, show_quick_capture};

fn main() {
    // The stdio MCP entry point must branch before Tauri, single-instance,
    // windows, tray, notifications or logging initialization. It reads a
    // snapshot of local data, serves JSON-RPC on inherited stdio and exits on
    // EOF; it never creates a WebView or listens on a port.
    if let Some(code) = mcp_stdio_exit_code() {
        std::process::exit(code);
    }
    app::run();
}

fn mcp_stdio_exit_code() -> Option<i32> {
    let args: Vec<String> = std::env::args().collect();
    if !args.iter().any(|arg| arg == "--mcp-stdio") {
        return None;
    }
    let exe_dir = match std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.to_path_buf()))
    {
        Some(dir) => dir,
        None => {
            eprintln!("无法确定 FlowDesk 数据目录；请使用 --data-dir 指定");
            return Some(2);
        }
    };
    let data_root = match flowdesk::mcp::mcp_data_root(&args, &exe_dir) {
        Ok(root) => root,
        Err(error) => {
            eprintln!("{error}");
            return Some(2);
        }
    };
    Some(flowdesk::mcp::run_stdio(data_root))
}
