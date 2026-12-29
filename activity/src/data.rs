use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{Local, TimeZone};

use crate::{
    database::{Database, DayBase},
    tinfo,
};

/// Which input class an event belongs to — drives the peak-rate accounting.
/// `Keyboard` feeds KPS (keys per second), `MouseClick` feeds CPS (clicks
/// per second). `Other` (e.g. scroll-direction markers) is counted for the
/// per-key totals but does NOT contribute to either rate peak.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    Keyboard,
    MouseClick,
    Other,
}

#[derive(Clone)]
pub struct DaySnapshot {
    pub date: String,
    pub counts: HashMap<String, u64>,
    pub apps: HashMap<String, (u64, u64)>,
    pub peaks: (u64, u64),
}

pub struct FlushBatch {
    days: Vec<DaySnapshot>,
    current: DaySnapshot,
    delta: HashMap<String, u64>,
    app_delta: HashMap<String, (u64, u64)>,
    pub activity: std::collections::BTreeMap<(i64, Arc<str>), crate::analytics::Bucket>,
}
impl FlushBatch {
    pub fn persist(&self, db: &mut Database) -> Result<(), String> {
        // Full-day replace is intentionally idempotent: a retry after a
        // partial failure replays the same snapshot without double-counting.
        // A delta-based merge would need a persisted flush generation to stay
        // idempotent, so we keep replace semantics and optimize the write
        // itself in the SQLite backend, committing the day's counts, peaks
        // and app attribution together and skipping unchanged row values.
        for d in self.days.iter().chain(std::iter::once(&self.current)) {
            if d.counts.is_empty() {
                continue;
            }
            db.upsert_day_snapshot(&d.date, &d.counts, d.peaks, &d.apps)?;
        }
        Ok(())
    }
}
pub struct MonitorData {
    pub activity: crate::analytics::ActivityBuffer,
    pub paused: bool,
    pending_days: Vec<DaySnapshot>,
    /// Dates in `pending_days` whose snapshot only contains in-memory deltas
    /// because the day was left before its persisted base had been loaded.
    /// They are merged with the persisted base before any report or flush.
    pending_need_base: HashSet<String>,
    /// True when `today` was entered by rotation without loading its persisted
    /// base into `base_counts`/`app_base` yet. Existing increments are kept and
    /// merged additively when the base is loaded.
    current_need_base: bool,
    pub base_counts: HashMap<String, u64>,
    pub incremental_counts: HashMap<String, u64>,
    pub today: String,
    /// Peak keys-per-second for the current day (in-memory, flushed on save).
    peak_kps: u64,
    /// Peak clicks-per-second for the current day.
    peak_cps: u64,
    /// Per-second running counters for the current wall-clock second.
    cur_sec_keys: u64,
    cur_sec_clicks: u64,
    /// Wall-clock second the `cur_sec_*` counters belong to.
    cur_sec_epoch: u64,
    /// Per-app cumulative (keys, clicks) already flushed to DB.
    app_base: HashMap<String, (u64, u64)>,
    /// Per-app incremental (keys, clicks) since last save. Keys are refcounted
    /// handles from `AppMonitor`, so recording an event needs no string copy.
    app_incr: HashMap<Arc<str>, (u64, u64)>,
    /// Unix minute currently cached in `today`; `Local::now()` is only called
    /// when the wall-clock minute advances.
    today_minute: i64,
    /// Monotonic counter bumped whenever report-relevant data changes. Lets
    /// the report layer cache results without watching every HashMap. The
    /// handle is shared across `MonitorData` replacements so a fresh snapshot
    /// can never reuse a stale cached report at revision 0.
    pub revision: Arc<AtomicU64>,
    /// Bumped only when *persisted* data changes (flush / import / day roll).
    /// Historical "previous period" reports depend only on persisted data, so
    /// they stay valid across the live events that bump `revision`.
    pub persist_revision: Arc<AtomicU64>,
}

/// Truncated unix seconds; used to bucket events into 1-second windows for
/// the KPS/CPS peak calculation.
fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Current unix second as a signed value (activity buckets use unix time).
fn now_secs_i64() -> i64 {
    now_secs() as i64
}

/// Local date for a given unix second. Called only on minute/day boundaries.
fn local_date(epoch_secs: i64) -> String {
    Local
        .timestamp_opt(epoch_secs, 0)
        .single()
        .map(|t| t.format("%Y-%m-%d").to_string())
        .unwrap_or_else(|| "1970-01-01".to_string())
}

impl MonitorData {
    /// Load today's persisted base snapshot.
    ///
    /// Fails when the base cannot be read: starting from an empty base would
    /// make the first full-day snapshot replace the stored day with only the
    /// events recorded since startup.
    pub fn new(db: &Database) -> Result<Self, String> {
        let today_str = Local::now().format("%Y-%m-%d").to_string();
        let DayBase {
            counts: base,
            peaks,
            apps: app_base,
        } = db
            .load_day_base_checked(&today_str)
            .map_err(|e| format!("读取今日（{today_str}）基础统计失败：{e}"))?;
        // Resume today's peak from a previous session if it was already saved.
        let (peak_kps, peak_cps) = peaks.unwrap_or((0, 0));

        tinfo!("data", "Data loading...");
        if base.is_empty() {
            tinfo!(
                "data",
                "No data found for {} in database, starting from scratch.",
                today_str
            );
        } else {
            tinfo!(
                "data",
                "Successfully loaded base data for {} from database.",
                today_str
            );
        }

        let start_epoch = now_secs();
        Ok(Self {
            base_counts: base,
            incremental_counts: HashMap::new(),
            today: today_str,
            today_minute: now_secs_i64().div_euclid(60),
            peak_kps,
            peak_cps,
            cur_sec_keys: 0,
            cur_sec_clicks: 0,
            cur_sec_epoch: start_epoch,
            app_base,
            app_incr: HashMap::new(),
            activity: Default::default(),
            paused: false,
            pending_days: Vec::new(),
            pending_need_base: HashSet::new(),
            current_need_base: false,
            revision: Arc::new(AtomicU64::new(0)),
            persist_revision: Arc::new(AtomicU64::new(0)),
        })
    }

    /// Record an input event of the given kind. Always increments the
    /// per-key count; `Keyboard`/`MouseClick` events additionally update the
    /// rolling 1-second window that produces the daily peak KPS / CPS.
    ///
    /// Hot path: one `SystemTime::now()` call and a refcounted `Arc` clone for
    /// the app label. The local date is resolved only when the unix minute
    /// advances. Key-name strings are allocated only on the first event for a
    /// key; later events reuse the existing map entry without allocating.
    pub fn record_event(&mut self, key_name: &str, kind: EventKind, app: &Arc<str>) {
        if self.paused {
            return;
        }
        let sec = now_secs_i64();
        let minute = sec.div_euclid(60);
        if minute != self.today_minute {
            // Minute boundary crossed: resolve the local date once, then reuse
            // it for every event in this minute.
            let date = local_date(sec);
            self.today_minute = minute;
            self.rotate_day(&date);
        }
        // One relaxed atomic per event: cheap enough for the input hot path and
        // lets report consumers cache results between event bursts.
        self.record_event_at(sec, key_name, kind, app);
    }

    fn record_event_at(
        &mut self,
        sec: i64,
        key_name: &str,
        kind: EventKind,
        app: &Arc<str>,
    ) {
        self.revision.fetch_add(1, Ordering::Relaxed);
        self.activity.record_at(sec, kind, app);
        // Hot path: key labels come from a tiny fixed set. Avoid allocating a
        // fresh `String` for every keystroke by probing with the borrowed key
        // first and only allocating on the rare first sight of a new label.
        if let Some(n) = self.incremental_counts.get_mut(key_name) {
            *n += 1;
        } else {
            self.incremental_counts.insert(key_name.to_string(), 1);
        }

        if kind == EventKind::Other {
            return;
        }

        let sec_u = sec as u64;
        if sec_u != self.cur_sec_epoch {
            // Second boundary crossed: settle the window, then start fresh.
            self.peak_kps = self.peak_kps.max(self.cur_sec_keys);
            self.peak_cps = self.peak_cps.max(self.cur_sec_clicks);
            self.cur_sec_keys = 0;
            self.cur_sec_clicks = 0;
            self.cur_sec_epoch = sec_u;
        }
        // Hot path: `Arc<str>: Borrow<str>`, so probe with the borrowed `&str`
        // and only clone the Arc when a new app bucket is first seen. This
        // removes one atomic refcount operation per keystroke/click.
        match kind {
            EventKind::Keyboard => {
                self.cur_sec_keys += 1;
                if let Some(v) = self.app_incr.get_mut(app.as_ref()) {
                    v.0 += 1;
                } else {
                    self.app_incr.insert(Arc::clone(app), (1, 0));
                }
            }
            EventKind::MouseClick => {
                self.cur_sec_clicks += 1;
                if let Some(v) = self.app_incr.get_mut(app.as_ref()) {
                    v.1 += 1;
                } else {
                    self.app_incr.insert(Arc::clone(app), (0, 1));
                }
            }
            EventKind::Other => {}
        }
    }

    /// True while any day still needs its persisted base loaded before a full
    /// snapshot may be written. Used to suppress absolute count pushes that
    /// would otherwise expose a delta-only total.
    pub fn needs_base(&self) -> bool {
        if self.current_need_base {
            return true;
        }
        self.pending_need_base
            .iter()
            .any(|date| self.pending_days.iter().any(|day| &day.date == date))
    }

    /// Dates whose persisted base must be loaded for the current in-memory
    /// state. Returned without holding any lock so callers can perform DB I/O
    /// outside the data lock and apply the results afterward.
    pub fn needed_day_bases(&self) -> Vec<String> {
        let mut needed = Vec::new();
        if self.current_need_base {
            needed.push(self.today.clone());
        }
        for date in &self.pending_need_base {
            if needed.iter().any(|existing| existing == date) {
                continue;
            }
            if self.pending_days.iter().any(|day| &day.date == date) {
                needed.push(date.clone());
            }
        }
        needed
    }

    /// Advance the wall-clock date, then report the dates whose persisted base
    /// must be loaded. Used by flush/snapshot paths that may rotate first.
    pub fn sync_date_and_needed_bases(&mut self) -> Vec<String> {
        self.sync_local_date();
        self.needed_day_bases()
    }

    /// Apply a base loaded without holding the data lock. Merges additively
    /// into whatever increments accumulated meanwhile, and ignores dates whose
    /// need was already satisfied or changed by a concurrent rotation.
    pub fn apply_loaded_day_base(&mut self, date: &str, base: DayBase) {
        let DayBase {
            counts,
            peaks,
            apps,
        } = base;
        let base_peaks = peaks.unwrap_or((0, 0));
        let pending_index = self.pending_days.iter().position(|day| day.date == date);
        let applies_pending = pending_index.is_some()
            && self
                .pending_need_base
                .contains(date);
        let applies_current = self.current_need_base && self.today == date;
        if applies_current && applies_pending {
            self.merge_pending_base(date, counts.clone(), apps.clone(), base_peaks);
            self.base_counts = counts;
            self.app_base = apps;
            self.peak_kps = self.peak_kps.max(base_peaks.0);
            self.peak_cps = self.peak_cps.max(base_peaks.1);
            self.current_need_base = false;
        } else if applies_current {
            self.base_counts = counts;
            self.app_base = apps;
            self.peak_kps = self.peak_kps.max(base_peaks.0);
            self.peak_cps = self.peak_cps.max(base_peaks.1);
            self.current_need_base = false;
        } else if applies_pending {
            self.merge_pending_base(date, counts, apps, base_peaks);
        } else if self.pending_need_base.contains(date) {
            self.pending_need_base.remove(date);
        }
    }

    fn merge_pending_base(
        &mut self,
        date: &str,
        base_counts: HashMap<String, u64>,
        base_apps: HashMap<String, (u64, u64)>,
        base_peaks: (u64, u64),
    ) {
        let Some(index) = self.pending_days.iter().position(|day| day.date == date) else {
            self.pending_need_base.remove(date);
            return;
        };
        let mut counts = base_counts;
        for (key, value) in &self.pending_days[index].counts {
            *counts.entry(key.clone()).or_insert(0) += *value;
        }
        let mut apps = base_apps;
        for (app, (keys, clicks)) in &self.pending_days[index].apps {
            let entry = apps.entry(app.clone()).or_insert((0, 0));
            entry.0 += *keys;
            entry.1 += *clicks;
        }
        let pending_peaks = self.pending_days[index].peaks;
        self.pending_days[index].counts = counts;
        self.pending_days[index].apps = apps;
        self.pending_days[index].peaks = (
            base_peaks.0.max(pending_peaks.0),
            base_peaks.1.max(pending_peaks.1),
        );
        self.pending_need_base.remove(date);
    }

    /// Rotate at the EVENT boundary, not at the save timer; midnight input must
    /// never be added to yesterday. Old snapshots survive failed writes.
    ///
    /// A date change also happens when the system clock jumps backwards or a
    /// user returns to an earlier date. The target day's persisted base must be
    /// restored (not silently replaced by only new events), and a snapshot that
    /// was already pending for the target day is restored instead of being
    /// appended a second time. Days left before their base was loaded are kept
    /// as deltas and merged with the persisted base before report/flush.
    fn rotate_day(&mut self, date: &str) {
        if self.today == date {
            return;
        }
        self.revision.fetch_add(1, Ordering::Relaxed);
        self.persist_revision.fetch_add(1, Ordering::Relaxed);
        let old_date = std::mem::replace(&mut self.today, date.to_owned());
        let old_was_delta = self.current_need_base;
        let snapshot = DaySnapshot {
            date: old_date.clone(),
            counts: self.get_key_counts(),
            apps: self.app_counts(),
            peaks: self.peaks(),
        };
        if let Some(index) = self.pending_days.iter().position(|d| d.date == old_date) {
            // Normally a date is only pending while it is not the current day
            // (restoring removes it from pending_days), but merge defensively
            // so repeated rotations can never duplicate a pending snapshot.
            let existing_was_delta = self.pending_need_base.contains(&old_date);
            if existing_was_delta || old_was_delta {
                let existing = &mut self.pending_days[index];
                for (key, value) in &snapshot.counts {
                    *existing.counts.entry(key.clone()).or_insert(0) += *value;
                }
                for (app, (keys, clicks)) in &snapshot.apps {
                    let entry = existing.apps.entry(app.clone()).or_insert((0, 0));
                    entry.0 += *keys;
                    entry.1 += *clicks;
                }
                existing.peaks = (
                    existing.peaks.0.max(snapshot.peaks.0),
                    existing.peaks.1.max(snapshot.peaks.1),
                );
                // A merged snapshot is a full-day snapshot as soon as either
                // side already contained its persisted base.
                if !existing_was_delta || !old_was_delta {
                    self.pending_need_base.remove(&old_date);
                } else {
                    self.pending_need_base.insert(old_date.clone());
                }
            } else {
                self.pending_days[index] = snapshot;
                self.pending_need_base.remove(&old_date);
            }
        } else {
            self.pending_days.push(snapshot);
            if old_was_delta {
                self.pending_need_base.insert(old_date.clone());
            }
        }
        // Reset the live day accumulators before restoring the target day.
        self.base_counts.clear();
        self.incremental_counts.clear();
        self.app_base.clear();
        self.app_incr.clear();
        self.peak_kps = 0;
        self.peak_cps = 0;
        self.cur_sec_keys = 0;
        self.cur_sec_clicks = 0;
        self.cur_sec_epoch = now_secs();
        self.today_minute = now_secs_i64().div_euclid(60);
        self.current_need_base = false;

        if let Some(index) = self.pending_days.iter().position(|d| d.date == date) {
            let restored = self.pending_days.remove(index);
            let was_delta = self.pending_need_base.remove(date);
            if was_delta {
                // The snapshot is only the delta accumulated during an earlier
                // visit whose base was never loaded. Keep that delta and load
                // the persisted base additively before the next report/flush.
                self.incremental_counts = restored.counts;
                self.app_incr = restored
                    .apps
                    .into_iter()
                    .map(|(app, counts)| (Arc::from(app.as_str()), counts))
                    .collect();
                self.peak_kps = restored.peaks.0;
                self.peak_cps = restored.peaks.1;
                self.current_need_base = true;
            } else {
                self.base_counts = restored.counts;
                self.app_base = restored.apps;
                self.peak_kps = restored.peaks.0;
                self.peak_cps = restored.peaks.1;
            }
        } else {
            self.current_need_base = true;
        }
    }

    /// Load the persisted base for the current day and any pending delta days.
    ///
    /// Called with the database lock held (outside the input hot path) before
    /// reading a report, writing a flush or exporting a snapshot. Fails without
    /// mutating flags on read errors so a later retry cannot overwrite a day
    /// whose persisted counts could not be read. Runtime read paths use the
    /// two-phase `needed_day_bases`/`apply_loaded_day_base` helpers instead so
    /// DB I/O never runs under the data write lock.
    pub fn ensure_day_bases(&mut self, db: &Database) -> Result<(), String> {
        let needed = self.needed_day_bases();
        if needed.is_empty() {
            self.prune_stale_pending_need_base();
            return Ok(());
        }
        let mut loaded = Vec::with_capacity(needed.len());
        for date in &needed {
            let base = db
                .load_day_base_checked(date)
                .map_err(|e| format!("读取 {date} 基础统计失败：{e}"))?;
            loaded.push((date.clone(), base));
        }
        for (date, base) in loaded {
            self.apply_loaded_day_base(&date, base);
        }
        self.prune_stale_pending_need_base();
        Ok(())
    }

    fn prune_stale_pending_need_base(&mut self) {
        let pending_dates: HashSet<String> =
            self.pending_days.iter().map(|day| day.date.clone()).collect();
        self.pending_need_base
            .retain(|date| pending_dates.contains(date));
    }
    /// Monotonic revision of report-relevant in-memory data.
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Relaxed)
    }
    /// Revision of persisted-only data (flush / import / day roll).
    pub fn persist_revision(&self) -> u64 {
        self.persist_revision.load(Ordering::Relaxed)
    }
    pub fn peaks(&self) -> (u64, u64) {
        (
            self.peak_kps.max(self.cur_sec_keys),
            self.peak_cps.max(self.cur_sec_clicks),
        )
    }
    pub fn app_counts(&self) -> HashMap<String, (u64, u64)> {
        let mut apps = self.app_base.clone();
        for (a, (k, c)) in &self.app_incr {
            let e = apps.entry(a.to_string()).or_insert((0, 0));
            e.0 += k;
            e.1 += c;
        }
        apps
    }
    pub fn apps_in_range(
        &self,
        start: &str,
        end: &str,
    ) -> Vec<(String, HashMap<String, (u64, u64)>)> {
        let mut rows: Vec<_> = self
            .pending_days
            .iter()
            .filter(|d| d.date.as_str() >= start && d.date.as_str() <= end)
            .map(|d| (d.date.clone(), d.apps.clone()))
            .collect();
        if self.today.as_str() >= start && self.today.as_str() <= end {
            rows.push((self.today.clone(), self.app_counts()));
        }
        rows
    }
    pub fn peaks_in_range(&self, start: &str, end: &str) -> (u64, u64) {
        self.pending_days
            .iter()
            .filter(|d| d.date.as_str() >= start && d.date.as_str() <= end)
            .map(|d| d.peaks)
            .chain(
                if self.today.as_str() >= start && self.today.as_str() <= end {
                    Some(self.peaks())
                } else {
                    None
                },
            )
            .fold((0, 0), |a, b| (a.0.max(b.0), a.1.max(b.1)))
    }
    /// Full-day totals overlay persisted rows when exporting an unflushed
    /// snapshot. Never add these totals to the database's existing totals.
    pub fn snapshot_days(&self) -> Vec<DaySnapshot> {
        let mut days = self.pending_days.clone();
        let counts = self.get_key_counts();
        if !counts.is_empty() {
            days.push(DaySnapshot {
                date: self.today.clone(),
                counts,
                apps: self.app_counts(),
                peaks: self.peaks(),
            });
        }
        days
    }
    pub fn counts_in_range(&self, start: &str, end: &str) -> Vec<(String, HashMap<String, u64>)> {
        let mut rows: Vec<_> = self
            .pending_days
            .iter()
            .filter(|d| d.date.as_str() >= start && d.date.as_str() <= end)
            .map(|d| (d.date.clone(), d.counts.clone()))
            .collect();
        if self.today.as_str() >= start && self.today.as_str() <= end {
            rows.push((self.today.clone(), self.get_key_counts()));
        }
        rows
    }
    /// Sorted live minute delta inside a report range. Values are cloned once
    /// under the data lock so report queries can run without holding it.
    pub fn pending_in_range(&self, start: &str, end: &str) -> Vec<crate::analytics::Bucket> {
        self.activity
            .pending
            .values()
            .filter(|row| row.date.as_str() >= start && row.date.as_str() <= end)
            .cloned()
            .collect()
    }
    /// Idempotent full-day writes: retrying a partially successful save cannot
    /// lose or double-count input. Clear pending deltas only after every write.
    pub fn has_pending_changes(&self) -> bool {
        !self.pending_days.is_empty()
            || !self.incremental_counts.is_empty()
            || !self.app_incr.is_empty()
            || !self.activity.pending.is_empty()
    }
    fn sync_local_date(&mut self) {
        // Reuse the minute cache; `record_event` keeps it current on the hot
        // path. If no event has arrived yet, resolve once here.
        let sec = now_secs_i64();
        let minute = sec.div_euclid(60);
        let date = local_date(sec);
        // Rotate on an actual date mismatch too: callers may set `today`
        // directly (tests, day-rollover recovery) without touching the cache.
        if minute != self.today_minute || self.today != date {
            self.today_minute = minute;
            self.rotate_day(&date);
        }
    }
    fn build_flush_batch(&self) -> FlushBatch {
        FlushBatch {
            days: self.pending_days.clone(),
            current: DaySnapshot {
                date: self.today.clone(),
                counts: self.get_key_counts(),
                apps: self.app_counts(),
                peaks: self.peaks(),
            },
            delta: self.incremental_counts.clone(),
            app_delta: self
                .app_incr
                .iter()
                .map(|(k, v)| (k.to_string(), *v))
                .collect(),
            activity: self.activity.pending.clone(),
        }
    }
    pub fn prepare_flush(&mut self) -> FlushBatch {
        self.sync_local_date();
        self.build_flush_batch()
    }
    /// Sync the local date and build a flush batch only once no day still needs
    /// its persisted base loaded. The runtime loads missing bases outside the
    /// data lock and calls this in a short critical section.
    pub fn prepare_flush_if_ready(&mut self) -> Option<FlushBatch> {
        self.sync_local_date();
        if self.needs_base() {
            None
        } else {
            Some(self.build_flush_batch())
        }
    }
    /// Prepare a flush after loading any deferred persisted day bases. Callers
    /// with a database handle must use this (rather than `prepare_flush`) so a
    /// rollback to an earlier day cannot overwrite that day with a delta-only
    /// snapshot.
    pub fn prepare_flush_checked(&mut self, db: &Database) -> Result<FlushBatch, String> {
        self.sync_local_date();
        self.ensure_day_bases(db)?;
        Ok(self.build_flush_batch())
    }
    pub fn acknowledge_flush(&mut self, batch: &FlushBatch) {
        // A flush moves counts between in-memory and persisted state; the
        // external snapshot is unchanged but cached reports must be refreshed
        // because their DB-query inputs changed.
        self.revision.fetch_add(1, Ordering::Relaxed);
        self.persist_revision.fetch_add(1, Ordering::Relaxed);
        self.pending_days.retain(|d| {
            !batch
                .days
                .iter()
                .chain(std::iter::once(&batch.current))
                .any(|saved| {
                    saved.date == d.date && saved.counts == d.counts && saved.apps == d.apps
                })
        });
        let pending_dates: HashSet<&str> = self
            .pending_days
            .iter()
            .map(|d| d.date.as_str())
            .collect();
        self.pending_need_base
            .retain(|date| pending_dates.contains(date.as_str()));
        if self.today == batch.current.date {
            self.base_counts = batch.current.counts.clone();
            self.app_base = batch.current.apps.clone();
            for (k, v) in &batch.delta {
                if let Some(n) = self.incremental_counts.get_mut(k) {
                    *n = n.saturating_sub(*v);
                }
            }
            self.incremental_counts.retain(|_, n| *n > 0);
            for (k, (keys, clicks)) in &batch.app_delta {
                if let Some(n) = self.app_incr.get_mut(k.as_str()) {
                    n.0 = n.0.saturating_sub(*keys);
                    n.1 = n.1.saturating_sub(*clicks);
                }
            }
            self.app_incr.retain(|_, n| n.0 + n.1 > 0);
        }
        // Subtract committed counts, but retain the second mask for a bucket
        // with NEW events: the DB unions masks, so replay cannot inflate time.
        for (k, saved) in &batch.activity {
            if let Some(n) = self.activity.pending.get_mut(k) {
                n.keys = n.keys.saturating_sub(saved.keys);
                n.clicks = n.clicks.saturating_sub(saved.clicks);
                n.scrolls = n.scrolls.saturating_sub(saved.scrolls);
            }
        }
        self.activity
            .pending
            .retain(|_, n| n.keys + n.clicks + n.scrolls > 0);
    }
    pub fn flush_checked(&mut self, db: &mut Database) -> Result<(), String> {
        let batch = self.prepare_flush_checked(db)?;
        batch.persist(db)?;
        self.acknowledge_flush(&batch);
        Ok(())
    }

    /// Convenience for non-key/non-click counters (e.g. scroll direction).
    pub fn increase_count(&mut self, key_name: &str) {
        let app: Arc<str> = Arc::from("unknown");
        self.record_event(key_name, EventKind::Other, &app);
    }

    /// O(1), without allocating/cloning the whole day's map on each input.
    pub fn key_count(&self, key: &str) -> u64 {
        self.base_counts.get(key).copied().unwrap_or(0)
            + self.incremental_counts.get(key).copied().unwrap_or(0)
    }

    pub fn get_key_counts(&self) -> HashMap<String, u64> {
        let mut total = self.base_counts.clone();
        for (key, value) in &self.incremental_counts {
            *total.entry(key.clone()).or_insert(0) += value;
        }
        total
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn rotate_day_for_test(&mut self, date: &str) {
        self.rotate_day(date);
        self.today_minute = now_secs_i64().div_euclid(60);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn force_current_need_base_for_test(&mut self, date: &str) {
        self.today = date.to_string();
        self.today_minute = now_secs_i64().div_euclid(60);
        self.base_counts.clear();
        self.incremental_counts.clear();
        self.app_base.clear();
        self.app_incr.clear();
        self.peak_kps = 0;
        self.peak_cps = 0;
        self.cur_sec_keys = 0;
        self.cur_sec_clicks = 0;
        self.cur_sec_epoch = now_secs();
        self.pending_days.clear();
        self.pending_need_base.clear();
        self.current_need_base = true;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn record_event_on_day_for_test(
        &mut self,
        date: &str,
        sec: i64,
        key_name: &str,
        kind: EventKind,
        app: &Arc<str>,
    ) {
        if self.today != date {
            self.rotate_day(date);
        }
        self.today_minute = sec.div_euclid(60);
        self.record_event_at(sec, key_name, kind, app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pause_stops_every_input_class() {
        let mut d = make_empty();
        d.paused = true;
        d.record_event("a", EventKind::Keyboard, &Arc::from("test.exe"));
        d.record_event("m_left", EventKind::MouseClick, &Arc::from("test.exe"));
        d.record_event("m_scroll_up", EventKind::Other, &Arc::from("test.exe"));
        assert!(d.get_key_counts().is_empty());
        assert!(d.activity.pending.is_empty());
    }
    #[test]
    fn dirty_state_tracks_all_input_classes_and_flush_ack() {
        for (key, kind) in [
            ("a", EventKind::Keyboard),
            ("m_left", EventKind::MouseClick),
            ("m_scroll_up", EventKind::Other),
        ] {
            let mut d = make_empty();
            assert!(!d.has_pending_changes());
            d.record_event(key, kind, &Arc::from("test.exe"));
            assert!(d.has_pending_changes());
            let batch = d.prepare_flush();
            d.acknowledge_flush(&batch);
            assert!(!d.has_pending_changes());
        }
    }
    #[test]
    fn flush_ack_preserves_input_arriving_during_save() {
        let mut d = make_empty();
        let mut db = make_db();
        d.record_event("a", EventKind::Keyboard, &Arc::from("test.exe"));
        let batch = d.prepare_flush();
        d.record_event("a", EventKind::Keyboard, &Arc::from("test.exe"));
        batch.persist(&mut db).unwrap();
        d.acknowledge_flush(&batch);
        assert_eq!(d.get_key_counts()["a"], 2);
        assert_eq!(d.incremental_counts["a"], 1);
        assert!(d.has_pending_changes());
        assert_eq!(d.activity.pending.values().map(|b| b.keys).sum::<u64>(), 1);
    }
    #[test]
    fn app_counts_resume_after_restart() {
        let mut db = make_db();
        let mut d = MonitorData::new(&db).unwrap();
        d.record_event("a", EventKind::Keyboard, &Arc::from("test.exe"));
        d.flush_checked(&mut db).unwrap();
        let mut loaded = MonitorData::new(&db).unwrap();
        loaded.record_event("a", EventKind::Keyboard, &Arc::from("test.exe"));
        assert_eq!(loaded.app_counts()["test.exe"].0, 2);
    }
    #[test]
    fn midnight_flush_includes_unsaved_previous_day_events() {
        let mut d = make_empty();
        let mut db = make_db();
        d.today = "2026-01-01".into();
        d.today_minute = -1; // force re-resolution on next event
        d.base_counts.insert("a".into(), 10);
        d.incremental_counts.insert("a".into(), 2);
        d.record_event("b", EventKind::Keyboard, &Arc::from("test.exe"));
        d.flush_checked(&mut db).unwrap();
        assert_eq!(db.get_stats_for_day("2026-01-01")["a"], 12);
        assert_eq!(db.get_stats_for_day(&make_today())["b"], 1);
    }
    fn make_empty() -> MonitorData {
        let today = Local::now().format("%Y-%m-%d").to_string();
        MonitorData {
            base_counts: HashMap::new(),
            incremental_counts: HashMap::new(),
            today,
            peak_kps: 0,
            peak_cps: 0,
            cur_sec_keys: 0,
            cur_sec_clicks: 0,
            cur_sec_epoch: now_secs(),
            app_base: HashMap::new(),
            app_incr: HashMap::new(),
            today_minute: now_secs_i64().div_euclid(60),
            activity: Default::default(),
            paused: false,
            pending_days: Vec::new(),
            pending_need_base: HashSet::new(),
            current_need_base: false,
            revision: Arc::new(AtomicU64::new(0)),
            persist_revision: Arc::new(AtomicU64::new(0)),
        }
    }

    fn make_today() -> String {
        Local::now().format("%Y-%m-%d").to_string()
    }

    fn make_db() -> Database {
        Database::new(":memory:")
    }

    #[test]
    fn test_increase_count_new_key() {
        let mut data = make_empty();
        data.increase_count("a");
        assert_eq!(data.incremental_counts.get("a"), Some(&1));
    }

    #[test]
    fn test_increase_count_existing_key() {
        let mut data = make_empty();
        data.increase_count("a");
        data.increase_count("a");
        data.increase_count("a");
        assert_eq!(data.incremental_counts.get("a"), Some(&3));
    }

    #[test]
    fn test_increase_count_multiple_keys() {
        let mut data = make_empty();
        data.increase_count("a");
        data.increase_count("b");
        data.increase_count("a");
        assert_eq!(data.incremental_counts.get("a"), Some(&2));
        assert_eq!(data.incremental_counts.get("b"), Some(&1));
    }

    #[test]
    fn test_get_key_counts_empty() {
        let data = make_empty();
        let counts = data.get_key_counts();
        assert!(counts.is_empty());
    }

    #[test]
    fn test_get_key_counts_incremental_only() {
        let mut data = make_empty();
        data.increase_count("x");
        data.increase_count("x");
        let counts = data.get_key_counts();
        assert_eq!(counts.get("x"), Some(&2));
        assert_eq!(counts.len(), 1);
    }

    #[test]
    fn test_get_key_counts_merges_base_and_incremental() {
        let mut data = make_empty();
        data.base_counts.insert("existing".to_string(), 10);
        data.increase_count("new");
        data.increase_count("existing");

        let counts = data.get_key_counts();
        assert_eq!(counts.get("existing"), Some(&11));
        assert_eq!(counts.get("new"), Some(&1));
    }

    #[test]
    fn test_get_key_counts_does_not_mutate_base() {
        let mut data = make_empty();
        data.base_counts.insert("k".to_string(), 5);
        data.increase_count("k");
        let _ = data.get_key_counts();
        assert_eq!(data.base_counts.get("k"), Some(&5));
    }

    #[test]
    fn test_flush_merges_and_clears_incremental() {
        let mut db = make_db();
        let today = make_today();

        // Pre-populate DB with base data
        let mut base = HashMap::new();
        base.insert("a".to_string(), 10);
        let _ = db.upsert_day_stats(&today, &base);

        // Load from DB and add incremental
        let mut data = MonitorData {
            base_counts: db.get_stats_for_day(&today),
            incremental_counts: HashMap::new(),
            today: today.clone(),
            peak_kps: 0,
            peak_cps: 0,
            cur_sec_keys: 0,
            cur_sec_clicks: 0,
            cur_sec_epoch: now_secs(),
            app_base: HashMap::new(),
            app_incr: HashMap::new(),
            today_minute: now_secs_i64().div_euclid(60),
            activity: Default::default(),
            paused: false,
            pending_days: Vec::new(),
            pending_need_base: HashSet::new(),
            current_need_base: false,
            revision: Arc::new(AtomicU64::new(0)),
            persist_revision: Arc::new(AtomicU64::new(0)),
        };
        data.increase_count("a");
        data.increase_count("b");

        data.flush_checked(&mut db).unwrap();

        assert!(data.incremental_counts.is_empty());
        assert_eq!(data.base_counts.get("a"), Some(&11));
        assert_eq!(data.base_counts.get("b"), Some(&1));

        // DB should reflect merged values (base from earlier + delta now)
        let saved = db.get_stats_for_day(&today);
        assert_eq!(saved.get("a"), Some(&11));
        assert_eq!(saved.get("b"), Some(&1));
    }

    #[test]
    fn test_flush_empty_incremental_does_nothing() {
        let mut db = make_db();
        let mut data = make_empty();
        data.base_counts.insert("k".to_string(), 7);

        data.flush_checked(&mut db).unwrap();

        assert_eq!(data.base_counts.get("k"), Some(&7));
        let saved = db.get_stats_for_day("2026-06-22");
        assert!(saved.is_empty());
    }

    #[test]
    fn test_flush_day_rollover_clears_base() {
        let mut db = make_db();
        let mut data = make_empty();
        let today = make_today();
        // Use real (mappable) static labels. Under the wide-table storage model
        // only slots.rs-mappable labels are persisted; the old long-table version
        // of this test used synthetic "old"/"new_day" strings that are no longer
        // representable and were silently dropped by the backend.
        data.base_counts.insert("a".to_string(), 99);
        data.today = "2000-01-01".to_string();
        data.today_minute = -1; // force re-resolution on next event
        data.increase_count("b");

        // flush_checked handles both saves: flushes yesterday, persists today
        data.flush_checked(&mut db).unwrap();

        assert_eq!(data.today, today);
        assert!(data.incremental_counts.is_empty());
        assert_eq!(
            data.base_counts.get("b"),
            Some(&1),
            "new day's data in base"
        );
        assert!(
            !data.base_counts.contains_key("a"),
            "yesterday's data cleared on rollover"
        );

        let saved = db.get_stats_for_day(&today);
        assert_eq!(saved.get("b"), Some(&1), "new data in today's db entry");
        let old_saved = db.get_stats_for_day("2000-01-01");
        assert_eq!(
            old_saved.get("a"),
            Some(&99),
            "old base saved to yesterday's date"
        );
    }

    #[test]
    fn test_wide_table_only_persists_mappable_labels() {
        // Under the wide-table model only slots.rs-mappable labels are stored.
        // Static labels and `unknown_{vk}` (option C) persist; arbitrary strings
        // are dropped because they cannot map to a fixed column. This documents
        // why the rollover test above must use real labels.
        let mut db = make_db();
        let today = make_today();
        let mut stats = HashMap::new();
        stats.insert("a".to_string(), 5);
        stats.insert("unknown_65".to_string(), 7);
        stats.insert("totally_made_up".to_string(), 99);
        let _ = db.upsert_day_stats(&today, &stats);

        let saved = db.get_stats_for_day(&today);
        assert_eq!(saved.get("a"), Some(&5));
        assert_eq!(saved.get("unknown_65"), Some(&7));
        assert_eq!(
            saved.get("totally_made_up"),
            None,
            "unmappable label must be dropped"
        );
        assert_eq!(saved.len(), 2);
    }

    #[test]
    fn test_flush_merges_incrementally() {
        let mut db = make_db();
        let today = make_today();

        // Pre-populate DB with base data (simulates previous session)
        let mut base = HashMap::new();
        base.insert("a".to_string(), 10);
        let _ = db.upsert_day_stats(&today, &base);

        // Load from DB (simulates MonitorData::new)
        let mut data = MonitorData {
            base_counts: db.get_stats_for_day(&today),
            incremental_counts: HashMap::new(),
            today: today.clone(),
            peak_kps: 0,
            peak_cps: 0,
            cur_sec_keys: 0,
            cur_sec_clicks: 0,
            cur_sec_epoch: now_secs(),
            app_base: HashMap::new(),
            app_incr: HashMap::new(),
            today_minute: now_secs_i64().div_euclid(60),
            activity: Default::default(),
            paused: false,
            pending_days: Vec::new(),
            pending_need_base: HashSet::new(),
            current_need_base: false,
            revision: Arc::new(AtomicU64::new(0)),
            persist_revision: Arc::new(AtomicU64::new(0)),
        };
        assert_eq!(data.base_counts.get("a"), Some(&10));

        // New keypresses since last save
        data.increase_count("a");
        data.increase_count("b");
        data.flush_checked(&mut db).unwrap();

        // Verify: incremental merge should have added to existing
        let saved = db.get_stats_for_day(&today);
        assert_eq!(
            saved.get("a"),
            Some(&11),
            "a was 10, incremented by 1 -> 11"
        );
        assert_eq!(saved.get("b"), Some(&1), "b new -> 1");

        // Another round of diffs
        data.increase_count("a");
        data.increase_count("c");
        data.flush_checked(&mut db).unwrap();

        let saved = db.get_stats_for_day(&today);
        assert_eq!(
            saved.get("a"),
            Some(&12),
            "a was 11, incremented by 1 -> 12"
        );
        assert_eq!(saved.get("b"), Some(&1), "b unchanged");
        assert_eq!(saved.get("c"), Some(&1), "c new -> 1");
    }

    #[test]
    fn test_record_event_attributes_by_app() {
        let mut data = make_empty();
        let today = make_today();

        // Keys in app A, clicks in app B, a scroll (Other) in app A.
        data.record_event("a", EventKind::Keyboard, &Arc::from("code.exe"));
        data.record_event("a", EventKind::Keyboard, &Arc::from("code.exe"));
        data.record_event("left", EventKind::MouseClick, &Arc::from("explorer.exe"));
        data.record_event("m_scroll_up", EventKind::Other, &Arc::from("code.exe"));

        let mut db = make_db();
        data.flush_checked(&mut db).unwrap();

        let app_stats = db.get_daily_app_stats_range(&today, &today);
        assert_eq!(
            app_stats.get("code.exe"),
            Some(&(2u64, 0u64)),
            "code.exe: 2 keys, 0 clicks"
        );
        assert_eq!(
            app_stats.get("explorer.exe"),
            Some(&(0u64, 1u64)),
            "explorer.exe: 0 keys, 1 click"
        );
        // Scroll (Other) does NOT contribute to keys/clicks per app.
        assert_eq!(app_stats.get("code.exe").map(|(_, c)| c), Some(&0u64));
    }

    fn seed_day(
        db: &mut Database,
        date: &str,
        counts: &[(&str, u64)],
        peaks: (u64, u64),
        apps: &[(&str, (u64, u64))],
    ) {
        let counts: HashMap<String, u64> = counts
            .iter()
            .map(|(k, v)| ((*k).to_string(), *v))
            .collect();
        let apps: HashMap<String, (u64, u64)> = apps
            .iter()
            .map(|(k, v)| ((*k).to_string(), *v))
            .collect();
        db.upsert_day_snapshot(date, &counts, peaks, &apps)
            .unwrap();
    }

    #[test]
    fn clock_rollback_restores_pending_and_persisted_bases_without_duplicates() {
        let mut db = make_db();
        let today = make_today();
        let future = "2099-01-01";
        let earlier = "2000-01-01";
        seed_day(
            &mut db,
            &today,
            &[("a", 10)],
            (3, 4),
            &[("code.exe", (10, 2))],
        );
        seed_day(
            &mut db,
            earlier,
            &[("b", 5)],
            (2, 2),
            &[("early.exe", (5, 2))],
        );

        let mut data = MonitorData::new(&db).unwrap();
        assert_eq!(data.base_counts.get("a"), Some(&10));
        data.incremental_counts.insert("a".into(), 1);
        data.app_incr.insert(Arc::from("code.exe"), (1, 0));

        // Leave today without flushing, accumulate a delta on the next day,
        // then return to today. The pending today snapshot must be restored
        // (base included) rather than duplicated.
        data.rotate_day(future);
        assert_eq!(data.pending_days.len(), 1);
        assert_eq!(data.pending_days[0].date, today);
        assert!(data.current_need_base);
        data.incremental_counts.insert("c".into(), 2);
        data.app_incr.insert(Arc::from("future.exe"), (2, 0));
        data.rotate_day(&today);
        assert_eq!(data.today, today);
        assert!(!data.current_need_base);
        assert_eq!(data.base_counts.get("a"), Some(&11));
        assert_eq!(data.app_base.get("code.exe"), Some(&(11, 2)));
        assert_eq!(data.peaks(), (3, 4));
        assert_eq!(data.pending_days.len(), 1);
        assert_eq!(data.pending_days[0].date, future);
        assert!(data.pending_need_base.contains(future));
        assert!(
            data.pending_days.iter().filter(|d| d.date == today).count() == 0,
            "restored day must not stay duplicated in pending_days"
        );

        data.flush_checked(&mut db).unwrap();
        assert_eq!(db.get_stats_for_day(&today).get("a"), Some(&11));
        assert_eq!(
            db.get_daily_app_stats_range(&today, &today)
                .get("code.exe"),
            Some(&(11, 2))
        );
        assert_eq!(db.get_stats_for_day(future).get("c"), Some(&2));
        assert!(data.pending_days.is_empty());

        // Roll back to an earlier persisted day and back again. The earlier
        // day's persisted base must survive when its pending delta flushes.
        data.rotate_day(earlier);
        assert_eq!(data.today, earlier);
        assert!(data.current_need_base);
        data.incremental_counts.insert("b".into(), 1);
        data.app_incr.insert(Arc::from("early.exe"), (1, 0));
        data.rotate_day(&today);
        assert_eq!(data.base_counts.get("a"), Some(&11));
        assert_eq!(data.pending_days.len(), 1);
        assert_eq!(data.pending_days[0].date, earlier);
        assert!(data.pending_need_base.contains(earlier));

        data.flush_checked(&mut db).unwrap();
        assert_eq!(db.get_stats_for_day(earlier).get("b"), Some(&6));
        assert_eq!(
            db.get_daily_app_stats_range(earlier, earlier)
                .get("early.exe"),
            Some(&(6, 2))
        );
        assert_eq!(db.get_stats_for_day(&today).get("a"), Some(&11));
        assert!(data.pending_days.is_empty());
        assert!(data.pending_need_base.is_empty());
    }

    #[test]
    fn day_rollover_loads_target_base_before_merging_new_events() {
        let mut db = make_db();
        let today = make_today();
        seed_day(
            &mut db,
            &today,
            &[("a", 10)],
            (3, 4),
            &[("code.exe", (10, 2))],
        );
        let mut data = make_empty();
        data.today = "2000-01-01".into();
        data.today_minute = -1;
        data.base_counts.insert("a".into(), 99);

        // Force a rollover to the real local today, then flush.
        data.increase_count("b");
        assert_eq!(data.today, today);
        assert!(data.current_need_base);
        data.flush_checked(&mut db).unwrap();

        assert_eq!(data.base_counts.get("a"), Some(&10));
        assert_eq!(data.base_counts.get("b"), Some(&1));
        assert_eq!(data.app_base.get("code.exe"), Some(&(10, 2)));
        let saved = db.get_stats_for_day(&today);
        assert_eq!(saved.get("a"), Some(&10));
        assert_eq!(saved.get("b"), Some(&1));
        assert_eq!(
            db.get_daily_app_stats_range(&today, &today)
                .get("code.exe"),
            Some(&(10, 2))
        );
        assert_eq!(db.get_stats_for_day("2000-01-01").get("a"), Some(&99));
        assert!(data.pending_days.is_empty());
    }

    #[test]
    fn read_error_refuses_to_seed_base_and_preserves_day() {
        let today = make_today();
        let path = std::env::temp_dir().join(format!(
            "flowdesk-c1-probe-{}-{}.sqlite",
            std::process::id(),
            now_secs()
        ));
        let path_str = path.to_string_lossy().to_string();
        let mut db = Database::new(&path_str);
        let mut base = HashMap::new();
        base.insert("a".to_string(), 10);
        base.insert("b".to_string(), 7);
        db.upsert_day_stats(&today, &base).unwrap();
        db.upsert_daily_summary(&today, 20, 30).unwrap();
        db.upsert_daily_app_stats(
            &today,
            &HashMap::from([("test.exe".to_string(), (10u64, 5u64))]),
        )
        .unwrap();

        // Corrupt one integer cell so reading today's wide row fails.
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute(
                "UPDATE daily_stats SET c41 = 'broken' WHERE date = ?1",
                [&today],
            )
            .unwrap();
        }

        // A read failure must refuse to construct a snapshot instead of
        // silently starting from an empty base whose next flush would replace
        // the stored day with only post-startup events.
        let err = MonitorData::new(&db)
            .err()
            .expect("corrupt day must fail to load");
        assert!(err.contains("基础统计"), "{err}");

        // No snapshot write may have happened: the seeded day is untouched.
        let conn = rusqlite::Connection::open(&path).unwrap();
        let (a, b, peaks): (String, i64, i64) = conn
            .query_row(
                "SELECT s.c41, s.c42, m.peak_kps FROM daily_stats s \
                 JOIN daily_stats_summary m ON m.date = s.date WHERE s.date = ?1",
                [&today],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(a, "broken");
        assert_eq!(b, 7, "seeded key counts must remain intact");
        assert_eq!(peaks, 20);

        // Repairing the cell makes the persisted base loadable again.
        conn.execute("UPDATE daily_stats SET c41 = 10 WHERE date = ?1", [&today])
            .unwrap();
        drop(conn);
        let loaded = MonitorData::new(&db).unwrap();
        assert_eq!(loaded.get_key_counts().get("a"), Some(&10));
        assert_eq!(loaded.get_key_counts().get("b"), Some(&7));
        assert_eq!((loaded.peak_kps, loaded.peak_cps), (20, 30));
        assert_eq!(loaded.app_counts().get("test.exe"), Some(&(10, 5)));

        drop(loaded);
        drop(db);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("sqlite-wal"));
        let _ = std::fs::remove_file(path.with_extension("sqlite-shm"));
    }
}
