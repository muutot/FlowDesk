use super::*;

impl Database {
    /// Full sync all primary data to backup on startup if `sync_on_start` is enabled.
    /// Used when switching to a new backup instance that already has data.
    pub(super) fn maybe_initial_sync(&mut self, db_cfg: &DatabaseConfig) {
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
            "Initial sync: pushing all data to backup ({})...",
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
        let ready = match self.fallback.as_ref() {
            Some(fb) => fb.ensure_ready(),
            None => return,
        };
        if let Err(e) = ready {
            twarn!("database", "Initial sync: backup unavailable: {}", e);
            if backup_remote {
                self.mark_remote_failure();
            }
            self.disconnected = true;
            for date in &dates {
                self.dirty_dates.insert(date.clone());
            }
            let _ = self.persist_sync_state();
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
                    // per dirty date.
                    let batch_result: Result<(usize, usize), String> = self
                        .inner
                        .read_day_rows(&dirty)
                        .and_then(|rows| {
                            let keys: usize = rows.iter().map(|r| r.counts.len()).sum();
                            let count = rows.len();
                            let fb = self
                                .fallback
                                .as_ref()
                                .expect("checked fallback is_some");
                            fb.ensure_ready()
                                .and_then(|()| fb.upsert_day_snapshots(&rows))
                                .map(|()| (keys, count))
                        });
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
                            let op = self.pending_primary.remove(0);
                            // Persist the shortened queue immediately so a
                            // crash cannot replay this operation again from
                            // a stale journal. A failed persist keeps the
                            // operation queued and retries later.
                            if !self.persist_sync_state_or_degrade(true) {
                                journal_failed = true;
                                self.pending_primary.insert(0, op);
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
