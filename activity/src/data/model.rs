use super::*;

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
    pub(super) days: Vec<DaySnapshot>,
    pub(super) current: DaySnapshot,
    pub(super) delta: HashMap<String, u64>,
    pub(super) app_delta: HashMap<String, (u64, u64)>,
    pub activity: std::collections::BTreeMap<(i64, Arc<str>), crate::analytics::Bucket>,
}

impl FlushBatch {
    /// Local dates whose persisted stats/apps/activity rows this batch wrote.
    pub fn changed_dates(&self) -> Vec<String> {
        let mut dates = std::collections::BTreeSet::new();
        for day in self.days.iter().chain(std::iter::once(&self.current)) {
            dates.insert(day.date.clone());
        }
        for bucket in self.activity.values() {
            dates.insert(bucket.date.clone());
        }
        dates.into_iter().collect()
    }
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
    pub(super) pending_days: Vec<DaySnapshot>,
    /// Dates in `pending_days` whose snapshot only contains in-memory deltas
    /// because the day was left before its persisted base had been loaded.
    /// They are merged with the persisted base before any report or flush.
    pub(super) pending_need_base: HashSet<String>,
    /// True when `today` was entered by rotation without loading its persisted
    /// base into `base_counts`/`app_base` yet. Existing increments are kept and
    /// merged additively when the base is loaded.
    pub(super) current_need_base: bool,
    pub base_counts: HashMap<String, u64>,
    pub incremental_counts: HashMap<String, u64>,
    pub today: String,
    /// Peak keys-per-second for the current day (in-memory, flushed on save).
    pub(super) peak_kps: u64,
    /// Peak clicks-per-second for the current day.
    pub(super) peak_cps: u64,
    /// Per-second running counters for the current wall-clock second.
    pub(super) cur_sec_keys: u64,
    pub(super) cur_sec_clicks: u64,
    /// Wall-clock second the `cur_sec_*` counters belong to.
    pub(super) cur_sec_epoch: u64,
    /// Per-app cumulative (keys, clicks) already flushed to DB.
    pub(super) app_base: HashMap<String, (u64, u64)>,
    /// Per-app incremental (keys, clicks) since last save. Keys are refcounted
    /// handles from `AppMonitor`, so recording an event needs no string copy.
    pub(super) app_incr: HashMap<Arc<str>, (u64, u64)>,
    /// Unix minute currently cached in `today`; `Local::now()` is only called
    /// when the wall-clock minute advances.
    pub(super) today_minute: i64,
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
