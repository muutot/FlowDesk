use super::*;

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
    let mut soonest: Option<i64> = None;
    for item in items.iter().filter(|item| !item.done) {
        let Some(at) = due_at_with(item, wall) else {
            continue;
        };
        let lead = lead_seconds_for(item, lead_seconds);
        for moment in [at.saturating_sub(lead), at] {
            // A moment already in the past is not schedulable: it either fired
            // already or was skipped (e.g. the app was closed), and waking for
            // it would spin.
            if moment <= now || fired.contains(&item.id, moment) {
                continue;
            }
            soonest = Some(match soonest {
                Some(current) => current.min(moment),
                None => moment,
            });
        }
    }
    if let Some(today) = today {
        if let Some(moment) =
            next_meeting_wake_with(meetings, now, lead_seconds, fired, wall, today)
        {
            soonest = Some(match soonest {
                Some(current) => current.min(moment),
                None => moment,
            });
        }
    }
    soonest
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
    let mut out = Vec::new();
    for item in items.iter().filter(|item| !item.done) {
        let Some(at) = due_at_with(item, wall) else {
            continue;
        };
        let lead = lead_seconds_for(item, lead_seconds);
        // Each moment is paired with the lead it represents; the deadline
        // itself (lead 0) is the latest moment. Every matched moment is spent
        // so none can replay later, but only the latest one is shown.
        let mut latest: Option<(i64, i64)> = None;
        for (moment, lead_secs) in [(at.saturating_sub(lead), lead), (at, 0)] {
            // A moment older than the grace window already elapsed while the
            // app was closed or across a restart — never replay it.
            if moment > now || now - moment > STALE_GRACE_SECS || fired.contains(&item.id, moment) {
                continue;
            }
            fired.insert(&item.id, moment);
            if latest.is_none_or(|(current, _)| moment >= current) {
                latest = Some((moment, lead_secs));
            }
        }
        if let Some((_, lead_secs)) = latest {
            out.push(item_reminder(item, lead_secs));
        }
    }
    if let Some(today) = today {
        out.extend(due_meeting_reminders_with(
            meetings,
            now,
            lead_seconds,
            fired,
            wall,
            today,
        ));
    }
    out
}

/// Which (todo or meeting occurrence, moment) pairs have already fired in this
/// process.
#[derive(Default)]
pub struct FiredSet {
    pub(super) seen: std::collections::HashSet<(String, i64)>,
}

impl FiredSet {
    pub(super) fn contains(&self, id: &str, moment: i64) -> bool {
        self.seen.contains(&(id.to_string(), moment))
    }
    pub(super) fn insert(&mut self, id: &str, moment: i64) {
        self.seen.insert((id.to_string(), moment));
    }
    /// Spend every moment at or before `now` without showing it.
    pub(super) fn skip_past(&mut self, items: &[TodoItem], now: i64, lead_seconds: i64) {
        for item in items.iter().filter(|item| !item.done) {
            let Some(at) = due_at(item) else { continue };
            let lead = lead_seconds_for(item, lead_seconds);
            for moment in [at.saturating_sub(lead), at] {
                if moment <= now {
                    self.insert(&item.id, moment);
                }
            }
        }
    }
    /// Drop entries whose moment is far in the past so the set cannot grow
    /// without bound over a long session.
    pub fn prune(&mut self, now: i64) {
        let horizon = now - 7 * 24 * 60 * 60;
        self.seen.retain(|(_, moment)| *moment >= horizon);
    }
}

/// One scheduler pass at `now`: the reminders to show, given what already
/// fired. A moment that comes due while reminders are disabled is spent here
/// instead of shown, so turning reminders back on replays nothing;
/// `was_enabled` carries that state from the previous pass.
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
    if !*was_enabled {
        fired.skip_past(items, now, settings.lead_seconds());
        if let Some(today) = local_date_at(now) {
            skip_past_meetings(meetings, now, settings.lead_seconds(), fired, today);
        }
    }
    *was_enabled = true;
    due_reminders(items, meetings, now, settings.lead_seconds(), fired)
}

/// How long the loop should sleep after a pass that observed `now`, given the
/// current clock reading `current`. The next wake is computed from the pass's
/// own `now` snapshot rather than a fresh reading, so a moment crossed while
/// notifying is not treated as already past; the remaining-time subtraction
/// then clamps to `MIN_SLEEP` and the next pass picks it up in the grace window.
pub(super) fn next_sleep(
    items: &[TodoItem],
    meetings: &[MeetingItem],
    now: i64,
    lead_seconds: i64,
    fired: &FiredSet,
    current: i64,
) -> Duration {
    match next_wake(items, meetings, now, lead_seconds, fired) {
        Some(at) => Duration::from_secs((at - current).max(0) as u64).clamp(MIN_SLEEP, MAX_SLEEP),
        // Nothing scheduled: sleep only until a list or settings change. The
        // long cap keeps this branch from ever being a busy loop even if a
        // change notification is lost.
        None => MAX_SLEEP,
    }
}
