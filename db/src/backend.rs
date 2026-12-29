use super::*;

pub trait DatabaseBackend: Send {
    /// One-time connection preparation for lazy remote backends. Local
    /// backends are always ready.
    fn ensure_ready(&self) -> Result<(), String> {
        Ok(())
    }
    fn get_stats_for_day(&self, date_str: &str) -> Result<HashMap<String, u64>, String>;
    /// Counts this device itself persisted for `date_str`.
    ///
    /// This is the only valid base for a full-day snapshot write. Backends
    /// that aggregate multiple device snapshots for reporting (E2E secure
    /// MongoDB) override it to filter by the local `device_id`; writing an
    /// aggregate back into one device's snapshot would double count.
    fn get_local_stats_for_day(&self, date_str: &str) -> Result<HashMap<String, u64>, String> {
        self.get_stats_for_day(date_str)
    }
    fn get_stats_for_range(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<HashMap<String, u64>, String>;
    /// Per-day stats in one call, used to fold live (unflushed) deltas without
    /// issuing one query per day. Default keeps other backends working.
    fn get_stats_by_day(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<HashMap<String, HashMap<String, u64>>, String> {
        let mut out = HashMap::new();
        for date in self.get_dates()? {
            if date.as_str() >= start_date && date.as_str() <= end_date {
                out.insert(date.clone(), self.get_stats_for_day(&date)?);
            }
        }
        Ok(out)
    }
    /// Per-day total counts for a date range, sorted ascending by date.
    /// Used by the frontend trend chart. Returns `(date, total)`.
    ///
    /// No default: a backend that silently returns an empty series would
    /// render a blank trend chart instead of failing loudly. Every backend
    /// must implement this.
    fn get_daily_totals(
        &self,
        _start_date: &str,
        _end_date: &str,
    ) -> Result<Vec<(String, u64)>, String> {
        panic!("DatabaseBackend::get_daily_totals not implemented for this backend");
    }
    fn upsert_day_stats(&self, date_str: &str, data: &HashMap<String, u64>) -> Result<(), String>;
    /// Save one full-day snapshot. Backends with transactional local storage
    /// override this to commit counts, peaks and app attribution together.
    /// Values remain absolute, so retrying a snapshot cannot add counts twice.
    fn upsert_day_snapshot(
        &self,
        date_str: &str,
        data: &HashMap<String, u64>,
        peaks: (u64, u64),
        apps: &HashMap<String, (u64, u64)>,
    ) -> Result<(), String> {
        self.upsert_day_stats(date_str, data)?;
        self.upsert_daily_summary(date_str, peaks.0, peaks.1)?;
        self.upsert_daily_app_stats(date_str, apps)
    }
    /// Replace several full-day snapshots. Remote backends override this to
    /// batch/concurrently issue the writes instead of one round trip sequence
    /// per date.
    fn upsert_day_snapshots(&self, rows: &[DayRow]) -> Result<(), String> {
        for row in rows {
            self.upsert_day_snapshot(&row.date, &row.counts, row.peaks, &row.apps)?;
        }
        Ok(())
    }
    /// Read several full-day snapshots. Remote backends override this to use
    /// range queries instead of one remote round trip sequence per date.
    fn read_day_rows(&self, dates: &[String]) -> Result<Vec<DayRow>, String> {
        let mut rows = Vec::with_capacity(dates.len());
        for date in dates {
            let counts = self.get_stats_for_day(date)?;
            let peaks = self.get_daily_summary(date)?.unwrap_or((0, 0));
            let apps = self.get_daily_app_stats_range(date, date)?;
            rows.push(DayRow {
                date: date.clone(),
                counts,
                peaks,
                apps,
            });
        }
        Ok(rows)
    }
    fn merge_incremental_stats(
        &self,
        date_str: &str,
        data: &HashMap<String, u64>,
    ) -> Result<(), String>;
    /// Persist the daily peak keys-per-second and clicks-per-second for a
    /// date. Peak values are monotonic per day, so this replaces (not adds).
    fn upsert_daily_summary(
        &self,
        date_str: &str,
        peak_kps: u64,
        peak_cps: u64,
    ) -> Result<(), String>;
    /// Exact replacement of a day's peak summary (used by Overwrite import so
    /// restoring an older backup can lower a stored peak).
    fn replace_daily_summary(
        &self,
        _date_str: &str,
        _peak_kps: u64,
        _peak_cps: u64,
    ) -> Result<(), String> {
        Err("replace_daily_summary is not implemented for this backend".to_string())
    }
    /// Apply imported peaks with mode semantics: Overwrite replaces exactly,
    /// Merge keeps the per-component maximum (peaks cannot be added).
    fn import_daily_summary(
        &self,
        date_str: &str,
        peak_kps: u64,
        peak_cps: u64,
        mode: ImportMode,
    ) -> Result<(), String> {
        match mode {
            ImportMode::Overwrite => self.replace_daily_summary(date_str, peak_kps, peak_cps),
            ImportMode::Merge => {
                let (existing_kps, existing_cps) =
                    self.get_daily_summary(date_str)?.unwrap_or((0, 0));
                self.upsert_daily_summary(
                    date_str,
                    existing_kps.max(peak_kps),
                    existing_cps.max(peak_cps),
                )
            }
        }
    }
    /// Load the daily peak (kps, cps) for a date, if recorded.
    ///
    /// No default: silently returning `None` would hide a missing
    /// implementation behind "no peaks recorded". Every backend must implement.
    fn get_daily_summary(&self, _date_str: &str) -> Result<Option<(u64, u64)>, String> {
        panic!("DatabaseBackend::get_daily_summary not implemented for this backend");
    }
    /// Per-day peak KPS/CPS for a date range, sorted ascending by date.
    /// Used by the stats page. Returns `(date, peak_kps, peak_cps)`.
    fn get_daily_summary_range(
        &self,
        _start_date: &str,
        _end_date: &str,
    ) -> Result<Vec<(String, u64, u64)>, String> {
        panic!("DatabaseBackend::get_daily_summary_range not implemented for this backend");
    }
    /// Persist the per-app (keys, clicks) cumulative for a date. The map is
    /// the full-day value (not a delta), so backends replace rather than add.
    ///
    /// No default: silently succeeding would drop every app attribution on
    /// backends that skip this. Every backend must implement.
    fn upsert_daily_app_stats(
        &self,
        _date_str: &str,
        _app_stats: &HashMap<String, (u64, u64)>,
    ) -> Result<(), String> {
        panic!("DatabaseBackend::upsert_daily_app_stats not implemented for this backend");
    }
    /// Aggregate per-app (keys, clicks) across a date range, summed per app.
    /// Used by the stats page "top apps" ranking.
    fn get_daily_app_stats_range(
        &self,
        _start_date: &str,
        _end_date: &str,
    ) -> Result<HashMap<String, (u64, u64)>, String> {
        panic!("DatabaseBackend::get_daily_app_stats_range not implemented for this backend");
    }
    /// Per-app totals persisted by this device itself for one date (the base
    /// for a full-day snapshot, analogous to `get_local_stats_for_day`).
    fn get_local_daily_app_stats(
        &self,
        date_str: &str,
    ) -> Result<HashMap<String, (u64, u64)>, String> {
        self.get_daily_app_stats_range(date_str, date_str)
    }
    /// Apply imported per-app totals for one date with logical-day semantics:
    /// `Overwrite` replaces the date's app totals, `Merge` adds to them.
    fn import_daily_app_stats(
        &self,
        date_str: &str,
        app_stats: &HashMap<String, (u64, u64)>,
        mode: ImportMode,
    ) -> Result<(), String> {
        match mode {
            ImportMode::Overwrite => self.upsert_daily_app_stats(date_str, app_stats),
            ImportMode::Merge => {
                let mut merged = self.get_daily_app_stats_range(date_str, date_str)?;
                checked_merge_app_stats(&mut merged, app_stats, date_str)?;
                self.upsert_daily_app_stats(date_str, &merged)
            }
        }
    }
    /// Idempotent variant of [`Self::import_daily_app_stats`] keyed by a
    /// durable `op_id`. Backends whose Merge is read-modify-write override
    /// this so replaying a write that already applied (but returned an error)
    /// cannot add the imported totals twice.
    fn import_daily_app_stats_with_op(
        &self,
        date_str: &str,
        app_stats: &HashMap<String, (u64, u64)>,
        mode: ImportMode,
        _op_id: &str,
    ) -> Result<(), String> {
        self.import_daily_app_stats(date_str, app_stats, mode)
    }
    /// Per-day per-app stats in one call (see `get_stats_by_day`).
    fn get_daily_app_stats_by_day(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<HashMap<String, HashMap<String, (u64, u64)>>, String> {
        let mut out = HashMap::new();
        for date in self.get_dates()? {
            if date.as_str() >= start_date && date.as_str() <= end_date {
                let mut m = HashMap::new();
                for (app, counts) in self.get_daily_app_stats_range(&date, &date)? {
                    m.insert(app, counts);
                }
                out.insert(date, m);
            }
        }
        Ok(out)
    }
    fn export_to_json(
        &self,
        format: &str,
        start_date: Option<&str>,
        end_date: Option<&str>,
        progress: &ExportProgress,
    ) -> Result<String, String>;
    fn import_from_json(
        &mut self,
        json_str: &str,
        mode: ImportMode,
    ) -> Result<(), ImportFailure>;
    fn try_ping(&self) -> Result<(), String>;
    fn backend_type(&self) -> BackendType;
    /// Stable identity of this backend's data target (database/table/device),
    /// used to reject a sync journal written for a different target.
    fn identity(&self) -> String {
        String::new()
    }
    /// Mark a fallback day as a complete import mirror so its stored peak
    /// summary can be trusted as a base when the primary is unavailable.
    fn mark_day_mirrored(&self, _date_str: &str) -> Result<(), String> {
        Ok(())
    }
    fn is_day_mirrored(&self, _date_str: &str) -> Result<bool, String> {
        Ok(false)
    }
    /// Get distinct dates that have data (used for fallback/backup sync).
    ///
    /// No default: an empty date list would make backup sync a silent
    /// no-op. Every backend must implement.
    fn get_dates(&self) -> Result<Vec<String>, String> {
        panic!("DatabaseBackend::get_dates not implemented for this backend");
    }
    /// Delete all data (used after syncing fallback to primary).
    fn clear_all(&self) -> Result<(), String> {
        panic!("DatabaseBackend::clear_all not implemented for this backend");
    }
    /// Delete one day from a local offline fallback buffer after the primary
    /// confirmed that day's replay. Backends that are never used as an
    /// offline buffer may leave this unsupported.
    fn clear_day(&self, _date_str: &str) -> Result<(), String> {
        Err("clear_day is not supported by this backend".to_string())
    }
}
