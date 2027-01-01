//! Opt-in break reminder with activity-weighted timing and a suppression stack.
//!
//! Everything here is pure and clock-injected so the state machine can be
//! tested deterministically. The desktop layer supplies already-observed
//! signals (input activity, meetings, fullscreen/DND, lock, manual pause) and
//! schedules one wake-up at `next_wake`; nothing in this module polls.
//!
//! Only the current local day's break count is kept. There are deliberately no
//! streaks, compliance percentages or productivity scores.

use chrono::{Duration, Local, LocalResult, NaiveDateTime, NaiveTime, TimeZone, Timelike};
use serde::{Deserialize, Serialize};

use crate::meeting::MeetingItem;

pub const DEFAULT_WORK_MINUTES: u32 = 50;
pub const DEFAULT_BREAK_MINUTES: u32 = 5;
pub const DEFAULT_IDLE_RESET_SECONDS: u32 = 300;
pub const MIN_WORK_MINUTES: u32 = 5;
pub const MAX_WORK_MINUTES: u32 = 180;
pub const MIN_BREAK_MINUTES: u32 = 1;
pub const MAX_BREAK_MINUTES: u32 = 30;
pub const MIN_IDLE_RESET_SECONDS: u32 = 60;
pub const MAX_IDLE_RESET_SECONDS: u32 = 1800;
/// A continuously suppressed due reminder expires after this long instead of
/// staying frozen forever.
pub const MAX_SUPPRESSION_SECONDS: i64 = 60 * 60;
/// A warning is emitted this long before the suppression cap.
pub const SUPPRESSION_WARNING_LEAD_SECONDS: i64 = 5 * 60;
pub const SNOOZE_MINUTES: [u32; 3] = [5, 10, 15];
pub const MAX_TODAY_BREAKS: u32 = 999;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BreakReminderSettings {
    pub enabled: bool,
    pub work_minutes: u32,
    pub break_minutes: u32,
    pub idle_reset_seconds: u32,
    /// Optional suppression source; meetings, fullscreen/DND, lock/sleep and
    /// manual pause are always respected.
    pub suppress_during_task_session: bool,
}

impl Default for BreakReminderSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            work_minutes: DEFAULT_WORK_MINUTES,
            break_minutes: DEFAULT_BREAK_MINUTES,
            idle_reset_seconds: DEFAULT_IDLE_RESET_SECONDS,
            suppress_during_task_session: false,
        }
    }
}

impl BreakReminderSettings {
    pub fn validate(&self) -> Result<(), String> {
        if !(MIN_WORK_MINUTES..=MAX_WORK_MINUTES).contains(&self.work_minutes) {
            return Err(format!(
                "工作时长必须在 {MIN_WORK_MINUTES}–{MAX_WORK_MINUTES} 分钟之间"
            ));
        }
        if !(MIN_BREAK_MINUTES..=MAX_BREAK_MINUTES).contains(&self.break_minutes) {
            return Err(format!(
                "休息时长必须在 {MIN_BREAK_MINUTES}–{MAX_BREAK_MINUTES} 分钟之间"
            ));
        }
        if !(MIN_IDLE_RESET_SECONDS..=MAX_IDLE_RESET_SECONDS).contains(&self.idle_reset_seconds) {
            return Err(format!(
                "空闲重置阈值必须在 {}–{} 分钟之间",
                MIN_IDLE_RESET_SECONDS / 60,
                MAX_IDLE_RESET_SECONDS / 60
            ));
        }
        Ok(())
    }

    pub fn clamped(self) -> Self {
        Self {
            work_minutes: self
                .work_minutes
                .clamp(MIN_WORK_MINUTES, MAX_WORK_MINUTES),
            break_minutes: self
                .break_minutes
                .clamp(MIN_BREAK_MINUTES, MAX_BREAK_MINUTES),
            idle_reset_seconds: self
                .idle_reset_seconds
                .clamp(MIN_IDLE_RESET_SECONDS, MAX_IDLE_RESET_SECONDS),
            ..self
        }
    }

    pub fn work_seconds(&self) -> i64 {
        i64::from(self.work_minutes) * 60
    }

    pub fn break_seconds(&self) -> i64 {
        i64::from(self.break_minutes) * 60
    }

    pub fn idle_reset_seconds(&self) -> i64 {
        i64::from(self.idle_reset_seconds)
    }
}

/// Persisted form of the break settings plus today's local break count. Only
/// the count for the current local day is restored; a stale date resets it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BreakReminderPersisted {
    pub settings: BreakReminderSettings,
    pub rest_date: String,
    pub rest_count: u32,
}

impl Default for BreakReminderPersisted {
    fn default() -> Self {
        Self {
            settings: BreakReminderSettings::default(),
            rest_date: String::new(),
            rest_count: 0,
        }
    }
}

impl BreakReminderPersisted {
    pub fn clamped(self) -> Self {
        Self {
            settings: self.settings.clamped(),
            rest_date: self.rest_date.trim().to_string(),
            rest_count: self.rest_count.min(MAX_TODAY_BREAKS),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SuppressionReason {
    Meeting,
    TaskSession,
    Fullscreen,
    DoNotDisturb,
    Locked,
    ManualPause,
}

impl SuppressionReason {
    pub const ALL: [Self; 6] = [
        Self::Meeting,
        Self::TaskSession,
        Self::Fullscreen,
        Self::DoNotDisturb,
        Self::Locked,
        Self::ManualPause,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Meeting => "meeting",
            Self::TaskSession => "task_session",
            Self::Fullscreen => "fullscreen",
            Self::DoNotDisturb => "do_not_disturb",
            Self::Locked => "locked",
            Self::ManualPause => "manual_pause",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Meeting => "会议进行中",
            Self::TaskSession => "任务会话进行中",
            Self::Fullscreen => "全屏 / 演示 / 屏保",
            Self::DoNotDisturb => "勿扰模式",
            Self::Locked => "锁屏 / 休眠 / 会话断开",
            Self::ManualPause => "手动暂停采集",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BreakObservation {
    pub meeting_active: bool,
    pub task_session_active: bool,
    pub fullscreen: bool,
    pub do_not_disturb: bool,
    pub locked: bool,
    pub manual_pause: bool,
}

impl BreakObservation {
    pub fn none() -> Self {
        Self::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SuppressionEntry {
    pub reason: SuppressionReason,
    pub since: i64,
}

/// Order-preserving active suppression sources. A source stays on the stack
/// until it clears, so clearing one reason never hides another still-active
/// one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SuppressionStack {
    entries: Vec<SuppressionEntry>,
}

impl SuppressionStack {
    pub fn set(&mut self, reason: SuppressionReason, active: bool, now: i64) {
        let existing = self.entries.iter().position(|entry| entry.reason == reason);
        match (active, existing) {
            (true, None) => self.entries.push(SuppressionEntry {
                reason,
                since: now,
            }),
            (false, Some(index)) => {
                self.entries.remove(index);
            }
            _ => {}
        }
    }

    pub fn contains(&self, reason: SuppressionReason) -> bool {
        self.entries.iter().any(|entry| entry.reason == reason)
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn entries(&self) -> &[SuppressionEntry] {
        &self.entries
    }

    pub fn reasons(&self) -> Vec<SuppressionReason> {
        self.entries.iter().map(|entry| entry.reason).collect()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum BreakEvent {
    Reminder {
        work_seconds: i64,
        break_minutes: u32,
        today_breaks: u32,
        resumed_after_suppression: bool,
    },
    SuppressionWarning {
        suppressed_seconds: i64,
        expires_in_seconds: i64,
        reasons: Vec<SuppressionReason>,
    },
    SuppressionExpired {
        suppressed_seconds: i64,
        reasons: Vec<SuppressionReason>,
    },
    RestEnded {
        started_at: i64,
        ends_at: i64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BreakReminderStatus {
    pub enabled: bool,
    pub work_minutes: u32,
    pub break_minutes: u32,
    pub idle_reset_seconds: u32,
    pub suppress_during_task_session: bool,
    pub work_active_seconds: i64,
    pub work_target_seconds: i64,
    pub work_remaining_seconds: i64,
    pub resting: bool,
    pub rest_started_at: Option<i64>,
    pub rest_ends_at: Option<i64>,
    pub rest_remaining_seconds: i64,
    pub reminder_shown: bool,
    pub snooze_until: Option<i64>,
    pub suppressed_reasons: Vec<SuppressionReason>,
    pub pending_suppression_since: Option<i64>,
    pub suppression_warning_at: Option<i64>,
    pub suppression_cap_at: Option<i64>,
    pub today_breaks: u32,
    pub today_date: String,
    pub next_wake_at: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Working,
    Resting { started_at: i64, ends_at: i64 },
}

#[derive(Clone, Debug)]
pub struct BreakReminderEngine {
    settings: BreakReminderSettings,
    phase: Phase,
    work_active_seconds: i64,
    last_activity_at: Option<i64>,
    reminder_shown: bool,
    snooze_until: Option<i64>,
    suppression: SuppressionStack,
    pending_suppression_since: Option<i64>,
    suppression_warning_sent: bool,
    today_date: String,
    today_breaks: u32,
}

pub fn local_date_key(now: i64) -> String {
    Local
        .timestamp_opt(now, 0)
        .earliest()
        .map(|dt| dt.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

/// Active meeting occurrence window covering `now`. Reads the same occurrence
/// expansion used by the calendar (`MeetingItem::occurs_on`); a meeting that
/// started the previous local day and crosses midnight is included. If
/// several occurrences overlap, the latest end wins so suppression does not
/// clear while another meeting is still running.
pub fn active_meeting(meetings: &[MeetingItem], now: i64) -> Option<(i64, i64)> {
    let local_now = Local.timestamp_opt(now, 0).earliest()?;
    let today = local_now.date_naive();
    let mut active: Option<(i64, i64)> = None;
    for offset in [-1_i64, 0] {
        let Some(date) = today.checked_add_signed(Duration::days(offset)) else {
            continue;
        };
        let date_key = date.format("%Y-%m-%d").to_string();
        for item in meetings {
            if !item.occurs_on(&date_key) {
                continue;
            }
            let Some(start_time) = parse_meeting_time(&item.start_time) else {
                continue;
            };
            let Some(naive) = date.and_hms_opt(
                start_time.hour(),
                start_time.minute(),
                start_time.second(),
            ) else {
                continue;
            };
            let Some(start) = resolve_local(naive) else {
                continue;
            };
            let duration_minutes = item.duration_minutes.clamp(1, 1440) as i64;
            let end = start.saturating_add(duration_minutes * 60);
            if now >= start && now < end {
                active = Some(match active {
                    Some((current_start, current_end)) => {
                        (current_start.min(start), current_end.max(end))
                    }
                    None => (start, end),
                });
            }
        }
    }
    active
}

fn parse_meeting_time(raw: &str) -> Option<NaiveTime> {
    let trimmed = raw.trim();
    NaiveTime::parse_from_str(trimmed, "%H:%M")
        .or_else(|_| NaiveTime::parse_from_str(trimmed, "%H:%M:%S"))
        .ok()
}

fn resolve_local(naive: NaiveDateTime) -> Option<i64> {
    match Local.from_local_datetime(&naive) {
        LocalResult::Single(dt) => Some(dt.timestamp()),
        LocalResult::Ambiguous(earliest, _) => Some(earliest.timestamp()),
        LocalResult::None => None,
    }
}

impl BreakReminderEngine {
    pub fn new(settings: BreakReminderSettings, now: i64) -> Self {
        Self {
            settings: settings.clamped(),
            phase: Phase::Working,
            work_active_seconds: 0,
            last_activity_at: None,
            reminder_shown: false,
            snooze_until: None,
            suppression: SuppressionStack::default(),
            pending_suppression_since: None,
            suppression_warning_sent: false,
            today_date: local_date_key(now),
            today_breaks: 0,
        }
    }

    /// Restore a persisted count only when it belongs to the current local day.
    pub fn restore_today_count(&mut self, now: i64, date: &str, count: u32) {
        let today = local_date_key(now);
        if !today.is_empty() && date == today {
            self.today_date = today;
            self.today_breaks = count.min(MAX_TODAY_BREAKS);
        }
    }

    pub fn settings(&self) -> BreakReminderSettings {
        self.settings
    }

    pub fn suppression(&self) -> &SuppressionStack {
        &self.suppression
    }

    pub fn today_date(&self) -> &str {
        &self.today_date
    }

    pub fn today_breaks(&self) -> u32 {
        self.today_breaks
    }

    pub fn is_resting(&self) -> bool {
        matches!(self.phase, Phase::Resting { .. })
    }

    fn sync_date(&mut self, now: i64) {
        let today = local_date_key(now);
        if !today.is_empty() && today != self.today_date {
            self.today_date = today;
            self.today_breaks = 0;
        }
    }

    fn reset_cycle(&mut self, last_activity_at: Option<i64>) {
        self.work_active_seconds = 0;
        self.reminder_shown = false;
        self.snooze_until = None;
        self.pending_suppression_since = None;
        self.suppression_warning_sent = false;
        self.last_activity_at = last_activity_at;
    }

    fn natural_rest_reset(&mut self, last_activity_at: Option<i64>) {
        self.reset_cycle(last_activity_at);
        self.phase = Phase::Working;
    }

    fn observe_sources(&mut self, now: i64, observation: BreakObservation) {
        let task_session =
            observation.task_session_active && self.settings.suppress_during_task_session;
        self.suppression
            .set(SuppressionReason::Meeting, observation.meeting_active, now);
        self.suppression
            .set(SuppressionReason::TaskSession, task_session, now);
        self.suppression
            .set(SuppressionReason::Fullscreen, observation.fullscreen, now);
        self.suppression.set(
            SuppressionReason::DoNotDisturb,
            observation.do_not_disturb,
            now,
        );
        self.suppression
            .set(SuppressionReason::Locked, observation.locked, now);
        self.suppression
            .set(SuppressionReason::ManualPause, observation.manual_pause, now);
    }

    /// Apply one input activity timestamp. Idle gaps at or above the reset
    /// threshold count as a natural rest and start a fresh work cycle.
    pub fn activity(&mut self, now: i64, observation: BreakObservation) -> Vec<BreakEvent> {
        self.evaluate(now, true, observation)
    }

    /// Apply a deadline or external change without claiming new input.
    pub fn tick(&mut self, now: i64, observation: BreakObservation) -> Vec<BreakEvent> {
        self.evaluate(now, false, observation)
    }

    fn evaluate(
        &mut self,
        now: i64,
        had_activity: bool,
        observation: BreakObservation,
    ) -> Vec<BreakEvent> {
        self.sync_date(now);
        self.observe_sources(now, observation);
        let mut events = Vec::new();
        if !self.settings.enabled {
            return events;
        }
        if let Phase::Resting { started_at, ends_at } = self.phase {
            if now >= ends_at {
                self.phase = Phase::Working;
                self.reset_cycle(if had_activity { Some(now) } else { None });
                events.push(BreakEvent::RestEnded { started_at, ends_at });
            }
            return events;
        }
        let work_target = self.settings.work_seconds();
        let idle_reset = self.settings.idle_reset_seconds();
        if had_activity {
            match self.last_activity_at {
                Some(last) if now >= last => {
                    let gap = now - last;
                    if gap >= idle_reset {
                        self.natural_rest_reset(Some(now));
                    } else {
                        self.work_active_seconds =
                            (self.work_active_seconds + gap).min(work_target);
                        self.last_activity_at = Some(now);
                    }
                }
                _ => {
                    self.last_activity_at = Some(now);
                }
            }
        } else if let Some(last) = self.last_activity_at {
            if now < last {
                self.last_activity_at = Some(now);
            } else {
                let gap = now - last;
                if gap >= idle_reset {
                    self.natural_rest_reset(None);
                } else {
                    self.work_active_seconds = (self.work_active_seconds + gap).min(work_target);
                    self.last_activity_at = Some(now);
                }
            }
        }

        if self.snooze_until.is_some_and(|until| now < until) {
            return events;
        }
        if self.snooze_until.is_some_and(|until| now >= until) {
            self.snooze_until = None;
        }
        if self.reminder_shown || self.work_active_seconds < work_target {
            return events;
        }

        if !self.suppression.is_empty() {
            match self.pending_suppression_since {
                None => {
                    self.pending_suppression_since = Some(now);
                    self.suppression_warning_sent = false;
                }
                Some(since) => {
                    let cap_at = since.saturating_add(MAX_SUPPRESSION_SECONDS);
                    let warning_at = cap_at.saturating_sub(SUPPRESSION_WARNING_LEAD_SECONDS);
                    if now >= cap_at {
                        let reasons = self.suppression.reasons();
                        events.push(BreakEvent::SuppressionExpired {
                            suppressed_seconds: now.saturating_sub(since),
                            reasons,
                        });
                        self.reset_cycle(if had_activity { Some(now) } else { None });
                    } else if !self.suppression_warning_sent && now >= warning_at {
                        self.suppression_warning_sent = true;
                        let reasons = self.suppression.reasons();
                        events.push(BreakEvent::SuppressionWarning {
                            suppressed_seconds: now.saturating_sub(since),
                            expires_in_seconds: cap_at.saturating_sub(now),
                            reasons,
                        });
                    }
                }
            }
            return events;
        }

        let resumed_after_suppression = self.pending_suppression_since.take().is_some();
        self.suppression_warning_sent = false;
        self.reminder_shown = true;
        self.snooze_until = None;
        events.push(BreakEvent::Reminder {
            work_seconds: self.work_active_seconds,
            break_minutes: self.settings.break_minutes,
            today_breaks: self.today_breaks,
            resumed_after_suppression,
        });
        events
    }

    pub fn start_rest(&mut self, now: i64) -> bool {
        self.sync_date(now);
        if !self.settings.enabled || self.is_resting() {
            return false;
        }
        let ends_at = now.saturating_add(self.settings.break_seconds());
        self.phase = Phase::Resting {
            started_at: now,
            ends_at,
        };
        self.reset_cycle(None);
        self.today_breaks = self.today_breaks.saturating_add(1).min(MAX_TODAY_BREAKS);
        true
    }

    pub fn end_rest(&mut self, now: i64) -> bool {
        if !self.is_resting() {
            return false;
        }
        self.phase = Phase::Working;
        self.reset_cycle(Some(now));
        true
    }

    pub fn snooze(&mut self, minutes: u32, now: i64) -> bool {
        if !self.settings.enabled
            || self.is_resting()
            || !SNOOZE_MINUTES.contains(&minutes)
            || !self.reminder_shown
        {
            return false;
        }
        self.reminder_shown = false;
        self.snooze_until = Some(now.saturating_add(i64::from(minutes) * 60));
        self.pending_suppression_since = None;
        self.suppression_warning_sent = false;
        true
    }

    pub fn skip(&mut self, now: i64) -> bool {
        if !self.settings.enabled || self.is_resting() {
            return false;
        }
        if !self.reminder_shown
            && self.snooze_until.is_none()
            && self.pending_suppression_since.is_none()
        {
            return false;
        }
        self.reset_cycle(Some(now));
        true
    }

    pub fn set_settings(&mut self, settings: BreakReminderSettings, now: i64) -> bool {
        self.sync_date(now);
        let next = settings.clamped();
        let previous = self.settings;
        let was_enabled = previous.enabled;
        let was_resting = self.is_resting();
        if previous.suppress_during_task_session && !next.suppress_during_task_session {
            self.suppression
                .set(SuppressionReason::TaskSession, false, now);
        }
        self.settings = next;
        if !next.enabled {
            self.phase = Phase::Working;
            self.reset_cycle(None);
            self.suppression.clear();
            return true;
        }
        if !was_enabled {
            self.phase = Phase::Working;
            self.reset_cycle(None);
            return true;
        }
        let timing_changed = previous.work_minutes != next.work_minutes
            || previous.idle_reset_seconds != next.idle_reset_seconds;
        if timing_changed && !was_resting {
            self.reset_cycle(None);
            return true;
        }
        false
    }

    /// True when the desktop layer should lazily probe fullscreen/DND at this
    /// evaluation (when a reminder is due or already pending suppression).
    pub fn needs_suppression_probe(&self, now: i64) -> bool {
        if !self.settings.enabled {
            return false;
        }
        match self.phase {
            Phase::Resting { .. } => false,
            Phase::Working => {
                self.pending_suppression_since.is_some()
                    || (self.work_active_seconds >= self.settings.work_seconds()
                        && !self.reminder_shown
                        && self.snooze_until.is_none_or(|until| now >= until))
            }
        }
    }

    pub fn has_pending_suppression(&self) -> bool {
        self.pending_suppression_since.is_some()
    }

    pub fn next_wake(&self, now: i64) -> Option<i64> {
        if !self.settings.enabled {
            return None;
        }
        if let Phase::Resting { ends_at, .. } = self.phase {
            return Some(ends_at.max(now));
        }
        if self.reminder_shown {
            return None;
        }
        if let Some(since) = self.pending_suppression_since {
            let cap_at = since.saturating_add(MAX_SUPPRESSION_SECONDS);
            let warning_at = cap_at.saturating_sub(SUPPRESSION_WARNING_LEAD_SECONDS);
            let mut wakes = Vec::new();
            if !self.suppression_warning_sent && warning_at > now {
                wakes.push(warning_at);
            }
            if cap_at > now {
                wakes.push(cap_at);
            }
            return Some(wakes.into_iter().min().unwrap_or(now));
        }
        if let Some(until) = self.snooze_until {
            return Some(until.max(now));
        }
        if self.work_active_seconds >= self.settings.work_seconds() {
            return Some(now);
        }
        self.last_activity_at.map(|last| {
            let remaining = self.settings.work_seconds() - self.work_active_seconds;
            last.saturating_add(remaining.max(1))
        })
    }

    pub fn status(&mut self, now: i64) -> BreakReminderStatus {
        self.sync_date(now);
        let work_target = self.settings.work_seconds();
        let (resting, rest_started_at, rest_ends_at, rest_remaining_seconds) = match self.phase {
            Phase::Working => (false, None, None, 0),
            Phase::Resting { started_at, ends_at } => (
                true,
                Some(started_at),
                Some(ends_at),
                ends_at.saturating_sub(now).max(0),
            ),
        };
        let (suppression_warning_at, suppression_cap_at) =
            match self.pending_suppression_since {
                Some(since) => {
                    let cap_at = since.saturating_add(MAX_SUPPRESSION_SECONDS);
                    (
                        Some(cap_at.saturating_sub(SUPPRESSION_WARNING_LEAD_SECONDS)),
                        Some(cap_at),
                    )
                }
                None => (None, None),
            };
        BreakReminderStatus {
            enabled: self.settings.enabled,
            work_minutes: self.settings.work_minutes,
            break_minutes: self.settings.break_minutes,
            idle_reset_seconds: self.settings.idle_reset_seconds,
            suppress_during_task_session: self.settings.suppress_during_task_session,
            work_active_seconds: self.work_active_seconds,
            work_target_seconds: work_target,
            work_remaining_seconds: (work_target - self.work_active_seconds).max(0),
            resting,
            rest_started_at,
            rest_ends_at,
            rest_remaining_seconds,
            reminder_shown: self.reminder_shown,
            snooze_until: self.snooze_until,
            suppressed_reasons: self.suppression.reasons(),
            pending_suppression_since: self.pending_suppression_since,
            suppression_warning_at,
            suppression_cap_at,
            today_breaks: self.today_breaks,
            today_date: self.today_date.clone(),
            next_wake_at: self.next_wake(now),
        }
    }

    pub fn persisted(&mut self, now: i64) -> BreakReminderPersisted {
        self.sync_date(now);
        BreakReminderPersisted {
            settings: self.settings,
            rest_date: self.today_date.clone(),
            rest_count: self.today_breaks,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meeting::MeetingOccurrenceData;
    use std::collections::BTreeMap;

    const T0: i64 = 1_800_000_000;

    fn local_ts(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> i64 {
        Local
            .with_ymd_and_hms(year, month, day, hour, minute, 0)
            .earliest()
            .expect("valid local time")
            .timestamp()
    }

    fn enabled_settings() -> BreakReminderSettings {
        BreakReminderSettings {
            enabled: true,
            ..Default::default()
        }
    }

    fn engine_at(t0: i64) -> BreakReminderEngine {
        BreakReminderEngine::new(enabled_settings(), t0)
    }

    fn active_for(engine: &mut BreakReminderEngine, start: i64, seconds: i64) -> Vec<BreakEvent> {
        let mut events = Vec::new();
        let mut now = start;
        let end = start + seconds;
        while now <= end {
            events.extend(engine.activity(now, BreakObservation::none()));
            now += 60;
        }
        events
    }

    fn reminder_events(events: &[BreakEvent]) -> Vec<&BreakEvent> {
        events
            .iter()
            .filter(|event| matches!(event, BreakEvent::Reminder { .. }))
            .collect()
    }

    #[test]
    fn disabled_is_inert_and_has_no_wake_plan() {
        let mut engine = BreakReminderEngine::new(BreakReminderSettings::default(), T0);
        assert_eq!(engine.activity(T0, BreakObservation::none()), vec![]);
        assert_eq!(engine.tick(T0 + 10 * 3600, BreakObservation::none()), vec![]);
        assert_eq!(engine.next_wake(T0), None);
        assert!(!engine.start_rest(T0));
        assert!(!engine.snooze(5, T0));
        assert!(!engine.skip(T0));
        let status = engine.status(T0);
        assert!(!status.enabled);
        assert_eq!(status.today_breaks, 0);
        assert_eq!(status.next_wake_at, None);
    }

    #[test]
    fn active_accumulation_fires_once_at_work_target() {
        let mut engine = engine_at(T0);
        let events = active_for(&mut engine, T0, 50 * 60);
        let reminders = reminder_events(&events);
        assert_eq!(reminders.len(), 1);
        assert!(matches!(
            reminders[0],
            BreakEvent::Reminder {
                work_seconds: 3000,
                break_minutes: 5,
                resumed_after_suppression: false,
                ..
            }
        ));
        let status = engine.status(T0 + 50 * 60);
        assert!(status.reminder_shown);
        assert_eq!(status.work_active_seconds, 3000);
        assert_eq!(status.next_wake_at, None);
        // Ignoring the reminder does not replay it on further input.
        assert!(reminder_events(&engine.activity(T0 + 50 * 60 + 60, BreakObservation::none())).is_empty());
    }

    #[test]
    fn next_wake_is_one_shot_from_last_activity() {
        let mut engine = engine_at(T0);
        assert_eq!(engine.next_wake(T0), None);
        engine.activity(T0, BreakObservation::none());
        assert_eq!(engine.next_wake(T0), Some(T0 + 3000));
        engine.activity(T0 + 600, BreakObservation::none());
        assert_eq!(engine.next_wake(T0 + 600), Some(T0 + 3600));
    }

    #[test]
    fn idle_gap_resets_work_and_does_not_fire() {
        let mut engine = engine_at(T0);
        for step in 0..=10 {
            assert!(reminder_events(&engine.activity(T0 + step * 60, BreakObservation::none())).is_empty());
        }
        // 600 active seconds, then a gap >= idle reset on the next tick.
        let events = engine.tick(T0 + 10 * 60 + 300, BreakObservation::none());
        assert!(events.is_empty());
        let status = engine.status(T0 + 10 * 60 + 300);
        assert_eq!(status.work_active_seconds, 0);
        assert!(!status.reminder_shown);
        assert_eq!(status.next_wake_at, None);
        // Returning after the idle gap starts a fresh cycle, not the old one.
        engine.activity(T0 + 20 * 60, BreakObservation::none());
        let status = engine.status(T0 + 20 * 60);
        assert_eq!(status.work_active_seconds, 0);
        assert_eq!(status.next_wake_at, Some(T0 + 20 * 60 + 3000));
        // A late deadline wake after going idle resets instead of reminding.
        let mut second = engine_at(T0);
        active_for(&mut second, T0, 20 * 60);
        let late = second.tick(T0 + 50 * 60, BreakObservation::none());
        assert!(late.is_empty());
        assert_eq!(second.status(T0 + 50 * 60).work_active_seconds, 0);
    }

    #[test]
    fn snooze_defers_and_skip_resets_cycle() {
        let now = T0;
        let mut engine = engine_at(now);
        active_for(&mut engine, now, 50 * 60);
        let due_at = now + 50 * 60;
        assert!(engine.snooze(10, due_at));
        assert_eq!(engine.next_wake(due_at), Some(due_at + 600));
        // Keep receiving normal input while snoozed.
        for step in 1..=10 {
            let events = engine.activity(due_at + step * 60, BreakObservation::none());
            if step < 10 {
                assert!(reminder_events(&events).is_empty());
            } else {
                assert_eq!(reminder_events(&events).len(), 1);
            }
        }
        assert!(engine.skip(due_at + 600));
        let status = engine.status(due_at + 600);
        assert_eq!(status.work_active_seconds, 0);
        assert!(!status.reminder_shown);
        assert_eq!(status.next_wake_at, Some(due_at + 600 + 3000));
        // No reminder at the old target after skipping.
        let events = engine.activity(due_at + 600 + 60, BreakObservation::none());
        assert!(reminder_events(&events).is_empty());
        // Invalid snooze values and snoozing without a shown reminder are ignored.
        let mut idle = engine_at(now);
        assert!(!idle.snooze(5, now));
        active_for(&mut idle, now, 50 * 60);
        assert!(!idle.snooze(7, now + 50 * 60));
    }

    #[test]
    fn snoozed_cycle_that_goes_idle_resets_instead_of_refiring() {
        let now = T0;
        let mut engine = engine_at(now);
        active_for(&mut engine, now, 50 * 60);
        let due_at = now + 50 * 60;
        assert!(engine.snooze(5, due_at));
        let events = engine.tick(due_at + 600, BreakObservation::none());
        assert!(reminder_events(&events).is_empty());
        assert_eq!(engine.status(due_at + 600).work_active_seconds, 0);
    }

    #[test]
    fn start_rest_counts_once_and_rest_ends_on_wake() {
        let now = T0;
        let mut engine = engine_at(now);
        active_for(&mut engine, now, 50 * 60);
        let due_at = now + 50 * 60;
        assert!(engine.start_rest(due_at));
        assert!(!engine.start_rest(due_at + 1));
        let status = engine.status(due_at);
        assert!(status.resting);
        assert_eq!(status.today_breaks, 1);
        assert_eq!(status.rest_ends_at, Some(due_at + 300));
        assert_eq!(status.next_wake_at, Some(due_at + 300));
        // Input during a rest does not accumulate work.
        let during = engine.activity(due_at + 120, BreakObservation::none());
        assert!(during.is_empty());
        assert_eq!(engine.status(due_at + 120).work_active_seconds, 0);
        let events = engine.tick(due_at + 300, BreakObservation::none());
        assert_eq!(
            events,
            vec![BreakEvent::RestEnded {
                started_at: due_at,
                ends_at: due_at + 300
            }]
        );
        let status = engine.status(due_at + 300);
        assert!(!status.resting);
        assert_eq!(status.work_active_seconds, 0);
        assert_eq!(status.next_wake_at, None);
        // Early end also works and does not double count.
        assert!(engine.start_rest(due_at + 310));
        assert!(engine.end_rest(due_at + 320));
        assert_eq!(engine.status(due_at + 320).today_breaks, 2);
        assert!(!engine.end_rest(due_at + 321));
    }

    #[test]
    fn suppression_stack_holds_due_reminder_until_all_reasons_clear() {
        let now = T0;
        let mut engine = engine_at(now);
        let busy = BreakObservation {
            meeting_active: true,
            fullscreen: true,
            ..Default::default()
        };
        let mut events = engine.activity(now, busy);
        for step in 1..=50 {
            events.extend(engine.activity(now + step * 60, busy));
        }
        assert!(reminder_events(&events).is_empty());
        let at_due = now + 50 * 60;
        let status = engine.status(at_due);
        assert_eq!(
            status.suppressed_reasons,
            vec![SuppressionReason::Meeting, SuppressionReason::Fullscreen]
        );
        assert_eq!(status.pending_suppression_since, Some(at_due));
        // Clearing one reason keeps the other active.
        let only_fullscreen = BreakObservation {
            fullscreen: true,
            ..Default::default()
        };
        assert!(reminder_events(&engine.activity(at_due + 60, only_fullscreen)).is_empty());
        // Clearing the last reason resumes the pending reminder immediately.
        let resumed = engine.activity(at_due + 120, BreakObservation::none());
        assert_eq!(reminder_events(&resumed).len(), 1);
        assert!(matches!(
            reminder_events(&resumed)[0],
            BreakEvent::Reminder {
                resumed_after_suppression: true,
                ..
            }
        ));
        assert_eq!(engine.status(at_due + 120).suppressed_reasons, vec![]);
    }

    #[test]
    fn every_suppression_source_is_recognized() {
        let cases = [
            (
                SuppressionReason::Meeting,
                BreakObservation {
                    meeting_active: true,
                    ..Default::default()
                },
            ),
            (
                SuppressionReason::TaskSession,
                BreakObservation {
                    task_session_active: true,
                    ..Default::default()
                },
            ),
            (
                SuppressionReason::Fullscreen,
                BreakObservation {
                    fullscreen: true,
                    ..Default::default()
                },
            ),
            (
                SuppressionReason::DoNotDisturb,
                BreakObservation {
                    do_not_disturb: true,
                    ..Default::default()
                },
            ),
            (
                SuppressionReason::Locked,
                BreakObservation {
                    locked: true,
                    ..Default::default()
                },
            ),
            (
                SuppressionReason::ManualPause,
                BreakObservation {
                    manual_pause: true,
                    ..Default::default()
                },
            ),
        ];
        for (reason, observation) in cases {
            let mut settings = enabled_settings();
            settings.suppress_during_task_session = true;
            let mut engine = BreakReminderEngine::new(settings, T0);
            let mut events = Vec::new();
            for step in 0..=50 {
                events.extend(engine.activity(T0 + step * 60, observation));
            }
            assert!(
                reminder_events(&events).is_empty(),
                "{reason:?} should hold the reminder"
            );
            assert!(engine.status(T0 + 3000).suppressed_reasons.contains(&reason));
            let resumed = engine.activity(T0 + 3000, BreakObservation::none());
            assert_eq!(
                reminder_events(&resumed).len(),
                1,
                "{reason:?} clearing should resume"
            );
        }
    }

    #[test]
    fn task_session_suppression_is_optional() {
        let busy = BreakObservation {
            task_session_active: true,
            ..Default::default()
        };
        let mut engine = engine_at(T0);
        let mut events = Vec::new();
        for step in 0..=50 {
            events.extend(engine.activity(T0 + step * 60, busy));
        }
        assert_eq!(reminder_events(&events).len(), 1);
        assert!(engine.status(T0 + 3000).suppressed_reasons.is_empty());
    }

    #[test]
    fn suppression_warns_before_cap_then_expires_without_sticking() {
        let now = T0;
        let busy = BreakObservation {
            meeting_active: true,
            ..Default::default()
        };
        let mut engine = engine_at(now);
        let mut events = Vec::new();
        for step in 0..=50 {
            events.extend(engine.activity(now + step * 60, busy));
        }
        assert!(reminder_events(&events).is_empty());
        let due_at = now + 3000;
        assert_eq!(
            engine.next_wake(due_at),
            Some(due_at + MAX_SUPPRESSION_SECONDS - SUPPRESSION_WARNING_LEAD_SECONDS)
        );
        // Keep receiving input while the meeting suppresses the reminder.
        let mut warning_events = Vec::new();
        for step in 1..=(MAX_SUPPRESSION_SECONDS - SUPPRESSION_WARNING_LEAD_SECONDS) / 60 {
            let at = due_at + step * 60;
            let events = engine.activity(at, busy);
            if at < due_at + MAX_SUPPRESSION_SECONDS - SUPPRESSION_WARNING_LEAD_SECONDS {
                assert!(events.is_empty(), "no warning before lead point at {step}");
            } else {
                warning_events = events;
            }
        }
        assert!(matches!(
            warning_events.as_slice(),
            [BreakEvent::SuppressionWarning {
                suppressed_seconds: 3300,
                expires_in_seconds: 300,
                reasons,
            }] if reasons == &vec![SuppressionReason::Meeting]
        ));
        // Warning fires once; next wake is the cap.
        assert!(engine
            .activity(due_at + MAX_SUPPRESSION_SECONDS - 120, busy)
            .is_empty());
        assert_eq!(engine.status(due_at + MAX_SUPPRESSION_SECONDS - 120).next_wake_at, Some(due_at + MAX_SUPPRESSION_SECONDS));
        let expires = engine.tick(due_at + MAX_SUPPRESSION_SECONDS, busy);
        assert!(matches!(
            expires.as_slice(),
            [BreakEvent::SuppressionExpired {
                suppressed_seconds: 3600,
                reasons,
            }] if reasons == &vec![SuppressionReason::Meeting]
        ));
        let status = engine.status(due_at + MAX_SUPPRESSION_SECONDS);
        assert_eq!(status.work_active_seconds, 0);
        assert_eq!(status.pending_suppression_since, None);
        assert_eq!(status.next_wake_at, None);
        // Clearing later does not replay the expired reminder.
        assert!(reminder_events(&engine.activity(due_at + MAX_SUPPRESSION_SECONDS + 60, BreakObservation::none())).is_empty());
    }

    #[test]
    fn clearing_suppression_before_cap_resumes_without_warning() {
        let now = T0;
        let busy = BreakObservation {
            manual_pause: true,
            ..Default::default()
        };
        let mut engine = engine_at(now);
        for step in 0..=50 {
            engine.activity(now + step * 60, busy);
        }
        let due_at = now + 3000;
        for step in 1..=500 {
            engine.activity(due_at + step, busy);
        }
        let events = engine.activity(due_at + 501, BreakObservation::none());
        assert_eq!(reminder_events(&events).len(), 1);
        assert!(matches!(
            reminder_events(&events)[0],
            BreakEvent::Reminder {
                resumed_after_suppression: true,
                ..
            }
        ));
    }

    #[test]
    fn natural_idle_during_suppression_cancels_pending_without_warning() {
        let now = T0;
        let busy = BreakObservation {
            fullscreen: true,
            ..Default::default()
        };
        let mut engine = engine_at(now);
        for step in 0..=50 {
            engine.activity(now + step * 60, busy);
        }
        let due_at = now + 3000;
        engine.tick(due_at, busy);
        assert!(engine.has_pending_suppression());
        let events = engine.tick(due_at + 300, busy);
        assert!(events.is_empty());
        assert!(!engine.has_pending_suppression());
        assert_eq!(engine.status(due_at + 300).work_active_seconds, 0);
    }

    #[test]
    fn date_rollover_resets_only_today_break_count() {
        let day1 = local_ts(2026, 6, 15, 23, 50);
        let day2 = local_ts(2026, 6, 16, 0, 10);
        let mut engine = engine_at(day1);
        assert!(engine.start_rest(day1));
        assert_eq!(engine.status(day1).today_breaks, 1);
        assert_eq!(engine.status(day1).today_date, "2026-06-15");
        assert_eq!(engine.status(day2).today_breaks, 0);
        assert_eq!(engine.status(day2).today_date, "2026-06-16");
        // Persisted count restores only for the same local day.
        let mut restored = engine_at(day1);
        restored.restore_today_count(day1, "2026-06-15", 3);
        assert_eq!(restored.status(day1).today_breaks, 3);
        let mut stale = engine_at(day2);
        stale.restore_today_count(day2, "2026-06-15", 3);
        assert_eq!(stale.status(day2).today_breaks, 0);
    }

    #[test]
    fn settings_validation_and_reset_rules() {
        assert!(BreakReminderSettings::default().validate().is_ok());
        assert!(BreakReminderSettings {
            work_minutes: 4,
            ..Default::default()
        }
        .validate()
        .is_err());
        assert!(BreakReminderSettings {
            break_minutes: 31,
            ..Default::default()
        }
        .validate()
        .is_err());
        assert!(BreakReminderSettings {
            idle_reset_seconds: 59,
            ..Default::default()
        }
        .validate()
        .is_err());
        let clamped = BreakReminderSettings {
            enabled: true,
            work_minutes: 999,
            break_minutes: 0,
            idle_reset_seconds: 1,
            suppress_during_task_session: true,
        }
        .clamped();
        assert_eq!(clamped.work_minutes, MAX_WORK_MINUTES);
        assert_eq!(clamped.break_minutes, MIN_BREAK_MINUTES);
        assert_eq!(clamped.idle_reset_seconds, MIN_IDLE_RESET_SECONDS);

        let mut engine = engine_at(T0);
        active_for(&mut engine, T0, 10 * 60);
        assert!(engine.status(T0 + 600).work_active_seconds >= 600);
        engine.set_settings(BreakReminderSettings::default(), T0 + 600);
        assert_eq!(engine.status(T0 + 600).work_active_seconds, 0);
        assert_eq!(engine.next_wake(T0 + 600), None);
    }

    #[test]
    fn next_wake_covers_snooze_warning_cap_and_rest() {
        let now = T0;
        let mut engine = engine_at(now);
        active_for(&mut engine, now, 50 * 60);
        let due_at = now + 50 * 60;
        assert_eq!(engine.next_wake(due_at), None); // reminder_shown waits for action
        assert!(engine.snooze(5, due_at));
        assert_eq!(engine.next_wake(due_at), Some(due_at + 300));
        let mut busy_engine = engine_at(now);
        let busy = BreakObservation {
            locked: true,
            ..Default::default()
        };
        for step in 0..=50 {
            busy_engine.activity(now + step * 60, busy);
        }
        assert_eq!(
            busy_engine.next_wake(due_at),
            Some(due_at + MAX_SUPPRESSION_SECONDS - SUPPRESSION_WARNING_LEAD_SECONDS)
        );
        let mut rest_engine = engine_at(now);
        assert!(rest_engine.start_rest(now));
        assert_eq!(rest_engine.next_wake(now + 100), Some(now + 300));
    }

    fn meeting(
        id: &str,
        date: &str,
        start: &str,
        duration: u32,
        repeat: &str,
    ) -> MeetingItem {
        MeetingItem {
            id: id.into(),
            title: format!("会议 {id}"),
            date: date.into(),
            start_time: start.into(),
            duration_minutes: duration,
            reminder_lead_seconds: None,
            repeat: repeat.into(),
            repeat_interval: 1,
            repeat_weekdays: Vec::new(),
            repeat_until: None,
            occurrences: BTreeMap::<String, MeetingOccurrenceData>::new(),
            created_at: "2026-06-01T09:00:00+08:00".into(),
            updated_at: "2026-06-01T09:00:00+08:00".into(),
        }
    }

    #[test]
    fn active_meeting_reads_occurrences_and_cross_midnight() {
        let day = local_ts(2026, 6, 15, 10, 30);
        let items = vec![meeting("m1", "2026-06-15", "10:00", 60, "none")];
        let active = active_meeting(&items, day).expect("meeting active");
        assert_eq!(active.0, local_ts(2026, 6, 15, 10, 0));
        assert_eq!(active.1, local_ts(2026, 6, 15, 11, 0));
        assert!(active_meeting(&items, local_ts(2026, 6, 15, 11, 0)).is_none());

        // Daily recurring occurrence on the next day.
        let recurring = vec![meeting("m2", "2026-06-15", "09:00", 30, "daily")];
        assert!(active_meeting(&recurring, local_ts(2026, 6, 16, 9, 15)).is_some());
        assert!(active_meeting(&recurring, local_ts(2026, 6, 16, 9, 30)).is_none());

        // Starts the previous local day and runs past midnight.
        let overnight = vec![meeting("m3", "2026-06-14", "23:30", 120, "none")];
        let active = active_meeting(&overnight, local_ts(2026, 6, 15, 0, 30))
            .expect("overnight meeting active");
        assert_eq!(active.1, local_ts(2026, 6, 15, 1, 30));
    }
}
