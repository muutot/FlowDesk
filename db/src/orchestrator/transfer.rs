use super::*;

impl Database {
    pub fn import_daily_summary(
        &mut self,
        date_str: &str,
        peak_kps: u64,
        peak_cps: u64,
        mode: ImportMode,
    ) -> Result<(), String> {
        let result = self.write_with_fallback(
            "import_daily_summary",
            date_str,
            || PendingPrimaryWrite::Summary {
                date: date_str.to_string(),
                peaks: (peak_kps, peak_cps),
                mode,
            },
            |b| b.import_daily_summary(date_str, peak_kps, peak_cps, mode),
        );
        if result.is_ok() {
            self.mirror_day_from_primary(date_str);
        }
        result
    }

}

impl Database {
    pub fn import_daily_app_stats(
        &mut self,
        date_str: &str,
        app_stats: &HashMap<String, (u64, u64)>,
        mode: ImportMode,
    ) -> Result<(), String> {
        // Generated once so an offline replay of this Merge can be recognized
        // and applied at most once by the remote primary.
        let op_id = next_op_id();
        self.import_daily_app_stats_with_op_id(date_str, app_stats, mode, &op_id)
    }

    /// Import daily app totals with a caller-provided idempotency key. A
    /// multi-stage import reuses the same key on retry, so an ambiguous
    /// remote failure cannot apply the Merge totals twice.
    pub fn import_daily_app_stats_with_op_id(
        &mut self,
        date_str: &str,
        app_stats: &HashMap<String, (u64, u64)>,
        mode: ImportMode,
        op_id: &str,
    ) -> Result<(), String> {
        let result = self.write_with_fallback(
            "import_daily_app_stats",
            date_str,
            || PendingPrimaryWrite::ImportAppStats {
                date: date_str.to_string(),
                apps: app_stats.clone(),
                mode,
                op_id: Some(op_id.to_string()),
            },
            |b| b.import_daily_app_stats_with_op(date_str, app_stats, mode, op_id),
        );
        if result.is_ok() {
            self.mirror_day_from_primary(date_str);
        }
        result
    }

}

impl Database {
    pub fn export_to_json(
        &self,
        format: &str,
        start: Option<&str>,
        end: Option<&str>,
        progress: &ExportProgress,
    ) -> String {
        self.read_with_fallback("export_to_json", |b| {
            b.export_to_json(format, start, end, progress)
        })
    }

    pub fn import_from_json(&mut self, json_str: &str, mode: ImportMode) -> Result<(), String> {
        // Parse once here so callers that already hold a `Value` can pass the
        // dates explicitly and skip this parse entirely.
        let dates = Self::dates_from_import_json(json_str);
        self.import_from_json_with_dates(json_str, mode, dates)
            .map_err(|failure| failure.message)
    }

    /// Extract affected dates from import JSON (nested or flat layout).
    pub fn dates_from_import_json(json_str: &str) -> Vec<String> {
        serde_json::from_str::<serde_json::Value>(json_str)
            .ok()
            .and_then(|v| {
                v.get("records").and_then(|r| match r {
                    serde_json::Value::Object(obj) => Some(obj.keys().cloned().collect()),
                    serde_json::Value::Array(arr) => Some(
                        arr.iter()
                            .filter_map(|it| {
                                it.get("date").and_then(|d| d.as_str().map(String::from))
                            })
                            .collect(),
                    ),
                    _ => None,
                })
            })
            .unwrap_or_default()
    }

    pub fn import_from_json_with_dates(
        &mut self,
        json_str: &str,
        mode: ImportMode,
        dates: Vec<String>,
    ) -> Result<(), ImportFailure> {
        let primary_remote = self.primary_is_remote();
        if primary_remote {
            if self.primary_offline || !self.remote_can_attempt() {
                return Err(ImportFailure::local(
                    "primary circuit open after recent failures",
                ));
            }
            // Ensure the lazy remote connection (and secure schema/migration)
            // is ready before the import; the short initial ping bounds the
            // wait when the host is unreachable.
            if let Err(e) = self.inner.ensure_ready() {
                self.mark_remote_failure();
                self.primary_offline = true;
                self.disconnected = true;
                return Err(ImportFailure::remote(e));
            }
        }
        if let Err(failure) = self.inner.import_from_json(json_str, mode) {
            // Local validation/parse errors must not extend the remote circuit
            // breaker's backoff; only real remote failures do.
            if primary_remote && failure.remote {
                self.mark_remote_failure();
            }
            return Err(failure);
        }
        if primary_remote {
            self.mark_remote_success();
        }

        // Mirror the import into the fallback/backup so a later failover does
        // not silently lose the imported history. The primary is authoritative:
        // a mirror failure queues primary -> fallback compensation and must
        // never be reclassified as a fallback -> primary replay.
        if primary_remote {
            if self.fallback.is_some() {
                // MongoDB primary + local SQLite fallback: mirror the full
                // final day state (counts, app attribution, peaks) for every
                // affected date, not only the counts applied by the backend.
                self.mirror_dates_to_fallback(&dates);
            }
            return Ok(());
        }
        // SQLite primary + optional MongoDB backup.
        let backup_remote = self
            .fallback
            .as_ref()
            .is_some_and(|fb| fb.backend_type() == BackendType::MongoDb);
        if backup_remote {
            // Mirror the full-day final primary state instead of replaying
            // the import delta onto the backup. A backup that is behind
            // (dirty dates from an earlier failed mirror) would otherwise
            // absorb only the delta and then be marked clean, permanently
            // diverging from the authoritative primary. Idempotent full-day
            // snapshots repair any stale backup state.
            if !self.remote_can_attempt() {
                self.queue_dirty_dates(&dates);
                let _ = self.persist_sync_state_or_degrade(false);
                return Ok(());
            }
            let rows = match self.inner.read_day_rows(&dates) {
                Ok(rows) => rows,
                Err(e) => {
                    twarn!("database", "Primary read failed during import mirror: {}", e);
                    self.queue_dirty_dates(&dates);
                    let _ = self.persist_sync_state_or_degrade(false);
                    return Ok(());
                }
            };
            let batch_result = match self.fallback.as_ref() {
                Some(fb) => Self::write_remote_backup_rows(fb.as_ref(), &rows),
                None => Ok((0, 0)),
            };
            match batch_result {
                Ok(_) => {
                    self.mark_remote_success();
                    for date in &dates {
                        self.dirty_dates.remove(date);
                    }
                    if self.disconnected
                        && !self.primary_offline
                        && self.dirty_dates.is_empty()
                        && self.pending_primary.is_empty()
                    {
                        self.disconnected = false;
                    }
                }
                Err(e) => {
                    self.mark_remote_failure();
                    twarn!("database", "Backup import failed: {}", e);
                    self.queue_dirty_dates(&dates);
                }
            }
            let _ = self.persist_sync_state_or_degrade(false);
            return Ok(());
        }
        let fb_result: Option<Result<(), ImportFailure>> = match self.fallback.as_mut() {
            Some(fb) => Some(fb.import_from_json(json_str, mode)),
            None => None,
        };
        match fb_result {
            Some(Ok(())) => {
                for date in &dates {
                    self.dirty_dates.remove(date);
                }
                if self.disconnected
                    && !self.primary_offline
                    && self.dirty_dates.is_empty()
                    && self.pending_primary.is_empty()
                {
                    self.disconnected = false;
                }
            }
            Some(Err(failure)) => {
                twarn!("database", "Backup import failed: {}", failure);
                for date in dates {
                    self.dirty_dates.insert(date);
                }
                self.disconnected = true;
            }
            None => {}
        }
        let _ = self.persist_sync_state_or_degrade(false);
        Ok(())
    }
}
