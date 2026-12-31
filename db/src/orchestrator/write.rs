use super::*;

impl Database {
    pub(super) fn write_to_local_fallback<F>(
        &mut self,
        op_name: &str,
        primary: &F,
        pending: PendingPrimaryWrite,
    ) -> Result<(), String>
    where
        F: Fn(&dyn DatabaseBackend) -> Result<(), String>,
    {
        twarn!("database", "Falling back to local SQLite for {}", op_name);
        let fb_result = match self.fallback.as_ref() {
            Some(fb) => fb.ensure_ready().and_then(|()| primary(fb.as_ref())),
            None => unreachable!("checked fallback is_some"),
        };
        match fb_result {
            Ok(()) => {
                if self.push_pending_primary(pending) {
                    Ok(())
                } else {
                    Err(format!(
                        "failed to persist pending primary write for {op_name}"
                    ))
                }
            }
            Err(e2) => {
                terror!("database", "Fallback {} also failed: {}", op_name, e2);
                Err(e2)
            }
        }
    }

    pub(super) fn write_with_fallback<F, P>(
        &mut self,
        op_name: &str,
        date: &str,
        pending_primary: P,
        primary: F,
    ) -> Result<(), String>
    where
        F: Fn(&dyn DatabaseBackend) -> Result<(), String>,
        P: FnOnce() -> PendingPrimaryWrite,
    {
        let is_backup_mode =
            self.inner.backend_type() == BackendType::Sqlite && self.fallback.is_some();

        if is_backup_mode {
            // Backup mode: SQLite primary + MongoDB backup (best-effort).
            // Per this function's contract, Err means the data reached NO
            // backend. A backup failure alone must NOT be reported as Err:
            // the primary already has the data, so marking dirty/disconnected
            // for a later sync is enough and avoids a false save-error banner.
            let primary_result = primary(self.inner.as_ref());
            if let Err(e) = &primary_result {
                twarn!("database", "Primary {} failed: {}", op_name, e);
            }
            let backup_is_remote = self.backup_is_remote();
            if !self.remote_can_attempt() {
                // Circuit open after recent remote failures: skip the backup
                // network call entirely and mark the date for later replay.
                if backup_is_remote {
                    self.disconnected = true;
                    self.dirty_dates.insert(date.to_string());
                    let _ = self.persist_sync_state();
                }
                return primary_result;
            }
            let fb_result = self.fallback.as_ref().map(|fb| {
                let ready = if backup_is_remote {
                    fb.ensure_ready()
                } else {
                    Ok(())
                };
                ready.and_then(|()| primary(fb.as_ref()))
            });
            match fb_result {
                Some(Ok(())) => {
                    if backup_is_remote {
                        self.mark_remote_success();
                    }
                    if self.disconnected && primary_result.is_ok() {
                        self.on_reconnect();
                    }
                }
                Some(Err(e)) => {
                    if backup_is_remote {
                        self.mark_remote_failure();
                    }
                    if !self.disconnected {
                        self.disconnected = true;
                        twarn!("database", "Backup {} failed: {}", op_name, e);
                    }
                    // Replay is full-day and primary-authoritative, so the
                    // latest primary state repairs whatever this write missed.
                    self.dirty_dates.insert(date.to_string());
                    let _ = self.persist_sync_state();
                }
                None => {}
            }
            primary_result
        } else if self.fallback.is_none() {
            // No fallback configured: primary is the only backend.
            let remote_primary = self.primary_is_remote();
            if remote_primary && !self.remote_can_attempt() {
                return Err("primary circuit open after recent failures".to_string());
            }
            let result = if remote_primary {
                self.inner
                    .ensure_ready()
                    .and_then(|()| primary(self.inner.as_ref()))
            } else {
                primary(self.inner.as_ref())
            };
            if remote_primary {
                if result.is_ok() {
                    self.mark_remote_success();
                } else {
                    self.mark_remote_failure();
                }
            }
            result
        } else {
            // Fallback mode: remote primary + local SQLite offline buffer.
            if self.primary_offline {
                // Probe and drain queued offline writes before sending new
                // data to the primary so replay order matches write order.
                if self.remote_can_attempt() {
                    self.try_reconnect();
                }
                if self.primary_offline {
                    return self.write_to_local_fallback(op_name, &primary, pending_primary());
                }
            } else if self.primary_is_remote() && !self.remote_can_attempt() {
                // A previous read failure opened the circuit; route writes to
                // the local buffer without waiting for another remote timeout.
                self.primary_offline = true;
                self.disconnected = true;
                return self.write_to_local_fallback(op_name, &primary, pending_primary());
            }
            if !self.pending_primary.is_empty() {
                // Older offline writes must reach the remote primary before a
                // newer direct write can overtake them. If replay still cannot
                // drain the queue, buffer this write behind it in the fallback.
                if self.remote_can_attempt() {
                    self.try_reconnect();
                }
                if self.primary_offline || !self.pending_primary.is_empty() {
                    return self.write_to_local_fallback(op_name, &primary, pending_primary());
                }
            }
            let remote_primary = self.primary_is_remote();
            let primary_result = if remote_primary {
                self.inner
                    .ensure_ready()
                    .and_then(|()| primary(self.inner.as_ref()))
            } else {
                primary(self.inner.as_ref())
            };
            match primary_result {
                Ok(()) => {
                    if remote_primary {
                        self.mark_remote_success();
                    }
                    if !self.dirty_dates.is_empty()
                        || self.disconnected
                        || !self.pending_primary.is_empty()
                    {
                        self.on_reconnect();
                    }
                    Ok(())
                }
                Err(e) => {
                    if remote_primary {
                        self.mark_remote_failure();
                    }
                    if !self.primary_offline {
                        self.primary_offline = true;
                        self.disconnected = true;
                        twarn!("database", "Primary {} failed: {}", op_name, e);
                    }
                    self.write_to_local_fallback(op_name, &primary, pending_primary())
                }
            }
        }
    }

}

impl Database {
    pub fn upsert_day_stats(
        &mut self,
        date_str: &str,
        data: &HashMap<String, u64>,
    ) -> Result<(), String> {
        self.write_with_fallback(
            "upsert_day_stats",
            date_str,
            || PendingPrimaryWrite::Counts {
                date: date_str.to_string(),
                data: data.clone(),
            },
            |b| b.upsert_day_stats(date_str, data),
        )
    }

    pub fn upsert_day_snapshot(
        &mut self,
        date_str: &str,
        data: &HashMap<String, u64>,
        peaks: (u64, u64),
        apps: &HashMap<String, (u64, u64)>,
    ) -> Result<(), String> {
        self.write_with_fallback(
            "upsert_day_snapshot",
            date_str,
            || PendingPrimaryWrite::Snapshot {
                date: date_str.to_string(),
                data: data.clone(),
                peaks,
                apps: apps.clone(),
            },
            |b| b.upsert_day_snapshot(date_str, data, peaks, apps),
        )
    }

    pub fn merge_incremental_stats(
        &mut self,
        date_str: &str,
        data: &HashMap<String, u64>,
    ) -> Result<(), String> {
        self.write_with_fallback(
            "merge_incremental_stats",
            date_str,
            || PendingPrimaryWrite::Increment {
                date: date_str.to_string(),
                data: data.clone(),
            },
            |b| b.merge_incremental_stats(date_str, data),
        )
    }

    pub fn upsert_daily_summary(
        &mut self,
        date_str: &str,
        peak_kps: u64,
        peak_cps: u64,
    ) -> Result<(), String> {
        self.write_with_fallback(
            "upsert_daily_summary",
            date_str,
            || PendingPrimaryWrite::Summary {
                date: date_str.to_string(),
                peaks: (peak_kps, peak_cps),
                mode: ImportMode::Merge,
            },
            |b| b.upsert_daily_summary(date_str, peak_kps, peak_cps),
        )
    }

}

impl Database {
    pub fn upsert_daily_app_stats(
        &mut self,
        date_str: &str,
        app_stats: &HashMap<String, (u64, u64)>,
    ) -> Result<(), String> {
        self.write_with_fallback(
            "upsert_daily_app_stats",
            date_str,
            || PendingPrimaryWrite::AppStats {
                date: date_str.to_string(),
                apps: app_stats.clone(),
            },
            |b| b.upsert_daily_app_stats(date_str, app_stats),
        )
    }

}
