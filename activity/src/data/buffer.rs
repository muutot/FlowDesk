use super::*;

/// Truncated unix seconds; used to bucket events into 1-second windows for
/// the KPS/CPS peak calculation.
pub(super) fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Current unix second as a signed value (activity buckets use unix time).
pub(super) fn now_secs_i64() -> i64 {
    now_secs() as i64
}

/// Local date for a given unix second. Called only on minute/day boundaries.
pub(super) fn local_date(epoch_secs: i64) -> String {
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

pub(super)     fn record_event_at(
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

pub(super)     fn merge_pending_base(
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
pub(super)     fn rotate_day(&mut self, date: &str) {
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

pub(super)     fn prune_stale_pending_need_base(&mut self) {
        let pending_dates: HashSet<String> =
            self.pending_days.iter().map(|day| day.date.clone()).collect();
        self.pending_need_base
            .retain(|date| pending_dates.contains(date));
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
