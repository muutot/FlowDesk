use super::*;

#[derive(Clone, Debug, Default)]
pub(super) struct OpenSession {
    pub(super) app: String,
    pub(super) started: i64,
    /// Last tick at which input was seen (unix seconds). Used to seal idle rows
    /// at the real last-input instant instead of the wall clock.
    pub(super) last_active: i64,
}

/// Pure decision for a tick. Kept free of OS/DB calls so the state machine can
/// be unit tested on any platform.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Decision {
    /// Same app, keep the open row; advance idle bookkeeping.
    Continue,
    /// Seal the open row and open a fresh one for `app`.
    StartNew,
    /// Seal the open row and open nothing (idle / no foreground).
    SealOnly,
}

pub(super) fn decide(
    open: Option<&OpenSession>,
    app: Option<&str>,
    now: i64,
    idle_secs: i64,
) -> Decision {
    let Some(app) = app.filter(|a| !a.is_empty()) else {
        return if open.is_some() {
            Decision::SealOnly
        } else {
            Decision::Continue
        };
    };
    let Some(session) = open else {
        return if idle_secs >= IDLE_AFTER_SECS {
            // Do not open a row while already idle.
            Decision::Continue
        } else {
            Decision::StartNew
        };
    };
    if session.app != app {
        return Decision::StartNew;
    }
    if now.saturating_sub(session.started) >= ROLL_AFTER_SECS {
        return Decision::StartNew;
    }
    if idle_secs >= IDLE_AFTER_SECS {
        return Decision::SealOnly;
    }
    Decision::Continue
}

/// True when the idle grace has been crossed either at this event or since the
/// last recorded real-input instant. The 5s tick may miss the threshold when
/// input resumes (or focus switches) between two ticks, so compare
/// `last_active` with the current event's implied last-input instant too.
pub(super) fn idle_gap_exceeded(last_active: i64, last_input: i64, idle_secs: i64) -> bool {
    idle_secs >= IDLE_AFTER_SECS
        || last_input.saturating_sub(last_active) >= IDLE_AFTER_SECS
}

/// Cutoff for sealing when the next event arrives after a long gap: more than
/// `SLEEP_GAP_SECS` since the previous tick means the machine slept (or the
/// sampler stalled), so activity stopped at that previous tick rather than at
/// `now`. Shared by finish and import so an exit/import right after wake does
/// not count the sleep gap either.
pub(super) fn sleep_cutoff(prev_tick: Option<i64>, now: i64) -> i64 {
    match prev_tick {
        Some(p) if now.saturating_sub(p) > SLEEP_GAP_SECS => p,
        _ => now,
    }
}

/// A session sealed out of the in-memory state, ready to be committed to the
/// store after the state locks are released.
pub(super) struct PendingSeal {
    pub(super) app: String,
    pub(super) segments: Vec<(i64, i64)>,
}

/// Runtime sampler: owns the open session, the store, and the stop flag.
pub struct Sampler {
    pub(super) store: UsageStore,
    pub(super) open: Mutex<OpenSession>,
    /// Wall clock of the previous tick, for sleep-gap detection.
    pub(super) prev_tick: Mutex<Option<i64>>,
    /// Serializes state transitions and store writes so focus/tick/finish and
    /// imports cannot reorder or interleave while the state locks are released
    /// for database I/O.
    pub(super) write_lock: Mutex<()>,
    /// Last sampler write failure, surfaced in runtime status so background
    /// focus/tick/exit errors are not silently lost.
    pub(super) last_error: Mutex<Option<String>>,
    pub(super) running: Arc<AtomicBool>,
    /// Shared collector pause flag. While true, focus/tick events never
    /// accrue usage; the runtime syncs the exact pause/resume instants via
    /// `sync_pause_at`.
    pub(super) paused: Arc<dyn Fn() -> bool + Send + Sync>,
    /// App-ignore predicate from the unified collection gate. Ignored apps are
    /// treated like "no usable foreground": the open session is sealed and no
    /// new one opens while they hold the foreground.
    pub(super) ignored: Arc<dyn Fn(&str) -> bool + Send + Sync>,
    /// The project's existing real-time foreground tracker. Focus changes are
    /// delivered as WinEvent callbacks, so we never poll `GetForegroundWindow`
    /// a second time — we only read this cached label.
    pub(super) app_monitor: Arc<crate::app_monitor::AppMonitor>,
}

impl Sampler {
    /// Access the persisted usage/category store (report build + CRUD).
    pub fn store(&self) -> &UsageStore {
        &self.store
    }

    pub fn new(path: &Path, app_monitor: Arc<crate::app_monitor::AppMonitor>) -> Result<Arc<Self>, String> {
        Self::new_with_pause(path, app_monitor, Arc::new(|| false))
    }

    /// Construct a sampler that honours a shared collector pause predicate.
    /// The runtime passes its `MonitorData::paused` predicate so entering
    /// pause stops foreground usage collection together with input/network.
    pub fn new_with_pause(
        path: &Path,
        app_monitor: Arc<crate::app_monitor::AppMonitor>,
        paused: Arc<dyn Fn() -> bool + Send + Sync>,
    ) -> Result<Arc<Self>, String> {
        Self::new_with_policy(path, app_monitor, paused, Arc::new(|_| false))
    }

    /// Construct a sampler bound to both the global pause predicate and the
    /// per-app ignore predicate of the shared collection gate.
    pub fn new_with_policy(
        path: &Path,
        app_monitor: Arc<crate::app_monitor::AppMonitor>,
        paused: Arc<dyn Fn() -> bool + Send + Sync>,
        ignored: Arc<dyn Fn(&str) -> bool + Send + Sync>,
    ) -> Result<Arc<Self>, String> {
        Ok(Arc::new(Self {
            store: UsageStore::open(path)?,
            open: Mutex::new(OpenSession::default()),
            prev_tick: Mutex::new(None),
            write_lock: Mutex::new(()),
            last_error: Mutex::new(None),
            running: Arc::new(AtomicBool::new(false)),
            paused,
            ignored,
            app_monitor,
        }))
    }

pub(super)     fn track_result<T>(&self, result: Result<T, String>, action: &str) -> Result<T, String> {
        if let Err(error) = &result {
            let message = format!("{action}失败：{error}");
            crate::twarn!("foreground", "{}", message);
            *self.last_error.lock() = Some(message);
        }
        result
    }

    pub fn last_error(&self) -> Option<String> {
        self.last_error.lock().clone()
    }

    /// Record the currently open session for assertions without sealing it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn open_session_for_test(&self) -> Option<(String, i64)> {
        let open = self.open.lock();
        if open.app.is_empty() {
            None
        } else {
            Some((open.app.clone(), open.started))
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn block_writes_for_test(&self) {
        self.store
            .conn
            .lock()
            .execute_batch("PRAGMA query_only=ON")
            .unwrap();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn unblock_writes_for_test(&self) {
        self.store
            .conn
            .lock()
            .execute_batch("PRAGMA query_only=OFF")
            .unwrap();
    }

    /// Ignore placeholder labels: the OS adapter returns `None` on failure,
    /// so a cached `unknown` must not create a bogus usage row.
pub(super)     fn usable(app: &str) -> Option<&str> {
        if app.is_empty() || app == "unknown" {
            None
        } else {
            Some(app)
        }
    }

    /// Apply both placeholder filtering and the shared app-ignore policy.
    /// Returns `None` for ignored apps so they accrue no foreground time.
    pub(super) fn sampled_app<'a>(&self, app: &'a str) -> Option<&'a str> {
        Self::usable(app).filter(|name| !(self.ignored)(name))
    }

    /// Snapshot the segments that sealing `snapshot` at `seal_at` would add.
    /// Pure state computation; the caller releases the state locks before
    /// committing the returned segments to SQLite.
pub(super)     fn pending_seal(snapshot: &OpenSession, seal_at: i64) -> Option<PendingSeal> {
        if snapshot.app.is_empty() {
            return None;
        }
        // A wall-clock rollback can make `seal_at < started`; keep the
        // already accumulated time instead of dropping the whole session.
        let effective_seal = seal_at.max(snapshot.started);
        Some(PendingSeal {
            app: snapshot.app.clone(),
            segments: split_session_segments(snapshot.started, effective_seal),
        })
    }

pub(super)     fn write_pending_seal(&self, pending: &PendingSeal) -> Result<(), String> {
        self.store.add_segments_at(&pending.app, &pending.segments)
    }

    /// Restore the pre-transition state after a failed store write so the next
    /// event/tick retries sealing the same session instead of losing its time.
pub(super)     fn restore_after_failed_seal(&self, open: OpenSession, prev_tick: Option<i64>) {
        let mut open_guard = self.open.lock();
        let mut prev_guard = self.prev_tick.lock();
        *open_guard = open;
        *prev_guard = prev_tick;
    }

    /// Seal any open session at `now` and leave the sampler idle. Must be
    /// called with `write_lock` held.
    fn pause_locked(&self, now: i64) -> Result<(), String> {
        let (previous_open, previous_prev_tick, pending) = {
            let mut open = self.open.lock();
            let mut prev_tick = self.prev_tick.lock();
            let previous_open = open.clone();
            let previous_prev_tick = *prev_tick;
            let pending = Self::pending_seal(&previous_open, now);
            *open = OpenSession::default();
            *prev_tick = None;
            (previous_open, previous_prev_tick, pending)
        };
        if let Some(pending) = pending {
            if let Err(error) = self.write_pending_seal(&pending) {
                self.restore_after_failed_seal(previous_open, previous_prev_tick);
                return Err(error);
            }
        }
        Ok(())
    }

    /// Open the current app at the resume instant when the sampler is idle
    /// after a pause, without backfilling the paused interval. Must be called
    /// with `write_lock` held.
    fn resume_locked(&self, now: i64) {
        let (open_empty, prev_none) = {
            let open = self.open.lock();
            let prev_tick = self.prev_tick.lock();
            (open.app.is_empty(), prev_tick.is_none())
        };
        if !open_empty || !prev_none {
            return;
        }
        let cached = self.app_monitor.current_app();
        let new_app = self.sampled_app(&cached).map(|s| s.to_string());
        let idle = idle_seconds();
        let session = Self::reopened_session(new_app.as_deref(), now, idle);
        if session.app.is_empty() {
            return;
        }
        let mut open = self.open.lock();
        let mut prev_tick = self.prev_tick.lock();
        if !open.app.is_empty() || prev_tick.is_some() {
            return;
        }
        *open = session;
        *prev_tick = Some(now);
    }

    /// Synchronize sampler state with the shared pause flag at `now`. Entering
    /// pause seals the open session at the pause instant; leaving pause opens
    /// the current app at the resume instant without backfilling the paused
    /// interval. Idempotent, so the runtime may call it on every pause change.
    pub fn sync_pause_at(&self, now: i64) -> Result<(), String> {
        let result = self.sync_pause_at_inner(now);
        self.track_result(result, "暂停状态同步")
    }

pub(super)     fn sync_pause_at_inner(&self, now: i64) -> Result<(), String> {
        let _write = self.write_lock.lock();
        if (self.paused)() {
            return self.pause_locked(now);
        }
        // The ignore list may have changed while a session for the now-ignored
        // app was open: seal it at the policy-change instant before resuming
        // (resume_locked will not reopen an ignored current app).
        let open_ignored = {
            let open = self.open.lock();
            !open.app.is_empty() && (self.ignored)(&open.app)
        };
        if open_ignored {
            self.pause_locked(now)?;
        }
        self.resume_locked(now);
        Ok(())
    }

pub(super)     fn reopened_session(new_app: Option<&str>, open_at: i64, idle_secs: i64) -> OpenSession {
        match new_app {
            Some(name) if idle_secs < IDLE_AFTER_SECS => OpenSession {
                app: name.to_string(),
                started: open_at,
                last_active: open_at,
            },
            _ => OpenSession::default(),
        }
    }

    /// Called from the foreground WinEvent subscription: the focused app just
    /// changed, so end the old session and start the new one immediately.
    /// `idle_secs` is injected for testability; the callback passes the real value.
    pub fn on_focus_change(&self, app: Arc<str>, idle_secs: i64, now: i64) -> Result<(), String> {
        let result = self.on_focus_change_inner(app, idle_secs, now);
        self.track_result(result, "焦点切换写入")
    }

pub(super)     fn on_focus_change_inner(
        &self,
        app: Arc<str>,
        idle_secs: i64,
        now: i64,
    ) -> Result<(), String> {
        let _write = self.write_lock.lock();
        if (self.paused)() {
            // Never open or update a session while paused. If the runtime did
            // not sync at the exact pause instant, close the previous session
            // at this event boundary rather than leaking paused time.
            return self.pause_locked(now);
        }
        let new_app = self.sampled_app(&app).map(|s| s.to_string());
        let (previous_open, previous_prev_tick, pending) = {
            let mut open = self.open.lock();
            let mut prev_tick = self.prev_tick.lock();
            let previous_open = open.clone();
            let previous_prev_tick = *prev_tick;
            // Sleep/suspend detection MUST run before the same-app shortcut. A
            // focus event right after wake commonly targets the same app the user
            // was in before sleeping; if it took the shortcut, the open session
            // would never be sealed at the pre-sleep tick and the whole gap would
            // be counted (see probe_same_app_focus_after_sleep...).
            let slept = prev_tick
                .map(|p| now.saturating_sub(p) > SLEEP_GAP_SECS)
                .unwrap_or(false);
            if slept {
                let seal_at = prev_tick.unwrap_or(now);
                let pending = Self::pending_seal(&previous_open, seal_at);
                // Reopen the now-focused app immediately: waiting for the next
                // 5s tick would silently drop up to POLL_SECS of its usage.
                *open = Self::reopened_session(new_app.as_deref(), now, idle_secs);
                *prev_tick = Some(now);
                (previous_open, previous_prev_tick, pending)
            } else {
                let snapshot = previous_open.clone();
                let last_input = now.saturating_sub(idle_secs.max(0));
                if !snapshot.app.is_empty()
                    && idle_gap_exceeded(snapshot.last_active, last_input, idle_secs)
                {
                    // The idle threshold was crossed between ticks: end the
                    // session at the real last-input instant and discard the idle
                    // tail instead of sealing it at this event's clock. Reopen
                    // only while the idle grace has not expired.
                    let pending = Self::pending_seal(&snapshot, snapshot.last_active);
                    *open = Self::reopened_session(new_app.as_deref(), now, idle_secs);
                    *prev_tick = Some(now);
                    (previous_open, previous_prev_tick, pending)
                } else {
                    // A focus switch between windows of the same process is not a session
                    // boundary for a per-app metric — just refresh the activity stamp, but
                    // never extend an idle session (that would re-open closed time). The
                    // stamp is the real last-input instant, not this callback's clock.
                    if new_app.as_deref() == Some(snapshot.app.as_str())
                        && !snapshot.app.is_empty()
                    {
                        if idle_secs < IDLE_AFTER_SECS {
                            open.last_active = last_input.max(snapshot.started);
                        }
                        *prev_tick = Some(now);
                        return Ok(());
                    }
                    let pending = Self::pending_seal(&snapshot, now);
                    *open = Self::reopened_session(new_app.as_deref(), now, idle_secs);
                    *prev_tick = Some(now);
                    (previous_open, previous_prev_tick, pending)
                }
            }
        };
        if let Some(pending) = pending {
            if let Err(error) = self.write_pending_seal(&pending) {
                self.restore_after_failed_seal(previous_open, previous_prev_tick);
                return Err(error);
            }
        }
        Ok(())
    }

    /// Periodic tick for time-based boundaries only: sleep gap, idle close and
    /// 30s rollover. Focus switches are handled immediately by `on_focus_change`,
    /// so this reads the cached app (passed in by `spawn`) rather than polling
    /// the OS. `app`/`idle_secs` are injected for testability.
    pub fn tick(&self, app: Option<&str>, idle_secs: i64, now: i64) -> Result<(), String> {
        let result = self.tick_inner(app, idle_secs, now);
        self.track_result(result, "定时采样写入")
    }

pub(super)     fn tick_inner(&self, app: Option<&str>, idle_secs: i64, now: i64) -> Result<(), String> {
        let _write = self.write_lock.lock();
        if (self.paused)() {
            return self.pause_locked(now);
        }
        // Filter placeholders and ignored apps once, up front, so the sleep
        // path below can reopen the now-focused app immediately too.
        let app = app.and_then(|name| self.sampled_app(name));
        let (previous_open, previous_prev_tick, pending) = {
            let mut open = self.open.lock();
            let mut prev_tick = self.prev_tick.lock();
            let previous_open = open.clone();
            let previous_prev_tick = *prev_tick;
            let has_open = !previous_open.app.is_empty();

            // Sleep/suspend: seal at the PREVIOUS tick, not the post-wake clock.
            let slept = prev_tick
                .map(|p| now.saturating_sub(p) > SLEEP_GAP_SECS)
                .unwrap_or(false);
            if slept {
                let seal_at = prev_tick.unwrap_or(previous_open.started);
                let pending = Self::pending_seal(&previous_open, seal_at);
                *open = Self::reopened_session(app, now, idle_secs);
                *prev_tick = Some(now);
                (previous_open, previous_prev_tick, pending)
            } else {
                *prev_tick = Some(now);
                match decide(
                    if has_open { Some(&previous_open) } else { None },
                    app,
                    now,
                    idle_secs,
                ) {
                    Decision::Continue => {
                        if idle_secs < IDLE_AFTER_SECS {
                            // Record the real last-input instant so an idle threshold
                            // later seals at the true boundary instead of this tick.
                            open.last_active = now
                                .saturating_sub(idle_secs.max(0))
                                .max(previous_open.started);
                        }
                        return Ok(());
                    }
                    Decision::SealOnly | Decision::StartNew => {
                        // Idle time is an uncommitted tail: seal at the real last
                        // input instant and reopen that tail there while the idle
                        // grace has not expired. At/after the threshold the tail is
                        // discarded and no new session is opened.
                        let last_input = now
                            .saturating_sub(idle_secs.max(0))
                            .max(previous_open.started);
                        let dropped_idle = has_open
                            && idle_gap_exceeded(previous_open.last_active, last_input, idle_secs);
                        let (seal_at, open_at) = if dropped_idle {
                            // The idle threshold was crossed between ticks: seal at
                            // the last real input and discard the idle tail.
                            (previous_open.last_active, last_input)
                        } else if has_open && idle_secs > 0 {
                            // Only an existing open session may backdate its
                            // uncommitted idle tail; a fresh session (startup seed,
                            // import reset or idle close) starts at this tick.
                            (last_input, last_input)
                        } else {
                            (now, now)
                        };
                        let reopen = if decide(None, app, now, idle_secs) == Decision::StartNew {
                            app
                        } else {
                            None
                        };
                        let pending = Self::pending_seal(&previous_open, seal_at);
                        *open = Self::reopened_session(reopen, open_at, idle_secs);
                        (previous_open, previous_prev_tick, pending)
                    }
                }
            }
        };
        if let Some(pending) = pending {
            if let Err(error) = self.write_pending_seal(&pending) {
                self.restore_after_failed_seal(previous_open, previous_prev_tick);
                return Err(error);
            }
        }
        Ok(())
    }

    /// Seal the still-open row on shutdown so the last segment is not lost.
    pub fn finish(&self) -> Result<(), String> {
        self.finish_at(now_secs())
    }

    /// `finish` with an injected clock, for deterministic tests.
    pub fn finish_at(&self, now: i64) -> Result<(), String> {
        let result = self.finish_at_inner(now);
        self.track_result(result, "前台时长结算")
    }

pub(super)     fn finish_at_inner(&self, now: i64) -> Result<(), String> {
        let _write = self.write_lock.lock();
        let (previous_open, previous_prev_tick, pending) = {
            let mut open = self.open.lock();
            let mut prev_tick = self.prev_tick.lock();
            let previous_open = open.clone();
            let previous_prev_tick = *prev_tick;
            let seal_at = sleep_cutoff(previous_prev_tick, now);
            let pending = Self::pending_seal(&previous_open, seal_at);
            *open = OpenSession::default();
            *prev_tick = None;
            (previous_open, previous_prev_tick, pending)
        };
        if let Some(pending) = pending {
            if let Err(error) = self.write_pending_seal(&pending) {
                self.restore_after_failed_seal(previous_open, previous_prev_tick);
                return Err(error);
            }
        }
        Ok(())
    }

    /// Subscribe to real-time focus changes and spawn the low-frequency timer
    /// for time-based boundaries. Stops on the returned flag.
    pub fn spawn(self: &Arc<Self>) -> Arc<AtomicBool> {
        let flag = self.running.clone();
        flag.store(true, Ordering::Relaxed);
        // Focus changes arrive immediately via the existing WinEvent hook's
        // serial worker. The callback seals/open sessions using the event's own
        // timestamp; database writes happen under the write serialization lock
        // without holding the open/prev_tick state locks.
        let focus_sampler = self.clone();
        let focus_running = flag.clone();
        self.app_monitor
            .subscribe(Arc::new(move |app: Arc<str>, at: i64, idle: i64| {
                if !focus_running.load(Ordering::Relaxed) {
                    return;
                }
                if let Err(_error) = focus_sampler.on_focus_change(app, idle, at) {
                    // Recorded in `last_error` and logged by `track_result`; keep
                    // the focus callback alive for future changes.
                }
            }));

        // The timer only handles boundaries that have no event: idle close,
        // 30s rollover, sleep gap. It reads the cached app — no OS polling.
        let sampler = self.clone();
        std::thread::spawn(move || {
            while sampler.running.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_secs(POLL_SECS));
                if !sampler.running.load(Ordering::Relaxed) {
                    break;
                }
                let cached = sampler.app_monitor.current_app();
                let idle = idle_seconds();
                if let Err(_error) = sampler.tick(Some(cached.as_ref()), idle, now_secs()) {
                    // Keep sampling; a single DB hiccup must not kill the loop.
                    // The error is recorded in `last_error` and logged.
                }
            }
            if let Err(_error) = sampler.finish() {
                // The final seal error is tracked in `last_error` and logged
                // by `finish_at`.
            }
        });
        flag
    }

    pub fn report(&self, start: &str, end: &str) -> Result<Vec<UsageRow>, String> {
        self.store.report(start, end)
    }
    pub fn report_by_category(&self, start: &str, end: &str) -> Result<Vec<CategoryRow>, String> {
        self.store.report_by_category(start, end)
    }
    pub fn report_by_date(&self, start: &str, end: &str) -> Result<Vec<DayUsage>, String> {
        self.store.report_by_date(start, end)
    }
    pub fn report_by_hour(&self, date: &str) -> Result<Vec<HourBucket>, String> {
        self.store.report_by_hour(date)
    }
    pub fn snapshot(&self) -> Result<Vec<UsageBackupRow>, String> {
        self.store.snapshot()
    }
    /// Every process basename seen in stored foreground usage, used by the
    /// privacy ignore-list picker. Ignoring an app never deletes its history.
    pub fn observed_apps(&self) -> Result<Vec<String>, String> {
        self.store.observed_apps()
    }
    /// Restore foreground usage with an import fence: seal the currently open
    /// session at the import boundary (so its pre-import seconds are kept for
    /// Merge and replaced by Overwrite when the date is in the backup), then
    /// reset the sampler state before writing backup rows. The dedicated write
    /// lock serializes the whole operation against focus/tick/finish callbacks
    /// so none of them can seal the old session into freshly restored data;
    /// the open/prev_tick state locks are released before store I/O.
    pub fn import_at(
        &self,
        rows: &[UsageBackupRow],
        mode: crate::database::ImportMode,
        now: i64,
    ) -> Result<(), String> {
        // Validate the backup before touching the open session: a rejected
        // import must leave the current session open and unsealed.
        UsageStore::validate_backup_rows(rows, mode)?;
        let _write = self.write_lock.lock();
        let (previous_open, previous_prev_tick, pending) = {
            let mut open = self.open.lock();
            let mut prev_tick = self.prev_tick.lock();
            let previous_open = open.clone();
            let previous_prev_tick = *prev_tick;
            let seal_at = sleep_cutoff(previous_prev_tick, now);
            let pending = Self::pending_seal(&previous_open, seal_at);
            *open = OpenSession::default();
            *prev_tick = None;
            (previous_open, previous_prev_tick, pending)
        };
        if let Some(pending) = pending {
            if let Err(error) = self.write_pending_seal(&pending) {
                self.restore_after_failed_seal(previous_open, previous_prev_tick);
                return Err(error);
            }
        }
        match mode {
            crate::database::ImportMode::Merge => self.store.merge_import(rows),
            crate::database::ImportMode::Overwrite => self.store.replace_import(rows),
        }
    }
    pub fn import_backup(
        &self,
        rows: &[UsageBackupRow],
        mode: crate::database::ImportMode,
    ) -> Result<(), String> {
        self.import_at(rows, mode, now_secs())
    }
    pub fn snapshot_hourly(&self) -> Result<Vec<HourlyBackupRow>, String> {
        self.store.snapshot_hourly()
    }

    /// Restore the 24-hour buckets with an import fence like daily rows.
    pub fn replace_hourly(&self, rows: &[HourlyBackupRow]) -> Result<(), String> {
        UsageStore::validate_hourly_rows(rows)?;
        let _write = self.write_lock.lock();
        self.store.replace_hourly(rows)
    }

    /// Merge one app identity into another, including all historical buckets.
    pub fn merge_app(&self, from: &str, to: &str) -> Result<(), String> {
        self.store.merge_app_time(from, to)
    }
}
