use super::*;

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Totals {
    pub keys: u64,
    pub clicks: u64,
    pub scrolls: u64,
    pub total: u64,
}

pub fn classify(counts: &HashMap<String, u64>) -> Totals {
    let mut t = Totals::default();
    for (k, n) in counts {
        if k.starts_with("m_scroll_") {
            t.scrolls += n;
        } else if k.starts_with("m_") {
            t.clicks += n;
        } else {
            t.keys += n;
        }
    }
    t.total = t.keys + t.clicks + t.scrolls;
    t
}

pub(super) struct PersistedPeriod {
    pub(super) stats_by_day: HashMap<String, HashMap<String, u64>>,
    pub(super) apps_by_day: HashMap<String, HashMap<String, (u64, u64)>>,
    pub(super) counts: HashMap<String, u64>,
    pub(super) daily: BTreeMap<String, u64>,
    pub(super) apps: HashMap<String, (u64, u64)>,
    pub(super) peaks: (u64, u64),
    pub(super) activity: crate::analytics::ActivityBase,
    pub(super) degraded: bool,
}

pub(super) struct HistoryCacheEntry {
    pub(super) start: String,
    pub(super) end: String,
    pub(super) persist_revision: u64,
    pub(super) period: Arc<PersistedPeriod>,
}

pub(super) struct EffectiveStartEntry {
    pub(super) start: String,
    pub(super) end: String,
    pub(super) persist_revision: u64,
    pub(super) health_revision: u64,
    pub(super) needs_sync: bool,
    pub(super) persisted: Option<String>,
}

impl Runtime {
    /// Release large report/session snapshots when all UIs have closed.
    pub fn release_ui_memory(&self) {
        let _operation = self.operation.lock();
        self.report_cache.lock().take();
        self.previous_cache.lock().take();
        self.history_cache.lock().clear();
        self.effective_start_cache.lock().clear();
        self.activity.lock().clear_archive_cache();
    }
    /// Clear every report cache after category or usage mutations.
    pub(super) fn clear_report_caches(&self) {
        *self.report_cache.lock() = None;
        *self.previous_cache.lock() = None;
        self.history_cache.lock().clear();
        self.effective_start_cache.lock().clear();
    }
    /// Memory-only catch-up on show/subscribe or a lagged bounded stream.
    pub fn live_key_counts(&self) -> Vec<listener::CountUpdate> {
        loop {
            {
                let data = self.data.read();
                if !data.needs_base() {
                    let revision = data.revision();
                    return data
                        .counts_in_range("0001-01-01", "9999-12-31")
                        .into_iter()
                        .flat_map(|(date, counts)| {
                            counts
                                .into_iter()
                                .map(move |(key, count)| listener::CountUpdate {
                                    key: key.into(),
                                    count,
                                    date: date.clone(),
                                    revision,
                                })
                        })
                        .collect();
                }
            }
            let db = self.db.lock();
            if let Err(error) = self.ensure_day_bases_for_db(&db, false) {
                twarn!("runtime", "加载实时按键计数的基础统计失败：{error}");
                return Vec::new();
            }
        }
    }
    /// Earliest persisted date with data inside `[start, end]`, cached for one
    /// persisted revision and connection state. DB distinct reads and activity
    /// archive-header checks run once per persisted state instead of once per
    /// live input revision.
    fn load_persisted_effective_start(
        &self,
        start: &str,
        end: &str,
        persist_revision: u64,
    ) -> Result<Option<String>, String> {
        let (dates, degraded, health_now, needs_sync_now) = {
            let db = self.db.lock();
            let dates = db.dates_checked()?;
            self.ensure_day_bases_for_db(&db, true)?;
            (
                dates,
                db.read_degraded(),
                db.health_revision(),
                db.needs_sync(),
            )
        };
        let mut earliest: Option<String> = None;
        let mut consider = |date: &str| {
            if date >= start
                && date <= end
                && analytics::validate_range(date, date).is_ok()
                && earliest.as_deref().is_none_or(|current| date < current)
            {
                earliest = Some(date.to_string());
            }
        };
        for date in &dates {
            consider(date);
        }
        let activity_earliest = self.activity.lock().earliest_date(start, end)?;
        if let Some(date) = activity_earliest.as_deref() {
            consider(date);
        }
        if !degraded && !needs_sync_now {
            let mut cache = self.effective_start_cache.lock();
            cache.retain(|entry| entry.persist_revision == persist_revision);
            cache.retain(|entry| {
                !(entry.start == start
                    && entry.end == end
                    && entry.health_revision == health_now
                    && entry.needs_sync == needs_sync_now)
            });
            if cache.len() >= 4 {
                cache.remove(0);
            }
            cache.push(EffectiveStartEntry {
                start: start.to_string(),
                end: end.to_string(),
                persist_revision,
                health_revision: health_now,
                needs_sync: needs_sync_now,
                persisted: earliest.clone(),
            });
        }
        Ok(earliest)
    }
    /// Earliest date with data inside `[start, end]` across persisted stats,
    /// persisted minute activity (including archived days) and live state.
    fn effective_start(
        &self,
        start: &str,
        end: &str,
        persist_revision: u64,
        health_revision: u64,
        needs_sync: bool,
    ) -> Result<String, String> {
        let cached = {
            let cache = self.effective_start_cache.lock();
            cache
                .iter()
                .find(|entry| {
                    entry.start == start
                        && entry.end == end
                        && entry.persist_revision == persist_revision
                        && entry.health_revision == health_revision
                        && entry.needs_sync == needs_sync
                })
                .map(|entry| entry.persisted.clone())
        };
        let persisted = match cached {
            Some(persisted) => persisted,
            None => {
                self.load_persisted_effective_start(start, end, persist_revision)?
            }
        };
        let mut earliest: Option<String> = None;
        let mut consider = |date: &str| {
            if date >= start
                && date <= end
                && analytics::validate_range(date, date).is_ok()
                && earliest.as_deref().is_none_or(|current| date < current)
            {
                earliest = Some(date.to_string());
            }
        };
        if let Some(date) = persisted.as_deref() {
            consider(date);
        }
        self.data
            .read()
            .visit_live_dates(start, end, |date| consider(date));
        Ok(earliest.unwrap_or_else(|| start.to_string()))
    }
    pub fn report(&self, start: &str, end: &str) -> Result<Arc<Value>, String> {
        let _operation = self.operation.lock();
        // Reuse the last report while in-memory data is unchanged. Revision is
        // bumped on every event/flush/import, so this is always fresh.
        let (revision, persist_revision) = {
            let data = self.data.read();
            (data.revision(), data.persist_revision())
        };
        // A cached report is only reusable while the database is healthy: a
        // degraded fallback result (or unsynced state) must be recomputed so
        // recovery and fallback data are never served stale. Aggregated
        // history is dropped as well; the previous-period cache only ever
        // holds healthy results and remains valid historical data.
        let (was_degraded, needs_sync_at_start, health_revision_at_start) = {
            let db = self.db.lock();
            let needs_sync = db.needs_sync();
            (
                db.read_degraded() || needs_sync,
                needs_sync,
                db.health_revision(),
            )
        };
        if was_degraded {
            *self.report_cache.lock() = None;
            self.history_cache.lock().clear();
            self.effective_start_cache.lock().clear();
        } else {
            let cached = self.report_cache.lock();
            if let Some(cached) = cached.as_ref() {
                let (cs, ce, cr, ch, csync) = &cached.0;
                if *cr == revision
                    && *ch == health_revision_at_start
                    && *csync == needs_sync_at_start
                    && cs == start
                    && ce == end
                {
                    return Ok(cached.1.clone());
                }
            }
        }
        self.db.lock().reset_read_degraded();
        analytics::validate_range(start, end)?;
        // The effective start is the later of the chosen start and the
        // earliest date with any data inside the range; an empty range keeps
        // the chosen start.
        let effective_start = self.effective_start(
            start,
            end,
            persist_revision,
            health_revision_at_start,
            needs_sync_at_start,
        )?;
        let (a, b) = analytics::validate_range(&effective_start, end)?;
        let comparison = analytics::previous_period(a, b);
        let compare = comparison.is_some();
        let current = self.period(&effective_start, end)?;
        // Historical previous period is immutable while typing: reuse the
        // cached result unless persisted data changed (flush/import/rollover).
        // Only a non-degraded result may enter the cache so fallback values do
        // not outlive the failure that required them.
        let prev_rev = self.data.read().persist_revision();
        let (previous_start, previous_end, previous, new_previous_entry) = match comparison {
            Some((previous_start, previous_end)) => {
                let previous_start = previous_start.to_string();
                let previous_end = previous_end.to_string();
                let (previous, entry) = {
                    let cached = self.previous_cache.lock();
                    let hit = cached.as_ref().map_or(false, |((s, e, r), _)| {
                        *r == prev_rev && s == &previous_start && e == &previous_end
                    });
                    if hit {
                        (cached.as_ref().unwrap().1.clone(), None)
                    } else {
                        // Release the cache lock before the DB query (no reentrancy).
                        drop(cached);
                        let value = self.period(&previous_start, &previous_end)?;
                        let shared = Arc::new(value);
                        (
                            shared.clone(),
                            Some((
                                (previous_start.clone(), previous_end.clone(), prev_rev),
                                shared,
                            )),
                        )
                    }
                };
                (
                    Some(previous_start),
                    Some(previous_end),
                    Some(Arc::unwrap_or_clone(previous)),
                    entry,
                )
            }
            None => (None, None, None, None),
        };
        let (degraded, needs_sync, health_revision) = {
            let db = self.db.lock();
            let needs_sync = db.needs_sync();
            (
                db.read_degraded() || needs_sync,
                needs_sync,
                db.health_revision(),
            )
        };
        let key = (
            start.to_string(),
            end.to_string(),
            revision,
            health_revision,
            needs_sync,
        );
        if !degraded {
            if let Some(entry) = new_previous_entry {
                *self.previous_cache.lock() = Some(entry);
            }
        }
        let value = Arc::new(json!({
            "start":effective_start,"end":end,"compare":compare,"previous_start":previous_start,"previous_end":previous_end,"current":current,"previous":previous,"degraded":degraded
        }));
        if degraded {
            *self.report_cache.lock() = None;
            self.history_cache.lock().clear();
            self.effective_start_cache.lock().clear();
        } else {
            *self.report_cache.lock() = Some((key, value.clone()));
        }
        Ok(value)
    }
pub(super)     fn persisted_period(
        &self,
        start: &str,
        end: &str,
        persist_revision: u64,
    ) -> Result<Arc<PersistedPeriod>, String> {
        {
            let cache = self.history_cache.lock();
            if let Some(entry) = cache.iter().find(|entry| {
                entry.persist_revision == persist_revision
                    && entry.start == start
                    && entry.end == end
            }) {
                if !entry.period.degraded {
                    return Ok(entry.period.clone());
                }
            }
        }
        let db = self.db.lock();
        // One wide-table scan each for stats and apps feeds both the per-day
        // maps and the pre-aggregated range totals.
        let stats_by_day = db.stats_by_day_checked(start, end)?;
        let apps_by_day = db.apps_by_day_checked(start, end)?;
        let mut peaks = (0, 0);
        for (_, k, c) in db.peaks_checked(start, end)? {
            peaks.0 = peaks.0.max(k);
            peaks.1 = peaks.1.max(c);
        }
        let degraded = db.read_degraded();
        let activity = self.activity.lock().persisted_base(start, end)?;
        drop(db);
        let mut counts: HashMap<String, u64> = HashMap::new();
        let mut daily: BTreeMap<String, u64> = BTreeMap::new();
        for (date, per_day) in &stats_by_day {
            daily.insert(date.clone(), per_day.values().sum());
            for (k, v) in per_day {
                *counts.entry(k.clone()).or_insert(0) += v;
            }
        }
        let mut apps: HashMap<String, (u64, u64)> = HashMap::new();
        for per_day in apps_by_day.values() {
            for (app, &(k, c)) in per_day {
                let entry = apps.entry(app.clone()).or_insert((0, 0));
                entry.0 += k;
                entry.1 += c;
            }
        }
        let period = Arc::new(PersistedPeriod {
            stats_by_day,
            apps_by_day,
            counts,
            daily,
            apps,
            peaks,
            activity,
            degraded,
        });
        let mut cache = self.history_cache.lock();
        cache.retain(|entry| entry.persist_revision == persist_revision);
        if !degraded {
            cache.retain(|entry| entry.start.as_str() != start || entry.end.as_str() != end);
            if cache.len() >= 4 {
                cache.remove(0);
            }
            cache.push(HistoryCacheEntry {
                start: start.to_string(),
                end: end.to_string(),
                persist_revision,
                period: period.clone(),
            });
        }
        Ok(period)
    }
pub(super)     fn period(&self, start: &str, end: &str) -> Result<Value, String> {
        // Persisted history and live deltas are captured with one consistent
        // persist revision; concurrent flush/import is excluded by operation.
        let (
            live_counts,
            live_apps,
            live_peaks,
            pending,
            live_revision,
            persist_revision,
        ) = {
            let db = self.db.lock();
            let snapshot = loop {
                self.ensure_day_bases_for_db(&db, true)?;
                let d = self.data.read();
                if d.needs_base() {
                    drop(d);
                    continue;
                }
                let snapshot = (
                    d.counts_in_range(start, end),
                    d.apps_in_range(start, end),
                    d.peaks_in_range(start, end),
                    d.pending_in_range(start, end),
                    d.revision(),
                    d.persist_revision(),
                );
                drop(d);
                break snapshot;
            };
            drop(db);
            snapshot
        };
        // Same capture instant as the report's live totals, so a delayed
        // report cannot double-count or roll back the fast key display.
        let live_days: BTreeMap<_, _> = live_counts
            .iter()
            .map(|(date, counts)| (date, counts))
            .collect();
        let live_snapshot = json!({"revision": live_revision, "days": live_days});
        let history = self.persisted_period(start, end, persist_revision)?;
        let mut counts = history.counts.clone();
        let mut daily = history.daily.clone();
        let mut apps = history.apps.clone();
        for (date, live) in live_counts {
            if let Some(persisted) = history.stats_by_day.get(&date) {
                for (k, v) in persisted {
                    if let Some(n) = counts.get_mut(k) {
                        *n = n.saturating_sub(*v);
                    }
                }
            }
            for (k, v) in &live {
                *counts.entry(k.clone()).or_insert(0) += v;
            }
            daily.insert(date, live.values().sum());
        }
        for (date, live) in live_apps {
            if let Some(persisted) = history.apps_by_day.get(&date) {
                for (app, (k, c)) in persisted {
                    if let Some(n) = apps.get_mut(app) {
                        n.0 = n.0.saturating_sub(*k);
                        n.1 = n.1.saturating_sub(*c);
                    }
                }
            }
            for (app, (k, c)) in live {
                let n = apps.entry(app).or_insert((0, 0));
                n.0 += k;
                n.1 += c;
            }
        }
        let mut peaks = history.peaks;
        peaks.0 = peaks.0.max(live_peaks.0);
        peaks.1 = peaks.1.max(live_peaks.1);
        let mut report = {
            let activity = self.activity.lock();
            activity.report_with_base(&history.activity, start, end, &pending)?
        };
        let mut ranked:Vec<_>=apps.into_iter().map(|(app,(keys,clicks))|json!({"app":app,"keys":keys,"clicks":clicks,"total":keys+clicks})).collect();
        ranked.sort_by_key(|a| std::cmp::Reverse(a["total"].as_u64().unwrap_or(0)));
        let (a, b) = analytics::validate_range(start, end)?;
        let span_days = (b - a).num_days() + 1;
        // Daily sequences feed the trend chart, daily detail rows and CSV
        // export. Ranges over one year only return aggregate data, so skip
        // both the zero-filled series and per-day activity points.
        let active_days = daily.values().filter(|total| **total > 0).count();
        let daily: Vec<_> = if span_days > analytics::MAX_COMPARE_DAYS {
            report.daily.clear();
            Vec::new()
        } else {
            (0..=(b - a).num_days())
                .map(|offset| {
                    let date = (a + Duration::days(offset)).to_string();
                    json!({"date":date,"total":daily.get(&date).copied().unwrap_or(0)})
                })
                .collect()
        };
        Ok(
            json!({"live_counts":live_snapshot,"totals":classify(&counts),"counts":counts,"daily":daily,"apps":ranked,"peak_kps":peaks.0,"peak_cps":peaks.1,"active_days":active_days,"activity":report}),
        )
    }
}
