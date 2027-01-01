use super::*;
use chrono::NaiveDate;

pub type NetworkBudgetObserver = Arc<dyn Fn(NetworkBudgetEvent) + Send + Sync>;

pub(super) struct Inner {
    pub(super) engine: TrafficEngine,
    pub(super) selection: SelectionMode,
    pub(super) interfaces: Vec<NetworkInterface>,
    pub(super) enabled: bool,
    pub(super) sampling: bool,
    pub(super) finished: bool,
    pub(super) was_paused: bool,
    pub(super) live: NetworkLive,
    pub(super) last_flush_mono_ms: u64,
    pub(super) budget: NetworkBudgetSettings,
    pub(super) budget_alerts: BudgetAlertState,
}

/// Owns the daily traffic store, the adapter selection and the low-frequency
/// sampler thread. Cloned as `Arc` inside `Runtime`.
pub struct NetworkMonitor {
    pub(super) store: Arc<NetworkStore>,
    pub(super) settings_path: PathBuf,
    pub(super) started: Instant,
    pub(super) inner: Mutex<Inner>,
    pub(super) live_tx: watch::Sender<NetworkLive>,
    pub(super) paused: Arc<dyn Fn() -> bool + Send + Sync>,
    pub(super) running: Arc<AtomicBool>,
    pub(super) wake_flag: AtomicBool,
    pub(super) wake_lock: Mutex<()>,
    pub(super) wake_cv: Condvar,
    pub(super) finish_lock: Mutex<()>,
    pub(super) budget_observer: Mutex<Option<NetworkBudgetObserver>>,
}

fn same_live_state(current: &NetworkLive, next: &NetworkLive) -> bool {
    current.up_bytes_per_sec == next.up_bytes_per_sec
        && current.down_bytes_per_sec == next.down_bytes_per_sec
        && current.today_date == next.today_date
        && current.today_up_bytes == next.today_up_bytes
        && current.today_down_bytes == next.today_down_bytes
        && current.paused == next.paused
        && current.enabled == next.enabled
        && current.sampling == next.sampling
        && current.error == next.error
}

impl NetworkMonitor {
    pub fn new(
        store_path: &Path,
        settings_path: &Path,
        enabled: bool,
        paused: Arc<dyn Fn() -> bool + Send + Sync>,
    ) -> Result<Arc<Self>, String> {
        let store = Arc::new(NetworkStore::open(store_path)?);
        let today_date = local_today();
        let loaded = store.day(&today_date)?.unwrap_or(DailyTraffic {
            date: today_date.clone(),
            up_bytes: 0,
            down_bytes: 0,
        });
        let stored_settings = load_settings(settings_path);
        let selection =
            SelectionMode::parse(&stored_settings.selection.mode, stored_settings.selection.adapter.as_deref())
                .unwrap_or(SelectionMode::Auto);
        let live = NetworkLive {
            today_date: today_date.clone(),
            today_up_bytes: loaded.up_bytes,
            today_down_bytes: loaded.down_bytes,
            paused: paused(),
            enabled,
            ..Default::default()
        };
        let (live_tx, _) = watch::channel(live.clone());
        let inner = Inner {
            engine: TrafficEngine::new(loaded),
            selection,
            interfaces: Vec::new(),
            enabled,
            sampling: false,
            finished: false,
            was_paused: false,
            live,
            last_flush_mono_ms: 0,
            budget: stored_settings.budget,
            budget_alerts: stored_settings.budget_alerts,
        };
        Ok(Arc::new(Self {
            store,
            settings_path: settings_path.to_path_buf(),
            started: Instant::now(),
            inner: Mutex::new(inner),
            live_tx,
            paused,
            running: Arc::new(AtomicBool::new(false)),
            wake_flag: AtomicBool::new(false),
            wake_lock: Mutex::new(()),
            wake_cv: Condvar::new(),
            finish_lock: Mutex::new(()),
            budget_observer: Mutex::new(None),
        }))
    }

pub(super)     fn mono_ms(&self) -> u64 {
        self.started.elapsed().as_millis().min(u64::MAX as u128) as u64
    }

    pub fn enabled(&self) -> bool {
        self.inner.lock().enabled
    }

    /// True when in-memory totals have unflushed changes.
    pub fn has_pending(&self) -> bool {
        self.inner.lock().engine.is_dirty()
    }

    /// Test hook: make the SQLite store reject writes like a read-only file.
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

    /// Test hook: consume and report whether a sampler wake was requested.
    #[cfg(any(test, feature = "test-support"))]
    pub fn take_wake_for_test(&self) -> bool {
        self.wake_flag.swap(false, Ordering::AcqRel)
    }

    /// Test hook: add unflushed traffic to today's engine row without
    /// touching the OS interface counters.
    #[cfg(any(test, feature = "test-support"))]
    pub fn add_pending_for_test(&self, up_bytes: u64, down_bytes: u64) {
        let mut inner = self.inner.lock();
        if inner.engine.today.date.is_empty() {
            inner.engine.today.date = local_today();
        }
        inner.engine.today.up_bytes = inner.engine.today.up_bytes.saturating_add(up_bytes);
        inner.engine.today.down_bytes = inner
            .engine
            .today
            .down_bytes
            .saturating_add(down_bytes);
        inner.engine.dirty = true;
        inner.live.today_date = inner.engine.today.date.clone();
        inner.live.today_up_bytes = inner.engine.today.up_bytes;
        inner.live.today_down_bytes = inner.engine.today.down_bytes;
        self.publish_live(inner.live.clone());
    }

    pub fn selection(&self) -> NetworkSelection {
        self.inner.lock().selection.to_selection()
    }

    pub fn subscribe_live(&self) -> watch::Receiver<NetworkLive> {
        self.live_tx.subscribe()
    }

    /// Refresh the watch value without waking subscribers when only `at_ms`
    /// changed; idle ticks keep identical rates, totals and status flags.
    pub(super) fn publish_live(&self, live: NetworkLive) {
        self.live_tx.send_if_modified(|current| {
            let changed = !same_live_state(current, &live);
            *current = live;
            changed
        });
    }

    /// Test hook: publish a live snapshot exactly like a sampler tick does.
    #[cfg(any(test, feature = "test-support"))]
    pub fn publish_live_for_test(&self, live: NetworkLive) {
        self.publish_live(live);
    }

    pub fn live(&self) -> NetworkLive {
        self.inner.lock().live.clone()
    }

    fn local_budget_date() -> Result<NaiveDate, String> {
        NaiveDate::parse_from_str(&local_today(), "%Y-%m-%d")
            .map_err(|err| format!("本地日期无效：{err}"))
    }

    fn notify_budget_event(&self, event: NetworkBudgetEvent) {
        let observer = self.budget_observer.lock().clone();
        if let Some(observer) = observer {
            observer(event);
        }
    }

    /// Register the desktop observer (tray progress + optional toast) and
    /// immediately publish the current status with no pending alerts so the
    /// tray reflects a persisted budget right after startup. The observer is
    /// invoked outside the monitor lock.
    pub fn set_budget_observer(&self, observer: NetworkBudgetObserver) {
        *self.budget_observer.lock() = Some(observer);
        if let Ok(status) = self.budget_status() {
            self.notify_budget_event(NetworkBudgetEvent {
                status,
                alerts: Vec::new(),
            });
        }
    }

    pub fn budget_settings(&self) -> NetworkBudgetSettings {
        self.inner.lock().budget.clone()
    }

    fn budget_status_locked(&self, inner: &Inner) -> Result<NetworkBudgetStatus, String> {
        let map = self.merged_days_locked(inner)?;
        let today = Self::local_budget_date()?;
        Ok(budget_status(
            &inner.budget,
            &inner.budget_alerts,
            &map,
            today,
        ))
    }

    /// Current billing-cycle status including unflushed traffic, without
    /// changing the persisted triggered-threshold state.
    pub fn budget_status(&self) -> Result<NetworkBudgetStatus, String> {
        let inner = self.inner.lock();
        self.budget_status_locked(&inner)
    }

    /// Persist a new monthly budget configuration. A changed configuration
    /// clears the persisted threshold history so the new budget can report
    /// its own 80%/100%/forecast thresholds once per cycle. Failed saves
    /// leave the in-memory configuration and file unchanged.
    pub fn set_budget(
        &self,
        settings: NetworkBudgetSettings,
    ) -> Result<NetworkBudgetStatus, String> {
        let next = settings.validate()?;
        let mut inner = self.inner.lock();
        let map = self.merged_days_locked(&inner)?;
        let today = Self::local_budget_date()?;
        let changed = inner.budget != next;
        let alerts = if changed {
            BudgetAlertState::default()
        } else {
            inner.budget_alerts.clone()
        };
        let persisted = NetworkSettings {
            selection: inner.selection.to_selection(),
            budget: next.clone(),
            budget_alerts: alerts.clone(),
        };
        save_settings(&self.settings_path, &persisted)?;
        let status = budget_status(&next, &alerts, &map, today);
        inner.budget = next;
        inner.budget_alerts = alerts;
        drop(inner);
        self.notify_budget_event(NetworkBudgetEvent {
            status: status.clone(),
            alerts: Vec::new(),
        });
        Ok(status)
    }

    /// Clear the current cycle's triggered thresholds so each threshold can
    /// fire once again in this cycle. Other cycles' history is kept.
    pub fn reset_budget_alerts(&self) -> Result<NetworkBudgetStatus, String> {
        let mut inner = self.inner.lock();
        let map = self.merged_days_locked(&inner)?;
        let today = Self::local_budget_date()?;
        let cycle_start = budget_cycle_bounds(inner.budget.cycle_start_day, today)
            .0
            .format("%Y-%m-%d")
            .to_string();
        let mut alerts = inner.budget_alerts.clone();
        alerts.reset_cycle(&cycle_start);
        let persisted = NetworkSettings {
            selection: inner.selection.to_selection(),
            budget: inner.budget.clone(),
            budget_alerts: alerts.clone(),
        };
        save_settings(&self.settings_path, &persisted)?;
        let status = budget_status(&inner.budget, &alerts, &map, today);
        inner.budget_alerts = alerts;
        drop(inner);
        self.notify_budget_event(NetworkBudgetEvent {
            status: status.clone(),
            alerts: Vec::new(),
        });
        Ok(status)
    }

    /// Evaluate thresholds for a stored-traffic update. Called only from a
    /// successful, unpaused sampler tick with new traffic; the returned event
    /// is delivered by the caller after releasing the inner lock.
    fn evaluate_budget_locked(
        &self,
        inner: &mut Inner,
        today: NaiveDate,
    ) -> (Option<NetworkBudgetEvent>, Option<String>) {
        let map = match self.merged_days_locked(inner) {
            Ok(map) => map,
            Err(err) => {
                return (
                    None,
                    Some(format!("读取月度预算流量数据失败：{err}")),
                )
            }
        };
        let evaluation = evaluate_budget(&inner.budget, &mut inner.budget_alerts, &map, today);
        let mut save_error = None;
        if evaluation.state_changed {
            let persisted = NetworkSettings {
                selection: inner.selection.to_selection(),
                budget: inner.budget.clone(),
                budget_alerts: inner.budget_alerts.clone(),
            };
            if let Err(err) = save_settings(&self.settings_path, &persisted) {
                save_error = Some(format!("保存月度预算提醒状态失败：{err}"));
            }
        }
        let event = if evaluation.alerts.is_empty() {
            None
        } else {
            Some(NetworkBudgetEvent {
                status: evaluation.status,
                alerts: evaluation.alerts,
            })
        };
        (event, save_error)
    }

    /// Test hook: run threshold evaluation for an explicit local date and
    /// return the alerts that would be delivered. Uses real stores/settings.
    #[cfg(any(test, feature = "test-support"))]
    pub fn evaluate_budget_for_test(&self, day: &str) -> Result<Vec<NetworkBudgetAlert>, String> {
        let today = NaiveDate::parse_from_str(day, "%Y-%m-%d")
            .map_err(|err| format!("无效日期：{err}"))?;
        let mut inner = self.inner.lock();
        let (event, save_error) = self.evaluate_budget_locked(&mut inner, today);
        let alerts = event
            .as_ref()
            .map(|event| event.alerts.clone())
            .unwrap_or_default();
        drop(inner);
        if let Some(event) = event {
            self.notify_budget_event(event);
        }
        if let Some(err) = save_error {
            return Err(err);
        }
        Ok(alerts)
    }

    /// Restore the network settings module of a full archive. Selection is
    /// always applied; budgets from newer archives are applied in the same
    /// settings write (clearing alert history when they change). Older
    /// archives without a budget keep the local budget untouched.
    pub fn apply_archive_settings(
        &self,
        selection: &NetworkSelection,
        budget: Option<&NetworkBudgetSettings>,
    ) -> Result<(), String> {
        let mode = SelectionMode::parse(&selection.mode, selection.adapter.as_deref())?;
        let normalized_selection = mode.to_selection();
        let validated_budget = match budget {
            Some(budget) => Some(budget.clone().validate()?),
            None => None,
        };
        let mut inner = self.inner.lock();
        let map = self.merged_days_locked(&inner)?;
        let today = Self::local_budget_date()?;
        let mut next_budget = inner.budget.clone();
        let mut next_alerts = inner.budget_alerts.clone();
        if let Some(budget) = &validated_budget {
            if next_budget != *budget {
                next_budget = budget.clone();
                next_alerts.clear();
            }
        }
        let persisted = NetworkSettings {
            selection: normalized_selection.clone(),
            budget: next_budget.clone(),
            budget_alerts: next_alerts.clone(),
        };
        save_settings(&self.settings_path, &persisted)?;
        let selection_changed = inner.selection != mode;
        inner.selection = mode.clone();
        inner.budget = next_budget;
        inner.budget_alerts = next_alerts;
        if selection_changed {
            if matches!(mode, SelectionMode::Auto) {
                inner.engine.reset_auto();
            }
            inner.live.up_bytes_per_sec = 0;
            inner.live.down_bytes_per_sec = 0;
            self.publish_live(inner.live.clone());
        }
        let status = if inner.budget.enabled {
            Some(budget_status(
                &inner.budget,
                &inner.budget_alerts,
                &map,
                today,
            ))
        } else {
            None
        };
        drop(inner);
        if selection_changed {
            self.wake();
        }
        if let Some(status) = status {
            self.notify_budget_event(NetworkBudgetEvent {
                status,
                alerts: Vec::new(),
            });
        }
        Ok(())
    }

    /// Wake the sampler so a changed selection, pause state or subscriber is
    /// picked up without waiting for the current sleep to expire.
    pub fn wake(&self) {
        self.wake_flag.store(true, Ordering::Release);
        let _guard = self.wake_lock.lock();
        self.wake_cv.notify_all();
    }

pub(super)     fn wait(&self, ms: u64) {
        let deadline = Instant::now() + Duration::from_millis(ms);
        loop {
            if !self.running.load(Ordering::Relaxed)
                || self.wake_flag.swap(false, Ordering::AcqRel)
            {
                return;
            }
            let now = Instant::now();
            if now >= deadline {
                return;
            }
            let mut guard = self.wake_lock.lock();
            if !self.running.load(Ordering::Relaxed)
                || self.wake_flag.swap(false, Ordering::AcqRel)
            {
                return;
            }
            let _ = self
                .wake_cv
                .wait_for(&mut guard, deadline.saturating_duration_since(now));
        }
    }

pub(super)     fn current_interval_ms(&self) -> u64 {
        if self.live_tx.receiver_count() > 0 {
            FAST_SAMPLE_MS
        } else {
            SLOW_SAMPLE_MS
        }
    }

    /// Start the sampler thread. Returns the running flag (mirrors the
    /// foreground sampler) so callers may stop it directly.
    pub fn spawn(self: &Arc<Self>) -> Arc<AtomicBool> {
        self.running.store(true, Ordering::Relaxed);
        {
            let mut inner = self.inner.lock();
            inner.sampling = true;
            inner.finished = false;
            inner.live.sampling = true;
            inner.live.enabled = inner.enabled;
            inner.live.paused = (self.paused)();
            self.publish_live(inner.live.clone());
        }
        let me = self.clone();
        std::thread::spawn(move || me.run_loop());
        self.running.clone()
    }

pub(super)     fn run_loop(self: Arc<Self>) {
        while self.running.load(Ordering::Relaxed) {
            let paused = (self.paused)();
            let enter_pause = {
                let mut inner = self.inner.lock();
                if inner.finished {
                    return;
                }
                if paused && !inner.was_paused {
                    inner.was_paused = true;
                    true
                } else if !paused && inner.was_paused {
                    inner.was_paused = false;
                    inner.engine.clear_baselines();
                    false
                } else {
                    false
                }
            };
            if paused {
                if enter_pause {
                    // Final sample before pausing, then flush so the last
                    // interval is not lost while the collector is paused.
                    self.sample_tick(true);
                    self.wait(1_000);
                } else {
                    self.wait(SLOW_SAMPLE_MS);
                }
                continue;
            }
            self.sample_tick(false);
            if !self.running.load(Ordering::Relaxed) {
                break;
            }
            self.wait(self.current_interval_ms());
        }
    }

    /// Publish a tick error without touching the engine's day totals or
    /// counter baselines unless the collector is entering pause.
    fn record_tick_error(
        &self,
        inner: &mut Inner,
        err: String,
        now_wall: i64,
        paused_now: bool,
        going_to_pause: bool,
    ) {
        if going_to_pause {
            inner.engine.clear_baselines();
        }
        let mut live = inner.live.clone();
        live.up_bytes_per_sec = 0;
        live.down_bytes_per_sec = 0;
        live.at_ms = now_wall;
        live.paused = paused_now;
        live.enabled = inner.enabled;
        live.sampling = inner.sampling;
        live.error = Some(err);
        inner.live = live.clone();
        self.publish_live(live);
    }

    fn sample_tick(&self, going_to_pause: bool) {
        let rows = read_interfaces();
        let now_mono = self.mono_ms();
        let now_wall = now_epoch_ms();
        let today = local_today();
        let paused_now = (self.paused)() || going_to_pause;
        let mut inner = self.inner.lock();
        if inner.finished {
            return;
        }
        let mut pending_budget_event: Option<NetworkBudgetEvent> = None;
        match rows {
            Ok(rows) => {
                if inner.engine.today().date.as_str() != today.as_str() {
                    // Restore the target day's persisted total before
                    // accumulating into it. Starting from zero and replacing
                    // the stored row would erase the earlier history whenever
                    // the wall clock falls back or returns to an older date.
                    let base = match self.store.day(&today) {
                        Ok(row) => row.unwrap_or(DailyTraffic {
                            date: today.clone(),
                            up_bytes: 0,
                            down_bytes: 0,
                        }),
                        Err(err) => {
                            // Keep the previous day and baselines so a later
                            // tick can retry instead of overwriting the target
                            // day with delta-only bytes.
                            self.record_tick_error(
                                &mut inner,
                                err,
                                now_wall,
                                paused_now,
                                going_to_pause,
                            );
                            return;
                        }
                    };
                    inner.engine.roll_to_day(&today, base);
                }
                let selection = inner.selection.clone();
                let outcome = inner
                    .engine
                    .observe(now_mono, now_wall, &today, &rows, &selection);
                let tick_up = outcome.tick_up_bytes;
                let tick_down = outcome.tick_down_bytes;
                inner.interfaces = outcome.interfaces;
                if going_to_pause {
                    inner.engine.clear_baselines();
                }
                let mut live = inner.live.clone();
                live.up_bytes_per_sec = if going_to_pause {
                    0
                } else {
                    outcome.live_up_bytes_per_sec
                };
                live.down_bytes_per_sec = if going_to_pause {
                    0
                } else {
                    outcome.live_down_bytes_per_sec
                };
                live.today_date = inner.engine.today().date.clone();
                live.today_up_bytes = inner.engine.today().up_bytes;
                live.today_down_bytes = inner.engine.today().down_bytes;
                live.at_ms = now_wall;
                live.paused = paused_now;
                live.enabled = inner.enabled;
                live.sampling = inner.sampling;
                live.error = None;
                inner.live = live.clone();
                self.publish_live(live);
                let flush_due = going_to_pause
                    || now_mono.saturating_sub(inner.last_flush_mono_ms) >= FLUSH_INTERVAL_MS;
                let mut flushed = false;
                if flush_due {
                    match Self::flush_locked(&self.store, &mut inner, now_mono) {
                        Ok(()) => flushed = true,
                        Err(err) => {
                            inner.live.error = Some(err);
                            self.publish_live(inner.live.clone());
                        }
                    }
                }
                // Budget thresholds are evaluated only on an existing network
                // update event: a successful, unpaused tick that actually
                // accumulated new traffic. No new thread or timer is added.
                let today_date = NaiveDate::parse_from_str(&today, "%Y-%m-%d").ok();
                if budget_tick_triggered(
                    inner.enabled,
                    inner.budget.enabled,
                    paused_now,
                    going_to_pause,
                    tick_up,
                    tick_down,
                ) {
                    if let Some(today_date) = today_date {
                        let (event, save_error) =
                            self.evaluate_budget_locked(&mut inner, today_date);
                        if let Some(err) = save_error {
                            inner.live.error = Some(err);
                            self.publish_live(inner.live.clone());
                        }
                        pending_budget_event = event;
                    }
                }
                // Refresh the tray progress after each existing flush event
                // when no threshold event is being delivered.
                if pending_budget_event.is_none() && flushed && inner.budget.enabled {
                    if let Some(today_date) = today_date {
                        match self.merged_days_locked(&inner) {
                            Ok(map) => {
                                pending_budget_event = Some(NetworkBudgetEvent {
                                    status: budget_status(
                                        &inner.budget,
                                        &inner.budget_alerts,
                                        &map,
                                        today_date,
                                    ),
                                    alerts: Vec::new(),
                                });
                            }
                            Err(err) => {
                                inner.live.error =
                                    Some(format!("读取月度预算流量数据失败：{err}"));
                                self.publish_live(inner.live.clone());
                            }
                        }
                    }
                }
            }
            Err(err) => {
                self.record_tick_error(&mut inner, err, now_wall, paused_now, going_to_pause);
            }
        }
        drop(inner);
        if let Some(event) = pending_budget_event {
            self.notify_budget_event(event);
        }
    }

pub(super)     fn flush_locked(store: &NetworkStore, inner: &mut Inner, now_mono: u64) -> Result<(), String> {
        if !inner.engine.is_dirty() {
            inner.last_flush_mono_ms = now_mono;
            return Ok(());
        }
        let rows = inner.engine.pending_rows();
        if !rows.is_empty() {
            store.upsert_days(&rows, now_epoch_ms())?;
        }
        inner.engine.mark_flushed();
        inner.last_flush_mono_ms = now_mono;
        Ok(())
    }

    /// Persist pending totals immediately (used by `Runtime::flush`).
    pub fn flush(&self) -> Result<(), String> {
        let mut inner = self.inner.lock();
        let mono = self.mono_ms();
        Self::flush_locked(&self.store, &mut inner, mono)
    }

    /// Stop the sampler, take one last (unpaused) sample, and flush. Safe to
    /// call when the sampler was never started and idempotent on repeat calls.
    pub fn finish(&self) -> Result<(), String> {
        let _finish = self.finish_lock.lock();
        self.running.store(false, Ordering::Relaxed);
        self.wake();
        let already = { self.inner.lock().finished };
        if already {
            return self.flush();
        }
        let sampling = { self.inner.lock().sampling };
        let paused = (self.paused)();
        if sampling {
            // Capture the final interval up to the exit instant. When the
            // sampler already handled the pause transition, baselines are
            // empty and this tick only records new baselines (zero delta), so
            // traffic from an earlier paused period is never counted.
            self.sample_tick(paused);
        }
        let mut inner = self.inner.lock();
        if inner.finished {
            return Ok(());
        }
        inner.sampling = false;
        inner.finished = true;
        inner.was_paused = false;
        inner.engine.clear_baselines();
        inner.live.sampling = false;
        inner.live.up_bytes_per_sec = 0;
        inner.live.down_bytes_per_sec = 0;
        inner.live.paused = paused;
        inner.live.today_date = inner.engine.today().date.clone();
        inner.live.today_up_bytes = inner.engine.today().up_bytes;
        inner.live.today_down_bytes = inner.engine.today().down_bytes;
        self.publish_live(inner.live.clone());
        let mono = self.mono_ms();
        Self::flush_locked(&self.store, &mut inner, mono)
    }

    /// Validate and persist a new adapter selection. Invalid input leaves the
    /// previous selection and settings file untouched.
    pub fn set_selection(&self, selection: &NetworkSelection) -> Result<NetworkSelection, String> {
        let mode = SelectionMode::parse(&selection.mode, selection.adapter.as_deref())?;
        let normalized = mode.to_selection();
        let mut inner = self.inner.lock();
        let persisted = NetworkSettings {
            selection: normalized.clone(),
            budget: inner.budget.clone(),
            budget_alerts: inner.budget_alerts.clone(),
        };
        save_settings(&self.settings_path, &persisted)?;
        if inner.selection != mode {
            inner.selection = mode.clone();
            if matches!(mode, SelectionMode::Auto) {
                inner.engine.reset_auto();
            }
            inner.live.up_bytes_per_sec = 0;
            inner.live.down_bytes_per_sec = 0;
            self.publish_live(inner.live.clone());
        }
        drop(inner);
        self.wake();
        Ok(normalized)
    }

pub(super)     fn merged_days_locked(&self, inner: &Inner) -> Result<BTreeMap<String, DailyTraffic>, String> {
        let mut map = BTreeMap::new();
        for row in self.store.all_days()? {
            map.insert(row.date.clone(), row);
        }
        // In-memory rows (including rolled-over days not yet flushed) win
        // over the stored partial values.
        for row in inner.engine.pending_rows() {
            map.insert(row.date.clone(), row);
        }
        Ok(map)
    }

    /// Read-only backup snapshot including unflushed traffic.
    pub fn snapshot(&self) -> Result<Vec<DailyTraffic>, String> {
        let inner = self.inner.lock();
        let map = self.merged_days_locked(&inner)?;
        Ok(map
            .into_values()
            .filter(|row| row.up_bytes > 0 || row.down_bytes > 0)
            .collect())
    }

    /// Import a backup's optional `network` field (`merge` adds, `overwrite`
    /// replaces only the dates present in the backup) and re-read today's row
    /// so the sampler continues from the imported totals with a fresh
    /// baseline.
    pub fn import_backup(
        &self,
        rows: &[DailyTraffic],
        mode: crate::database::ImportMode,
    ) -> Result<(), String> {
        validate_backup_rows(rows)?;
        let mut inner = self.inner.lock();
        let today_date = local_today();
        // Persist unflushed engine rows (including rolled-over days) and apply
        // the backup in one store transaction while holding the inner lock:
        // a tick or date rollover that landed after the caller's flush must
        // not be discarded by `set_today`. Overwrite still replaces only the
        // dates present in the backup, so pending bytes for other dates stay.
        let pending = inner.engine.pending_rows();
        let today = self.store.import_with_pending(
            &pending,
            rows,
            mode,
            &today_date,
            now_epoch_ms(),
        )?;
        inner.engine.set_today(today);
        inner.last_flush_mono_ms = self.mono_ms();
        inner.live.today_date = inner.engine.today().date.clone();
        inner.live.today_up_bytes = inner.engine.today().up_bytes;
        inner.live.today_down_bytes = inner.engine.today().down_bytes;
        inner.live.up_bytes_per_sec = 0;
        inner.live.down_bytes_per_sec = 0;
        // Imported history changes the cycle totals; the persisted
        // triggered-threshold markers no longer describe user-visible alerts
        // that actually fired for this history, so clear them and let the
        // next qualifying traffic update evaluate once more.
        if inner.budget_alerts != BudgetAlertState::default() {
            inner.budget_alerts.clear();
            let persisted = NetworkSettings {
                selection: inner.selection.to_selection(),
                budget: inner.budget.clone(),
                budget_alerts: inner.budget_alerts.clone(),
            };
            if let Err(err) = save_settings(&self.settings_path, &persisted) {
                inner.live.error = Some(format!("保存月度预算提醒状态失败：{err}"));
            }
        }
        let mut budget_event = None;
        if inner.budget.enabled {
            if let Ok(today_date) = NaiveDate::parse_from_str(&today_date, "%Y-%m-%d") {
                match self.merged_days_locked(&inner) {
                    Ok(map) => {
                        budget_event = Some(NetworkBudgetEvent {
                            status: budget_status(
                                &inner.budget,
                                &inner.budget_alerts,
                                &map,
                                today_date,
                            ),
                            alerts: Vec::new(),
                        });
                    }
                    Err(err) => {
                        inner.live.error =
                            Some(format!("读取月度预算流量数据失败：{err}"));
                    }
                }
            }
        }
        self.publish_live(inner.live.clone());
        drop(inner);
        if let Some(event) = budget_event {
            self.notify_budget_event(event);
        }
        Ok(())
    }

    /// Count how many of the given dates already have a stored or unflushed
    /// row. Used to tell the user which days an overwrite import replaces.
    pub fn existing_days(&self, rows: &[DailyTraffic]) -> Result<usize, String> {
        let inner = self.inner.lock();
        let map = self.merged_days_locked(&inner)?;
        Ok(rows.iter().filter(|row| map.contains_key(&row.date)).count())
    }

    pub fn report(&self, start: &str, end: &str) -> Result<NetworkReport, String> {
        let (_, end_date) = crate::analytics::validate_range(start, end)?;
        let paused = (self.paused)();
        let today_date = local_today();
        let month_prefix: String = today_date.chars().take(7).collect();
        let inner = self.inner.lock();
        let map = self.merged_days_locked(&inner)?;
        let mut days = Vec::new();
        let mut range_start: Option<String> = None;
        let mut range_up = 0u64;
        let mut range_down = 0u64;
        let mut total_up = 0u64;
        let mut total_down = 0u64;
        let mut month_up = 0u64;
        let mut month_down = 0u64;
        for row in map.values() {
            total_up = total_up.saturating_add(row.up_bytes);
            total_down = total_down.saturating_add(row.down_bytes);
            if row.date.starts_with(&month_prefix) {
                month_up = month_up.saturating_add(row.up_bytes);
                month_down = month_down.saturating_add(row.down_bytes);
            }
            if row.date.as_str() >= start
                && row.date.as_str() <= end
                && (row.up_bytes > 0 || row.down_bytes > 0)
            {
                range_start.get_or_insert_with(|| row.date.clone());
                range_up = range_up.saturating_add(row.up_bytes);
                range_down = range_down.saturating_add(row.down_bytes);
                days.push(row.clone());
            }
        }
        // Effective range start: the later of the chosen start and the
        // earliest date with traffic inside the range; an empty range keeps
        // the chosen start. The one-year cutoff uses this effective span, so a
        // long requested range whose data fits within a year still returns its
        // daily rows (matching the keyboard report and the frontend's
        // isOverOneYear(report.start, report.end) check).
        let report_start = range_start.unwrap_or_else(|| start.to_string());
        let (report_start_date, _) =
            crate::analytics::validate_range(&report_start, end)?;
        let over_year =
            (end_date - report_start_date).num_days() + 1 > crate::analytics::MAX_COMPARE_DAYS;
        if over_year {
            days.clear();
        }
        let today = map.get(&today_date).cloned().unwrap_or(DailyTraffic {
            date: today_date.clone(),
            up_bytes: 0,
            down_bytes: 0,
        });
        let budget_today = NaiveDate::parse_from_str(&today_date, "%Y-%m-%d")
            .map_err(|err| format!("本地日期无效：{err}"))?;
        let budget = budget_status(&inner.budget, &inner.budget_alerts, &map, budget_today);
        let mut live = inner.live.clone();
        live.paused = paused;
        live.enabled = inner.enabled;
        live.sampling = inner.sampling;
        live.today_date = today.date.clone();
        live.today_up_bytes = today.up_bytes;
        live.today_down_bytes = today.down_bytes;
        Ok(NetworkReport {
            start: report_start,
            end: end.to_string(),
            days,
            range_up_bytes: range_up,
            range_down_bytes: range_down,
            today,
            month: MonthTraffic {
                month: month_prefix,
                up_bytes: month_up,
                down_bytes: month_down,
            },
            total: TrafficTotals {
                up_bytes: total_up,
                down_bytes: total_down,
            },
            interfaces: inner.interfaces.clone(),
            selection: inner.selection.to_selection(),
            budget,
            live,
            enabled: inner.enabled,
            sampling: inner.sampling,
            paused,
        })
    }
}
