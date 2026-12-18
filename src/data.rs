use std::collections::HashMap;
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
    pub(crate) revision: Arc<AtomicU64>,
    /// Bumped only when *persisted* data changes (flush / import / day roll).
    /// Historical "previous period" reports depend only on persisted data, so
    /// they stay valid across the live events that bump `revision`.
    pub(crate) persist_revision: Arc<AtomicU64>,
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

    /// Rotate at the EVENT boundary, not at the save timer; midnight input must
    /// never be added to yesterday. Old snapshots survive failed writes.
    fn rotate_day(&mut self, date: &str) {
        if self.today == date {
            return;
        }
        self.revision.fetch_add(1, Ordering::Relaxed);
        self.persist_revision.fetch_add(1, Ordering::Relaxed);
        self.pending_days.push(DaySnapshot {
            date: self.today.clone(),
            counts: self.get_key_counts(),
            apps: self.app_counts(),
            peaks: self.peaks(),
        });
        self.today = date.to_owned();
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
    /// Idempotent full-day writes: retrying a partially successful save cannot
    /// lose or double-count input. Clear pending deltas only after every write.
    pub fn has_pending_changes(&self) -> bool {
        !self.pending_days.is_empty()
            || !self.incremental_counts.is_empty()
            || !self.app_incr.is_empty()
            || !self.activity.pending.is_empty()
    }
    pub fn prepare_flush(&mut self) -> FlushBatch {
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
        let batch = self.prepare_flush();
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
