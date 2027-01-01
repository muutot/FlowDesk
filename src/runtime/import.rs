use super::*;

#[cfg(test)]
mod tests;

/// Maximum accepted backup JSON size for desktop and HTTP imports.
pub const MAX_IMPORT_BYTES: usize = 100 * 1024 * 1024;

fn ensure_import_size(text: &str) -> Result<(), String> {
    if text.len() > MAX_IMPORT_BYTES {
        return Err("导入文件超过 100MB 限制".into());
    }
    Ok(())
}

/// Validated backup payload shared by normal imports and complete-archive
/// restore. Constructed before acquiring the operation lock, so a malformed
/// archive is rejected before any maintenance mode or restore point starts.
pub(super) struct PreparedImport {
    pub(super) metadata: Vec<DayMetadata>,
    pub(super) legacy: Value,
    pub(super) rows: Vec<analytics::Bucket>,
    pub(super) foreground_rows: Option<Vec<crate::foreground_time::UsageBackupRow>>,
    pub(super) network_rows: Option<Vec<crate::network_monitor::DailyTraffic>>,
    pub(super) import_dates: Vec<String>,
    pub(super) affected_dates: BTreeSet<String>,
}

impl Runtime {
    /// Parse a backup JSON text and import it. The desktop command uses this
    /// entry point; the HTTP compat API parses once and calls `import_value`
    /// so a large body is not scanned and parsed twice.
    pub fn import(&self, text: &str, mode: ImportMode) -> Result<(), String> {
        ensure_import_size(text)?;
        let value: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        self.import_value(text, value, mode)
    }

    /// Import an already-parsed backup `value` while keeping `text` for the
    /// journal signature. The desktop passes `Overwrite` (restore backup); the
    /// HTTP layer forwards the caller's mode (overwrite / merge).
    ///
    /// Guard discipline: pause capture, flush the pending snapshot so it
    /// cannot later overwrite imported rows, hold `operation` for the whole
    /// import, and only then swap in a fresh in-memory snapshot reloaded from
    /// the database. The previous HTTP path skipped all of this and raced the
    /// save loop: a flush batch captured before the import replayed a stale
    /// full-day replace over the imported day and silently dropped it.
    pub(crate) fn import_value(
        &self,
        text: &str,
        value: Value,
        mode: ImportMode,
    ) -> Result<(), String> {
        let prepared = Self::prepare_import_backup(text, value, mode)?;
        // The journal, pause flag and flush must be serialized with other
        // exclusive operations: acquiring the lock after them allowed two
        // imports to clobber the journal and each other's previous_paused.
        let _operation = self.operation.lock();
        let reason = matches!(mode, ImportMode::Overwrite).then_some("stats-import");
        self.run_import_locked(text, &prepared, mode, reason, true)
    }

    /// Parse and validate a backup payload without touching any store.
    pub(super) fn prepare_import_backup(
        text: &str,
        value: Value,
        mode: ImportMode,
    ) -> Result<PreparedImport, String> {
        ensure_import_size(text)?;
        let metadata: Vec<DayMetadata> = if value["schema"] == "flowdesk-desktop/v1"
            || value["schema"] == "keymouse-desktop/v1"
        {
            serde_json::from_value(value.get("metadata").cloned().unwrap_or(json!([])))
                .map_err(|e| e.to_string())?
        } else {
            Vec::new()
        };
        for d in &metadata {
            flowdesk_common::date::parse_canonical_date(&d.date)
                .ok_or("日统计日期无效")?;
            if d.peak_kps > i64::MAX as u64
                || d.peak_cps > i64::MAX as u64
                || d.apps
                    .values()
                    .any(|(k, c)| *k > i64::MAX as u64 || *c > i64::MAX as u64)
            {
                return Err("日统计计数过大".into());
            }
        }
        let (legacy, rows) = if value["schema"] == "flowdesk-desktop/v1"
            || value["schema"] == "keymouse-desktop/v1"
        {
            let rows: Vec<analytics::Bucket> =
                serde_json::from_value(value["activity"].clone()).map_err(|e| e.to_string())?;
            for r in &rows {
                if r.keys > i64::MAX as u64
                    || r.clicks > i64::MAX as u64
                    || r.scrolls > i64::MAX as u64
                    || r.app.len() > 512
                    || r.minute < 0
                    || r.minute % 60 != 0
                    || r.active_mask >> 60 != 0
                    || flowdesk_common::date::parse_canonical_date(&r.date).is_none()
                {
                    return Err("活动记录格式无效".into());
                }
            }
            (value["legacy"].clone(), rows)
        } else if value.get("schema").is_some() {
            return Err("不支持的备份版本".into());
        } else {
            (value.clone(), Vec::new())
        };
        // Foreground backup is optional: old backups have no such field, and
        // importing one must not wipe already-collected foreground time.
        let foreground_rows: Option<Vec<crate::foreground_time::UsageBackupRow>> =
            if value.get("foreground").is_some() {
                Some(
                    serde_json::from_value(value["foreground"].clone())
                        .map_err(|e| format!("前台时长记录格式无效: {e}"))?,
                )
            } else {
                None
            };
        if let Some(rows) = &foreground_rows {
            // Validate before writing any other stage or touching the open
            // foreground session, so a malformed row cannot leave a partial
            // import that is impossible to retry cleanly.
            crate::foreground_time::UsageStore::validate_backup_rows(rows, mode)?;
        }
        // Network traffic is optional too: old backups have no such field and
        // importing one must not wipe already-collected traffic totals.
        let network_rows: Option<Vec<crate::network_monitor::DailyTraffic>> =
            if value.get("network").is_some() {
                let rows: Vec<crate::network_monitor::DailyTraffic> =
                    serde_json::from_value(value["network"].clone())
                        .map_err(|e| format!("网络流量记录格式无效: {e}"))?;
                crate::network_monitor::validate_backup_rows(&rows)?;
                Some(rows)
            } else {
                None
            };
        // Dates covered by this backup. Overwrite import replaces all minute
        // activity on these dates (matching the date-level overwrite of daily
        // stats, metadata and foreground time), so dates present only in
        // legacy/metadata/foreground rows must be included too. Metadata is
        // moved in the stage loop below, so capture its dates here.
        let import_dates: Vec<String> = legacy
            .get("records")
            .and_then(|r| match r {
                Value::Object(obj) => Some(obj.keys().cloned().collect()),
                Value::Array(arr) => Some(
                    arr.iter()
                        .filter_map(|it| it.get("date").and_then(|d| d.as_str().map(String::from)))
                        .collect(),
                ),
                _ => None,
            })
            .unwrap_or_default();
        let mut affected_dates: BTreeSet<String> = import_dates.iter().cloned().collect();
        affected_dates.extend(metadata.iter().map(|meta| meta.date.clone()));
        affected_dates.extend(rows.iter().map(|row| row.date.clone()));
        if let Some(fg) = &foreground_rows {
            affected_dates.extend(fg.iter().map(|row| row.date.clone()));
        }
        Ok(PreparedImport {
            metadata,
            legacy,
            rows,
            foreground_rows,
            network_rows,
            import_dates,
            affected_dates,
        })
    }

    /// Apply a validated import while the caller already holds `operation`.
    /// `restore_point_reason` creates a recovery point after pausing/flushing
    /// and before the first write; `release_operation_pause` is false during
    /// complete-archive restore so maintenance pause stays active across all
    /// modules until the caller finishes.
    pub(super) fn run_import_locked(
        &self,
        text: &str,
        prepared: &PreparedImport,
        mode: ImportMode,
        restore_point_reason: Option<&str>,
        release_operation_pause: bool,
    ) -> Result<(), String> {
        let PreparedImport {
            metadata,
            legacy,
            rows,
            foreground_rows,
            network_rows,
            import_dates,
            affected_dates,
        } = prepared;
        // Caller already holds `operation` (normal imports and complete-archive
        // restore both serialize the whole maintenance section under it).
        let mut journal =
            self.prepare_import_journal(&Self::import_signature(text, mode), mode)?;
        self.mutate_gate(|gate| {
            gate.set_operation_paused(true);
        });
        if let Err(error) = self.flush_locked() {
            if release_operation_pause {
                self.mutate_gate(|gate| {
                    gate.set_operation_paused(false);
                });
            }
            return Err(error);
        }
        if let Some(reason) = restore_point_reason {
            if let Err(error) = self.create_restore_point_locked(reason) {
                if release_operation_pause {
                    self.mutate_gate(|gate| {
                        gate.set_operation_paused(false);
                    });
                }
                return Err(error);
            }
        }
        let mut db = self.db.lock();
        let result = (|| {
            self.run_import_stage(&mut journal, "day_stats", mode, || {
                db.import_from_json_with_dates(&legacy.to_string(), mode, import_dates.clone())
                    .map_err(|failure| ImportStageError {
                        message: failure.message,
                        may_have_committed: failure.possibly_partial,
                    })
            })?;
            for (index, meta) in metadata.iter().cloned().enumerate() {
                let stage = format!("metadata:{index}:{}", meta.date);
                // A retry of this journal reuses the same import id, so a
                // Merge app-stats write that committed before an ambiguous
                // remote failure is recognized instead of added twice.
                let op_id = format!("{}:{}", journal.import_id, stage);
                self.run_import_stage(&mut journal, &stage, mode, || {
                    db.import_daily_summary(&meta.date, meta.peak_kps, meta.peak_cps, mode)?;
                    db.import_daily_app_stats_with_op_id(&meta.date, &meta.apps, mode, &op_id)?;
                    Ok(())
                })?;
            }
            self.run_import_stage(&mut journal, "activity", mode, || {
                let mut activity = self.activity.lock();
                match mode {
                    ImportMode::Merge => activity.merge_import(rows),
                    ImportMode::Overwrite => {
                        activity.replace_import_dates(rows, affected_dates)
                    }
                }
                .map_err(ImportStageError::from)
            })?;
            if let Some(fg) = &foreground_rows {
                self.run_import_stage(&mut journal, "foreground", mode, || {
                    self.foreground
                        .import_backup(fg, mode)
                        .map_err(ImportStageError::from)
                })?;
            }
            if let Some(net) = &network_rows {
                self.run_import_stage(&mut journal, "network", mode, || {
                    self.network
                        .import_backup(net, mode)
                        .map_err(ImportStageError::from)
                })?;
            }
            Ok::<_, String>(())
        })();
        // Only swap the in-memory snapshot when the whole import succeeded.
        // A partial failure (e.g. day stats written but activity replace
        // failed) may have committed some stages; reload the authoritative DB
        // snapshot so the next flush cannot overwrite imported data with the
        // old in-memory base. Restore the previous paused state on success.
        if let Err(err) = result {
            match MonitorData::new(&db) {
                Ok(mut loaded) => {
                    loaded.paused = self.gate.is_paused();
                    {
                        let guard = self.data.read();
                        loaded.revision = Arc::clone(&guard.revision);
                        loaded.persist_revision = Arc::clone(&guard.persist_revision);
                    }
                    loaded.revision.fetch_add(1, Ordering::Relaxed);
                    loaded.persist_revision.fetch_add(1, Ordering::Relaxed);
                    *self.data.write() = loaded;
                    self.clear_report_caches();
                    if release_operation_pause {
                        self.mutate_gate(|gate| {
                            gate.set_operation_paused(false);
                        });
                    }
                    return Err(err);
                }
                Err(reload_err) => {
                    terror!(
                        "runtime",
                        "Partial import failed ({}) and snapshot reload failed: {}",
                        err,
                        reload_err
                    );
                    // Keep the collector paused: the old snapshot must not be
                    // flushed over the partially imported database. Promote the
                    // internal operation pause to a manual pause so the user
                    // can explicitly resume after fixing the database.
                    self.clear_report_caches();
                    self.mutate_gate(|gate| {
                        if release_operation_pause {
                            gate.set_operation_paused(false);
                        }
                        gate.set_manual_paused(true);
                    });
                    return Err(format!(
                        "{err}；且重新加载今日统计失败：{reload_err}"
                    ));
                }
            }
        }
        let mut loaded = match MonitorData::new(&db) {
            Ok(loaded) => loaded,
            Err(err) => {
                // The import already committed to the database. Keep the
                // collector paused and the previous snapshot in place instead
                // of swapping in an empty base whose next flush would replace
                // the freshly imported day.
                terror!("runtime", "Import committed but reload failed: {}", err);
                self.clear_report_caches();
                self.mutate_gate(|gate| {
                    if release_operation_pause {
                        gate.set_operation_paused(false);
                    }
                    gate.set_manual_paused(true);
                });
                return Err(format!("导入已写入数据库，但重新加载今日统计失败：{err}"));
            }
        };
        loaded.paused = self.gate.is_paused();
        // Carry the revision handle across the snapshot swap so the
        // cached report is always invalidated by the import.
        {
            let guard = self.data.read();
            loaded.revision = Arc::clone(&guard.revision);
            loaded.persist_revision = Arc::clone(&guard.persist_revision);
        }
        loaded.revision.fetch_add(1, Ordering::Relaxed);
        loaded.persist_revision.fetch_add(1, Ordering::Relaxed);
        *self.data.write() = loaded;
        self.clear_report_caches();
        let clear_result = self.clear_import_journal();
        // Pick up the restored pause state promptly (and re-baseline counters
        // after the import fence in `NetworkMonitor::import_backup`).
        if release_operation_pause {
            self.mutate_gate(|gate| {
                gate.set_operation_paused(false);
            });
        }
        clear_result
    }
}
