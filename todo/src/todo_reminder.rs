//! Desktop reminders for timed to-dos and meetings.
//!
//! Scheduling is deadline-driven, not polling: the loop computes the soonest
//! future reminder moment from the current lists and settings and sleeps exactly
//! until then (or until a list or the settings change). An idle schedule
//! therefore costs zero wake-ups — which is what the "tray mode stays
//! event-driven" rule in AGENTS.md asks for, and why this does not reuse a
//! fixed-interval timer.
//!
//! To-dos remind before and at their due date/time. Meetings remind before and
//! at each occurrence's start time, expanding recurring series with the same
//! rules as the calendar; ended occurrences and past moments are never replayed.
//!
//! Reminder bookkeeping is kept in memory only. A restart never replays past
//! moments: only reminders due within a short grace window around now fire, so
//! a reopened app stays quiet about deadlines and meetings that elapsed while
//! it was closed. Persisting "already notified" markers would risk swallowing
//! real reminders if the wall clock moved backwards, so that trade-off is
//! deliberately avoided.

use std::sync::Arc;
use std::time::Duration;

use chrono::{
    DateTime, FixedOffset, Local, LocalResult, NaiveDate, NaiveDateTime, NaiveTime, TimeZone,
};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::meeting::{MeetingItem, MeetingStore};
use crate::todo::{TodoItem, TodoStore};

mod clock;
mod meetings;
mod schedule;
mod snooze;
mod runner;
#[cfg(test)]
mod tests;

#[allow(unused_imports)]
use clock::*;
#[allow(unused_imports)]
use meetings::*;
#[allow(unused_imports)]
use schedule::*;
#[allow(unused_imports)]
use snooze::*;
#[allow(unused_imports)]
use runner::*;

pub use clock::{due_at, item_reminder};
pub use schedule::{due_reminders, next_wake, FiredSet};
pub use snooze::{
    make_snooze_entry, prune_stale_snoozes, snooze_key, upsert_snooze, SnoozeChoice, SnoozeEntry,
};
pub use runner::run;

/// How early a due-time reminder fires before the deadline.
pub const DEFAULT_LEAD_MINUTES: u64 = 15;
/// Bounds of the user-facing lead setting. A zero lead would silently mean
/// "no early reminder", which `enabled: false` already expresses.
pub const MIN_LEAD_MINUTES: u64 = 5;
pub const MAX_LEAD_MINUTES: u64 = 120;
/// Guard against a pathological sleep length (and keep the wake-up cheap).
const MAX_SLEEP: Duration = Duration::from_secs(24 * 60 * 60);
/// Minimum sleep so a burst of list changes cannot spin the loop.
const MIN_SLEEP: Duration = Duration::from_millis(250);
/// Only fire moments within this many seconds *before* now. Anything older was
/// missed while the app was closed (or across a restart) and must not replay.
const STALE_GRACE_SECS: i64 = 90;

/// Scheduler settings, persisted by the caller and handed to the loop through
/// a watch channel so a change takes effect on the next wake-up rather than
/// the next restart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReminderSettings {
    /// When false the loop stays asleep and fires nothing, even for moments
    /// that come due while it is disabled.
    pub enabled: bool,
    /// How many minutes before a deadline the early reminder fires.
    pub lead_minutes: u64,
}

impl Default for ReminderSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            lead_minutes: DEFAULT_LEAD_MINUTES,
        }
    }
}

impl ReminderSettings {
    /// The same settings with the lead forced into the supported range.
    pub fn clamped(self) -> Self {
        Self {
            lead_minutes: self
                .lead_minutes
                .clamp(MIN_LEAD_MINUTES, MAX_LEAD_MINUTES),
            ..self
        }
    }

    pub fn lead_seconds(self) -> i64 {
        (self.lead_minutes.min(i64::MAX as u64 / 60) * 60) as i64
    }
}

/// One reminder the user should see.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reminder {
    pub title: String,
    pub body: String,
    /// Set when the reminder refers to a single item, so the click can open it.
    pub todo_id: Option<String>,
    /// Set when the reminder refers to a meeting occurrence; `meeting_date`
    /// carries the local occurrence date (`YYYY-MM-DD`).
    pub meeting_id: Option<String>,
    /// Local occurrence date (`YYYY-MM-DD`) paired with `meeting_id`.
    pub meeting_date: Option<String>,
    /// Set when this reminder is the second delivery of a snoozed reminder, so
    /// the desktop side can retire exactly that snooze entry after showing it.
    #[serde(default)]
    pub snooze_until: Option<i64>,
}
