//! Foreground app usage time ("screen time"), clean-room implemented.
//!
//! This is deliberately a DIFFERENT metric from the minute-level input
//! activity journal in `analytics`. There, an "active second" needs a real
//! keystroke/click. Here, an app counts as occupied while it holds the
//! foreground, even when the user is merely reading. The two must never be
//! mixed: the UI labels them separately.
//!
//! Design (all logic written from scratch, no third-party code copied):
//!   * A 5-second tick samples the foreground process basename and the
//!     keyboard/mouse idle time.
//!   * One open row is kept in memory. When the focus changes, the machine
//!     sleeps, or the row reaches `ROLL_AFTER_SECS`, the open row is sealed
//!     (`duration_secs = ended - started`) and a new one may be opened.
//!   * Idle time beyond `IDLE_AFTER_SECS` pauses accumulation: the row is
//!     sealed at the last input instant, so leaving a window open all night
//!     does not count as eight hours of work.
//!   * A wall-clock jump of more than `SLEEP_GAP_SECS` between two ticks is
//!     treated as sleep: the previous row is sealed at the PREVIOUS tick time,
//!     never at the post-wake clock.
//!   * Crash orphans (open rows with zero duration) are removed at startup.
//!
//! Privacy: only the process basename is stored. Window titles, URLs and key
//! content are never read.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use chrono::{Local, TimeZone, Timelike};
use parking_lot::Mutex;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

mod model;
mod store;
mod sampler;
mod time;
#[cfg(test)]
mod tests;

#[allow(unused_imports)]
use model::*;
#[allow(unused_imports)]
use time::*;
#[allow(unused_imports)]
use store::*;
#[allow(unused_imports)]
use sampler::*;

pub use model::UsageRow;
pub use model::Category;
pub use model::categorize;
pub use model::CategoryRow;
pub use model::DayUsage;
pub use model::HourBucket;
pub use model::UsageBackupRow;
pub use model::HourlyBackupRow;
pub use model::ForegroundSegment;
pub use model::SegmentBackupRow;
pub use time::now_secs;
#[cfg(windows)]
pub use time::idle_seconds;
#[cfg(not(windows))]
pub use time::idle_seconds;
pub use store::UsageStore;
pub use sampler::Sampler;

pub const POLL_SECS: u64 = 5;
/// Force a new row after this many seconds on the same app, so stats stay at
/// most this far behind and a single long row cannot hide a mid-app focus loss
/// that the sampler missed.
pub const ROLL_AFTER_SECS: i64 = 30;
/// No input for this long pauses accumulation (Hindsight-style idle grace).
pub const IDLE_AFTER_SECS: i64 = 180;
/// A wall-clock jump larger than this between ticks counts as sleep/suspend.
pub const SLEEP_GAP_SECS: i64 = 15;
