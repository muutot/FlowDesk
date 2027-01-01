#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod app;
mod app_icons;
mod cli;
mod commands;
mod desktop_actions;
mod init;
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
mod windows;

// Existing sibling modules (`desktop_actions.rs`, `ui_events.rs`) reach these
// through `super::...`; re-export them at the crate root so their paths stay
// unchanged.
pub(crate) use state::DesktopState;
pub(crate) use windows::{destroy_ui, show, show_overview_panel, show_quick_capture};

fn main() {
    app::run();
}
