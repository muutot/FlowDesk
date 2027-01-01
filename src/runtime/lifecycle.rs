use super::*;

#[cfg(test)]
mod tests;

#[derive(Default, Serialize)]
pub(super) struct ArchiveStatus {
    pub(super) last_utc_day: Option<i64>,
    pub(super) rows: usize,
    pub(super) compressed_bytes: usize,
    pub(super) uncompressed_bytes: usize,
    pub(super) error: Option<String>,
}

/// Test-only hook invoked after the first stop flush succeeds and before the
/// background loops are torn down, keyed by runtime address so parallel tests
/// cannot trigger each other. Lets a regression inject work that makes the
/// final flush fail.
#[cfg(test)]
static AFTER_FIRST_FLUSH_HOOK: std::sync::Mutex<
    Option<(usize, Box<dyn FnOnce() + Send>)>,
> = std::sync::Mutex::new(None);

/// Test-only hook invoked after the final stop flush succeeds and before
/// samplers are torn down, so a regression can inject pending network rows
/// or force a finish-time write failure.
#[cfg(test)]
static AFTER_FINAL_FLUSH_HOOK: std::sync::Mutex<
    Option<(usize, Box<dyn FnOnce() + Send>)>,
> = std::sync::Mutex::new(None);

impl Runtime {
    #[cfg(test)]
    fn run_after_first_flush_hook(&self) {
        let hook = {
            let mut slot = AFTER_FIRST_FLUSH_HOOK
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let target = self as *const Runtime as usize;
            if slot.as_ref().is_some_and(|(key, _)| *key == target) {
                slot.take().map(|(_, hook)| hook)
            } else {
                None
            }
        };
        if let Some(hook) = hook {
            hook();
        }
    }

    #[cfg(not(test))]
    fn run_after_first_flush_hook(&self) {}

    #[cfg(test)]
    fn run_after_final_flush_hook(&self) {
        let hook = {
            let mut slot = AFTER_FINAL_FLUSH_HOOK
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let target = self as *const Runtime as usize;
            if slot.as_ref().is_some_and(|(key, _)| *key == target) {
                slot.take().map(|(_, hook)| hook)
            } else {
                None
            }
        };
        if let Some(hook) = hook {
            hook();
        }
    }

    #[cfg(not(test))]
    fn run_after_final_flush_hook(&self) {}

    /// Clear the internal stop/import pause source while preserving any
    /// manual or lock/session pause that is still active. The mirrored
    /// `data.paused` flag, foreground sampler and network sampler are synced
    /// back to the surviving sources.
    fn restore_pause_after_failed_stop(&self) {
        self.mutate_gate(|gate| {
            gate.set_operation_paused(false);
        });
    }

    /// Restore capture and the save loop after a failed finalization step so
    /// the app keeps saving while the user retries quitting.
    fn recover_after_failed_finalize(self: &Arc<Self>, had_save_loop: bool) {
        self.restore_pause_after_failed_stop();
        if had_save_loop {
            self.shutdown.send_replace(false);
            let interval =
                std::time::Duration::from_secs(self.config.save_interval_secs.clamp(1, 300));
            let rt = self.clone();
            let timer = tokio::spawn(save_loop(rt, interval, self.shutdown.subscribe()));
            *self.timer.lock() = Some(timer);
        }
    }

    /// Mirror a pause-flag transition to the foreground sampler at the current
    /// instant so paused time is not attributed and resume never backfills.
    /// Errors are recorded by the sampler (`foreground_error` in status).
pub(super) fn sync_foreground_pause(&self) {
        let _ = self
            .foreground
            .sync_pause_at(crate::foreground_time::now_secs());
    }

    /// Recompute the mirrored `data.paused` flag and foreground boundary from
    /// the authoritative gate while holding `pause_lock`. Returns the previous
    /// mirrored pause value plus the new flags so callers can wake the network
    /// sampler only when the effective pause state changed.
    fn sync_gate_state_locked(&self) -> (bool, PauseFlags) {
        let flags = self.gate.flags();
        let effective = flags.paused();
        let before = {
            let mut data = self.data.write();
            let before = data.paused;
            if before != effective {
                data.paused = effective;
            }
            before
        };
        self.sync_foreground_pause();
        (before, flags)
    }

    fn after_gate_change(&self, before_paused: bool, flags: PauseFlags) {
        if before_paused != flags.paused() {
            self.network.wake();
        }
        self.change_tx.send_modify(|_| ());
        self.notify_pause_observer(flags);
    }

    fn notify_pause_observer(&self, flags: PauseFlags) {
        let observer = self.pause_observer.lock().clone();
        if let Some(observer) = observer {
            observer(flags);
        }
    }

    /// Refresh mirrored runtime state from the gate without mutating it (for
    /// example after the listener already applied a WTS transition on its own
    /// thread).
    pub(super) fn sync_gate_state(&self) {
        let (before, flags) = {
            let _pause = self.pause_lock.lock();
            self.sync_gate_state_locked()
        };
        self.after_gate_change(before, flags);
    }

    /// Apply one gate mutation atomically with the mirrored pause flag and
    /// foreground boundary, then wake observers.
    pub(super) fn mutate_gate(&self, mutate: impl FnOnce(&CollectionGate)) {
        let (before, flags) = {
            let _pause = self.pause_lock.lock();
            mutate(&self.gate);
            self.sync_gate_state_locked()
        };
        self.after_gate_change(before, flags);
    }

    /// Enter the internal stop pause before the first flush. Foreground is
    /// deliberately NOT synced here: a failed stop must leave the open
    /// foreground session untouched so the next retry can seal it normally.
    fn begin_stop_pause(&self) {
        let _pause = self.pause_lock.lock();
        self.gate.set_operation_paused(true);
        let effective = self.gate.is_paused();
        let mut data = self.data.write();
        if data.paused != effective {
            data.paused = effective;
        }
    }

    pub fn pause_flags(&self) -> PauseFlags {
        self.gate.flags()
    }

    pub fn set_pause_observer(&self, observer: PauseObserver) {
        *self.pause_observer.lock() = Some(Arc::clone(&observer));
        observer(self.gate.flags());
    }

    pub fn apply_session_event(&self, event: SessionEvent) -> Value {
        self.mutate_gate(|gate| {
            gate.apply_session_event(event);
        });
        self.status()
    }
    #[cfg(test)]
pub(super)     fn invoke_day_base_load_hook(&self, date: &str) {
        let hook = self.day_base_load_hook.lock().clone();
        if let Some(hook) = hook {
            hook(date);
        }
    }

    #[cfg(not(test))]
pub(super)     fn invoke_day_base_load_hook(&self, _date: &str) {}

pub(super)     fn load_day_base_outside_data_lock(
        &self,
        db: &Database,
        date: &str,
    ) -> Result<(crate::database::DayBase, bool), String> {
        self.invoke_day_base_load_hook(date);
        db.load_day_base_checked_status(date)
            .map(|read| (read.value, read.degraded))
    }

    /// Load any deferred persisted day bases while holding the database lock
    /// but never holding the data write lock across DB I/O. A rotation during
    /// the unlocked load changes the pending set; loop until it is stable.
pub(super)     fn ensure_day_bases_for_db(
        &self,
        db: &Database,
        sync_date: bool,
    ) -> Result<(), String> {
        self.ensure_day_bases_for_db_status(db, sync_date).map(|_| ())
    }

    /// Load any deferred persisted day bases while holding the database lock
    /// but never holding the data write lock across DB I/O. Returns whether
    /// any loaded base came from the local fallback because the primary failed.
pub(super)     fn ensure_day_bases_for_db_status(
        &self,
        db: &Database,
        sync_date: bool,
    ) -> Result<bool, String> {
        let mut degraded = false;
        loop {
            let needed = {
                let mut data = self.data.write();
                if sync_date {
                    data.sync_date_and_needed_bases()
                } else {
                    data.needed_day_bases()
                }
            };
            if needed.is_empty() {
                return Ok(degraded);
            }
            let mut loaded = Vec::with_capacity(needed.len());
            for date in needed {
                let (base, base_degraded) = self
                    .load_day_base_outside_data_lock(db, &date)
                    .map_err(|e| format!("读取 {date} 基础统计失败：{e}"))?;
                degraded |= base_degraded;
                loaded.push((date, base));
            }
            let mut data = self.data.write();
            for (date, base) in loaded {
                data.apply_loaded_day_base(&date, base);
            }
            if !data.needs_base() {
                return Ok(degraded);
            }
        }
    }
    /// Load deferred persisted day bases (for example after a local day
    /// rollback) without holding the data write lock across database reads.
    /// The compat API calls this before emitting absolute counts so it never
    /// serves counts that are missing their persisted base.
    pub fn ensure_day_bases(&self) -> Result<(), String> {
        self.ensure_day_bases_with_status().map(|_| ())
    }

    /// Like `ensure_day_bases`, also reporting whether a loaded base came from
    /// the local fallback (degraded data).
    pub fn ensure_day_bases_with_status(&self) -> Result<bool, String> {
        if !self.data.read().needs_base() {
            return Ok(false);
        }
        let db = self.db.lock();
        self.ensure_day_bases_for_db_status(&db, false)
    }
    pub fn flush(&self) -> Result<(), String> {
        let _operation = self.operation.lock();
        self.flush_locked()
    }

    /// Flush while the caller already holds the `operation` lock. Import paths
    /// use this so pausing, journaling, flushing and writing are one
    /// exclusive critical section.
    pub(super) fn flush_locked(&self) -> Result<(), String> {
        // Even a clean flush retries a degraded database connection so pending
        // backup/fallback sync work is not stranded while no new input arrives.
        self.db.lock().try_reconnect();
        // No-op saves must not rewrite the full day or invalidate caches.
        let data_dirty =
            self.data.read().has_pending_changes() || self.last_save_error.lock().is_some();
        let network_dirty = self.network.has_pending();
        if !data_dirty && !network_dirty {
            return Ok(());
        }
        let result: Result<(), String> = (|| {
            if data_dirty {
                let mut db = self.db.lock();
                let batch = loop {
                    self.ensure_day_bases_for_db(&db, true)?;
                    let mut data = self.data.write();
                    if let Some(batch) = data.prepare_flush_if_ready() {
                        break batch;
                    }
                };
                batch.persist(&mut db)?;
                drop(db);
                self.activity.lock().flush(&batch.activity)?;
                let changed_dates = batch.changed_dates();
                self.data.write().acknowledge_flush(&batch);
                let persist_revision = self.data.read().persist_revision();
                self.mark_persisted_days_changed(changed_dates, persist_revision);
            }
            self.network.flush()?;
            Ok(())
        })();
        match &result {
            Ok(()) => {
                *self.last_saved.lock() = Some(Local::now().to_rfc3339());
                *self.last_save_error.lock() = None;
                self.archive_after_save();
                self.change_tx.send_modify(|_| ());
            }
            Err(e) => {
                *self.last_save_error.lock() = Some(e.clone());
                // Notify so the UI can surface the error banner even when no
                // further input events arrive (e.g. while paused).
                self.change_tx.send_modify(|_| ());
            }
        };
        result
    }
    /// One old UTC day per successful save, with no idle archive timer. Archive
    /// failure must never replay an already committed activity delta.
pub(super)     fn archive_after_save(&self) {
        if !self.config.activity_archive.enabled {
            return;
        }
        let keep_days = self.config.activity_archive.keep_days.clamp(1, 36_500) as i64;
        let cutoff = Utc::now().timestamp().div_euclid(86_400) - keep_days;
        let result = self.activity.lock().archive_one_day(cutoff);
        let mut status = self.archive_status.lock();
        match result {
            Ok(Some(day)) => {
                *status = ArchiveStatus {
                    last_utc_day: Some(day.utc_day),
                    rows: day.rows,
                    compressed_bytes: day.compressed_bytes,
                    uncompressed_bytes: day.uncompressed_bytes,
                    error: None,
                };
            }
            Ok(None) => status.error = None,
            Err(error) => {
                if status.error.as_deref() != Some(&error) {
                    twarn!("runtime", "历史活动压缩归档失败（本次统计已保存）: {error}");
                }
                status.error = Some(error);
            }
        }
    }
    pub async fn stop(self: &Arc<Self>) -> Result<(), String> {
        self.begin_stop_pause();

        let rt = self.clone();
        let first = tokio::task::spawn_blocking(move || rt.flush())
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r);
        if let Err(e) = first {
            // The app keeps running after a failed save (the UI offers a
            // retry), so leave the save loop and foreground sampler alive and
            // retrying instead of silently going dead.
            self.restore_pause_after_failed_stop();
            return Err(e);
        }
        self.run_after_first_flush_hook();

        // Seal the foreground session before tearing down loops. A failure
        // here keeps the save loop, foreground sampler and open session alive
        // so the app remains recoverable and a later stop() retries the seal.
        if let Err(e) = self.foreground.finish() {
            self.restore_pause_after_failed_stop();
            return Err(format!("前台时长结算失败: {e}"));
        }

        // The live data is persisted; now tear down the save loop before the
        // final flush. Keep the foreground flag running until the final flush
        // succeeds so a failure leaves the sampler alive.
        let _ = self.shutdown.send(true);
        let timer = self.timer.lock().take();
        let had_save_loop = timer.is_some();
        if let Some(t) = timer {
            let _ = t.await;
        }
        let rt = self.clone();
        let second = tokio::task::spawn_blocking(move || rt.flush())
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r);

        match second {
            Ok(()) => {
                self.run_after_final_flush_hook();
                // Stop the foreground sampler and seal any session opened
                // during the final flush. Keep the flags until both finishes
                // succeed so a failure can restore the samplers.
                let fg_flag = self.fg_stop.lock().take();
                if let Some(flag) = &fg_flag {
                    flag.store(false, Ordering::Relaxed);
                }
                let fg_result = self.foreground.finish();
                let net_flag = self.network_stop.lock().take();
                if let Some(flag) = &net_flag {
                    flag.store(false, Ordering::Relaxed);
                }
                let net_result = self.network.finish();
                let mut errors = Vec::new();
                if let Err(e) = &fg_result {
                    errors.push(format!("前台时长结算失败: {e}"));
                }
                if let Err(e) = &net_result {
                    errors.push(format!("网络流量结算失败: {e}"));
                }
                if errors.is_empty() {
                    return Ok(());
                }
                // A finish failure must not leave capture half-dead: restore
                // the foreground flag and restart the network sampler (and
                // save loop) so a retry can flush the surviving tail rows.
                if let Some(flag) = fg_flag {
                    flag.store(true, Ordering::Relaxed);
                    *self.fg_stop.lock() = Some(flag);
                }
                if net_flag.is_some() {
                    let flag = self.network.spawn();
                    *self.network_stop.lock() = Some(flag);
                }
                self.recover_after_failed_finalize(had_save_loop);
                Err(errors.join("; "))
            }
            Err(e) => {
                // Leave no half-torn-down state: restore capture and restart
                // the save loop we stopped for the final flush so retries and
                // normal autosave continue while the app stays open.
                self.recover_after_failed_finalize(had_save_loop);
                Err(e)
            }
        }
    }
    /// Synchronous, idempotent finalization for exits that bypass
    /// [`Runtime::stop`] (OS shutdown/logoff emits `RunEvent::Exit` without
    /// `ExitRequested`). Every step is attempted; a failure in one never
    /// skips the others.
    pub fn finalize_on_exit(&self) -> Result<(), String> {
        let mut errors = Vec::new();
        if let Err(e) = self.flush() {
            errors.push(e);
        }
        if let Err(e) = self.foreground.finish() {
            errors.push(e);
        }
        if let Err(e) = self.network.finish() {
            errors.push(e);
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }
    /// Collector state the UI shows. Only fields something reads are built:
    /// the per-key day counts used to be cloned into every response, on every
    /// stats refresh, for no consumer.
    pub fn status(&self) -> Value {
        let paused = self.data.read().paused;
        let flags = self.gate.flags();
        json!({
            "paused": paused,
            "manual_paused": flags.manual,
            "session_paused": flags.session_paused(),
            "session_locked": flags.session_locked,
            "session_disconnected": flags.session_disconnected,
            "pause_reason": flags.reason(),
            "backend": self.config.database.backend,
            "listener": self.config.listener,
            "data_dir": self.data_dir.to_string_lossy(),
            "log_path": self.config.log.file,
            "last_saved": *self.last_saved.lock(),
            "save_error": *self.last_save_error.lock(),
            "save_interval_secs": self.config.save_interval_secs,
            "foreground_error": self.foreground.last_error(),
            "activity_archive": {
                "enabled": self.config.activity_archive.enabled,
                "keep_days": self.config.activity_archive.keep_days,
                "status": *self.archive_status.lock()
            }
        })
    }
    pub fn change_receiver(&self) -> watch::Receiver<()> {
        self.change_tx.subscribe()
    }
    pub fn set_paused(&self, paused: bool) -> Value {
        let _operation = self.operation.lock();
        self.mutate_gate(|gate| {
            gate.set_manual_paused(paused);
        });
        self.status()
    }
    /// Flip the manual pause source in a single critical section. The tray
    /// menu uses this to avoid a check-then-act race with the main window's
    /// pause button. Lock/session auto-pause is independent: clearing manual
    /// pause while locked keeps collection paused until unlock.
    pub fn toggle_paused(&self) -> Value {
        let _operation = self.operation.lock();
        self.mutate_gate(|gate| {
            let manual = gate.flags().manual;
            gate.set_manual_paused(!manual);
        });
        self.status()
    }
}

/// Block on changes when clean; arm one fixed deadline only while dirty.
pub(super) async fn save_loop(
    rt: Arc<Runtime>,
    interval: std::time::Duration,
    mut stop: watch::Receiver<bool>,
) {
    let mut changes = rt.change_receiver();
    loop {
        if *stop.borrow() {
            break;
        }
        if !rt.data.read().has_pending_changes()
            && rt.last_save_error.lock().is_none()
            && !rt.db.lock().needs_sync()
        {
            tokio::select! {
                result = changes.changed() => { if result.is_err() { break; } },
                _ = stop.changed() => break,
            }
            continue;
        }
        tokio::select! {
            _ = tokio::time::sleep(interval) => {},
            _ = stop.changed() => break,
        }
        let save = rt.clone();
        let result = tokio::task::spawn_blocking(move || save.flush()).await;
        handle_save_task_result(rt.as_ref(), result);
        let _ = changes.borrow_and_update();
    }
}

/// Report a panicked blocking save task instead of discarding its JoinError.
/// `flush()` records ordinary Err results itself; only a panic bypasses that.
pub(super) fn handle_save_task_result(
    rt: &Runtime,
    result: Result<Result<(), String>, tokio::task::JoinError>,
) {
    if let Err(join_error) = result {
        let message = format!("保存任务异常退出：{join_error}");
        terror!("runtime", "{}", message);
        *rt.last_save_error.lock() = Some(message);
        rt.change_tx.send_modify(|_| ());
    }
}
