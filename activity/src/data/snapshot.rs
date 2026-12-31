use super::*;

impl MonitorData {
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
    /// Visit dates in `[start, end]` that hold non-zero in-memory counts or
    /// pending minute activity. Scans the live maps in place so effective-start
    /// checks do not clone every per-key map on each report revision.
    pub fn visit_live_dates(
        &self,
        start: &str,
        end: &str,
        mut visit: impl FnMut(&str),
    ) {
        for day in &self.pending_days {
            if day.date.as_str() >= start
                && day.date.as_str() <= end
                && day.counts.values().any(|count| *count > 0)
            {
                visit(&day.date);
            }
        }
        if self.today.as_str() >= start
            && self.today.as_str() <= end
            && (self.base_counts.values().any(|count| *count > 0)
                || self.incremental_counts.values().any(|count| *count > 0))
        {
            visit(&self.today);
        }
        for bucket in self.activity.pending.values() {
            if bucket.date.as_str() >= start
                && bucket.date.as_str() <= end
                && (bucket.keys > 0
                    || bucket.clicks > 0
                    || bucket.scrolls > 0
                    || bucket.active_mask != 0)
            {
                visit(&bucket.date);
            }
        }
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
pub(super)     fn sync_local_date(&mut self) {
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
pub(super)     fn build_flush_batch(&self) -> FlushBatch {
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
}
