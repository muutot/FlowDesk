use std::collections::{HashMap, HashSet};

use super::*;

struct PreparedTodo<'a> {
    item: &'a TodoItem,
    at: i64,
    lead: i64,
}

/// Parsed schedule shared by one wake-up's firing pass and next-wake
/// calculation, so each due timestamp and recurrence series is resolved once.
pub(super) struct PreparedSchedule<'a> {
    todos: Vec<PreparedTodo<'a>>,
    meetings: Vec<PreparedMeeting<'a>>,
    snoozes: Vec<&'a SnoozeEntry>,
    today: Option<NaiveDate>,
}

impl<'a> PreparedSchedule<'a> {
    pub(super) fn new<W: WallClock + ?Sized>(
        items: &'a [TodoItem],
        meetings: &'a [MeetingItem],
        lead_seconds: i64,
        wall: &W,
        today: Option<NaiveDate>,
    ) -> Self {
        Self::new_with_snoozes(items, meetings, &[], lead_seconds, wall, today)
    }

    pub(super) fn new_with_snoozes<W: WallClock + ?Sized>(
        items: &'a [TodoItem],
        meetings: &'a [MeetingItem],
        snoozes: &'a [SnoozeEntry],
        lead_seconds: i64,
        wall: &W,
        today: Option<NaiveDate>,
    ) -> Self {
        let todos = items
            .iter()
            .filter(|item| !item.done)
            .filter_map(|item| {
                Some(PreparedTodo {
                    item,
                    at: due_at_with(item, wall)?,
                    lead: lead_seconds_for(item, lead_seconds),
                })
            })
            .collect();
        let prepared_meetings = if today.is_some() {
            meetings
                .iter()
                .filter_map(|item| PreparedMeeting::new(item, lead_seconds))
                .collect()
        } else {
            Vec::new()
        };
        let snoozes = snoozes
            .iter()
            .filter(|entry| snooze_target_active(entry, items, meetings))
            .collect();
        Self {
            todos,
            meetings: prepared_meetings,
            snoozes,
            today,
        }
    }

    pub(super) fn spend_past(&mut self, now: i64, fired: &mut FiredSet) {
        for todo in &self.todos {
            for moment in [todo.at.saturating_sub(todo.lead), todo.at] {
                if moment <= now {
                    fired.insert(&todo.item.id, moment);
                }
            }
        }
        for entry in &self.snoozes {
            if entry.until <= now {
                fired.insert(&fired_key(entry), entry.until);
            }
        }
        if let Some(today) = self.today {
            skip_past_meetings_prepared_with(&mut self.meetings, now, fired, &Local, today);
        }
    }

    pub(super) fn due<W: WallClock + ?Sized>(
        &mut self,
        now: i64,
        fired: &mut FiredSet,
        wall: &W,
    ) -> Vec<Reminder> {
        let mut out = Vec::new();
        for todo in &self.todos {
            // Each moment is paired with the lead it represents; the deadline
            // itself (lead 0) is the latest moment. Every matched moment is
            // spent so none can replay later, but only the latest one is shown.
            let mut latest: Option<(i64, i64)> = None;
            for (moment, lead_secs) in [
                (todo.at.saturating_sub(todo.lead), todo.lead),
                (todo.at, 0),
            ] {
                if moment > now
                    || now.saturating_sub(moment) > STALE_GRACE_SECS
                    || fired.contains(&todo.item.id, moment)
                {
                    continue;
                }
                fired.insert(&todo.item.id, moment);
                if latest.is_none_or(|(current, _)| moment >= current) {
                    latest = Some((moment, lead_secs));
                }
            }
            if let Some((_, lead_secs)) = latest {
                out.push(item_reminder(todo.item, lead_secs));
            }
        }
        for entry in &self.snoozes {
            let key = fired_key(entry);
            if entry.until > now
                || now.saturating_sub(entry.until) > STALE_GRACE_SECS
                || fired.contains(&key, entry.until)
            {
                continue;
            }
            fired.insert(&key, entry.until);
            out.push(snooze_reminder(entry));
        }
        if let Some(today) = self.today {
            out.extend(due_meeting_reminders_prepared_with(
                &mut self.meetings,
                now,
                fired,
                wall,
                today,
            ));
        }
        out
    }

    pub(super) fn next_wake<W: WallClock + ?Sized>(
        &mut self,
        now: i64,
        fired: &FiredSet,
        wall: &W,
    ) -> Option<i64> {
        let mut soonest: Option<i64> = None;
        for todo in &self.todos {
            for moment in [todo.at.saturating_sub(todo.lead), todo.at] {
                // A moment already in the past is not schedulable: it either
                // fired already or was skipped (e.g. the app was closed), and
                // waking for it would spin.
                if moment <= now || fired.contains(&todo.item.id, moment) {
                    continue;
                }
                soonest = Some(match soonest {
                    Some(current) => current.min(moment),
                    None => moment,
                });
            }
        }
        for entry in &self.snoozes {
            if entry.until > now && !fired.contains(&fired_key(entry), entry.until) {
                soonest = Some(match soonest {
                    Some(current) => current.min(entry.until),
                    None => entry.until,
                });
            }
        }
        if let Some(today) = self.today {
            if let Some(moment) =
                next_meeting_wake_prepared_with(&mut self.meetings, now, fired, wall, today)
            {
                soonest = Some(match soonest {
                    Some(current) => current.min(moment),
                    None => moment,
                });
            }
        }
        soonest
    }
}

/// The next moment this loop must wake for, given what has already fired.
/// `None` means "nothing scheduled" — the loop then waits for a list or
/// settings change only, which is the zero-wake-up idle case.
pub fn next_wake(
    items: &[TodoItem],
    meetings: &[MeetingItem],
    now: i64,
    lead_seconds: i64,
    fired: &FiredSet,
) -> Option<i64> {
    next_wake_with(
        items,
        meetings,
        now,
        lead_seconds,
        fired,
        &Local,
        local_date_at(now),
    )
}

pub(super) fn next_wake_with<W: WallClock + ?Sized>(
    items: &[TodoItem],
    meetings: &[MeetingItem],
    now: i64,
    lead_seconds: i64,
    fired: &FiredSet,
    wall: &W,
    today: Option<NaiveDate>,
) -> Option<i64> {
    let mut schedule = PreparedSchedule::new(items, meetings, lead_seconds, wall, today);
    schedule.next_wake(now, fired, wall)
}

/// Reminders that are due exactly at `now` and have not fired yet. If a task's
/// early and deadline moments both fall into the grace window in one pass,
/// only the latest (deadline) reminder is produced, while both moments are
/// recorded as fired.
pub fn due_reminders(
    items: &[TodoItem],
    meetings: &[MeetingItem],
    now: i64,
    lead_seconds: i64,
    fired: &mut FiredSet,
) -> Vec<Reminder> {
    due_reminders_with(
        items,
        meetings,
        now,
        lead_seconds,
        fired,
        &Local,
        local_date_at(now),
    )
}

pub(super) fn due_reminders_with<W: WallClock + ?Sized>(
    items: &[TodoItem],
    meetings: &[MeetingItem],
    now: i64,
    lead_seconds: i64,
    fired: &mut FiredSet,
    wall: &W,
    today: Option<NaiveDate>,
) -> Vec<Reminder> {
    let mut schedule = PreparedSchedule::new(items, meetings, lead_seconds, wall, today);
    schedule.due(now, fired, wall)
}

/// Which (todo or meeting occurrence, moment) pairs have already fired in this
/// process. Keyed by id first so lookups with a borrowed `&str` do not allocate.
#[derive(Default)]
pub struct FiredSet {
    pub(super) seen: HashMap<String, HashSet<i64>>,
}

impl FiredSet {
    pub(super) fn contains(&self, id: &str, moment: i64) -> bool {
        self.seen
            .get(id)
            .is_some_and(|moments| moments.contains(&moment))
    }
    pub(super) fn insert(&mut self, id: &str, moment: i64) {
        self.seen.entry(id.to_string()).or_default().insert(moment);
    }
    /// Drop entries whose moment is far in the past so the set cannot grow
    /// without bound over a long session.
    pub fn prune(&mut self, now: i64) {
        let horizon = now - 7 * 24 * 60 * 60;
        self.seen.retain(|_, moments| {
            moments.retain(|moment| *moment >= horizon);
            !moments.is_empty()
        });
    }
}

/// One scheduler pass at `now`: the reminders to show, given what already
/// fired. A moment that comes due while reminders are disabled is spent here
/// instead of shown, so turning reminders back on replays nothing;
/// `was_enabled` carries that state from the previous pass.
#[cfg(test)]
pub(super) fn pass(
    items: &[TodoItem],
    meetings: &[MeetingItem],
    settings: ReminderSettings,
    now: i64,
    was_enabled: &mut bool,
    fired: &mut FiredSet,
) -> Vec<Reminder> {
    if !settings.enabled {
        *was_enabled = false;
        return Vec::new();
    }
    let mut schedule = PreparedSchedule::new(
        items,
        meetings,
        settings.lead_seconds(),
        &Local,
        local_date_at(now),
    );
    pass_prepared(&mut schedule, settings, now, was_enabled, fired)
}

pub(super) fn pass_prepared(
    schedule: &mut PreparedSchedule<'_>,
    settings: ReminderSettings,
    now: i64,
    was_enabled: &mut bool,
    fired: &mut FiredSet,
) -> Vec<Reminder> {
    if !settings.enabled {
        *was_enabled = false;
        return Vec::new();
    }
    if !*was_enabled {
        schedule.spend_past(now, fired);
    }
    *was_enabled = true;
    schedule.due(now, fired, &Local)
}

/// How long the loop should sleep after a pass that observed `now`, given the
/// current clock reading `current`. The next wake is computed from the pass's
/// own `now` snapshot rather than a fresh reading, so a moment crossed while
/// notifying is not treated as already past; the remaining-time subtraction
/// then clamps to `MIN_SLEEP` and the next pass picks it up in the grace window.
#[cfg(test)]
pub(super) fn next_sleep(
    items: &[TodoItem],
    meetings: &[MeetingItem],
    now: i64,
    lead_seconds: i64,
    fired: &FiredSet,
    current: i64,
) -> Duration {
    sleep_until(
        next_wake(items, meetings, now, lead_seconds, fired),
        current,
    )
}

pub(super) fn next_sleep_prepared(
    schedule: &mut PreparedSchedule<'_>,
    now: i64,
    fired: &FiredSet,
    current: i64,
) -> Duration {
    sleep_until(schedule.next_wake(now, fired, &Local), current)
}

fn sleep_until(next: Option<i64>, current: i64) -> Duration {
    match next {
        Some(at) => Duration::from_secs((at - current).max(0) as u64).clamp(MIN_SLEEP, MAX_SLEEP),
        // Nothing scheduled: sleep only until a list or settings change. The
        // long cap keeps this branch from ever being a busy loop even if a
        // change notification is lost.
        None => MAX_SLEEP,
    }
}
