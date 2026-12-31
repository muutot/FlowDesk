use super::*;

pub(super) fn archive_fingerprint(header: &crate::activity_archive::ArchiveHeader) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    header.utc_day.hash(&mut hasher);
    header.version.hash(&mut hasher);
    header.min_date.hash(&mut hasher);
    header.max_date.hash(&mut hasher);
    header.row_count.hash(&mut hasher);
    header.payload_len.hash(&mut hasher);
    hasher.finish()
}

pub(super) fn build_archive_fragments(
    rows: Vec<Bucket>,
) -> Vec<(String, Arc<ActivitySummary>)> {
    let mut by_date: BTreeMap<String, ActivitySummary> = BTreeMap::new();
    for row in rows {
        let date = row.date.clone();
        by_date
            .entry(date)
            .or_insert_with(ActivitySummary::new)
            .push(row);
    }
    by_date
        .into_iter()
        .map(|(date, mut summary)| {
            summary.close_minute();
            (date, Arc::new(summary))
        })
        .collect()
}

/// Holds one minute, application/day aggregates, and the newest 30 sessions.
/// Memory is independent of the number of historical minute records.
#[derive(Clone)]
pub(super) struct ActivitySummary {
    pub(super) minute: Option<Bucket>,
    pub(super) apps: HashMap<String, AppActivity>,
    pub(super) hourly: Vec<ActivityPoint>,
    pub(super) daily: BTreeMap<String, ActivityPoint>,
    pub(super) sessions: VecDeque<Session>,
    pub(super) first_minute: Option<i64>,
    pub(super) first_session: Option<Session>,
    pub(super) last_minute: Option<i64>,
    pub(super) active_seconds: u64,
    pub(super) active_minutes: u64,
    pub(super) keys: u64,
    pub(super) session_count: usize,
    pub(super) longest_session_seconds: u64,
}

impl ActivitySummary {
pub(super)     fn new() -> Self {
        Self {
            minute: None,
            apps: HashMap::new(),
            hourly: (0..24)
                .map(|h| ActivityPoint {
                    label: format!("{:02}:00", h),
                    ..Default::default()
                })
                .collect(),
            daily: BTreeMap::new(),
            sessions: VecDeque::with_capacity(30),
            first_minute: None,
            first_session: None,
            last_minute: None,
            active_seconds: 0,
            active_minutes: 0,
            keys: 0,
            session_count: 0,
            longest_session_seconds: 0,
        }
    }
pub(super)     fn push(&mut self, row: Bucket) {
        let app = self
            .apps
            .entry(row.app.clone())
            .or_insert_with(|| AppActivity {
                app: row.app.clone(),
                ..Default::default()
            });
        app.keys = app.keys.saturating_add(row.keys);
        app.clicks = app.clicks.saturating_add(row.clicks);
        app.scrolls = app.scrolls.saturating_add(row.scrolls);
        app.active_seconds = app
            .active_seconds
            .saturating_add(u64::from(row.active_mask.count_ones()));
        if self.minute.as_ref().is_some_and(|b| b.minute == row.minute) {
            self.minute.as_mut().unwrap().merge(&row);
        } else {
            self.finish_minute();
            self.minute = Some(row);
        }
    }
pub(super)     fn push_ref(&mut self, row: &Bucket) {
        let app = self
            .apps
            .entry(row.app.clone())
            .or_insert_with(|| AppActivity {
                app: row.app.clone(),
                ..Default::default()
            });
        app.keys = app.keys.saturating_add(row.keys);
        app.clicks = app.clicks.saturating_add(row.clicks);
        app.scrolls = app.scrolls.saturating_add(row.scrolls);
        app.active_seconds = app
            .active_seconds
            .saturating_add(u64::from(row.active_mask.count_ones()));
        if self.minute.as_ref().is_some_and(|b| b.minute == row.minute) {
            self.minute.as_mut().unwrap().merge(row);
        } else {
            self.finish_minute();
            self.minute = Some(row.clone());
        }
    }
pub(super)     fn has_open_minute(&self) -> bool {
        self.minute.is_some()
    }
pub(super)     fn last_seen_minute(&self) -> Option<i64> {
        self.minute
            .as_ref()
            .map(|bucket| bucket.minute)
            .or(self.last_minute)
    }
pub(super)     fn close_minute(&mut self) {
        self.finish_minute();
    }
pub(super)     fn finish_minute(&mut self) {
        let Some(b) = self.minute.take() else { return };
        let minute = b.minute;
        if self.first_minute.is_none() {
            self.first_minute = Some(minute);
        }
        let sec = u64::from(b.active_mask.count_ones());
        self.active_seconds = self.active_seconds.saturating_add(sec);
        self.active_minutes = self.active_minutes.saturating_add(1);
        self.keys = self.keys.saturating_add(b.keys);
        // One timestamp conversion per minute bucket, reused for both the
        // hourly bin and the session label (the old code converted twice).
        let local_minute = Local.timestamp_opt(minute, 0).single();
        let hour = local_minute.map(|t| t.hour() as usize).unwrap_or(0);
        for p in [
            &mut self.hourly[hour],
            self.daily
                .entry(b.date.clone())
                .or_insert_with(|| ActivityPoint {
                    label: b.date.clone(),
                    ..Default::default()
                }),
        ] {
            p.keys = p.keys.saturating_add(b.keys);
            p.clicks = p.clicks.saturating_add(b.clicks);
            p.scrolls = p.scrolls.saturating_add(b.scrolls);
            p.active_seconds = p.active_seconds.saturating_add(sec);
        }
        let stamp = local_minute.map(|t| t.to_rfc3339()).unwrap_or_default();
        // A five-minute gap ends an input session. This is NOT foreground app usage time.
        if self
            .last_minute
            .map(|prev| minute - prev >= 300)
            .unwrap_or(true)
        {
            self.session_count += 1;
            if self.sessions.len() == 30 {
                self.sessions.pop_front();
            }
            self.sessions.push_back(Session {
                start: stamp.clone(),
                end: stamp.clone(),
                ..Default::default()
            });
            if self.first_session.is_none() {
                self.first_session = self.sessions.back().cloned();
            }
        }
        if let Some(s) = self.sessions.back_mut() {
            s.end = stamp;
            s.active_seconds = s.active_seconds.saturating_add(sec);
            s.keys = s.keys.saturating_add(b.keys);
            s.clicks = s.clicks.saturating_add(b.clicks);
            self.longest_session_seconds = self.longest_session_seconds.max(s.active_seconds);
            if self.session_count == 1 {
                self.first_session = Some(s.clone());
            }
        }
        self.last_minute = Some(minute);
    }
    /// Append a finalized, later rollup. Both sides must have no open minute.
pub(super)     fn merge_closed_from(&mut self, right: &ActivitySummary) {
        debug_assert!(self.minute.is_none());
        debug_assert!(right.minute.is_none());
        let Some(right_first) = right.first_minute else {
            return;
        };
        if self.first_minute.is_none() {
            *self = right.clone();
            return;
        }
        let left_last = self.last_minute.expect("closed left rollup has last minute");
        let merge_boundary = right_first - left_last < 300;
        self.active_seconds = self.active_seconds.saturating_add(right.active_seconds);
        self.active_minutes = self.active_minutes.saturating_add(right.active_minutes);
        self.keys = self.keys.saturating_add(right.keys);
        for (app, other) in &right.apps {
            let entry = self
                .apps
                .entry(app.clone())
                .or_insert_with(|| AppActivity {
                    app: app.clone(),
                    ..Default::default()
                });
            entry.keys = entry.keys.saturating_add(other.keys);
            entry.clicks = entry.clicks.saturating_add(other.clicks);
            entry.scrolls = entry.scrolls.saturating_add(other.scrolls);
            entry.active_seconds = entry.active_seconds.saturating_add(other.active_seconds);
        }
        for (left, right) in self.hourly.iter_mut().zip(&right.hourly) {
            left.keys = left.keys.saturating_add(right.keys);
            left.clicks = left.clicks.saturating_add(right.clicks);
            left.scrolls = left.scrolls.saturating_add(right.scrolls);
            left.active_seconds = left.active_seconds.saturating_add(right.active_seconds);
        }
        for (date, other) in &right.daily {
            let entry = self.daily.entry(date.clone()).or_insert_with(|| ActivityPoint {
                label: date.clone(),
                ..Default::default()
            });
            entry.keys = entry.keys.saturating_add(other.keys);
            entry.clicks = entry.clicks.saturating_add(other.clicks);
            entry.scrolls = entry.scrolls.saturating_add(other.scrolls);
            entry.active_seconds = entry.active_seconds.saturating_add(other.active_seconds);
        }
        let left_count = self.session_count;
        let right_count = right.session_count;
        let left_first = self.first_session.clone();
        let mut sessions = std::mem::take(&mut self.sessions);
        let mut right_sessions = right.sessions.clone();
        if merge_boundary {
            let left_last_session = sessions
                .pop_back()
                .expect("closed left rollup with rows has a session");
            let right_first_session = if right_count <= right_sessions.len() {
                right_sessions
                    .pop_front()
                    .expect("right first session is in the retained history")
            } else {
                right
                    .first_session
                    .clone()
                    .expect("right rollup has its first session")
            };
            let merged = Session {
                start: left_last_session.start,
                end: right_first_session.end,
                active_seconds: left_last_session
                    .active_seconds
                    .saturating_add(right_first_session.active_seconds),
                keys: left_last_session
                    .keys
                    .saturating_add(right_first_session.keys),
                clicks: left_last_session
                    .clicks
                    .saturating_add(right_first_session.clicks),
            };
            sessions.push_back(merged.clone());
            sessions.extend(right_sessions);
            while sessions.len() > 30 {
                sessions.pop_front();
            }
            self.sessions = sessions;
            self.session_count = left_count + right_count - 1;
            self.first_session = if left_count == 1 {
                Some(merged.clone())
            } else {
                left_first
            };
            self.longest_session_seconds = self
                .longest_session_seconds
                .max(right.longest_session_seconds)
                .max(merged.active_seconds);
        } else {
            sessions.extend(right_sessions);
            while sessions.len() > 30 {
                sessions.pop_front();
            }
            self.sessions = sessions;
            self.session_count = left_count + right_count;
            self.first_session = left_first.or_else(|| right.first_session.clone());
            self.longest_session_seconds = self
                .longest_session_seconds
                .max(right.longest_session_seconds);
        }
        self.last_minute = right.last_minute;
    }
pub(super)     fn finish(mut self, coverage_start: Option<String>) -> ActivityReport {
        self.finish_minute();
        let mut apps: Vec<_> = self.apps.into_values().collect();
        apps.sort_by(|a, b| {
            b.keys
                .saturating_add(b.clicks)
                .cmp(&a.keys.saturating_add(a.clicks))
                .then(a.app.cmp(&b.app))
        });
        ActivityReport {
            active_seconds: self.active_seconds,
            active_minutes: self.active_minutes,
            keys_per_active_minute: if self.active_minutes == 0 {
                0.0
            } else {
                self.keys as f64 / self.active_minutes as f64
            },
            hourly: self.hourly,
            daily: self.daily.into_values().collect(),
            apps,
            sessions: self.sessions.into_iter().rev().collect(),
            session_count: self.session_count,
            longest_session_seconds: self.longest_session_seconds,
            coverage_start,
        }
    }
}
