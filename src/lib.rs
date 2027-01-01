//! FlowDesk core facade.
//!
//! Domain logic lives in workspace crates (`flowdesk-log`, `flowdesk-db`,
//! `flowdesk-todo`, `flowdesk-activity`, `flowdesk-capture`); this crate owns
//! configuration, security, the collector runtime and the HTTP API, and
//! re-exports the domain modules under their historical `flowdesk::*` paths.

pub mod api;
pub mod break_reminder;
pub mod config;
pub mod mcp;
pub mod period_report;
pub mod update;
pub mod runtime;
pub mod sessions;
pub mod security;
pub mod timeline;

pub use flowdesk_activity::{analytics, data};
#[cfg(test)]
pub(crate) use flowdesk_activity::activity_archive;
pub use flowdesk_capture::{
    app_monitor, categories, collection, foreground_time, listener, network_monitor,
};
pub use flowdesk_db as database;
pub(crate) use flowdesk_db::storage;
pub use flowdesk_log as log;
pub use flowdesk_log::{tdebug, terror, tinfo, ttrace, twarn};
pub use flowdesk_todo::{meeting, todo, todo_reminder};
