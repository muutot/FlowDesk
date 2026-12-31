use super::*;
use std::collections::BTreeMap;

/// Persisted record of full-day rows that already reached the configured
/// SQLite-primary backup. Keyed by date and bound to the primary+backup
/// identity so a new backup instance never skips its initial full copy.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct BackupSyncWatermark {
    identity: String,
    #[serde(default)]
    fingerprints: BTreeMap<String, String>,
}

/// Stable content fingerprint for one day's full snapshot (counts, peaks and
/// app attribution). The fingerprint never stores raw labels or app names.
fn snapshot_fingerprint(row: &DayRow) -> String {
    fn feed(hash: &mut u64, bytes: &[u8]) {
        *hash ^= bytes.len() as u64;
        *hash = hash.wrapping_mul(0x100000001b3);
        for byte in bytes {
            *hash ^= *byte as u64;
            *hash = hash.wrapping_mul(0x100000001b3);
        }
    }
    let mut hash = 0xcbf29ce484222325u64;
    let mut counts: Vec<(&String, &u64)> = row.counts.iter().collect();
    counts.sort_by(|a, b| a.0.cmp(b.0));
    feed(&mut hash, b"counts");
    feed(&mut hash, &(counts.len() as u64).to_le_bytes());
    for (label, value) in counts {
        feed(&mut hash, label.as_bytes());
        feed(&mut hash, &value.to_le_bytes());
    }
    let mut apps: Vec<(&String, &(u64, u64))> = row.apps.iter().collect();
    apps.sort_by(|a, b| a.0.cmp(b.0));
    feed(&mut hash, b"apps");
    feed(&mut hash, &(apps.len() as u64).to_le_bytes());
    for (app, (keys, clicks)) in apps {
        feed(&mut hash, app.as_bytes());
        feed(&mut hash, &keys.to_le_bytes());
        feed(&mut hash, &clicks.to_le_bytes());
    }
    feed(&mut hash, b"peaks");
    feed(&mut hash, &row.peaks.0.to_le_bytes());
    feed(&mut hash, &row.peaks.1.to_le_bytes());
    format!("{hash:016x}")
}

impl Database {
    fn backup_watermark_path(&self) -> Option<PathBuf> {
        self.journal_path
            .as_deref()
            .map(|path| path.with_file_name("backup_sync_watermark.json"))
    }

    fn load_backup_watermark(&self) -> BackupSyncWatermark {
        let Some(path) = self.backup_watermark_path() else {
            return BackupSyncWatermark::default();
        };
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return BackupSyncWatermark::default();
            }
            Err(e) => {
                twarn!(
                    "database",
                    "Failed to read backup sync watermark {}: {}",
                    path.display(),
                    e
                );
                return BackupSyncWatermark::default();
            }
        };
        match serde_json::from_str::<BackupSyncWatermark>(&text) {
            Ok(watermark) if watermark.identity == self.journal_identity() => watermark,
            Ok(_) => {
                tinfo!(
                    "database",
                    "Ignoring backup sync watermark for a different target"
                );
                BackupSyncWatermark::default()
            }
            Err(e) => {
                twarn!(
                    "database",
                    "Ignoring corrupt backup sync watermark {}: {}",
                    path.display(),
                    e
                );
                BackupSyncWatermark::default()
            }
        }
    }

    fn persist_backup_watermark(&self, fingerprints: BTreeMap<String, String>) {
        let Some(path) = self.backup_watermark_path() else {
            return;
        };
        let watermark = BackupSyncWatermark {
            identity: self.journal_identity(),
            fingerprints,
        };
        let text = match serde_json::to_string(&watermark) {
            Ok(text) => text,
            Err(e) => {
                twarn!(
                    "database",
                    "Failed to serialize backup sync watermark: {}",
                    e
                );
                return;
            }
        };
        let tmp = path.with_extension("json.tmp");
        let write_result = (|| -> std::io::Result<()> {
            let mut file = std::fs::File::create(&tmp)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            Ok(())
        })();
        if let Err(e) = write_result {
            twarn!(
                "database",
                "Failed to write backup sync watermark {}: {}",
                tmp.display(),
                e
            );
            return;
        }
        if let Err(e) = std::fs::rename(&tmp, &path) {
            twarn!(
                "database",
                "Failed to commit backup sync watermark {}: {}",
                path.display(),
                e
            );
        }
    }

    /// Write a batch of full-day rows to a remote backup. Callers hand over
    /// all rows at once so the backend can issue bounded concurrent writes
    /// instead of 3-4 serial round trips per date.
    pub(super) fn write_remote_backup_rows(
        backup: &dyn DatabaseBackend,
        rows: &[DayRow],
    ) -> Result<(usize, usize), String> {
        if rows.is_empty() {
            return Ok((0, 0));
        }
        let keys: usize = rows.iter().map(|row| row.counts.len()).sum();
        let count = rows.len();
        backup.ensure_ready()?;
        backup.upsert_day_snapshots(rows)?;
        Ok((keys, count))
    }

    /// Record the complete current primary day set as pending and mark the
    /// database degraded, matching the old first-failure fail-fast contract.
    fn fail_initial_sync(&mut self, dates: &[String], backup_remote: bool, error: &str) {
        twarn!("database", "Initial sync failed: {}", error);
        if backup_remote {
            self.mark_remote_failure();
        }
        self.disconnected = true;
        for date in dates {
            self.dirty_dates.insert(date.clone());
        }
        let _ = self.persist_sync_state();
        twarn!(
            "database",
            "Initial sync stopped after failure; {} date(s) queued",
            dates.len()
        );
    }

    /// Full sync all primary data to backup on startup if `sync_on_start` is enabled.
    /// Used when switching to a new backup instance that already has data.
    pub(crate) fn maybe_initial_sync(&mut self, db_cfg: &DatabaseConfig) {
        // `sqlite.backup` describes the SQLite-primary -> MongoDB backup
        // topology only. A MongoDB primary uses `mongodb.fallback` instead.
        if self.inner.backend_type() != BackendType::Sqlite {
            return;
        }
        let Some(backup) = db_cfg.sqlite.backup.as_ref() else {
            return;
        };
        if !backup.enable || !backup.sync_on_start {
            return;
        }
        if self.fallback.is_none() {
            tinfo!(
                "database",
                "sync_on_start set but no backup configured, skipping"
            );
            return;
        }
        tinfo!(
            "database",
            "Initial sync: checking backup ({})...",
            backup.target
        );
        let dates = match self.inner.get_dates() {
            Ok(d) => d,
            Err(e) => {
                twarn!("database", "Initial sync: failed to read dates: {}", e);
                return;
            }
        };
        let backup_remote = self.backup_is_remote();
        if backup_remote {
            self.initial_sync_remote_backup(&dates);
            return;
        }
        let ready = match self.fallback.as_ref() {
            Some(fb) => fb.ensure_ready(),
            None => return,
        };
        if let Err(e) = ready {
            self.fail_initial_sync(&dates, backup_remote, &e);
            return;
        }
        let mut total = 0usize;
        for (index, date) in dates.iter().enumerate() {
            // `sync_date_to` copies the full per-day record (counts, peaks and
            // app attribution). Skipping a partial read here would leave the
            // new backup silently incomplete.
            let result = match self.fallback.as_ref() {
                Some(fb) => Self::sync_date_to(self.inner.as_ref(), fb.as_ref(), date),
                None => unreachable!("checked fallback is_some"),
            };
            match result {
                Ok(n) => total += n,
                Err(e) => {
                    // Fail fast on the first failed date: a black-holed backup
                    // would otherwise turn a 365-day initial sync into hundreds
                    // of serial timeouts and block startup for hours. All
                    // remaining dates are queued for the normal reconnect path.
                    twarn!("database", "Initial sync failed for {}: {}", date, e);
                    if backup_remote {
                        self.mark_remote_failure();
                    }
                    self.disconnected = true;
                    for remaining in &dates[index..] {
                        self.dirty_dates.insert(remaining.clone());
                    }
                    let _ = self.persist_sync_state();
                    twarn!(
                        "database",
                        "Initial sync stopped after {} failure(s); {} date(s) queued",
                        index + 1,
                        dates.len() - index
                    );
                    return;
                }
            }
        }
        tinfo!(
            "database",
            "Initial sync complete: synced {} keys across {} dates",
            total,
            dates.len()
        );
    }

    /// Remote-backup initial sync: read the local primary rows once, skip
    /// rows whose fingerprint already matches the persisted watermark, and
    /// push the remainder through the backend's batched/concurrent writer.
    fn initial_sync_remote_backup(&mut self, dates: &[String]) {
        let rows = match self.inner.read_day_rows(dates) {
            Ok(rows) => rows,
            Err(e) => {
                // Local primary read failure: queue every date for retry, but
                // do not blame the remote circuit breaker.
                self.fail_initial_sync(dates, false, &e);
                return;
            }
        };
        let watermark = self.load_backup_watermark();
        let mut fingerprints = BTreeMap::new();
        let mut pending = Vec::new();
        for row in rows {
            let fingerprint = snapshot_fingerprint(&row);
            if watermark.fingerprints.get(&row.date) != Some(&fingerprint) {
                pending.push(row.clone());
            }
            fingerprints.insert(row.date, fingerprint);
        }
        if pending.is_empty() {
            if fingerprints != watermark.fingerprints {
                self.persist_backup_watermark(fingerprints);
            }
            tinfo!(
                "database",
                "Initial sync skipped: backup already up to date ({} dates)",
                dates.len()
            );
            return;
        }
        let result = match self.fallback.as_ref() {
            Some(fb) => Self::write_remote_backup_rows(fb.as_ref(), &pending),
            None => return,
        };
        match result {
            Ok((total, count)) => {
                self.persist_backup_watermark(fingerprints);
                tinfo!(
                    "database",
                    "Initial sync complete: synced {} keys across {} changed dates ({} total)",
                    total,
                    count,
                    dates.len()
                );
            }
            Err(e) => {
                // The batch may have partially landed. Queue every current
                // date so the normal reconnect pass repairs the backup with
                // idempotent full-day snapshots.
                self.fail_initial_sync(dates, true, &e);
            }
        }
    }
}

impl Database {
    /// Copy one date's full record (day counts + peak summary + per-app stats)
    /// from `src` to `dst`. All three are full-day values, so replace semantics
    /// are correct and a retried sync cannot double count.
    pub(crate) fn sync_date_to(
        src: &dyn DatabaseBackend,
        dst: &dyn DatabaseBackend,
        date: &str,
    ) -> Result<usize, String> {
        let data = src.get_stats_for_day(date)?;
        dst.upsert_day_stats(date, &data)?;
        if let Some(peaks) = src.get_daily_summary(date)? {
            dst.replace_daily_summary(date, peaks.0, peaks.1)?;
        }
        let apps = src.get_daily_app_stats_range(date, date)?;
        dst.upsert_daily_app_stats(date, &apps)?;
        Ok(data.len())
    }

    /// Overwrite-mirror full-day rows from the primary into the local
    /// fallback. Counts and app attribution are written first and the peak
    /// summary plus mirror marker last, so a partially written day is never
    /// accepted as a complete base by `load_day_base_checked`.
    pub(super) fn mirror_rows_to_fallback(
        fallback: &dyn DatabaseBackend,
        rows: &[DayRow],
    ) -> Result<(), String> {
        fallback.ensure_ready()?;
        for row in rows {
            fallback.upsert_day_stats(&row.date, &row.counts)?;
        }
        for row in rows {
            fallback.upsert_daily_app_stats(&row.date, &row.apps)?;
        }
        for row in rows {
            fallback.replace_daily_summary(&row.date, row.peaks.0, row.peaks.1)?;
            fallback.mark_day_mirrored(&row.date)?;
        }
        Ok(())
    }

    pub(super) fn queue_dirty_dates(&mut self, dates: &[String]) {
        for date in dates {
            self.dirty_dates.insert(date.clone());
        }
        self.disconnected = true;
    }

    /// Mirror imported days from a MongoDB primary into the local fallback
    /// using overwrite semantics. Failures queue the dates for the reconnect
    /// compensation pass instead of losing the import on failover.
    pub(super) fn mirror_dates_to_fallback(&mut self, dates: &[String]) {
        if dates.is_empty() || self.fallback.is_none() {
            return;
        }
        match self.inner.read_day_rows(dates) {
            Ok(rows) => {
                let write_result = match self.fallback.as_deref() {
                    Some(fb) => Self::mirror_rows_to_fallback(fb, &rows),
                    None => Ok(()),
                };
                match write_result {
                    Ok(()) => {
                        for date in dates {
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
                        twarn!("database", "Fallback mirror failed: {}", e);
                        self.queue_dirty_dates(dates);
                    }
                }
            }
            Err(e) => {
                twarn!("database", "Fallback mirror read failed: {}", e);
                self.mark_remote_failure();
                self.queue_dirty_dates(dates);
            }
        }
        let _ = self.persist_sync_state_or_degrade(false);
    }

    /// Mirror one day's final primary state into the local fallback after a
    /// metadata import (summary or app totals).
    pub(super) fn mirror_day_from_primary(&mut self, date_str: &str) {
        if !self.primary_is_remote() || self.fallback.is_none() || self.primary_offline {
            return;
        }
        let dates = [date_str.to_string()];
        self.mirror_dates_to_fallback(&dates);
    }

    pub(crate) fn on_reconnect(&mut self) {
        match self.inner.backend_type() {
            BackendType::Sqlite => {
                if self.dirty_dates.is_empty() {
                    self.disconnected = false;
                    let _ = self.persist_sync_state_or_degrade(false);
                    return;
                }
                tinfo!("database", "Primary reconnected");
                // Both Immediate and Tick must reconcile dirty dates on
                // reconnect. Tick previously returned here and silently
                // dropped every date queued while the backup was offline.
                let mut dirty: Vec<String> = std::mem::take(&mut self.dirty_dates)
                    .into_iter()
                    .collect();
                dirty.sort();
                if self.fallback.is_none() {
                    self.disconnected = false;
                    let _ = self.persist_sync_state_or_degrade(false);
                    return;
                }
                let backup_remote = self.backup_is_remote();
                tinfo!(
                    "database",
                    "Syncing {} dirty dates to backup...",
                    dirty.len()
                );
                if backup_remote {
                    // Read the full-day rows from the local primary, then
                    // hand the whole set to the remote backend as one batch so
                    // reconnect cost does not scale as 6 remote round trips
                    // per dirty date. A local primary read failure is not a
                    // remote outage: queue the dates again without tripping
                    // the remote circuit breaker.
                    let rows = match self.inner.read_day_rows(&dirty) {
                        Ok(rows) => rows,
                        Err(e) => {
                            twarn!(
                                "database",
                                "Local read for backup batch sync failed: {}",
                                e
                            );
                            self.dirty_dates.extend(dirty);
                            self.disconnected = true;
                            let _ = self.persist_sync_state_or_degrade(false);
                            twarn!(
                                "database",
                                "Backup sync incomplete: {} dates still pending",
                                self.dirty_dates.len()
                            );
                            return;
                        }
                    };
                    let batch_result = {
                        let fb = self
                            .fallback
                            .as_ref()
                            .expect("checked fallback is_some");
                        Self::write_remote_backup_rows(fb.as_ref(), &rows)
                    };
                    match batch_result {
                        Ok((total, count)) => {
                            self.disconnected = false;
                            tinfo!(
                                "database",
                                "Backup sync complete: synced {} keys across {} dates",
                                total,
                                count
                            );
                        }
                        Err(e) => {
                            self.mark_remote_failure();
                            twarn!("database", "Backup batch sync failed: {}", e);
                            self.dirty_dates.extend(dirty);
                            self.disconnected = true;
                            twarn!(
                                "database",
                                "Backup sync incomplete: {} dates still pending",
                                self.dirty_dates.len()
                            );
                        }
                    }
                    let _ = self.persist_sync_state_or_degrade(false);
                    return;
                }
                let mut pending = Vec::new();
                let mut total = 0usize;
                let mut failed = false;
                for date in &dirty {
                    let result = match self.fallback.as_deref() {
                        Some(fb) => Self::sync_date_to(self.inner.as_ref(), fb, date),
                        None => unreachable!("checked fallback is_some"),
                    };
                    match result {
                        Ok(n) => total += n,
                        Err(e) => {
                            twarn!("database", "Backup sync failed for {}: {}", date, e);
                            pending.push(date.clone());
                            failed = true;
                        }
                    }
                }
                self.dirty_dates.extend(pending);
                // Stay degraded until every pending date is confirmed by the
                // backup so try_reconnect keeps retrying the remainder.
                self.disconnected = !self.dirty_dates.is_empty();
                let _ = self.persist_sync_state_or_degrade(false);
                if failed {
                    twarn!(
                        "database",
                        "Backup sync incomplete: {} dates still pending",
                        self.dirty_dates.len()
                    );
                } else {
                    tinfo!(
                        "database",
                        "Backup sync complete: synced {} keys across {} dates",
                        total,
                        dirty.len()
                    );
                }
            }
            BackendType::MongoDb => {
                tinfo!("database", "Primary reconnected");
                // 1. Replay only queued offline writes, in order. A fallback
                //    may contain stale dates from older runs; they must never
                //    be treated as authoritative or copied back over primary.
                //    Replay does not depend on a fallback being configured.
                let mut primary_failed = false;
                let mut journal_failed = false;
                let mut replayed_dates = HashSet::new();
                while !self.pending_primary.is_empty() {
                    let date = self.pending_primary[0].date().to_string();
                    let result = self.pending_primary[0].replay(self.inner.as_ref());
                    match result {
                        Ok(()) => {
                            replayed_dates.insert(date);
                            // The primary already applied this operation, so
                            // remove it from memory even if persisting the
                            // shortened queue fails. Replaying it again later
                            // could double-apply incremental/merge writes.
                            // `journal_failed` keeps the database degraded so
                            // a later reconnect/flush retries persistence.
                            self.pending_primary.remove(0);
                            if !self.persist_sync_state_or_degrade(false) {
                                journal_failed = true;
                                break;
                            }
                        }
                        Err(e) => {
                            twarn!(
                                "database",
                                "Replay to primary failed for {}: {}",
                                date,
                                e
                            );
                            primary_failed = true;
                            break;
                        }
                    }
                }
                if primary_failed {
                    self.mark_remote_failure();
                }
                self.primary_offline = primary_failed;

                // 2. Clear a fallback day only after the primary confirmed
                //    every queued operation for that date.
                for date in replayed_dates {
                    if self.pending_primary.iter().any(|p| p.date() == date) {
                        continue;
                    }
                    if let Some(fb) = self.fallback.as_deref() {
                        if let Err(e) = fb.clear_day(&date) {
                            twarn!(
                                "database",
                                "Failed to clear replayed fallback day {}: {}",
                                date,
                                e
                            );
                        }
                    }
                }

                // 3. Retry primary -> fallback mirror writes (for example an
                //    import that committed on the primary but failed to mirror).
                if !primary_failed && !self.dirty_dates.is_empty() && self.fallback.is_some() {
                    let mut dates: Vec<String> = std::mem::take(&mut self.dirty_dates)
                        .into_iter()
                        .collect();
                    dates.sort();
                    // One batched read from the remote primary instead of three
                    // round trips per dirty date, then a bulk local write.
                    match self.inner.read_day_rows(&dates) {
                        Ok(rows) => {
                            let total: usize = rows.iter().map(|r| r.counts.len()).sum();
                            let row_count = rows.len();
                            let write_result = match self.fallback.as_deref() {
                                Some(fb) => Self::mirror_rows_to_fallback(fb, &rows),
                                None => unreachable!("checked fallback is_some"),
                            };
                            match write_result {
                                Ok(()) => {
                                    tinfo!(
                                        "database",
                                        "Fallback mirror complete: synced {} keys across {} dates",
                                        total,
                                        row_count
                                    );
                                }
                                Err(e) => {
                                    twarn!("database", "Fallback mirror failed: {}", e);
                                    self.dirty_dates.extend(dates);
                                    twarn!(
                                        "database",
                                        "Fallback mirror incomplete: {} dates still pending",
                                        self.dirty_dates.len()
                                    );
                                }
                            }
                        }
                        Err(e) => {
                            twarn!("database", "Fallback mirror read failed: {}", e);
                            self.mark_remote_failure();
                            self.dirty_dates.extend(dates);
                            twarn!(
                                "database",
                                "Fallback mirror incomplete: {} dates still pending",
                                self.dirty_dates.len()
                            );
                        }
                    }
                }
                self.disconnected = self.primary_offline
                    || journal_failed
                    || !self.pending_primary.is_empty()
                    || !self.dirty_dates.is_empty();
                let _ = self.persist_sync_state_or_degrade(false);
                if !self.disconnected {
                    tinfo!("database", "Primary reconnect sync complete");
                }
            }
        }
    }

    /// True when a backend is degraded or still has unsynced writes.
    pub fn needs_sync(&self) -> bool {
        self.disconnected
            || self.primary_offline
            || !self.pending_primary.is_empty()
            || !self.dirty_dates.is_empty()
    }

    /// Attempt to reconnect the primary/backup and sync data.
    /// Returns true only when every pending write/date reached its target.
    pub fn try_reconnect(&mut self) -> bool {
        if !self.needs_sync() {
            return true;
        }
        if !self.remote_can_attempt() {
            return false;
        }
        match self.inner.backend_type() {
            BackendType::Sqlite => {
                // SQLite primary: reconnect backup (MongoDB)
                if self.fallback.is_none() {
                    self.disconnected = false;
                    return true;
                }
                let ping = match self.fallback.as_ref() {
                    Some(fb) => fb.try_ping(),
                    None => unreachable!("checked fallback is_some"),
                };
                let backup_remote = self.backup_is_remote();
                match ping {
                    Ok(()) => {
                        if backup_remote {
                            self.mark_remote_success();
                        }
                        self.on_reconnect();
                        !self.needs_sync()
                    }
                    Err(e) => {
                        if backup_remote {
                            self.mark_remote_failure();
                        }
                        twarn!("database", "Backup reconnect ping failed: {}", e);
                        self.disconnected = true;
                        false
                    }
                }
            }
            BackendType::MongoDb => {
                // MongoDB primary: reconnect primary and drain buffered writes.
                match self.inner.try_ping() {
                    Ok(()) => {
                        self.mark_remote_success();
                        self.on_reconnect();
                        !self.needs_sync()
                    }
                    Err(e) => {
                        self.mark_remote_failure();
                        twarn!("database", "Reconnect ping failed: {}", e);
                        self.primary_offline = true;
                        self.disconnected = true;
                        false
                    }
                }
            }
        }
    }

}
