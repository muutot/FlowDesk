//! Network traffic statistics (upload/download), inspired by TrafficMonitor's
//! approach but written from scratch for FlowDesk.
//!
//! Windows does not expose a per-byte event for network traffic, so the only
//! way to measure it is to poll the OS interface counters (64-bit cumulative
//! octet counts) and integrate the deltas. This module:
//!
//!   * reads cumulative counters via the IP Helper API (`GetIfTable2` /
//!     `MIB_IF_ROW2`), skipping NDIS filter rows that mirror another
//!     adapter's counters and the software loopback;
//!   * samples every 5 s while no window is visible (one low-frequency
//!     sampler thread, matching the foreground-time sampler), and every 1 s
//!     only while a visible UI is subscribed to live speeds;
//!   * keeps an in-memory today total and writes one aggregate row per local
//!     date (upload/download bytes) into `network.sqlite` every 30 s when
//!     dirty, on pause, and on exit;
//!   * never stores URLs, domains, packet contents, addresses, or per-process
//!     traffic. The adapter picker only sees interface names held in memory;
//!     the chosen adapter is remembered by its GUID in `network-settings.json`.
//!
//! The selected adapter is one of:
//!   * `auto` — the hardware adapter with the largest cumulative traffic,
//!     re-evaluated when the current adapter stays idle for 30 s and another
//!     adapter has moved more bytes;
//!   * `all` — every connected (operational) adapter, excluding filter rows
//!     and loopback. VPN/tunnel adapters can overlap physical counters, so
//!     this mode may double-count tunnelled bytes;
//!   * `specific` — one adapter identified by its stable interface GUID.
//!
//! The pure `TrafficEngine` has no OS or clock dependencies, so accumulation,
//! counter-reset handling, auto-selection and day rollover are unit tested
//! without touching real network traffic.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{Local, Utc};
use parking_lot::{Condvar, Mutex};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

mod types;
mod engine;
mod store;
mod os;
mod monitor;
mod traffic_monitor;
mod budget;
#[cfg(test)]
mod tests;

#[allow(unused_imports)]
use types::*;
#[allow(unused_imports)]
use engine::*;
#[allow(unused_imports)]
use store::*;
#[allow(unused_imports)]
use os::*;
#[allow(unused_imports)]
use monitor::*;
#[allow(unused_imports)]
use traffic_monitor::*;
#[allow(unused_imports)]
use budget::*;


pub use types::SLOW_SAMPLE_MS;
pub use types::FAST_SAMPLE_MS;
pub use types::FLUSH_INTERVAL_MS;
pub use types::MAX_RATE_GAP_MS;
pub use types::AUTO_RESELECT_MS;
pub use types::DailyTraffic;
pub use types::NetworkSelection;
pub use types::SelectionMode;
pub use types::InterfaceSample;
pub use types::NetworkInterface;
pub use types::NetworkLive;
pub use types::MonthTraffic;
pub use types::TrafficTotals;
pub use types::NetworkReport;
pub use types::TrafficMonitorImportSummary;
pub use types::validate_backup_rows;
pub use traffic_monitor::format_traffic_monitor_history;
pub use traffic_monitor::parse_traffic_monitor_history;
pub use traffic_monitor::summarize_traffic_monitor_history;
pub use budget::*;
pub use engine::TickOutcome;
pub use engine::TrafficEngine;
pub use store::NetworkStore;
#[cfg(windows)]
pub use os::read_interfaces;
#[cfg(not(windows))]
pub use os::read_interfaces;
pub use monitor::NetworkMonitor;
