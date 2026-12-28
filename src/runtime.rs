//! Desktop collector lifecycle: no HTTP listener is started in this mode.
use crate::{
    analytics::{self, ActivityStore},
    app_monitor::AppMonitor,
    config::{Config, FallbackSyncMode},
    data::MonitorData,
    database::{Database, ImportMode},
    listener, terror, tinfo, twarn,
};
use chrono::{Duration, Local, Utc};
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    io::Write,
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};
use tokio::sync::watch;

/// Maximum accepted backup JSON size for desktop and HTTP imports.
pub const MAX_IMPORT_BYTES: usize = 100 * 1024 * 1024;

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
#[derive(Serialize, Deserialize)]
struct DayMetadata {
    date: String,
    peak_kps: u64,
    peak_cps: u64,
    apps: HashMap<String, (u64, u64)>,
}

/// Durable checkpoint for a multi-store import. A Merge import touches the day
/// database, daily metadata, activity and foreground stores in separate
/// transactions; if a later stage fails, retrying the identical request must
/// skip the stages that already committed instead of adding them twice.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct ImportJournal {
    signature: String,
    mode: String,
    completed: Vec<String>,
    /// Merge stage whose commit was started but not yet confirmed in the
    /// journal. Legacy journals omit this field and load as `None`.
    #[serde(default)]
    pending_stage: Option<String>,
}

impl ImportJournal {
    fn is_done(&self, stage: &str) -> bool {
        self.completed.iter().any(|done| done == stage)
    }
}

#[derive(Default, Serialize)]
struct ArchiveStatus {
    last_utc_day: Option<i64>,
    rows: usize,
    compressed_bytes: usize,
    uncompressed_bytes: usize,
    error: Option<String>,
}

/// How a [`Runtime`] chooses its configuration and data roots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeMode {
    /// Installed/portable desktop app: config and logs live beside the
    /// executable, databases live in the sibling `db` directory, and the old
    /// per-user databases / bare working-directory database are migrated or
    /// adopted once.
    DesktopPortable,
    /// Optional localhost API service rooted at its working directory: reads
    /// `config.json` there when present, adopts a bare working-directory
    /// `monitor.sqlite` when creating the first config, and never inherits the
    /// executable/per-user desktop fallbacks.
    CompatService,
    /// Smoke/resource verification: always uses defaults under an isolated
    /// temp root and never reads user config, working-directory databases or
    /// environment overrides.
    TestIsolated,
}

struct PersistedPeriod {
    stats_by_day: HashMap<String, HashMap<String, u64>>,
    apps_by_day: HashMap<String, HashMap<String, (u64, u64)>>,
    counts: HashMap<String, u64>,
    daily: BTreeMap<String, u64>,
    apps: HashMap<String, (u64, u64)>,
    peaks: (u64, u64),
    activity: crate::analytics::ActivityBase,
    degraded: bool,
}

struct HistoryCacheEntry {
    start: String,
    end: String,
    persist_revision: u64,
    period: Arc<PersistedPeriod>,
}

pub struct Runtime {
    operation: Mutex<()>,
    pub change_tx: watch::Sender<()>,
    pub input_feedback: Arc<listener::InputFeedback>,
    pub client_count: Arc<AtomicUsize>,
    pub data: Arc<RwLock<MonitorData>>,
    pub db: Arc<Mutex<Database>>,
    activity: Mutex<ActivityStore>,
    pub app_monitor: Arc<AppMonitor>,
    /// Foreground app usage-time sampler (independent SQLite store).
    foreground: Arc<crate::foreground_time::Sampler>,
    fg_stop: Mutex<Option<Arc<std::sync::atomic::AtomicBool>>>,
    /// Aggregate daily network traffic sampler (independent SQLite store).
    pub network: Arc<crate::network_monitor::NetworkMonitor>,
    network_stop: Mutex<Option<Arc<std::sync::atomic::AtomicBool>>>,
    pub config: Config,
    pub data_dir: PathBuf,
    /// Pending import checkpoint, mirrored to `data_dir/import_journal.json`
    /// when `data_dir` is available so a retry after restart is also safe.
    import_journal: Mutex<Option<ImportJournal>>,
    pub last_save_error: Mutex<Option<String>>,
    pub last_saved: Mutex<Option<String>>,
    archive_status: Mutex<ArchiveStatus>,
    shutdown: watch::Sender<bool>,
    timer: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// Last computed report. Keyed by (start, end, data revision, remote
    /// health revision, needs-sync), so the two expensive `period()` query
    /// batches are skipped when nothing relevant changed between refreshes
    /// (e.g. focus/visibility events), and results computed under an older
    /// connection health state are not reused after recovery/failure.
    /// The value is an `Arc`: a cache hit during UI refresh (every ~1.2s
    /// while input is active) must not deep-clone the whole report tree.
    report_cache: Mutex<Option<((String, String, u64, u64, bool), Arc<Value>)>>,
    /// The "previous period" is historical data that does not change while
    /// the user types. Cache it separately, keyed only on the persist
    /// revision, so an active-typing report miss only recomputes the current
    /// period instead of both (halving DB query batches).
    previous_cache: Mutex<Option<((String, String, u64), Arc<Value>)>>,
    /// Persisted aggregates for a report range, valid for one persist
    /// revision. Live input events only add the tiny in-memory overlay, so
    /// typing never rescans summary tables, archives or raw minute rows.
    history_cache: Mutex<Vec<HistoryCacheEntry>>,
    #[cfg(test)]
    day_base_load_hook: Mutex<Option<Arc<dyn Fn(&str) + Send + Sync>>>,
    #[cfg(test)]
    journal_completion_failure: Mutex<Option<String>>,
}
impl Runtime {
    pub async fn start(data_dir: PathBuf) -> Result<Arc<Self>, String> {
        Self::start_with_mode(data_dir, RuntimeMode::CompatService, true).await
    }
    /// Backwards-compatible wrapper for the original portable-desktop entry
    /// point. Verification callers must use [`Runtime::start_with_mode`] with
    /// [`RuntimeMode::TestIsolated`].
    pub async fn start_with_listener(
        data_dir: PathBuf,
        capture: bool,
    ) -> Result<Arc<Self>, String> {
        Self::start_with_mode(data_dir, RuntimeMode::DesktopPortable, capture).await
    }
    pub async fn start_with_mode(
        data_dir: PathBuf,
        mode: RuntimeMode,
        capture: bool,
    ) -> Result<Arc<Self>, String> {
        crate::security::current_integrity()?.require_desktop_access()?;
        std::fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;
        let dir = data_dir.clone();
        let (config, db, data, activity, foreground_store_path, network_store_path) =
            tokio::task::spawn_blocking(move || {
                let (config, db_dir, _log_dir) = prepare_runtime_config(&dir, mode)?;
                // Only portable desktop installs copy the old per-user
                // databases. Compatibility and test modes must never pull in
                // the desktop database.
                if capture && mode == RuntimeMode::DesktopPortable {
                    migrate_legacy_databases(&db_dir);
                }
                crate::log::init_logger(&config.log);
                // Fail closed before any backend can silently degrade a
                // passphrase-protected backup to plaintext. This validates the
                // passphrase, catches FFI wiring failures and device-identity
                // failures without a panic; the user's vault key itself is
                // derived once inside MongoBackend init_db.
                if let Some(sync) = config.database.mongodb.sync.as_ref() {
                    if sync
                        .validate_passphrase()
                        .map_err(|e| format!("config.json 无效: {e}"))?
                        .is_some()
                    {
                        flowdesk_common::crypto::self_test()
                            .map_err(|e| format!("端到端加密自检失败，拒绝以明文写入备份：{e}"))?;
                        flowdesk_common::crypto::load_or_create_device_id(
                            sync.device_id.as_deref(),
                            Some(&dir),
                        )
                        .map_err(|e| format!("端到端设备标识不可用：{e}"))?;
                    }
                }
                if mode == RuntimeMode::DesktopPortable {
                    // E2E device identity can be created after config
                    // preparation; keep it private like config.json.
                    let device_id_path = dir.join(".device_id");
                    if device_id_path.exists() {
                        harden_private_path(&device_id_path);
                    }
                }
                let db = Database::connect(&config.database, Some(&dir))
                    .map_err(|e| format!("数据库配置无效: {}", e))?;
                let data = MonitorData::new(&db).map_err(|e| {
                    format!("读取今日基础统计失败，拒绝启动以避免覆盖已保存记录：{e}")
                })?;
                let activity = ActivityStore::open(&db_dir.join("activity.sqlite"))?;
                let foreground_path = db_dir.join("foreground.sqlite");
                let network_path = db_dir.join("network.sqlite");
                Ok::<_, String>((config, db, data, activity, foreground_path, network_path))
            })
            .await
            .map_err(|e| {
                if e.is_panic() {
                    let payload = e.into_panic();
                    let reason = payload
                        .downcast_ref::<String>()
                        .map(String::as_str)
                        .or_else(|| payload.downcast_ref::<&str>().copied())
                        .unwrap_or("未知存储初始化错误");
                    format!("初始化存储失败：{reason}")
                } else {
                    e.to_string()
                }
            })??;
        let app_monitor = Arc::new(AppMonitor::new());
        if capture {
            app_monitor.start();
        }
        let foreground =
            crate::foreground_time::Sampler::new(&foreground_store_path, Arc::clone(&app_monitor))?;
        let fg_stop = if capture {
            Some(foreground.spawn())
        } else {
            None
        };
        let data = Arc::new(RwLock::new(data));
        let net_data = Arc::clone(&data);
        let network_enabled = config.network.enabled;
        let network = crate::network_monitor::NetworkMonitor::new(
            &network_store_path,
            &data_dir.join("network-settings.json"),
            network_enabled,
            Arc::new(move || net_data.read().paused),
        )?;
        let network_stop = if capture && network_enabled {
            Some(network.spawn())
        } else {
            None
        };
        let (shutdown, stop) = watch::channel(false);
        let (changes, _) = watch::channel(());
        let client_count = Arc::new(AtomicUsize::new(0));
        let runtime = Arc::new(Self {
            input_feedback: Arc::new(listener::InputFeedback::default()),
            operation: Mutex::new(()),
            change_tx: changes.clone(),
            client_count: client_count.clone(),
            data,
            db: Arc::new(Mutex::new(db)),
            activity: Mutex::new(activity),
            app_monitor,
            foreground,
            fg_stop: Mutex::new(fg_stop),
            network,
            network_stop: Mutex::new(network_stop),
            config,
            data_dir,
            import_journal: Mutex::new(None),
            last_save_error: Mutex::new(None),
            last_saved: Mutex::new(None),
            archive_status: Mutex::new(ArchiveStatus::default()),
            shutdown,
            timer: Mutex::new(None),
            report_cache: Mutex::new(None),
            previous_cache: Mutex::new(None),
            history_cache: Mutex::new(Vec::new()),
            #[cfg(test)]
            day_base_load_hook: Mutex::new(None),
            #[cfg(test)]
            journal_completion_failure: Mutex::new(None),
        });
        if capture {
            listener::start_with_feedback(
                listener::ListenerKind::from_str(&runtime.config.listener),
                runtime.data.clone(),
                changes,
                client_count,
                runtime.app_monitor.clone(),
                Some(runtime.input_feedback.clone()),
            );
        }
        let rt = runtime.clone();
        let interval = std::time::Duration::from_secs(rt.config.save_interval_secs.clamp(1, 300));
        let timer = tokio::spawn(save_loop(rt, interval, stop));
        *runtime.timer.lock() = Some(timer);
        Ok(runtime)
    }
    #[cfg(test)]
    fn invoke_day_base_load_hook(&self, date: &str) {
        let hook = self.day_base_load_hook.lock().clone();
        if let Some(hook) = hook {
            hook(date);
        }
    }

    #[cfg(not(test))]
    fn invoke_day_base_load_hook(&self, _date: &str) {}

    fn load_day_base_outside_data_lock(
        &self,
        db: &Database,
        date: &str,
    ) -> Result<crate::database::DayBase, String> {
        self.invoke_day_base_load_hook(date);
        db.load_day_base_checked(date)
    }

    /// Load any deferred persisted day bases while holding the database lock
    /// but never holding the data write lock across DB I/O. A rotation during
    /// the unlocked load changes the pending set; loop until it is stable.
    fn ensure_day_bases_for_db(
        &self,
        db: &Database,
        sync_date: bool,
    ) -> Result<(), String> {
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
                return Ok(());
            }
            let mut loaded = Vec::with_capacity(needed.len());
            for date in needed {
                let base = self
                    .load_day_base_outside_data_lock(db, &date)
                    .map_err(|e| format!("读取 {date} 基础统计失败：{e}"))?;
                loaded.push((date, base));
            }
            let mut data = self.data.write();
            for (date, base) in loaded {
                data.apply_loaded_day_base(&date, base);
            }
            if !data.needs_base() {
                return Ok(());
            }
        }
    }
    /// Load deferred persisted day bases (for example after a local day
    /// rollback) without holding the data write lock across database reads.
    /// The compat API calls this before emitting absolute counts so it never
    /// serves counts that are missing their persisted base.
    pub fn ensure_day_bases(&self) -> Result<(), String> {
        if !self.data.read().needs_base() {
            return Ok(());
        }
        let db = self.db.lock();
        self.ensure_day_bases_for_db(&db, false)
    }
    pub fn flush(&self) -> Result<(), String> {
        let _operation = self.operation.lock();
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
                self.data.write().acknowledge_flush(&batch);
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
    fn archive_after_save(&self) {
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
        // Remember the previous state so a failed save can restore it: leaving
        // the collector paused after a recoverable save error would silently
        // stop capture while the user believes it is still running.
        let previous_paused = {
            let mut d = self.data.write();
            let previous = d.paused;
            d.paused = true;
            previous
        };

        let rt = self.clone();
        let first = tokio::task::spawn_blocking(move || rt.flush())
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r);
        if let Err(e) = first {
            // The app keeps running after a failed save (the UI offers a
            // retry), so leave the save loop and foreground sampler alive and
            // retrying instead of silently going dead.
            self.data.write().paused = previous_paused;
            return Err(e);
        }

        // The live data is persisted; now tear down the background loops.
        let _ = self.shutdown.send(true);
        // Stop the foreground sampler. The sampler thread may be mid-5s-sleep
        // and is detached, so process exit will not wait for its own finish().
        // Seal the open session synchronously here to avoid losing the tail
        // segment (bounded to ROLL_AFTER_SECS); finish() is idempotent, so if
        // the thread does run finish() afterwards it simply sees no open row.
        if let Some(flag) = self.fg_stop.lock().take() {
            flag.store(false, Ordering::Relaxed);
        }
        // finish() is a no-op when there is no open session (e.g. HTTP compat
        // service that never started the sampler), so it is safe unconditionally.
        if let Err(e) = self.foreground.finish() {
            twarn!("runtime", "前台时长结算失败: {e}");
        }
        let timer = self.timer.lock().take();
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
                // Stop the network sampler only after both saves succeeded so
                // a recoverable failure leaves it running with the save loop.
                if let Some(flag) = self.network_stop.lock().take() {
                    flag.store(false, Ordering::Relaxed);
                }
                if let Err(e) = self.network.finish() {
                    twarn!("runtime", "网络流量结算失败: {e}");
                }
                Ok(())
            }
            Err(e) => {
                self.data.write().paused = previous_paused;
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
        json!({"paused":paused,"backend":self.config.database.backend,"listener":self.config.listener,"data_dir":self.data_dir.to_string_lossy(),"log_path":self.config.log.file,"last_saved":*self.last_saved.lock(),"save_error":*self.last_save_error.lock(),"save_interval_secs":self.config.save_interval_secs,"foreground_error":self.foreground.last_error(),
            "activity_archive": {"enabled":self.config.activity_archive.enabled,"keep_days":self.config.activity_archive.keep_days,"status":*self.archive_status.lock()}})
    }
    /// Foreground app usage time report, independent of the input journal.
    pub fn foreground_report(&self, start: &str, end: &str) -> Result<Value, String> {
        analytics::validate_range(start, end)?;
        let rows = self.foreground.report(start, end)?;
        let total: u64 = rows.iter().map(|r| r.seconds).sum();
        let apps: Vec<Value> = rows
            .iter()
            .map(|r| {
                json!({
                    "app": r.app,
                    "seconds": r.seconds,
                    // Use the user-override-aware resolver so the app list and the
                    // category aggregates always agree (builtin fallback inside).
                    "category": self.foreground.store().category_of(&r.app),
                })
            })
            .collect();
        let categories: Vec<Value> = self
            .foreground
            .report_by_category(start, end)?
            .iter()
            .map(|r| json!({"category": r.category, "seconds": r.seconds}))
            .collect();
        let by_date: Vec<Value> = self
            .foreground
            .report_by_date(start, end)?
            .iter()
            .map(|d| {
                json!({
                    "date": d.date,
                    "categories": d.categories.iter().map(|c| json!({
                        "category": c.category, "seconds": c.seconds
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        // Hour-of-day distribution for the end date (the day being viewed in
        // day mode). Each slot has per-category seconds for the 24h stacked bar.
        let by_hour: Vec<Value> = self
            .foreground
            .report_by_hour(end)?
            .iter()
            .map(|h| {
                json!({
                    "hour": h.hour,
                    "categories": h.categories.iter().map(|c| json!({
                        "category": c.category, "seconds": c.seconds
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        // Custom category metadata (id -> name/color) so the frontend can
        // render user-defined categories without a separate round-trip.
        let categories_meta: Vec<Value> = self
            .foreground
            .store()
            .categories()
            .list_categories()
            .unwrap_or_default()
            .iter()
            .map(|c| json!({"id": c.id, "name": c.name, "color": c.color}))
            .collect();
        let assignments: Vec<Value> = self
            .foreground
            .store()
            .categories()
            .list_assignments()
            .unwrap_or_default()
            .iter()
            .map(|a| json!({"app": a.process_name, "category": a.category_id}))
            .collect();
        Ok(json!({
            "start": start, "end": end, "total_seconds": total,
            "apps": apps, "categories": categories, "by_date": by_date,
            "by_hour": by_hour, "categories_meta": categories_meta,
            "assignments": assignments,
        }))
    }
    /// Aggregate daily network traffic report (upload/download bytes),
    /// independent of the input journal.
    pub fn network_report(&self, start: &str, end: &str) -> Result<Value, String> {
        let report = self.network.report(start, end)?;
        serde_json::to_value(report).map_err(|e| e.to_string())
    }
    /// Change the adapter selection (`auto` / `all` / `specific` + GUID) and
    /// persist it in `<data_dir>/network-settings.json`.
    pub fn set_network_selection(
        &self,
        mode: &str,
        adapter: Option<String>,
    ) -> Result<Value, String> {
        let selection = crate::network_monitor::NetworkSelection {
            mode: mode.to_string(),
            adapter,
        };
        let saved = self.network.set_selection(&selection)?;
        serde_json::to_value(saved).map_err(|e| e.to_string())
    }
    // ---- User-defined foreground app categories ----------------------------
    fn category_store(&self) -> Arc<crate::categories::CategoryStore> {
        Arc::clone(self.foreground.store().categories())
    }
    pub fn list_categories(&self) -> Result<Value, String> {
        Ok(
            serde_json::to_value(self.category_store().list_categories()?)
                .map_err(|e| e.to_string())?,
        )
    }
    pub fn create_category(
        &self,
        input: crate::categories::CategoryInput,
    ) -> Result<Value, String> {
        Ok(
            serde_json::to_value(self.category_store().create_category(input)?)
                .map_err(|e| e.to_string())?,
        )
    }
    pub fn update_category(
        &self,
        id: &str,
        patch: crate::categories::CategoryPatch,
    ) -> Result<(), String> {
        self.category_store().update_category(id, patch)
    }
    pub fn delete_category(&self, id: &str) -> Result<(), String> {
        let result = self.category_store().delete_category(id);
        if result.is_ok() {
            *self.report_cache.lock() = None;
            *self.previous_cache.lock() = None;
            self.history_cache.lock().clear();
        }
        result
    }
    pub fn assign_app_category(&self, app: &str, category_id: &str) -> Result<(), String> {
        let result = self.category_store().assign_app(app, category_id);
        if result.is_ok() {
            *self.report_cache.lock() = None;
            *self.previous_cache.lock() = None;
            self.history_cache.lock().clear();
        }
        result
    }
    pub fn unassign_app(&self, app: &str) -> Result<(), String> {
        let result = self.category_store().unassign_app(app);
        if result.is_ok() {
            *self.report_cache.lock() = None;
            *self.previous_cache.lock() = None;
            self.history_cache.lock().clear();
        }
        result
    }
    /// Merge a renamed app into another identity. Usage buckets and category
    /// mapping move in one foreground-store transaction before caches clear.
    pub fn merge_app(&self, from: &str, to: &str) -> Result<(), String> {
        self.foreground.merge_app(from, to)?;
        *self.report_cache.lock() = None;
        *self.previous_cache.lock() = None;
        self.history_cache.lock().clear();
        Ok(())
    }

    pub fn list_unclassified_apps(&self) -> Result<Value, String> {
        Ok(
            serde_json::to_value(self.category_store().list_unclassified_apps(7)?)
                .map_err(|e| e.to_string())?,
        )
    }
    /// Release large report/session snapshots when all UIs have closed.
    pub fn release_ui_memory(&self) {
        let _operation = self.operation.lock();
        self.report_cache.lock().take();
        self.previous_cache.lock().take();
        self.history_cache.lock().clear();
        self.activity.lock().clear_archive_cache();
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
    pub fn change_receiver(&self) -> watch::Receiver<()> {
        self.change_tx.subscribe()
    }
    pub fn set_paused(&self, paused: bool) -> Value {
        self.data.write().paused = paused;
        self.network.wake();
        self.change_tx.send_modify(|_| ());
        self.status()
    }
    /// Flip the paused flag in a single critical section. The tray menu uses
    /// this to avoid a check-then-act race with the main window's pause button.
    pub fn toggle_paused(&self) -> Value {
        {
            let mut d = self.data.write();
            d.paused = !d.paused;
        }
        self.network.wake();
        self.change_tx.send_modify(|_| ());
        self.status()
    }
    pub fn report(&self, start: &str, end: &str) -> Result<Arc<Value>, String> {
        let _operation = self.operation.lock();
        // Reuse the last report while in-memory data is unchanged. Revision is
        // bumped on every event/flush/import, so this is always fresh.
        let revision = self.data.read().revision();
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
        let (a, b) = analytics::validate_range(start, end)?;
        let days = (b - a).num_days() + 1;
        let previous_start = (a - Duration::days(days)).to_string();
        let previous_end = (a - Duration::days(1)).to_string();
        let current = self.period(start, end)?;
        // Historical previous period is immutable while typing: reuse the
        // cached result unless persisted data changed (flush/import/rollover).
        // Only a non-degraded result may enter the cache so fallback values do
        // not outlive the failure that required them.
        let prev_rev = self.data.read().persist_revision();
        let (previous, new_previous_entry) = {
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
        // Unwrap the shared previous-period value once per cache miss (the
        // previous_cache keeps its own Arc); `json!` needs an owned Value.
        let previous = Arc::unwrap_or_clone(previous);
        let value = Arc::new(json!({
            "start":start,"end":end,"previous_start":previous_start,"previous_end":previous_end,"current":current,"previous":previous,"degraded":degraded
        }));
        if degraded {
            *self.report_cache.lock() = None;
            self.history_cache.lock().clear();
        } else {
            *self.report_cache.lock() = Some((key, value.clone()));
        }
        Ok(value)
    }
    fn persisted_period(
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
    fn period(&self, start: &str, end: &str) -> Result<Value, String> {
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
        let report = {
            let activity = self.activity.lock();
            activity.report_with_base(&history.activity, start, end, &pending)?
        };
        let mut ranked:Vec<_>=apps.into_iter().map(|(app,(keys,clicks))|json!({"app":app,"keys":keys,"clicks":clicks,"total":keys+clicks})).collect();
        ranked.sort_by_key(|a| std::cmp::Reverse(a["total"].as_u64().unwrap_or(0)));
        let (a, b) = analytics::validate_range(start, end)?;
        let daily: Vec<_> = (0..=(b - a).num_days())
            .map(|offset| {
                let date = (a + Duration::days(offset)).to_string();
                json!({"date":date,"total":daily.get(&date).copied().unwrap_or(0)})
            })
            .collect();
        let active_days = daily
            .iter()
            .filter(|d| d["total"].as_u64().unwrap_or(0) > 0)
            .count();
        Ok(
            json!({"live_counts":live_snapshot,"totals":classify(&counts),"counts":counts,"daily":daily,"apps":ranked,"peak_kps":peaks.0,"peak_cps":peaks.1,"active_days":active_days,"activity":report}),
        )
    }
    /// A failed save must not prevent recovery of the still-live counters.
    pub fn export(&self) -> Result<String, String> {
        let save_error = self.flush().err();
        self.snapshot_backup(save_error)
    }
    /// Read-only backup: never clears pending changes or writes to either DB.
    pub fn export_snapshot(&self) -> Result<String, String> {
        let save_error = self.last_save_error.lock().clone();
        self.snapshot_backup(save_error)
    }
    fn snapshot_backup(&self, save_error: Option<String>) -> Result<String, String> {
        let _operation = self.operation.lock();
        // Freeze the live part at one instant while excluding saves/imports.
        // Release the data lock before DB queries so capture is not blocked.
        let (days, pending, unflushed) = {
            let db = self.db.lock();
            db.reset_read_degraded();
            let snapshot = loop {
                self.ensure_day_bases_for_db(&db, true)?;
                let data = self.data.read();
                if data.needs_base() {
                    drop(data);
                    continue;
                }
                let snapshot = (
                    data.snapshot_days(),
                    data.activity.pending.clone(),
                    data.has_pending_changes(),
                );
                drop(data);
                break snapshot;
            };
            drop(db);
            snapshot
        };
        let db = self.db.lock();
        let mut legacy: Value =
            serde_json::from_str(&db.export_checked()?).map_err(|e| e.to_string())?;
        let records = legacy
            .get_mut("records")
            .and_then(Value::as_object_mut)
            .ok_or("备份数据库记录格式无效")?;
        // These are full-day totals, not deltas. Replace a partly saved day
        // rather than adding it again after a failed companion DB write.
        for day in &days {
            records.insert(day.date.clone(), json!(day.counts));
        }
        let mut dates: Vec<_> = records.keys().cloned().collect();
        dates.sort();
        let first = dates.first().cloned().unwrap_or_default();
        let last = dates.last().cloned().unwrap_or_default();
        let mut peaks_by_day: HashMap<String, (u64, u64)> = if dates.is_empty() {
            HashMap::new()
        } else {
            db.peaks_checked(&first, &last)?
                .into_iter()
                .map(|(d, k, c)| (d, (k, c)))
                .collect()
        };
        let mut apps_by_day = if dates.is_empty() {
            HashMap::new()
        } else {
            db.apps_by_day_checked(&first, &last)?
        };
        if db.read_degraded() {
            return Err("主数据库读取已降级为本地离线缓冲，备份可能不完整，已拒绝生成".into());
        }
        for day in days {
            peaks_by_day.insert(day.date.clone(), day.peaks);
            apps_by_day.insert(day.date, day.apps);
        }
        let metadata: Vec<_> = dates
            .into_iter()
            .map(|date| DayMetadata {
                apps: apps_by_day.remove(&date).unwrap_or_default(),
                peak_kps: peaks_by_day.get(&date).map(|p| p.0).unwrap_or(0),
                peak_cps: peaks_by_day.get(&date).map(|p| p.1).unwrap_or(0),
                date,
            })
            .collect();
        drop(db);
        let activity = self.activity.lock();
        let foreground = self.foreground.snapshot()?;
        let network_pending = self.network.has_pending();
        let network = self.network.snapshot()?;
        let unflushed = unflushed || network_pending;
        #[derive(serde::Serialize)]
        struct Backup<A: serde::Serialize, F: serde::Serialize, N: serde::Serialize> {
            schema: &'static str,
            exported_at: String,
            legacy: Value,
            activity: A,
            metadata: Vec<DayMetadata>,
            foreground: F,
            network: N,
            unflushed_snapshot: bool,
            save_error: Option<String>,
        }
        serde_json::to_string_pretty(&Backup {
            schema: "flowdesk-desktop/v1",
            exported_at: Local::now().to_rfc3339(),
            legacy,
            activity: activity.snapshot_rows(&pending),
            metadata,
            foreground,
            network,
            unflushed_snapshot: unflushed,
            save_error,
        })
        .map_err(|e| e.to_string())
    }
    fn import_mode_name(mode: ImportMode) -> &'static str {
        match mode {
            ImportMode::Overwrite => "overwrite",
            ImportMode::Merge => "merge",
        }
    }

    fn import_signature(text: &str, mode: ImportMode) -> String {
        let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
        let mut h2: u64 = 0x8422_2325_cbf2_9ce4;
        for &byte in text.as_bytes() {
            h1 ^= byte as u64;
            h1 = h1.wrapping_mul(0x0000_0100_0000_01b3);
            h2 = h2.rotate_left(5) ^ byte as u64;
            h2 = h2.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        }
        format!(
            "{}:{}:{:016x}{:016x}",
            Self::import_mode_name(mode),
            text.len(),
            h1,
            h2
        )
    }

    fn import_journal_path(&self) -> Option<PathBuf> {
        if self.data_dir.as_os_str().is_empty() {
            None
        } else {
            Some(self.data_dir.join("import_journal.json"))
        }
    }

    fn persist_import_journal_at(
        path: Option<&Path>,
        journal: Option<&ImportJournal>,
    ) -> Result<(), String> {
        let Some(path) = path else {
            return Ok(());
        };
        match journal {
            Some(journal) => {
                let serialized =
                    serde_json::to_string(journal).map_err(|e| e.to_string())?;
                let tmp = path.with_extension("json.tmp");
                let mut file = std::fs::File::create(&tmp)
                    .map_err(|e| format!("写入导入日志失败：{e}"))?;
                file.write_all(serialized.as_bytes())
                    .map_err(|e| format!("写入导入日志失败：{e}"))?;
                file.sync_all()
                    .map_err(|e| format!("同步导入日志失败：{e}"))?;
                drop(file);
                // `std::fs::rename` replaces an existing target atomically on
                // Windows as well; never delete the old journal first or a
                // failed rename leaves no checkpoint at all.
                if let Err(error) = std::fs::rename(&tmp, path) {
                    let _ = std::fs::remove_file(&tmp);
                    return Err(format!("提交导入日志失败：{error}"));
                }
                Ok(())
            }
            None => {
                if path.exists() {
                    std::fs::remove_file(path).map_err(|e| format!("清除导入日志失败：{e}"))?;
                }
                Ok(())
            }
        }
    }

    /// Resume the checkpoint for the same backup/mode, or start a new one.
    fn prepare_import_journal(
        &self,
        signature: &str,
        mode: ImportMode,
    ) -> Result<ImportJournal, String> {
        let mode_name = Self::import_mode_name(mode);
        let path = self.import_journal_path();
        let mut guard = self.import_journal.lock();
        if guard.is_none() {
            if let Some(path) = path.as_deref() {
                if path.exists() {
                    match std::fs::read_to_string(path)
                        .map_err(|e| e.to_string())
                        .and_then(|text| serde_json::from_str::<ImportJournal>(&text).map_err(|e| e.to_string()))
                    {
                        Ok(journal) => *guard = Some(journal),
                        Err(err) => twarn!(
                            "runtime",
                            "忽略损坏的导入日志 {}：{}",
                            path.display(),
                            err
                        ),
                    }
                }
            }
        }
        if let Some(existing) = (*guard).clone() {
            if existing.signature == signature && existing.mode == mode_name {
                if let Some(stage) = &existing.pending_stage {
                    if mode == ImportMode::Merge {
                        return Err(format!(
                            "上次合并导入在阶段 {stage} 完成前中断，无法确认该阶段是否已写入；请确认数据后改用覆盖导入（Overwrite）重试"
                        ));
                    }
                    let mut cleared = existing.clone();
                    cleared.pending_stage = None;
                    Self::persist_import_journal_at(path.as_deref(), Some(&cleared))?;
                    *guard = Some(cleared.clone());
                    return Ok(cleared);
                }
                return Ok(existing);
            }
        }
        let fresh = ImportJournal {
            signature: signature.to_string(),
            mode: mode_name.to_string(),
            completed: Vec::new(),
            pending_stage: None,
        };
        Self::persist_import_journal_at(path.as_deref(), Some(&fresh))?;
        *guard = Some(fresh.clone());
        Ok(fresh)
    }

    fn run_import_stage<F>(
        &self,
        journal: &mut ImportJournal,
        stage: &str,
        mode: ImportMode,
        commit: F,
    ) -> Result<(), String>
    where
        F: FnOnce() -> Result<(), String>,
    {
        if journal.is_done(stage) {
            return Ok(());
        }
        if mode == ImportMode::Merge {
            // Persist intent before the non-idempotent stage commits so a
            // crash between commit and completion cannot be auto-retried.
            journal.pending_stage = Some(stage.to_string());
            if let Err(error) = Self::persist_import_journal_at(
                self.import_journal_path().as_deref(),
                Some(journal),
            ) {
                journal.pending_stage = None;
                return Err(error);
            }
            *self.import_journal.lock() = Some(journal.clone());
        }
        match commit() {
            Ok(()) => {
                if !journal.is_done(stage) {
                    journal.completed.push(stage.to_string());
                }
                journal.pending_stage = None;
                *self.import_journal.lock() = Some(journal.clone());
                if self.take_journal_completion_failure(stage) {
                    return Err(format!(
                        "写入导入日志失败：阶段 {stage} 完成记录落盘中断"
                    ));
                }
                Self::persist_import_journal_at(
                    self.import_journal_path().as_deref(),
                    Some(journal),
                )
            }
            Err(error) => {
                // The stage transaction failed before committing; clear the
                // unconfirmed intent so an explicit retry can resume from the
                // previously completed stages.
                if journal.pending_stage.is_some() {
                    journal.pending_stage = None;
                    *self.import_journal.lock() = Some(journal.clone());
                    if let Err(clear_error) = Self::persist_import_journal_at(
                        self.import_journal_path().as_deref(),
                        Some(journal),
                    ) {
                        twarn!(
                            "runtime",
                            "导入阶段 {} 失败后清除预写日志失败：{}",
                            stage,
                            clear_error
                        );
                    }
                }
                Err(error)
            }
        }
    }

    #[cfg(test)]
    fn take_journal_completion_failure(&self, stage: &str) -> bool {
        let mut hook = self.journal_completion_failure.lock();
        if hook.as_deref() == Some(stage) {
            *hook = None;
            true
        } else {
            false
        }
    }

    #[cfg(not(test))]
    fn take_journal_completion_failure(&self, _stage: &str) -> bool {
        false
    }

    fn clear_import_journal(&self) {
        *self.import_journal.lock() = None;
        if let Err(err) =
            Self::persist_import_journal_at(self.import_journal_path().as_deref(), None)
        {
            twarn!("runtime", "清除导入日志失败：{}", err);
        }
    }

    /// Single import entry point shared by the desktop command and the HTTP
    /// compat API. The desktop passes `Overwrite` (restore backup); the HTTP
    /// layer forwards the caller's mode (overwrite / merge).
    ///
    /// Guard discipline: pause capture, flush the pending snapshot so it
    /// cannot later overwrite imported rows, hold `operation` for the whole
    /// import, and only then swap in a fresh in-memory snapshot reloaded from
    /// the database. The previous HTTP path skipped all of this and raced the
    /// save loop: a flush batch captured before the import replayed a stale
    /// full-day replace over the imported day and silently dropped it.
    pub fn import(&self, text: &str, mode: ImportMode) -> Result<(), String> {
        if text.len() > MAX_IMPORT_BYTES {
            return Err("导入文件超过 100MB 限制".into());
        }
        let value: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let metadata: Vec<DayMetadata> = if value["schema"] == "flowdesk-desktop/v1"
            || value["schema"] == "keymouse-desktop/v1"
        {
            serde_json::from_value(value.get("metadata").cloned().unwrap_or(json!([])))
                .map_err(|e| e.to_string())?
        } else {
            Vec::new()
        };
        for d in &metadata {
            chrono::NaiveDate::parse_from_str(&d.date, "%Y-%m-%d").map_err(|_| "日统计日期无效")?;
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
                    || chrono::NaiveDate::parse_from_str(&r.date, "%Y-%m-%d").is_err()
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
        let mut journal =
            self.prepare_import_journal(&Self::import_signature(text, mode), mode)?;
        let paused = {
            let mut d = self.data.write();
            let previous = d.paused;
            d.paused = true;
            previous
        };
        if let Err(error) = self.flush() {
            self.data.write().paused = paused;
            return Err(error);
        }
        let _operation = self.operation.lock();
        let mut db = self.db.lock();
        let result = (|| {
            self.run_import_stage(&mut journal, "day_stats", mode, || {
                db.import_from_json_with_dates(&legacy.to_string(), mode, import_dates)
            })?;
            for (index, meta) in metadata.into_iter().enumerate() {
                let stage = format!("metadata:{index}:{}", meta.date);
                self.run_import_stage(&mut journal, &stage, mode, || {
                    db.import_daily_summary(&meta.date, meta.peak_kps, meta.peak_cps, mode)?;
                    db.import_daily_app_stats(&meta.date, &meta.apps, mode)
                })?;
            }
            self.run_import_stage(&mut journal, "activity", mode, || {
                let mut activity = self.activity.lock();
                match mode {
                    ImportMode::Merge => activity.merge_import(&rows),
                    ImportMode::Overwrite => {
                        activity.replace_import_dates(&rows, &affected_dates)
                    }
                }
            })?;
            if let Some(fg) = &foreground_rows {
                self.run_import_stage(&mut journal, "foreground", mode, || {
                    self.foreground.import_backup(fg, mode)
                })?;
            }
            if let Some(net) = &network_rows {
                self.run_import_stage(&mut journal, "network", mode, || {
                    self.network.import_backup(net, mode)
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
                    loaded.paused = paused;
                    {
                        let guard = self.data.read();
                        loaded.revision = Arc::clone(&guard.revision);
                        loaded.persist_revision = Arc::clone(&guard.persist_revision);
                    }
                    loaded.revision.fetch_add(1, Ordering::Relaxed);
                    loaded.persist_revision.fetch_add(1, Ordering::Relaxed);
                    *self.data.write() = loaded;
                    self.change_tx.send_modify(|_| ());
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
                    // flushed over the partially imported database.
                    self.change_tx.send_modify(|_| ());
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
                self.change_tx.send_modify(|_| ());
                return Err(format!("导入已写入数据库，但重新加载今日统计失败：{err}"));
            }
        };
        loaded.paused = paused;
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
        self.clear_import_journal();
        // Pick up the restored pause state promptly (and re-baseline counters
        // after the import fence in `NetworkMonitor::import_backup`).
        self.network.wake();
        Ok(())
    }
}
/// Block on changes when clean; arm one fixed deadline only while dirty.
async fn save_loop(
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
fn handle_save_task_result(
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

/// Normalize a relative database path and reject anything that could escape
/// its designated `db` directory. Absolute paths and `:memory:` are returned as
/// `None` because they are explicit operator choices rather than portable
/// relative paths.
fn relative_db_path(file: &str) -> Result<Option<PathBuf>, String> {
    if file == ":memory:" {
        return Ok(None);
    }
    let path = Path::new(file);
    if path.as_os_str().is_empty() {
        return Err("数据库路径不能为空".into());
    }
    if path.is_absolute() {
        return Ok(None);
    }
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => normalized.push(part),
            Component::CurDir => {}
            Component::ParentDir => {
                return Err(format!("数据库相对路径不能逃出 db 目录: {file}"));
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(format!("数据库路径无效: {file}"));
            }
        }
    }
    if normalized.as_os_str().is_empty() {
        return Err(format!("数据库路径无效: {file}"));
    }
    Ok(Some(normalized))
}

/// Resolve a configured database path against the portable `db` directory.
/// Relative paths are validated so `..` cannot escape it; absolute paths are
/// kept untouched for backwards compatibility with explicit operator configs.
fn resolve_db_path(file: &mut String, dir: &Path) -> Result<(), String> {
    if let Some(relative) = relative_db_path(file)? {
        *file = dir.join(relative).to_string_lossy().to_string();
    }
    Ok(())
}

fn validate_config_db_paths(cfg: &Config) -> Result<(), String> {
    relative_db_path(&cfg.database.sqlite.path)?;
    if let Some(fallback) = &cfg.database.mongodb.fallback {
        relative_db_path(&fallback.path)?;
    }
    Ok(())
}

/// Resolve a configured log file against the portable `logs` directory.
/// Relative paths accept only normal components and must not escape; a single
/// legacy leading `logs` component (from the default `logs/monitor.log`) is
/// stripped because `log_dir` already points at `logs`. Absolute paths are
/// explicit operator choices and stay untouched.
fn resolve_log_path(file: &mut String, log_dir: &Path) -> Result<(), String> {
    if file.trim().is_empty() {
        return Err("日志路径不能为空".into());
    }
    let path = Path::new(file);
    if path.is_absolute() {
        return Ok(());
    }
    let mut parts: Vec<&std::ffi::OsStr> = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => parts.push(part),
            Component::CurDir => {}
            Component::ParentDir => {
                return Err(format!("日志相对路径不能逃出 logs 目录: {file}"));
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(format!("日志路径无效: {file}"));
            }
        }
    }
    if parts.first().and_then(|part| part.to_str()) == Some("logs") {
        parts.remove(0);
    }
    if parts.is_empty() {
        return Err(format!("日志路径无效: {file}"));
    }
    let mut relative = PathBuf::new();
    for part in parts {
        relative.push(part);
    }
    *file = log_dir.join(relative).to_string_lossy().to_string();
    Ok(())
}

/// Copy, never move, the old per-user app-data databases into the portable
/// `db` directory on first run. The originals stay untouched so a rollback to
/// a previous build keeps working, and an interrupted copy just retries.
///
/// Only the two main databases are migrated. Their `-wal`/`-shm` sidecars are
/// deliberately NOT copied: replaying a stale WAL over a newer main file can
/// silently revert months of history. `copy_database_consistently` opens each
/// source read-only and uses `VACUUM INTO`, which folds any committed WAL
/// content into a single static image with no sidecars.
fn migrate_legacy_databases(db_dir: &Path) {
    let Some(appdata) = std::env::var_os("APPDATA") else {
        return;
    };
    let root = std::path::PathBuf::from(appdata);
    // Read both directory names: the first is a pre-release build,
    // the second is the original identity used by older installs.
    let legacy_dirs = [
        root.join("dev.input.desktop"),
        root.join("top.keymouse.monitor"),
    ];
    for file in ["monitor.sqlite", "activity.sqlite"] {
        let target = db_dir.join(file);
        // Never clobber data that is already newer here; a partially
        // migrated run leaves both sides intact.
        if target.exists() {
            continue;
        }
        for legacy_dir in &legacy_dirs {
            let source = legacy_dir.join(file);
            if !source.exists() {
                continue;
            }
            match crate::storage::copy_database_consistently(&source, &target) {
                Ok(()) => {
                    tinfo!("storage", "已从 {} 迁移 {}", legacy_dir.display(), file);
                    break;
                }
                Err(e) => twarn!("storage", "迁移 {} 失败：{}", file, e),
            }
        }
    }
}

fn load_config(dir: &Path, mode: RuntimeMode) -> Result<Config, String> {
    match mode {
        RuntimeMode::TestIsolated => Ok(Config::default()),
        RuntimeMode::DesktopPortable => {
            let exe_dir = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(Path::to_path_buf));
            let cwd = std::env::current_dir().ok();
            let config = load_config_with(dir, exe_dir.as_deref(), cwd.as_deref())?;
            // Best-effort: the portable config holds Mongo credentials and the
            // E2E passphrase; restrict it to the current user and SYSTEM
            // instead of inheriting the executable directory's ACL.
            harden_private_path(&dir.join("config.json"));
            Ok(config)
        }
        RuntimeMode::CompatService => load_config_with(dir, None, Some(dir)),
    }
}

/// Best-effort DACL hardening for files/directories holding portable secrets
/// or statistics. Failures only warn; startup must not be blocked.
fn harden_private_path(path: &Path) {
    if let Err(error) = crate::security::restrict_to_current_user(path) {
        twarn!(
            "runtime",
            "收紧 {} 权限失败（便携目录需保持用户私有）：{}",
            path.display(),
            error
        );
    }
}

/// Reject a whitespace-only `sync.passphrase` (which used to silently disable
/// E2E encryption); `null` and `""` remain explicit plaintext choices.
fn validate_sync_passphrase(cfg: &Config) -> Result<(), String> {
    if let Some(sync) = cfg.database.mongodb.sync.as_ref() {
        sync.validate_passphrase()
            .map_err(|e| format!("config.json 无效: {e}"))?;
    }
    Ok(())
}

/// Load (or create) `dir/config.json`. Relative database paths are persisted
/// as relative strings so moving a portable directory keeps pointing at the
/// moved `db` folder; they are resolved and containment-checked by
/// [`prepare_runtime_config`]. Legacy executable fallback and bare
/// working-directory database adoption are only used when explicit paths are
/// supplied: portable desktop passes its exe/cwd directories, while compat
/// service passes its working directory as `cwd` to preserve bare-db adoption.
fn load_config_with(
    dir: &Path,
    exe_dir: Option<&Path>,
    cwd: Option<&Path>,
) -> Result<Config, String> {
    let target = dir.join("config.json");
    if !target.exists() {
        // Config lives beside the executable; the database directory never
        // holds a config. Only inherit from an old config found next to the
        // executable itself, so launching from an unrelated folder cannot
        // silently bind this app to that folder's database.
        let old = exe_dir.filter(|p| *p != dir && p.join("config.json").exists());
        let mut cfg = if let Some(old) = old {
            let cfg: Config = serde_json::from_str(
                &std::fs::read_to_string(old.join("config.json")).map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
            cfg
        } else {
            Config::default()
        };
        // Existing bare monitor.sqlite without config: keep its absolute path.
        if old.is_none() {
            if let Some(cwd) = cwd {
                if cwd.join("monitor.sqlite").exists() {
                    cfg.database.sqlite.path = cwd.join("monitor.sqlite").to_string_lossy().into();
                }
            }
        }
        validate_sync_passphrase(&cfg)?;
        validate_config_db_paths(&cfg)?;
        std::fs::write(
            &target,
            serde_json::to_string_pretty(&cfg).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    let cfg: Config =
        serde_json::from_str(&std::fs::read_to_string(target).map_err(|e| e.to_string())?)
            .map_err(|e| format!("config.json 无效: {}", e))?;
    // Every declared sync mode now drains on reconnect; reject unknown values
    // so a typo cannot silently disable backup reconciliation.
    let modes = [
        cfg.database.sqlite.backup.as_ref().map(|b| &b.sync_mode),
        cfg.database.mongodb.fallback.as_ref().map(|f| &f.sync_mode),
    ];
    for mode in modes.into_iter().flatten() {
        if !matches!(mode, FallbackSyncMode::Immediate | FallbackSyncMode::Tick) {
            return Err("config.json 无效: sync_mode 只支持 immediate 或 tick".into());
        }
    }
    validate_sync_passphrase(&cfg)?;
    validate_config_db_paths(&cfg)?;
    Ok(cfg)
}

/// Prepare the effective config and its isolated data directories for `dir`.
/// All relative databases resolve under `dir/db` and relative logs under
/// `dir/logs`; `TestIsolated` never reads or writes a user config file.
fn prepare_runtime_config(
    dir: &Path,
    mode: RuntimeMode,
) -> Result<(Config, PathBuf, PathBuf), String> {
    let db_dir = dir.join("db");
    let log_dir = dir.join("logs");
    std::fs::create_dir_all(&db_dir).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&log_dir).map_err(|e| e.to_string())?;
    if mode == RuntimeMode::DesktopPortable {
        // Portable databases and logs (and files created inside later) must be
        // private to the current user; config.json is hardened in load_config
        // right after it is created/read.
        harden_private_path(&db_dir);
        harden_private_path(&log_dir);
    }
    let mut config = load_config(dir, mode)?;
    resolve_db_path(&mut config.database.sqlite.path, &db_dir)?;
    if let Some(fallback) = &mut config.database.mongodb.fallback {
        resolve_db_path(&mut fallback.path, &db_dir)?;
    }
    // A relative log file is placed under the sibling `logs` directory; an
    // absolute path from config keeps its location. Legacy configs storing
    // the default `logs/monitor.log` must not nest into `logs/logs/...`.
    resolve_log_path(&mut config.log.file, &log_dir)?;
    if let Some(parent) = Path::new(&config.log.file).parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    Ok((config, db_dir, log_dir))
}
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    pub(crate) fn runtime_with_db(db: Database) -> Runtime {
        let data = MonitorData::new(&db).unwrap();
        let (changes, _) = watch::channel(());
        let (shutdown, _) = watch::channel(false);
        Runtime {
            input_feedback: Arc::new(listener::InputFeedback::default()),
            operation: Mutex::new(()),
            change_tx: changes,
            client_count: Arc::new(AtomicUsize::new(0)),
            data: Arc::new(RwLock::new(data)),
            db: Arc::new(Mutex::new(db)),
            activity: Mutex::new(ActivityStore::open(Path::new(":memory:")).unwrap()),
            app_monitor: Arc::new(AppMonitor::new()),
            foreground: crate::foreground_time::Sampler::new(
                Path::new(":memory:"),
                Arc::new(AppMonitor::new()),
            )
            .unwrap(),
            fg_stop: Mutex::new(None),
            network: crate::network_monitor::NetworkMonitor::new(
                Path::new(":memory:"),
                Path::new(""),
                Config::default().network.enabled,
                Arc::new(|| false),
            )
            .unwrap(),
            network_stop: Mutex::new(None),
            config: Config::default(),
            data_dir: PathBuf::new(),
            import_journal: Mutex::new(None),
            last_save_error: Mutex::new(None),
            last_saved: Mutex::new(None),
            archive_status: Mutex::new(ArchiveStatus::default()),
            shutdown,
            timer: Mutex::new(None),
            report_cache: Mutex::new(None),
            previous_cache: Mutex::new(None),
            history_cache: Mutex::new(Vec::new()),
            day_base_load_hook: Mutex::new(None),
            journal_completion_failure: Mutex::new(None),
        }
    }
    #[cfg(test)]
    pub(crate) fn runtime_with_config(config: Config, db: Database) -> Runtime {
        let mut runtime = runtime_with_db(db);
        runtime.config = config;
        runtime
    }
    fn runtime() -> Runtime {
        runtime_with_db(Database::new(":memory:"))
    }
    fn seed(rt: &Runtime) {
        let mut d = rt.data.write();
        for _ in 0..7 {
            d.record_event(
                "a",
                crate::data::EventKind::Keyboard,
                &std::sync::Arc::from("test.exe"),
            );
        }
        for _ in 0..3 {
            d.record_event(
                "m_left",
                crate::data::EventKind::MouseClick,
                &std::sync::Arc::from("test.exe"),
            );
        }
        d.record_event(
            "m_scroll_up",
            crate::data::EventKind::Other,
            &std::sync::Arc::from("test.exe"),
        );
    }
    fn seed_old_activity(rt: &Runtime, app: &str) -> String {
        let time = Utc::now() - Duration::days(200);
        let minute = time.timestamp().div_euclid(60) * 60;
        let date = time.format("%Y-%m-%d").to_string();
        let bucket = analytics::Bucket {
            minute,
            date: date.clone(),
            app: app.into(),
            keys: 4,
            active_mask: 3,
            ..Default::default()
        };
        rt.activity
            .lock()
            .flush(&BTreeMap::from([((minute, app.into()), bucket)]))
            .unwrap();
        date
    }
    #[test]
    fn optional_archive_runs_after_save_and_remains_in_streamed_backup() {
        let mut rt = runtime();
        rt.config.activity_archive.enabled = true;
        rt.config.activity_archive.keep_days = 1;
        let old = seed_old_activity(&rt, "old.exe");
        seed(&rt);
        rt.flush().unwrap();
        assert_eq!(rt.archive_status.lock().rows, 1);
        assert!(rt.archive_status.lock().error.is_none());
        assert!(!rt.data.read().has_pending_changes());
        let backup = rt.export_snapshot().unwrap();
        let value: Value = serde_json::from_str(&backup).unwrap();
        assert_eq!(
            value["activity"]
                .as_array()
                .unwrap()
                .iter()
                .find(|b| b["app"] == "old.exe")
                .unwrap()["keys"],
            4
        );
        let restored = runtime();
        restored.import(&backup, ImportMode::Overwrite).unwrap();
        restored.import(&backup, ImportMode::Overwrite).unwrap();
        let report = restored.report(&old, &old).unwrap();
        assert_eq!(report["current"]["activity"]["apps"][0]["app"], "old.exe");
        assert_eq!(report["current"]["activity"]["apps"][0]["keys"], 4);
    }
    #[test]
    fn archive_failure_does_not_retry_a_successfully_committed_delta() {
        let mut rt = runtime();
        rt.config.activity_archive.enabled = true;
        rt.config.activity_archive.keep_days = 1;
        let old = seed_old_activity(&rt, &"x".repeat(4097));
        seed(&rt);
        rt.flush().unwrap();
        assert!(rt.archive_status.lock().error.is_some());
        assert!(rt.last_save_error.lock().is_none());
        assert!(!rt.data.read().has_pending_changes());
        rt.flush().unwrap();
        assert_eq!(rt.activity.lock().range(&old, &old).unwrap()[0].keys, 4);
        let today = rt.data.read().today.clone();
        let report = rt.report(&today, &today).unwrap();
        assert_eq!(report["current"]["activity"]["apps"][0]["keys"], 7);
    }
    #[test]
    fn live_count_baseline_matches_report_and_memory_snapshot_without_saving() {
        let rt = runtime();
        seed(&rt);
        let day = rt.data.read().today.clone();
        let report = rt.report(&day, &day).unwrap();
        let baseline = &report["current"]["live_counts"];
        assert_eq!(baseline["days"][&day]["a"], 7);
        let revision = baseline["revision"].as_u64().unwrap();
        seed(&rt);
        let updates = rt.live_key_counts();
        let a = updates.iter().find(|u| u.key == "a").unwrap();
        assert_eq!(a.count, 14);
        assert_eq!(a.date, day);
        assert!(a.revision > revision);
        assert!(rt.data.read().has_pending_changes());
        rt.flush().unwrap();
        let fresh = rt.report(&day, &day).unwrap();
        assert_eq!(fresh["current"]["counts"]["a"], 14);
        assert_eq!(fresh["current"]["live_counts"]["days"][&day]["a"], 14);
        assert!(
            fresh["current"]["live_counts"]["revision"]
                .as_u64()
                .unwrap()
                > a.revision
        );
    }
    #[test]
    fn read_only_snapshot_keeps_pending_and_restores_exactly_once() {
        let rt = runtime();
        seed(&rt);
        rt.flush().unwrap();
        seed(&rt);
        let revision = rt.data.read().revision();
        let backup = rt.export_snapshot().unwrap();
        assert!(rt.data.read().has_pending_changes());
        assert_eq!(rt.data.read().revision(), revision);
        let value: Value = serde_json::from_str(&backup).unwrap();
        assert_eq!(value["unflushed_snapshot"], true);
        assert!(value["save_error"].is_null());
        let restored = runtime();
        restored.import(&backup, ImportMode::Overwrite).unwrap();
        restored.import(&backup, ImportMode::Overwrite).unwrap();
        let today = Local::now().format("%Y-%m-%d").to_string();
        let r = restored.report(&today, &today).unwrap();
        assert_eq!(r["current"]["totals"]["total"], 22);
        assert_eq!(r["current"]["apps"][0]["keys"], 14);
        assert_eq!(r["current"]["activity"]["apps"][0]["keys"], 14);
    }
    #[test]
    fn failed_companion_save_still_exports_live_data_without_double_counting() {
        let rt = runtime();
        seed(&rt);
        rt.activity.lock().block_writes_for_test();
        let backup = rt.export().unwrap();
        assert!(rt.data.read().has_pending_changes());
        let value: Value = serde_json::from_str(&backup).unwrap();
        assert_eq!(value["unflushed_snapshot"], true);
        assert!(value["save_error"].as_str().unwrap().contains("readonly"));
        // The day DB already saved successfully; the backup must not add it.
        let restored = runtime();
        restored.import(&backup, ImportMode::Overwrite).unwrap();
        let today = Local::now().format("%Y-%m-%d").to_string();
        let r = restored.report(&today, &today).unwrap();
        assert_eq!(r["current"]["totals"]["total"], 11);
        assert_eq!(r["current"]["apps"][0]["keys"], 7);
        assert_eq!(r["current"]["activity"]["apps"][0]["keys"], 7);
    }
    #[tokio::test]
    async fn save_loop_is_idle_when_clean_and_commits_during_continuous_input() {
        let rt = Arc::new(runtime());
        let (stop, rx) = watch::channel(false);
        let timer = tokio::spawn(save_loop(
            rt.clone(),
            std::time::Duration::from_millis(20),
            rx,
        ));
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(rt.last_saved.lock().is_none());
        let producer_rt = rt.clone();
        let producer = tokio::spawn(async move {
            for _ in 0..100 {
                producer_rt.data.write().record_event(
                    "a",
                    crate::data::EventKind::Keyboard,
                    &Arc::from("test.exe"),
                );
                producer_rt.change_tx.send_modify(|_| ());
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        });
        tokio::time::timeout(std::time::Duration::from_millis(250), async {
            while rt.last_saved.lock().is_none() {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("continuous input must not postpone the save deadline");
        assert!(!producer.is_finished());
        producer.abort();
        let _ = stop.send(true);
        timer.await.unwrap();
        rt.flush().unwrap();
        assert!(!rt.data.read().has_pending_changes());
    }
    #[tokio::test]
    async fn failed_stop_keeps_save_loop_and_foreground_sampler_running() {
        use std::sync::atomic::AtomicBool;
        let rt = Arc::new(runtime());
        seed(&rt);
        rt.activity.lock().block_writes_for_test();
        let fg_start = crate::foreground_time::now_secs() - 10;
        rt.foreground
            .on_focus_change(Arc::from("code.exe"), 0, fg_start)
            .unwrap();
        let stop_rx = rt.shutdown.subscribe();
        let timer = tokio::spawn(save_loop(
            rt.clone(),
            std::time::Duration::from_millis(20),
            stop_rx,
        ));
        *rt.timer.lock() = Some(timer);
        let fg_flag = Arc::new(AtomicBool::new(true));
        *rt.fg_stop.lock() = Some(fg_flag.clone());

        let err = rt.stop().await.expect_err("first flush must fail");
        assert!(err.contains("readonly"), "{err}");
        assert!(!rt.data.read().paused, "previous paused state restored");
        assert!(rt.timer.lock().is_some(), "save loop must stay alive");
        assert!(
            rt.fg_stop.lock().is_some(),
            "foreground flag must stay alive"
        );
        assert!(fg_flag.load(Ordering::Relaxed));
        assert!(
            rt.foreground
                .report("0001-01-01", "9999-12-31")
                .unwrap()
                .is_empty(),
            "failed stop must not seal the foreground session"
        );

        rt.activity.lock().unblock_writes_for_test();
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while rt.last_saved.lock().is_none() || rt.data.read().has_pending_changes() {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("save loop must keep retrying after a failed stop");
        let today = rt.data.read().today.clone();
        assert_eq!(
            rt.db.lock().get_stats_for_day(&today).get("a"),
            Some(&7)
        );

        rt.stop().await.expect("second stop succeeds");
        assert!(rt.timer.lock().is_none());
        assert!(rt.fg_stop.lock().is_none());
        assert!(!fg_flag.load(Ordering::Relaxed));
        assert!(
            !rt.foreground
                .report("0001-01-01", "9999-12-31")
                .unwrap()
                .is_empty(),
            "successful stop seals the foreground session"
        );
    }
    #[tokio::test]
    async fn save_loop_reports_panicking_flush_task() {
        let rt = runtime();
        let changes = rt.change_receiver();
        let result = tokio::task::spawn_blocking(|| -> () { panic!("boom") }).await;
        let join_error = result.expect_err("blocking save task must panic");
        handle_save_task_result(&rt, Err(join_error));
        let error = rt
            .last_save_error
            .lock()
            .clone()
            .expect("save error must be recorded");
        assert!(error.starts_with("保存任务异常退出："), "{error}");
        assert!(changes.has_changed().unwrap());
    }
    #[test]
    fn clean_flush_does_not_write_notify_or_invalidate_cache() {
        let rt = runtime();
        seed(&rt);
        rt.flush().unwrap();
        let today = Local::now().format("%Y-%m-%d").to_string();
        rt.report(&today, &today).unwrap();
        let changes = rt.change_receiver();
        let revision = rt.data.read().revision();
        let saved = rt.last_saved.lock().clone();
        rt.flush().unwrap();
        assert!(!changes.has_changed().unwrap());
        assert_eq!(rt.data.read().revision(), revision);
        assert_eq!(*rt.last_saved.lock(), saved);
        assert!(rt.report_cache.lock().is_some());
    }
    #[test]
    fn tray_releases_ui_caches_without_affecting_capture() {
        let rt = runtime();
        seed(&rt);
        let today = Local::now().format("%Y-%m-%d").to_string();
        let before = rt.report(&today, &today).unwrap();
        assert!(rt.report_cache.lock().is_some());
        rt.release_ui_memory();
        assert!(rt.report_cache.lock().is_none());
        assert!(rt.previous_cache.lock().is_none());
        assert_eq!(rt.report(&today, &today).unwrap(), before);
        assert!(!rt.data.read().paused);
    }
    #[test]
    fn live_counts_do_not_double_count_after_flush() {
        let rt = runtime();
        seed(&rt);
        let today = Local::now().format("%Y-%m-%d").to_string();
        let before = rt.report(&today, &today).unwrap();
        rt.flush().unwrap();
        let after = rt.report(&today, &today).unwrap();
        assert_eq!(before["current"]["totals"], after["current"]["totals"]);
        assert_eq!(after["current"]["totals"]["total"], 11);
        assert_eq!(
            before["current"]["activity"]["active_seconds"],
            after["current"]["activity"]["active_seconds"]
        );
    }
    #[test]
    fn report_cache_reuses_result_and_invalidates_on_new_event() {
        let rt = runtime();
        seed(&rt);
        let today = Local::now().format("%Y-%m-%d").to_string();

        let first = rt.report(&today, &today).unwrap();
        // No data changed: the cached value must be served unchanged.
        let second = rt.report(&today, &today).unwrap();
        assert_eq!(first, second);

        // A new input event bumps the revision and must invalidate the cache.
        rt.data.write().record_event(
            "b",
            crate::data::EventKind::Keyboard,
            &std::sync::Arc::from("test.exe"),
        );
        let third = rt.report(&today, &today).unwrap();
        assert_eq!(third["current"]["totals"]["total"], 12);
        assert_ne!(third, first);
    }

    #[test]
    fn live_events_reuse_persisted_report_and_archived_day_summaries() {
        let rt = runtime();
        let archived_at = Local::now() - Duration::days(2);
        let archived_minute = archived_at.timestamp().div_euclid(60) * 60;
        let archived_date = archived_at.format("%Y-%m-%d").to_string();
        let today = Local::now().format("%Y-%m-%d").to_string();
        {
            let mut activity = rt.activity.lock();
            activity
                .replace_import(&[crate::analytics::Bucket {
                    minute: archived_minute,
                    date: archived_date.clone(),
                    app: "old.exe".into(),
                    keys: 7,
                    clicks: 2,
                    scrolls: 0,
                    active_mask: 3,
                }])
                .unwrap();
            let cutoff = crate::activity_archive::utc_day(archived_minute) + 1;
            activity.archive_one_day(cutoff).unwrap().unwrap();
        }
        let first = rt.report(&archived_date, &today).unwrap();
        assert_eq!(first["current"]["activity"]["apps"][0]["app"], "old.exe");
        let base_calls = rt.activity.lock().persisted_base_calls_for_test();
        assert_eq!(rt.activity.lock().archive_decode_count_for_test(), 1);

        for _ in 0..3 {
            rt.data.write().record_event(
                "a",
                crate::data::EventKind::Keyboard,
                &Arc::from("live.exe"),
            );
        }
        let second = rt.report(&archived_date, &today).unwrap();
        assert_eq!(second["current"]["totals"]["total"], 3);
        assert_eq!(rt.activity.lock().persisted_base_calls_for_test(), base_calls);
        assert_eq!(rt.activity.lock().archive_decode_count_for_test(), 1);

        rt.flush().unwrap();
        let third = rt.report(&archived_date, &today).unwrap();
        assert_eq!(third["current"]["totals"]["total"], 3);
        assert_eq!(
            rt.activity.lock().persisted_base_calls_for_test(),
            base_calls + 2
        );
        // The save rescans raw rows but reuses cached archive day summaries
        // instead of decompressing historical payloads again.
        assert_eq!(rt.activity.lock().archive_decode_count_for_test(), 1);

        rt.data.write().record_event(
            "b",
            crate::data::EventKind::Keyboard,
            &Arc::from("live.exe"),
        );
        let fourth = rt.report(&archived_date, &today).unwrap();
        assert_eq!(fourth["current"]["totals"]["total"], 4);
        assert_eq!(
            rt.activity.lock().persisted_base_calls_for_test(),
            base_calls + 2
        );
        assert_eq!(rt.activity.lock().archive_decode_count_for_test(), 1);
    }

    #[test]
    fn backup_restore_is_idempotent_and_includes_activity() {
        let rt = runtime();
        seed(&rt);
        let text = rt.export().unwrap();
        let restored = runtime();
        restored.import(&text, ImportMode::Overwrite).unwrap();
        restored.import(&text, ImportMode::Overwrite).unwrap();
        let today = Local::now().format("%Y-%m-%d").to_string();
        let r = restored.report(&today, &today).unwrap();
        assert_eq!(r["current"]["totals"]["total"], 11);
        assert_eq!(r["current"]["activity"]["session_count"], 1);
        assert_eq!(r["current"]["apps"][0]["keys"], 7);
    }
    #[test]
    fn scroll_is_not_a_click() {
        let t = classify(&HashMap::from([
            ("a".into(), 10),
            ("m_left".into(), 3),
            ("m_scroll_up".into(), 8),
        ]));
        assert_eq!((t.keys, t.clicks, t.scrolls, t.total), (10, 3, 8, 21));
    }

    #[test]
    fn import_rejects_negative_minute_timestamps() {
        // -60 % 60 == 0 in Rust, so the modulo check alone accepted negative
        // minutes and produced pre-1970 session timestamps.
        let rt = runtime();
        let bad = json!({
            "schema": "flowdesk-desktop/v1",
            "legacy": {},
            "activity": [{
                "minute": -60,
                "date": "2026-01-01",
                "app": "test.exe",
                "keys": 1,
                "clicks": 0,
                "scrolls": 0,
                "active_mask": 1
            }],
            "metadata": []
        })
        .to_string();
        assert!(rt.import(&bad, ImportMode::Overwrite).is_err());
    }

    /// Regression for the old HTTP import path: it called the database
    /// directly without pausing capture or flushing first, so a save batch
    /// captured before the import replayed a stale full-day replace over the
    /// imported day and silently dropped it. The shared guard (pause → flush →
    /// import → reload snapshot) must leave the live view EXACTLY at the
    /// imported counts, with no residue from the unflushed session.
    #[test]
    fn import_overwrite_replaces_unflushed_live_counts() {
        let rt = runtime();
        seed(&rt); // 7 keys + 3 clicks + 1 scroll, all unflushed
        assert!(rt.data.read().has_pending_changes());
        let today = Local::now().format("%Y-%m-%d").to_string();
        let imported = json!({
            "records": { &today: { "a": 100u64 } }
        })
        .to_string();
        rt.import(&imported, ImportMode::Overwrite).unwrap();
        let live = rt.data.read().get_key_counts();
        assert_eq!(
            live.get("a"),
            Some(&100),
            "live view must equal the imported snapshot"
        );
        assert_eq!(
            live.len(),
            1,
            "no residue from the unflushed session may survive"
        );
        assert!(
            !rt.data.read().has_pending_changes(),
            "imported snapshot is the persisted truth"
        );
        // The saved database holds the imported day too.
        assert_eq!(rt.db.lock().get_stats_for_day(&today).get("a"), Some(&100));
        // And a fresh report does not resurrect the pre-import counts.
        let r = rt.report(&today, &today).unwrap();
        assert_eq!(r["current"]["totals"]["total"], 100);
    }

    #[test]
    fn partial_import_failure_reloads_snapshot_from_database() {
        let today = Local::now().format("%Y-%m-%d").to_string();
        let mut db = Database::new(":memory:");
        db.upsert_daily_summary(&today, 500, 400).unwrap();
        let rt = runtime_with_db(db);
        seed(&rt);
        rt.flush().unwrap();

        // Fail the activity stage after day-stats and metadata have already
        // been written to the database.
        rt.activity.lock().block_writes_for_test();
        let minute = Utc::now().timestamp().div_euclid(60) * 60;
        let imported = json!({
            "schema": "flowdesk-desktop/v1",
            "legacy": { "records": { &today: { "a": 100u64 } } },
            "metadata": [{
                "date": &today,
                "peak_kps": 5u64,
                "peak_cps": 4u64,
                "apps": { "test.exe": [3u64, 2u64] }
            }],
            "activity": [{
                "minute": minute,
                "date": &today,
                "app": "test.exe",
                "keys": 9,
                "clicks": 0,
                "scrolls": 0,
                "active_mask": 1
            }]
        })
        .to_string();
        rt.import(&imported, ImportMode::Overwrite)
            .expect_err("activity store is blocked");
        assert!(!rt.data.read().paused, "previous paused state restored");
        let live = rt.data.read().get_key_counts();
        assert_eq!(live.get("a"), Some(&100));
        assert_eq!(live.len(), 1, "snapshot must match committed DB rows");
        {
            let db = rt.db.lock();
            assert_eq!(db.get_daily_summary(&today), Some((5, 4)));
            assert_eq!(
                db.get_daily_app_stats_range(&today, &today).get("test.exe"),
                Some(&(3, 2))
            );
        }

        // Unblock and add a live event: flushing must preserve the imported
        // rows instead of replaying the pre-import snapshot (a=7 + clicks).
        rt.activity.lock().unblock_writes_for_test();
        rt.data.write().record_event(
            "a",
            crate::data::EventKind::Keyboard,
            &std::sync::Arc::from("test.exe"),
        );
        rt.flush().unwrap();
        assert_eq!(
            rt.db.lock().get_stats_for_day(&today).get("a"),
            Some(&101)
        );
        let report = rt.report(&today, &today).unwrap();
        assert_eq!(report["current"]["totals"]["total"], 101);
    }

    #[test]
    fn merge_import_retry_after_activity_failure_applies_once() {
        let rt = runtime();
        let today = Local::now().format("%Y-%m-%d").to_string();
        let minute = Utc::now().timestamp().div_euclid(60) * 60;
        let backup = json!({
            "schema": "flowdesk-desktop/v1",
            "legacy": { "records": { &today: { "a": 100u64 } } },
            "metadata": [{
                "date": &today,
                "peak_kps": 50u64,
                "peak_cps": 40u64,
                "apps": { "test.exe": [3u64, 2u64] }
            }],
            "activity": [{
                "minute": minute,
                "date": &today,
                "app": "test.exe",
                "keys": 9,
                "clicks": 2,
                "scrolls": 1,
                "active_mask": 1
            }],
            "foreground": [{ "date": &today, "app": "test.exe", "seconds": 30u64 }]
        })
        .to_string();

        rt.activity.lock().block_writes_for_test();
        assert!(rt.import(&backup, ImportMode::Merge).is_err());
        // Day stats and metadata committed before activity failed.
        assert_eq!(rt.data.read().get_key_counts().get("a"), Some(&100));
        rt.activity.lock().unblock_writes_for_test();

        rt.import(&backup, ImportMode::Merge).unwrap();
        {
            let db = rt.db.lock();
            assert_eq!(db.get_stats_for_day(&today).get("a"), Some(&100));
            assert_eq!(
                db.get_daily_app_stats_range(&today, &today).get("test.exe"),
                Some(&(3, 2))
            );
            assert_eq!(db.get_daily_summary(&today), Some((50, 40)));
        }
        let report = rt.report(&today, &today).unwrap();
        assert_eq!(report["current"]["activity"]["apps"][0]["keys"], 9);
        let fg = rt.foreground.snapshot().unwrap();
        assert_eq!(fg.len(), 1);
        assert_eq!(fg[0].seconds, 30);
    }

    #[test]
    fn merge_import_retry_after_foreground_failure_applies_once() {
        let rt = runtime();
        let today = Local::now().format("%Y-%m-%d").to_string();
        let minute = Utc::now().timestamp().div_euclid(60) * 60;
        let backup = json!({
            "schema": "flowdesk-desktop/v1",
            "legacy": { "records": { &today: { "a": 100u64 } } },
            "metadata": [{
                "date": &today,
                "peak_kps": 50u64,
                "peak_cps": 40u64,
                "apps": { "test.exe": [3u64, 2u64] }
            }],
            "activity": [{
                "minute": minute,
                "date": &today,
                "app": "test.exe",
                "keys": 9,
                "clicks": 2,
                "scrolls": 1,
                "active_mask": 1
            }],
            "foreground": [{ "date": &today, "app": "test.exe", "seconds": 30u64 }]
        })
        .to_string();

        rt.foreground.block_writes_for_test();
        assert!(rt.import(&backup, ImportMode::Merge).is_err());
        rt.foreground.unblock_writes_for_test();

        rt.import(&backup, ImportMode::Merge).unwrap();
        {
            let db = rt.db.lock();
            assert_eq!(db.get_stats_for_day(&today).get("a"), Some(&100));
            assert_eq!(
                db.get_daily_app_stats_range(&today, &today).get("test.exe"),
                Some(&(3, 2))
            );
        }
        let report = rt.report(&today, &today).unwrap();
        assert_eq!(
            report["current"]["activity"]["apps"][0]["keys"], 9,
            "activity must not be re-applied on retry"
        );
        let fg = rt.foreground.snapshot().unwrap();
        assert_eq!(fg.len(), 1);
        assert_eq!(fg[0].seconds, 30);
    }

    #[test]
    fn merge_import_same_backup_twice_applies_twice() {
        let rt = runtime();
        let today = Local::now().format("%Y-%m-%d").to_string();
        let backup = json!({
            "schema": "flowdesk-desktop/v1",
            "legacy": { "records": { &today: { "a": 100u64 } } },
            "metadata": [{
                "date": &today,
                "peak_kps": 50u64,
                "peak_cps": 40u64,
                "apps": { "test.exe": [3u64, 2u64] }
            }],
            "activity": []
        })
        .to_string();
        rt.import(&backup, ImportMode::Merge).unwrap();
        rt.import(&backup, ImportMode::Merge).unwrap();
        let db = rt.db.lock();
        assert_eq!(db.get_stats_for_day(&today).get("a"), Some(&200));
        assert_eq!(
            db.get_daily_app_stats_range(&today, &today).get("test.exe"),
            Some(&(6, 4))
        );
    }

    #[test]
    fn import_journal_survives_restart_and_clears_after_success() {
        let base = std::env::temp_dir().join(format!(
            "flowdesk-import-journal-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&base).unwrap();
        let db_path = base.join("monitor.sqlite");
        let db_path_str = db_path.to_string_lossy().to_string();
        let journal_path = base.join("import_journal.json");
        let today = Local::now().format("%Y-%m-%d").to_string();
        let minute = Utc::now().timestamp().div_euclid(60) * 60;
        let backup = json!({
            "schema": "flowdesk-desktop/v1",
            "legacy": { "records": { &today: { "a": 100u64 } } },
            "metadata": [{
                "date": &today,
                "peak_kps": 50u64,
                "peak_cps": 40u64,
                "apps": { "test.exe": [3u64, 2u64] }
            }],
            "activity": [{
                "minute": minute,
                "date": &today,
                "app": "test.exe",
                "keys": 9,
                "clicks": 2,
                "scrolls": 1,
                "active_mask": 1
            }],
            "foreground": [{ "date": &today, "app": "test.exe", "seconds": 30u64 }]
        })
        .to_string();

        {
            let mut rt = runtime_with_db(Database::new(&db_path_str));
            rt.data_dir = base.clone();
            rt.activity.lock().block_writes_for_test();
            assert!(rt.import(&backup, ImportMode::Merge).is_err());
            assert!(journal_path.exists(), "failed import must leave a journal");
        }
        let mut rt = runtime_with_db(Database::new(&db_path_str));
        rt.data_dir = base.clone();
        assert_eq!(rt.data.read().get_key_counts().get("a"), Some(&100));
        rt.import(&backup, ImportMode::Merge).unwrap();
        {
            let db = rt.db.lock();
            assert_eq!(db.get_stats_for_day(&today).get("a"), Some(&100));
            assert_eq!(
                db.get_daily_app_stats_range(&today, &today).get("test.exe"),
                Some(&(3, 2))
            );
        }
        let report = rt.report(&today, &today).unwrap();
        assert_eq!(report["current"]["activity"]["apps"][0]["keys"], 9);
        let fg = rt.foreground.snapshot().unwrap();
        assert_eq!(fg.len(), 1);
        assert_eq!(fg[0].seconds, 30);
        assert!(
            !journal_path.exists(),
            "successful import must clear the journal"
        );

        drop(rt);
        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(base.join("monitor.sqlite-wal"));
        let _ = std::fs::remove_file(base.join("monitor.sqlite-shm"));
        let _ = std::fs::remove_file(&journal_path);
        let _ = std::fs::remove_dir(&base);
    }

    #[test]
    fn report_fails_instead_of_zeros_when_primary_unavailable_and_fallback_empty() {
        let today = Local::now().format("%Y-%m-%d").to_string();
        let primary = crate::database::tests::FakeBackend::new(
            crate::database::BackendType::MongoDb,
        );
        primary.seed_day(
            &today,
            HashMap::from([("a".into(), 5)]),
            Some((1, 1)),
            HashMap::new(),
        );
        let fallback = crate::database::tests::FakeBackend::new(
            crate::database::BackendType::Sqlite,
        );
        let db = crate::database::tests::database_with_fake_backends(
            primary.clone(),
            fallback,
        );
        let rt = runtime_with_db(db);
        primary.set_fail_reads(true);
        let err = rt
            .report(&today, &today)
            .expect_err("report must not silently return zeros");
        assert!(err.contains("fallback returned no data"), "{err}");
    }

    #[test]
    fn snapshot_backup_rejects_degraded_reads() {
        let today = Local::now().format("%Y-%m-%d").to_string();
        let primary = crate::database::tests::FakeBackend::new(
            crate::database::BackendType::MongoDb,
        );
        primary.seed_day(
            &today,
            HashMap::from([("a".into(), 5)]),
            Some((1, 1)),
            HashMap::new(),
        );
        let fallback = crate::database::tests::FakeBackend::new(
            crate::database::BackendType::Sqlite,
        );
        fallback.seed_day(
            &today,
            HashMap::from([("a".into(), 3)]),
            Some((1, 1)),
            HashMap::new(),
        );
        let db = crate::database::tests::database_with_fake_backends(
            primary.clone(),
            fallback,
        );
        let rt = runtime_with_db(db);
        primary.set_fail_reads(true);
        rt.export_snapshot()
            .expect_err("degraded reads must not be frozen into a backup");
        // Once the primary recovers the same runtime can export a complete backup.
        primary.set_fail_reads(false);
        rt.db.lock().clear_remote_backoff_for_test();
        let backup = rt.export_snapshot().unwrap();
        let value: Value = serde_json::from_str(&backup).unwrap();
        assert_eq!(value["schema"], "flowdesk-desktop/v1");
        assert_eq!(value["legacy"]["records"][today.as_str()]["a"], 5);
    }

    #[test]
    fn finalize_on_exit_flushes_pending_counts_and_seals_foreground_once() {
        let rt = runtime();
        assert!(
            rt.finalize_on_exit().is_ok(),
            "no open session must still succeed"
        );
        seed(&rt);
        let today = rt.data.read().today.clone();
        let base = crate::foreground_time::now_secs() - 60;
        rt.foreground
            .on_focus_change(Arc::from("code.exe"), 0, base)
            .unwrap();
        rt.finalize_on_exit().unwrap();
        assert!(!rt.data.read().has_pending_changes());
        assert_eq!(rt.db.lock().get_stats_for_day(&today).get("a"), Some(&7));
        let rows = rt.foreground.report("0001-01-01", "9999-12-31").unwrap();
        let first: u64 = rows
            .iter()
            .filter(|r| r.app == "code.exe")
            .map(|r| r.seconds)
            .sum();
        assert!(first >= 60, "open foreground session must be sealed: {first}");

        // A repeated exit callback must not seal or save again.
        rt.finalize_on_exit().unwrap();
        let rows = rt.foreground.report("0001-01-01", "9999-12-31").unwrap();
        let second: u64 = rows
            .iter()
            .filter(|r| r.app == "code.exe")
            .map(|r| r.seconds)
            .sum();
        assert_eq!(second, first);
        assert_eq!(rt.db.lock().get_stats_for_day(&today).get("a"), Some(&7));
    }

    #[test]
    fn finalize_on_exit_still_flushes_when_foreground_seal_fails() {
        let rt = runtime();
        seed(&rt);
        let today = rt.data.read().today.clone();
        rt.foreground.block_writes_for_test();
        let base = crate::foreground_time::now_secs() - 10;
        rt.foreground
            .on_focus_change(Arc::from("code.exe"), 0, base)
            .unwrap();
        let err = rt.finalize_on_exit().expect_err("foreground seal fails");
        assert!(err.contains("readonly"), "{err}");
        assert!(!rt.data.read().has_pending_changes());
        assert_eq!(rt.db.lock().get_stats_for_day(&today).get("a"), Some(&7));
    }

    #[test]
    fn network_backup_field_roundtrips_and_old_backups_keep_traffic() {
        let rt = runtime();
        let today = Local::now().format("%Y-%m-%d").to_string();
        let backup = json!({
            "schema": "flowdesk-desktop/v1",
            "legacy": {"records": {}},
            "activity": [],
            "metadata": [],
            "foreground": [],
            "network": [
                {"date": today.clone(), "up_bytes": 123, "down_bytes": 456},
                {"date": "2020-01-02", "up_bytes": 1, "down_bytes": 2}
            ]
        })
        .to_string();
        rt.import(&backup, ImportMode::Overwrite).unwrap();
        let report = rt.network_report(&today, &today).unwrap();
        assert_eq!(report["today"]["up_bytes"], 123);
        assert_eq!(report["today"]["down_bytes"], 456);
        let exported: Value = serde_json::from_str(&rt.export().unwrap()).unwrap();
        assert_eq!(
            exported["network"],
            json!([
                {"date": "2020-01-02", "up_bytes": 1, "down_bytes": 2},
                {"date": today.clone(), "up_bytes": 123, "down_bytes": 456}
            ])
        );

        // Old backups without a network field keep collected traffic.
        let old = json!({
            "schema": "flowdesk-desktop/v1",
            "legacy": {"records": {}},
            "activity": [],
            "metadata": [],
            "foreground": []
        })
        .to_string();
        rt.import(&old, ImportMode::Overwrite).unwrap();
        assert_eq!(
            rt.network_report(&today, &today).unwrap()["today"]["up_bytes"],
            123
        );

        // Duplicate/invalid network rows are rejected before any stage runs.
        let bad = json!({
            "schema": "flowdesk-desktop/v1",
            "legacy": {"records": {}},
            "activity": [],
            "metadata": [],
            "network": [
                {"date": "2020-01-02", "up_bytes": 1, "down_bytes": 2},
                {"date": "2020-01-02", "up_bytes": 3, "down_bytes": 4}
            ]
        })
        .to_string();
        assert!(rt.import(&bad, ImportMode::Overwrite).is_err());
        assert_eq!(
            rt.network_report(&today, &today).unwrap()["today"]["up_bytes"],
            123
        );
    }

    #[test]
    fn import_reload_failure_keeps_previous_snapshot_and_pauses() {
        let today = Local::now().format("%Y-%m-%d").to_string();
        let path = std::env::temp_dir().join(format!(
            "flowdesk-import-reload-{}-{}.sqlite",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path_str = path.to_string_lossy().to_string();
        let mut db = Database::new(&path_str);
        db.upsert_day_stats(&today, &HashMap::from([("a".to_string(), 1u64)]))
            .unwrap();
        let rt = runtime_with_db(db);
        assert_eq!(rt.data.read().get_key_counts().get("a"), Some(&1));

        // Corrupt today's row after the snapshot was loaded so the import
        // itself can commit another date, but the post-import reload fails.
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute(
                "UPDATE daily_stats SET c41 = 'broken' WHERE date = ?1",
                [&today],
            )
            .unwrap();
        }
        let imported = json!({
            "records": { "2024-01-02": { "a": 5u64 } }
        })
        .to_string();
        let err = rt
            .import(&imported, ImportMode::Merge)
            .expect_err("corrupt today row must fail the reload");
        assert!(err.contains("重新加载今日统计失败"), "{err}");

        // The committed import stays in the database, today's row was not
        // overwritten and the previous in-memory snapshot remains paused
        // instead of being swapped for an empty base.
        let conn = rusqlite::Connection::open(&path).unwrap();
        let imported_a: i64 = conn
            .query_row(
                "SELECT c41 FROM daily_stats WHERE date = '2024-01-02'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(imported_a, 5);
        let today_a: String = conn
            .query_row(
                "SELECT c41 FROM daily_stats WHERE date = ?1",
                [&today],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(today_a, "broken");
        drop(conn);
        assert_eq!(rt.data.read().get_key_counts().get("a"), Some(&1));
        assert!(rt.data.read().paused);

        drop(rt);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("sqlite-wal"));
        let _ = std::fs::remove_file(path.with_extension("sqlite-shm"));
    }

    fn config_test_dir(label: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "flowdesk-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn portable_config_persists_relative_db_paths_and_follows_moved_directory() {
        let root = config_test_dir("portable-config");
        let portable = root.join("portable");
        std::fs::create_dir_all(&portable).unwrap();

        let cfg = load_config_with(&portable, None, None).unwrap();
        assert_eq!(cfg.database.sqlite.path, "monitor.sqlite");
        let written: Value = serde_json::from_str(
            &std::fs::read_to_string(portable.join("config.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(written["database"]["sqlite"]["path"], "monitor.sqlite");

        let (prepared, db_dir, log_dir) =
            prepare_runtime_config(&portable, RuntimeMode::DesktopPortable).unwrap();
        assert_eq!(db_dir, portable.join("db"));
        assert_eq!(
            PathBuf::from(&prepared.database.sqlite.path),
            db_dir.join("monitor.sqlite")
        );
        assert_eq!(PathBuf::from(&prepared.log.file), log_dir.join("monitor.log"));

        let moved = root.join("moved");
        std::fs::rename(&portable, &moved).unwrap();
        let (moved_cfg, moved_db, _) =
            prepare_runtime_config(&moved, RuntimeMode::DesktopPortable).unwrap();
        assert_eq!(moved_db, moved.join("db"));
        assert_eq!(
            PathBuf::from(&moved_cfg.database.sqlite.path),
            moved_db.join("monitor.sqlite")
        );
        assert_eq!(
            PathBuf::from(&moved_cfg.log.file),
            moved.join("logs").join("monitor.log")
        );
        assert!(!PathBuf::from(&moved_cfg.database.sqlite.path).starts_with(&portable));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn relative_log_configs_resolve_once_under_logs_directory() {
        let dir = config_test_dir("log-paths");
        let write_cfg = |file: &str| {
            let mut cfg = Config::default();
            cfg.log.file = file.to_string();
            std::fs::write(
                dir.join("config.json"),
                serde_json::to_string_pretty(&cfg).unwrap(),
            )
            .unwrap();
        };

        // Legacy/default prefixed relative path is not nested under logs twice.
        write_cfg("logs/monitor.log");
        let (prepared, _, log_dir) =
            prepare_runtime_config(&dir, RuntimeMode::DesktopPortable).unwrap();
        assert_eq!(PathBuf::from(&prepared.log.file), log_dir.join("monitor.log"));

        write_cfg("logs/custom.log");
        let (prepared, _, log_dir) =
            prepare_runtime_config(&dir, RuntimeMode::DesktopPortable).unwrap();
        assert_eq!(PathBuf::from(&prepared.log.file), log_dir.join("custom.log"));

        write_cfg("custom.log");
        let (prepared, _, log_dir) =
            prepare_runtime_config(&dir, RuntimeMode::DesktopPortable).unwrap();
        assert_eq!(PathBuf::from(&prepared.log.file), log_dir.join("custom.log"));

        // Absolute operator paths keep their location.
        let absolute = dir.join("explicit.log");
        let absolute_text = absolute.to_string_lossy().to_string();
        write_cfg(&absolute_text);
        let (prepared, _, _) =
            prepare_runtime_config(&dir, RuntimeMode::DesktopPortable).unwrap();
        assert_eq!(prepared.log.file, absolute_text);

        // Paths escaping the logs directory are rejected.
        write_cfg("../outside.log");
        assert!(prepare_runtime_config(&dir, RuntimeMode::DesktopPortable).is_err());
        write_cfg("logs");
        assert!(prepare_runtime_config(&dir, RuntimeMode::DesktopPortable).is_err());

        // status() reports the resolved path.
        write_cfg("logs/custom.log");
        let (prepared, _, _) =
            prepare_runtime_config(&dir, RuntimeMode::DesktopPortable).unwrap();
        let mut rt = runtime();
        rt.config = prepared;
        assert_eq!(rt.status()["log_path"], rt.config.log.file.as_str());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn config_rejects_relative_db_paths_escaping_db_directory() {
        let dir = config_test_dir("escape-config");
        let mut cfg = Config::default();
        cfg.database.sqlite.path = "../outside.sqlite".into();
        std::fs::write(
            dir.join("config.json"),
            serde_json::to_string_pretty(&cfg).unwrap(),
        )
        .unwrap();
        let err = load_config_with(&dir, None, None).unwrap_err();
        assert!(err.contains("逃出"), "{err}");

        let mut cfg = Config::default();
        cfg.database.mongodb.fallback = Some(crate::config::FallbackConfig {
            path: "nested/../../outside.sqlite".into(),
            ..Default::default()
        });
        std::fs::write(
            dir.join("config.json"),
            serde_json::to_string_pretty(&cfg).unwrap(),
        )
        .unwrap();
        let err = load_config_with(&dir, None, None).unwrap_err();
        assert!(err.contains("逃出"), "{err}");

        let db_dir = dir.join("db");
        let mut path = "sub/../../outside.sqlite".to_string();
        assert!(resolve_db_path(&mut path, &db_dir).is_err());
        let mut path = String::new();
        assert!(resolve_db_path(&mut path, &db_dir).is_err());
        let mut path = ":memory:".to_string();
        resolve_db_path(&mut path, &db_dir).unwrap();
        assert_eq!(path, ":memory:");
        let absolute = dir.join("explicit.sqlite").to_string_lossy().to_string();
        let mut path = absolute.clone();
        resolve_db_path(&mut path, &db_dir).unwrap();
        assert_eq!(path, absolute);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn config_rejects_whitespace_only_sync_passphrase_and_keeps_empty_plaintext() {
        let dir = config_test_dir("sync-passphrase-config");
        let write_cfg = |target: &Path, passphrase: Option<&str>| {
            let mut cfg = Config::default();
            cfg.database.mongodb.sync = Some(flowdesk_common::config::MongoSyncConfig {
                passphrase: passphrase.map(str::to_string),
                device_id: None,
            });
            std::fs::write(
                target.join("config.json"),
                serde_json::to_string_pretty(&cfg).unwrap(),
            )
            .unwrap();
        };

        write_cfg(&dir, Some("   "));
        let err = load_config_with(&dir, None, None).unwrap_err();
        assert!(err.contains("空白"), "{err}");
        let err = prepare_runtime_config(&dir, RuntimeMode::CompatService).unwrap_err();
        assert!(err.contains("空白"), "{err}");

        // An inherited config with a whitespace-only passphrase must fail
        // before it is copied into the new data directory.
        let exe = dir.join("exe");
        let data = dir.join("data");
        std::fs::create_dir_all(&exe).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        write_cfg(&exe, Some(" \t "));
        let err = load_config_with(&data, Some(&exe), None).unwrap_err();
        assert!(err.contains("空白"), "{err}");
        assert!(!data.join("config.json").exists());

        // `""` remains an explicit plaintext choice; a real passphrase loads.
        write_cfg(&dir, Some(""));
        let cfg = load_config_with(&dir, None, None).unwrap();
        let sync = cfg.database.mongodb.sync.as_ref().unwrap();
        assert_eq!(sync.validate_passphrase().unwrap(), None);

        write_cfg(&dir, Some("real-passphrase"));
        let cfg = load_config_with(&dir, None, None).unwrap();
        let sync = cfg.database.mongodb.sync.as_ref().unwrap();
        assert_eq!(
            sync.validate_passphrase().unwrap(),
            Some("real-passphrase")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn isolated_mode_ignores_existing_user_config_and_uses_temp_roots() {
        let dir = config_test_dir("isolated-config");
        let sentinel = dir.join("sentinel.sqlite");
        let mut user_cfg = Config::default();
        user_cfg.database.sqlite.path = sentinel.to_string_lossy().to_string();
        let existing = serde_json::to_string_pretty(&user_cfg).unwrap();
        std::fs::write(dir.join("config.json"), &existing).unwrap();
        let bare_db = dir.join("monitor.sqlite");
        std::fs::write(&bare_db, b"sentinel").unwrap();

        let (cfg, db_dir, log_dir) =
            prepare_runtime_config(&dir, RuntimeMode::TestIsolated).unwrap();
        assert_eq!(db_dir, dir.join("db"));
        assert_eq!(log_dir, dir.join("logs"));
        assert_eq!(
            PathBuf::from(&cfg.database.sqlite.path),
            db_dir.join("monitor.sqlite")
        );
        assert_eq!(PathBuf::from(&cfg.log.file), log_dir.join("monitor.log"));
        assert_eq!(
            std::fs::read_to_string(dir.join("config.json")).unwrap(),
            existing
        );
        assert!(!sentinel.exists());
        assert_eq!(std::fs::read(&bare_db).unwrap(), b"sentinel");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_config_and_bare_database_fallbacks_require_explicit_desktop_paths() {
        let root = config_test_dir("legacy-config");
        let exe = root.join("old-exe");
        let data = root.join("portable");
        let cwd = root.join("launch");
        let empty_exe = root.join("empty-exe");
        for dir in [&exe, &data, &cwd, &empty_exe] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let mut legacy_cfg = Config::default();
        legacy_cfg.database.sqlite.path = "legacy.sqlite".into();
        std::fs::write(
            exe.join("config.json"),
            serde_json::to_string_pretty(&legacy_cfg).unwrap(),
        )
        .unwrap();
        std::fs::write(cwd.join("monitor.sqlite"), b"bare").unwrap();

        // Without explicit desktop fallbacks a new root gets default relative paths.
        let plain = load_config_with(&data, None, None).unwrap();
        assert_eq!(plain.database.sqlite.path, "monitor.sqlite");

        // Removing the generated config and passing the exe dir adopts the old
        // config while keeping its relative path portable.
        std::fs::remove_file(data.join("config.json")).unwrap();
        let inherited = load_config_with(&data, Some(&exe), None).unwrap();
        assert_eq!(inherited.database.sqlite.path, "legacy.sqlite");

        // A bare working-directory monitor.sqlite is only adopted when the cwd
        // fallback is explicitly supplied (DesktopPortable).
        let adopted_data = root.join("portable-adopted");
        std::fs::create_dir_all(&adopted_data).unwrap();
        let adopted = load_config_with(&adopted_data, Some(&empty_exe), Some(&cwd)).unwrap();
        assert_eq!(
            PathBuf::from(&adopted.database.sqlite.path),
            cwd.join("monitor.sqlite")
        );
        let plain_data = root.join("portable-plain");
        std::fs::create_dir_all(&plain_data).unwrap();
        let plain = load_config_with(&plain_data, None, None).unwrap();
        assert_eq!(plain.database.sqlite.path, "monitor.sqlite");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn report_loads_deferred_day_base_without_blocking_input_hot_path() {
        use std::sync::atomic::AtomicBool;
        use std::sync::Barrier;
        use std::time::{Duration as StdDuration, Instant};

        let today = Local::now().format("%Y-%m-%d").to_string();
        let mut db = Database::new(":memory:");
        db.upsert_day_snapshot(
            &today,
            &HashMap::from([("a".to_string(), 100u64)]),
            (0, 0),
            &HashMap::new(),
        )
        .unwrap();
        let rt = Arc::new(runtime_with_db(db));
        rt.data
            .write()
            .force_current_need_base_for_test(&today);

        let entered = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));
        let first = Arc::new(AtomicBool::new(true));
        {
            let entered = Arc::clone(&entered);
            let release = Arc::clone(&release);
            let first = Arc::clone(&first);
            let target = today.clone();
            *rt.day_base_load_hook.lock() = Some(Arc::new(move |date: &str| {
                if date == target && first.swap(false, Ordering::SeqCst) {
                    let _ = entered.wait();
                    let _ = release.wait();
                }
            }));
        }

        let report_rt = Arc::clone(&rt);
        let report_day = today.clone();
        let report_handle =
            std::thread::spawn(move || report_rt.report(&report_day, &report_day));
        let _ = entered.wait();

        let data = Arc::clone(&rt.data);
        let (event_done_tx, event_done_rx) = std::sync::mpsc::channel();
        let event_handle = std::thread::spawn(move || {
            data.write().record_event(
                "b",
                crate::data::EventKind::Keyboard,
                &Arc::from("test.exe"),
            );
            event_done_tx.send(()).unwrap();
        });
        let started = Instant::now();
        let event_result = event_done_rx.recv_timeout(StdDuration::from_millis(1000));
        let elapsed = started.elapsed();
        let _ = release.wait();
        let report = report_handle
            .join()
            .unwrap()
            .expect("report must finish after the base load resumes");
        event_handle.join().unwrap();

        assert!(
            event_result.is_ok(),
            "record_event must not block while a day base is loading ({elapsed:?})"
        );
        assert!(elapsed < StdDuration::from_millis(1000), "{elapsed:?}");
        assert_eq!(report["current"]["counts"]["a"], 100);
        assert_eq!(report["current"]["counts"]["b"], 1);
        assert_eq!(report["current"]["totals"]["total"], 101);
        assert!(!rt.data.read().needs_base());

        rt.flush().unwrap();
        {
            let db = rt.db.lock();
            assert_eq!(db.get_stats_for_day(&today).get("a"), Some(&100));
            assert_eq!(db.get_stats_for_day(&today).get("b"), Some(&1));
        }
        assert!(!rt.data.read().needs_base());
        assert!(!rt.data.read().has_pending_changes());
    }

    #[test]
    fn report_cache_does_not_keep_degraded_fallback_results() {
        let day = "2000-01-10";
        let prev = "2000-01-09";
        let apps_for = |app: &str, date: &str| {
            HashMap::from([(
                date.to_string(),
                HashMap::from([(app.to_string(), (1u64, 0u64))]),
            )])
        };
        let primary =
            crate::database::tests::FakeBackend::new(crate::database::BackendType::MongoDb);
        primary.seed_day(
            day,
            HashMap::from([("a".into(), 5)]),
            Some((1, 1)),
            apps_for("app.exe", day),
        );
        primary.seed_day(
            prev,
            HashMap::from([("a".into(), 7)]),
            Some((1, 1)),
            apps_for("prev.exe", prev),
        );
        let fallback =
            crate::database::tests::FakeBackend::new(crate::database::BackendType::Sqlite);
        fallback.seed_day(
            day,
            HashMap::from([("a".into(), 3)]),
            Some((1, 1)),
            apps_for("fb.exe", day),
        );
        fallback.seed_day(
            prev,
            HashMap::from([("a".into(), 4)]),
            Some((1, 1)),
            apps_for("fbprev.exe", prev),
        );
        let db = crate::database::tests::database_with_fake_backends(primary.clone(), fallback);
        let rt = runtime_with_db(db);

        primary.set_fail_reads(true);
        let degraded = rt.report(day, day).unwrap();
        assert_eq!(degraded["degraded"], true);
        assert_eq!(degraded["current"]["counts"]["a"], 3);
        assert_eq!(degraded["previous"]["counts"]["a"], 4);
        assert!(rt.report_cache.lock().is_none());
        assert!(
            rt.previous_cache.lock().is_none(),
            "fallback previous result must not be cached"
        );

        primary.set_fail_reads(false);
        rt.db.lock().clear_remote_backoff_for_test();
        let recovered = rt.report(day, day).unwrap();
        assert_eq!(recovered["degraded"], false);
        assert_eq!(recovered["current"]["counts"]["a"], 5);
        assert_eq!(recovered["previous"]["counts"]["a"], 7);
        assert!(rt.report_cache.lock().is_some());
        assert!(rt.previous_cache.lock().is_some());

        // Another observed primary failure invalidates the healthy caches
        // instead of serving them indefinitely.
        primary.set_fail_reads(true);
        rt.db
            .lock()
            .stats_by_day_checked(day, day)
            .expect("fallback has data");
        let degraded_again = rt.report(day, day).unwrap();
        assert_eq!(degraded_again["degraded"], true);
        assert_eq!(degraded_again["current"]["counts"]["a"], 3);
        assert_eq!(degraded_again["previous"]["counts"]["a"], 7);
        assert_ne!(degraded_again["previous"]["counts"]["a"], 4);
        assert!(rt.report_cache.lock().is_none());
        assert!(rt.history_cache.lock().is_empty());
    }

    #[test]
    fn live_key_counts_loads_persisted_base_after_day_rollback() {
        let d1 = "2000-01-10";
        let d2 = Local::now().format("%Y-%m-%d").to_string();
        let mut db = Database::new(":memory:");
        db.upsert_day_snapshot(
            d1,
            &HashMap::from([("a".to_string(), 100u64)]),
            (0, 0),
            &HashMap::new(),
        )
        .unwrap();
        let rt = runtime_with_db(db);
        rt.data.write().rotate_day_for_test(d1);
        let loaded = rt.live_key_counts();
        assert!(
            loaded
                .iter()
                .any(|u| u.key == "a" && u.date.as_str() == d1 && u.count == 100),
            "{loaded:?}"
        );

        rt.data.write().rotate_day_for_test(&d2);
        let now_sec = Local::now().timestamp();
        rt.data.write().record_event_on_day_for_test(
            &d2,
            now_sec,
            "b",
            crate::data::EventKind::Keyboard,
            &Arc::from("test.exe"),
        );
        rt.flush().unwrap();

        rt.data.write().rotate_day_for_test(d1);
        rt.data.write().record_event_on_day_for_test(
            d1,
            947_462_400,
            "a",
            crate::data::EventKind::Keyboard,
            &Arc::from("test.exe"),
        );
        assert!(rt.data.read().needs_base());
        let updates = rt.live_key_counts();
        assert!(
            updates
                .iter()
                .any(|u| u.key == "a" && u.date.as_str() == d1 && u.count == 101),
            "{updates:?}"
        );
        assert_eq!(rt.data.read().get_key_counts().get("a"), Some(&101));
        assert!(!rt.data.read().needs_base());
        let report = rt.report(d1, d1).unwrap();
        assert_eq!(report["current"]["counts"]["a"], 101);
    }

    #[test]
    fn release_ui_memory_clears_decoded_archive_cache() {
        let rt = runtime();
        let archived_at = Local::now() - Duration::days(2);
        let archived_minute = archived_at.timestamp().div_euclid(60) * 60;
        let archived_date = archived_at.format("%Y-%m-%d").to_string();
        {
            let mut activity = rt.activity.lock();
            activity
                .replace_import(&[crate::analytics::Bucket {
                    minute: archived_minute,
                    date: archived_date.clone(),
                    app: "old.exe".into(),
                    keys: 7,
                    clicks: 2,
                    scrolls: 0,
                    active_mask: 3,
                }])
                .unwrap();
            let cutoff = crate::activity_archive::utc_day(archived_minute) + 1;
            activity.archive_one_day(cutoff).unwrap().unwrap();
        }
        let first = rt.report(&archived_date, &archived_date).unwrap();
        assert_eq!(first["current"]["activity"]["apps"][0]["app"], "old.exe");
        assert!(rt.activity.lock().archive_cache_len_for_test() > 0);
        assert_eq!(rt.activity.lock().archive_decode_count_for_test(), 1);

        rt.release_ui_memory();
        assert_eq!(rt.activity.lock().archive_cache_len_for_test(), 0);
        assert!(rt.report_cache.lock().is_none());
        assert!(rt.previous_cache.lock().is_none());
        assert!(rt.history_cache.lock().is_empty());

        let second = rt.report(&archived_date, &archived_date).unwrap();
        assert_eq!(second, first);
        assert_eq!(rt.activity.lock().archive_decode_count_for_test(), 2);
        assert_eq!(rt.activity.lock().archive_cache_len_for_test(), 1);
    }

    #[test]
    fn invalid_foreground_import_is_rejected_before_any_stage_or_session_change() {
        let day = "2000-01-10".to_string();
        let minute = 947_462_400i64;
        let rt = runtime();
        let base = crate::foreground_time::now_secs() - 10;
        rt.foreground
            .on_focus_change(Arc::from("code.exe"), 0, base)
            .unwrap();
        let backup_with_foreground = |foreground: Value| {
            json!({
                "schema": "flowdesk-desktop/v1",
                "legacy": { "records": { &day: { "a": 50u64 } } },
                "metadata": [{
                    "date": &day,
                    "peak_kps": 5u64,
                    "peak_cps": 4u64,
                    "apps": { "test.exe": [3u64, 2u64] }
                }],
                "activity": [{
                    "minute": minute,
                    "date": &day,
                    "app": "test.exe",
                    "keys": 9,
                    "clicks": 0,
                    "scrolls": 0,
                    "active_mask": 1
                }],
                "foreground": foreground
            })
            .to_string()
        };
        let duplicate = backup_with_foreground(json!([
            { "date": &day, "app": "dupe.exe", "seconds": 30u64 },
            { "date": &day, "app": "dupe.exe", "seconds": 40u64 }
        ]));
        let err = rt
            .import(&duplicate, ImportMode::Overwrite)
            .expect_err("duplicate foreground rows must be rejected");
        assert!(err.contains("重复"), "{err}");
        assert!(!rt.data.read().paused);
        {
            let db = rt.db.lock();
            assert!(db.get_stats_for_day(&day).is_empty());
            assert_eq!(db.get_daily_summary(&day), None);
            assert!(db.get_daily_app_stats_range(&day, &day).is_empty());
        }
        assert!(rt.foreground.snapshot().unwrap().is_empty());
        assert!(rt.activity.lock().range(&day, &day).unwrap().is_empty());
        assert_eq!(
            rt.foreground.open_session_for_test(),
            Some(("code.exe".to_string(), base))
        );

        let invalid_date = backup_with_foreground(json!([
            { "date": "2000-13-40", "app": "code.exe", "seconds": 30u64 }
        ]));
        assert!(rt
            .import(&invalid_date, ImportMode::Overwrite)
            .is_err());
        assert!(!rt.data.read().paused);
        assert_eq!(
            rt.foreground.open_session_for_test(),
            Some(("code.exe".to_string(), base))
        );

        let corrected = backup_with_foreground(json!([
            { "date": &day, "app": "code.exe", "seconds": 40u64 },
            { "date": &day, "app": "chrome.exe", "seconds": 60u64 }
        ]));
        rt.import(&corrected, ImportMode::Overwrite).unwrap();
        assert_eq!(rt.foreground.open_session_for_test(), None);
        {
            let db = rt.db.lock();
            assert_eq!(db.get_stats_for_day(&day).get("a"), Some(&50));
            assert_eq!(db.get_daily_summary(&day), Some((5, 4)));
            assert_eq!(
                db.get_daily_app_stats_range(&day, &day).get("test.exe"),
                Some(&(3, 2))
            );
        }
        let fg_rows: HashMap<String, u64> = rt
            .foreground
            .snapshot()
            .unwrap()
            .into_iter()
            .filter(|r| r.date.as_str() == day.as_str())
            .map(|r| (r.app, r.seconds))
            .collect();
        assert_eq!(fg_rows.get("code.exe"), Some(&40));
        assert_eq!(fg_rows.get("chrome.exe"), Some(&60));
        assert!(!rt.activity.lock().range(&day, &day).unwrap().is_empty());
        let report = rt.report(&day, &day).unwrap();
        assert_eq!(report["current"]["counts"]["a"], 50);
        assert_eq!(report["current"]["activity"]["apps"][0]["keys"], 9);
    }

    #[test]
    fn foreground_sampler_errors_are_exposed_in_status() {
        let rt = runtime();
        assert!(rt.status()["foreground_error"].is_null());
        let base = crate::foreground_time::now_secs() - 20;
        rt.foreground
            .on_focus_change(Arc::from("code.exe"), 0, base)
            .unwrap();
        rt.foreground.block_writes_for_test();
        assert!(rt
            .foreground
            .on_focus_change(Arc::from("chrome.exe"), 0, base + 5)
            .is_err());
        let status = rt.status();
        let message = status["foreground_error"]
            .as_str()
            .expect("status must expose foreground write error");
        assert!(message.contains("焦点切换"), "{message}");
        assert!(
            message.contains("readonly") || message.contains("不可写"),
            "{message}"
        );

        assert!(rt
            .foreground
            .tick(Some("chrome.exe"), 0, base + 10)
            .is_err());
        let status = rt.status();
        let message = status["foreground_error"]
            .as_str()
            .expect("status must update to the tick error");
        assert!(message.contains("定时采样"), "{message}");
        rt.foreground.unblock_writes_for_test();
        rt.foreground.finish_at(base + 15).unwrap();
    }

    #[test]
    fn merge_app_commits_usage_and_category_mapping_atomically() {
        let dir = config_test_dir("merge-app-atomic");
        let fg_path = dir.join("foreground.sqlite");
        let mut rt = runtime();
        rt.foreground =
            crate::foreground_time::Sampler::new(&fg_path, Arc::new(AppMonitor::new())).unwrap();
        let categories = rt.foreground.store().categories();
        categories
            .create_category(crate::categories::CategoryInput {
                id: "work".into(),
                name: "工作".into(),
                color: "#a78bfa".into(),
            })
            .unwrap();
        categories.assign_app("Old Tool.exe", "work").unwrap();

        let base = 946_684_805i64;
        rt.foreground
            .on_focus_change(Arc::from("Old Tool.exe"), 0, base)
            .unwrap();
        rt.foreground
            .on_focus_change(Arc::from("New Tool.exe"), 0, base + 10)
            .unwrap();
        rt.foreground.finish_at(base + 20).unwrap();
        let day = rt.foreground.snapshot().unwrap()[0].date.clone();
        let app_seconds = |report: &Value| -> HashMap<String, u64> {
            report["apps"]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| {
                    (
                        a["app"].as_str().unwrap().to_string(),
                        a["seconds"].as_u64().unwrap(),
                    )
                })
                .collect()
        };
        let hour_seconds = |report: &Value| -> u64 {
            report["by_hour"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|h| h["categories"].as_array().unwrap().iter())
                .map(|c| c["seconds"].as_u64().unwrap())
                .sum()
        };

        let before = rt.foreground_report(&day, &day).unwrap();
        assert_eq!(before["total_seconds"], 20);
        let apps = app_seconds(&before);
        assert_eq!(apps.get("Old Tool.exe"), Some(&10));
        assert_eq!(apps.get("New Tool.exe"), Some(&10));
        assert_eq!(hour_seconds(&before), 20);
        let assignments = categories.list_assignments().unwrap();
        assert_eq!(assignments.len(), 1);
        assert_eq!(assignments[0].process_name, "old tool.exe");
        assert_eq!(assignments[0].category_id, "work");

        {
            let conn = rusqlite::Connection::open(&fg_path).unwrap();
            conn.execute_batch(
                "CREATE TRIGGER fail_app_category_insert BEFORE INSERT ON app_category
                 BEGIN SELECT RAISE(ABORT, 'injected'); END;
                 CREATE TRIGGER fail_app_category_update BEFORE UPDATE ON app_category
                 BEGIN SELECT RAISE(ABORT, 'injected'); END;",
            )
            .unwrap();
        }
        let err = rt
            .merge_app("Old Tool.exe", "New Tool.exe")
            .expect_err("category write trigger must fail the merge");
        assert!(err.contains("injected"), "{err}");
        let after_error = rt.foreground_report(&day, &day).unwrap();
        assert_eq!(after_error["total_seconds"], 20);
        let apps = app_seconds(&after_error);
        assert_eq!(apps.get("Old Tool.exe"), Some(&10));
        assert_eq!(apps.get("New Tool.exe"), Some(&10));
        assert_eq!(hour_seconds(&after_error), 20);
        assert_eq!(categories.category_of("Old Tool.exe").as_deref(), Some("work"));
        assert_eq!(categories.category_of("New Tool.exe"), None);
        let assignments = categories.list_assignments().unwrap();
        assert_eq!(assignments.len(), 1);
        assert_eq!(assignments[0].process_name, "old tool.exe");
        assert_eq!(assignments[0].category_id, "work");
        assert_eq!(after_error["assignments"].as_array().unwrap().len(), 1);
        assert_eq!(after_error["assignments"][0]["app"], "old tool.exe");
        assert_eq!(after_error["assignments"][0]["category"], "work");

        {
            let conn = rusqlite::Connection::open(&fg_path).unwrap();
            conn.execute_batch(
                "DROP TRIGGER fail_app_category_insert;
                 DROP TRIGGER fail_app_category_update;",
            )
            .unwrap();
        }
        rt.merge_app("Old Tool.exe", "New Tool.exe").unwrap();
        let merged = rt.foreground_report(&day, &day).unwrap();
        assert_eq!(merged["total_seconds"], 20);
        let apps = app_seconds(&merged);
        assert_eq!(apps.len(), 1);
        assert_eq!(apps.get("New Tool.exe"), Some(&20));
        assert_eq!(hour_seconds(&merged), 20);
        let category_rows = merged["categories"].as_array().unwrap();
        assert_eq!(category_rows.len(), 1);
        assert_eq!(category_rows[0]["category"], "work");
        assert_eq!(category_rows[0]["seconds"], 20);
        assert_eq!(categories.category_of("Old Tool.exe"), None);
        assert_eq!(
            categories.category_of("New Tool.exe").as_deref(),
            Some("work")
        );
        let assignments = categories.list_assignments().unwrap();
        assert_eq!(assignments.len(), 1);
        assert_eq!(assignments[0].process_name, "new tool.exe");
        assert_eq!(assignments[0].category_id, "work");
        assert_eq!(
            merged["assignments"][0]["app"],
            assignments[0].process_name.as_str()
        );
        assert_eq!(
            merged["assignments"][0]["category"],
            assignments[0].category_id.as_str()
        );
        drop(rt);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn compat_service_adopts_bare_working_directory_database() {
        let dir = config_test_dir("compat-bare-db");
        let bare = dir.join("monitor.sqlite");
        std::fs::write(&bare, b"bare").unwrap();
        let cfg = load_config(&dir, RuntimeMode::CompatService).unwrap();
        assert_eq!(PathBuf::from(&cfg.database.sqlite.path), bare);
        let written: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.join("config.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(
            written["database"]["sqlite"]["path"],
            bare.to_string_lossy().as_ref()
        );
        let (prepared, _db_dir, _log_dir) =
            prepare_runtime_config(&dir, RuntimeMode::CompatService).unwrap();
        assert_eq!(PathBuf::from(&prepared.database.sqlite.path), bare);

        let dir2 = config_test_dir("compat-config-db");
        let mut cfg = Config::default();
        cfg.database.sqlite.path = "custom.sqlite".into();
        std::fs::write(
            dir2.join("config.json"),
            serde_json::to_string_pretty(&cfg).unwrap(),
        )
        .unwrap();
        std::fs::write(dir2.join("monitor.sqlite"), b"bare").unwrap();
        let cfg = load_config(&dir2, RuntimeMode::CompatService).unwrap();
        assert_eq!(cfg.database.sqlite.path, "custom.sqlite");
        let (prepared, db_dir, _log_dir) =
            prepare_runtime_config(&dir2, RuntimeMode::CompatService).unwrap();
        assert_eq!(
            PathBuf::from(&prepared.database.sqlite.path),
            db_dir.join("custom.sqlite")
        );
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    #[test]
    fn merge_import_with_unconfirmed_stage_requires_overwrite_after_restart() {
        let base = std::env::temp_dir().join(format!(
            "flowdesk-merge-pending-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&base).unwrap();
        let db_path = base.join("monitor.sqlite");
        let db_path_str = db_path.to_string_lossy().to_string();
        let journal_path = base.join("import_journal.json");
        let day = "2000-01-10".to_string();
        let minute = 947_462_400i64;
        let backup = json!({
            "schema": "flowdesk-desktop/v1",
            "legacy": { "records": { &day: { "a": 100u64 } } },
            "metadata": [{
                "date": &day,
                "peak_kps": 50u64,
                "peak_cps": 40u64,
                "apps": { "test.exe": [3u64, 2u64] }
            }],
            "activity": [{
                "minute": minute,
                "date": &day,
                "app": "test.exe",
                "keys": 9,
                "clicks": 2,
                "scrolls": 1,
                "active_mask": 1
            }],
            "foreground": [{ "date": &day, "app": "test.exe", "seconds": 30u64 }]
        })
        .to_string();
        {
            let mut rt = runtime_with_db(Database::new(&db_path_str));
            rt.data_dir = base.clone();
            *rt.journal_completion_failure.lock() = Some("day_stats".into());
            let err = rt
                .import(&backup, ImportMode::Merge)
                .expect_err("injected completion-journal failure");
            assert!(err.contains("写入导入日志失败"), "{err}");
            assert_eq!(rt.db.lock().get_stats_for_day(&day).get("a"), Some(&100));
            let on_disk: ImportJournal = serde_json::from_str(
                &std::fs::read_to_string(&journal_path).unwrap(),
            )
            .unwrap();
            assert_eq!(on_disk.pending_stage.as_deref(), Some("day_stats"));
            assert!(on_disk.completed.is_empty());
            let memory = (*rt.import_journal.lock()).clone().unwrap();
            assert!(memory.is_done("day_stats"));
            assert!(memory.pending_stage.is_none());
        }
        {
            let mut rt = runtime_with_db(Database::new(&db_path_str));
            rt.data_dir = base.clone();
            let err = rt
                .import(&backup, ImportMode::Merge)
                .expect_err("unconfirmed stage must block automatic Merge retry");
            assert!(err.contains("Overwrite") || err.contains("覆盖"), "{err}");
            assert_eq!(rt.db.lock().get_stats_for_day(&day).get("a"), Some(&100));
            assert_eq!(rt.db.lock().get_daily_summary(&day), None);
            assert!(rt
                .foreground
                .snapshot()
                .unwrap()
                .iter()
                .all(|r| r.date.as_str() != day.as_str()));
            assert!(rt.activity.lock().range(&day, &day).unwrap().is_empty());

            rt.import(&backup, ImportMode::Overwrite).unwrap();
            assert!(!journal_path.exists());
            {
                let db = rt.db.lock();
                assert_eq!(db.get_stats_for_day(&day).get("a"), Some(&100));
                assert_eq!(db.get_daily_summary(&day), Some((50, 40)));
                assert_eq!(
                    db.get_daily_app_stats_range(&day, &day).get("test.exe"),
                    Some(&(3, 2))
                );
            }
            let report = rt.report(&day, &day).unwrap();
            assert_eq!(report["current"]["counts"]["a"], 100);
            assert_eq!(report["current"]["activity"]["apps"][0]["keys"], 9);
            let fg = rt.foreground.snapshot().unwrap();
            assert_eq!(
                fg.iter()
                    .filter(|r| r.date.as_str() == day.as_str())
                    .map(|r| r.seconds)
                    .sum::<u64>(),
                30
            );

            rt.import(&backup, ImportMode::Overwrite).unwrap();
            {
                let db = rt.db.lock();
                assert_eq!(db.get_stats_for_day(&day).get("a"), Some(&100));
                assert_eq!(db.get_daily_summary(&day), Some((50, 40)));
                assert_eq!(
                    db.get_daily_app_stats_range(&day, &day).get("test.exe"),
                    Some(&(3, 2))
                );
            }
            let report = rt.report(&day, &day).unwrap();
            assert_eq!(report["current"]["counts"]["a"], 100);
            assert_eq!(report["current"]["activity"]["apps"][0]["keys"], 9);
            let fg = rt.foreground.snapshot().unwrap();
            assert_eq!(
                fg.iter()
                    .filter(|r| r.date.as_str() == day.as_str())
                    .map(|r| r.seconds)
                    .sum::<u64>(),
                30
            );
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn import_journal_write_failure_preserves_previous_checkpoint() {
        let base = std::env::temp_dir().join(format!(
            "flowdesk-journal-atomic-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&base).unwrap();
        let path = base.join("import_journal.json");
        let old = ImportJournal {
            signature: "old".into(),
            mode: "merge".into(),
            completed: vec!["day_stats".into()],
            pending_stage: None,
        };
        Runtime::persist_import_journal_at(Some(&path), Some(&old)).unwrap();
        let old_text = std::fs::read_to_string(&path).unwrap();
        let tmp = path.with_extension("json.tmp");
        std::fs::create_dir_all(&tmp).unwrap();
        let next = ImportJournal {
            signature: "new".into(),
            mode: "merge".into(),
            completed: Vec::new(),
            pending_stage: Some("day_stats".into()),
        };
        let err = Runtime::persist_import_journal_at(Some(&path), Some(&next)).unwrap_err();
        assert!(err.contains("写入导入日志失败"), "{err}");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            old_text,
            "failed write must leave the previous checkpoint intact"
        );
        std::fs::remove_dir_all(&tmp).unwrap();
        Runtime::persist_import_journal_at(Some(&path), Some(&next)).unwrap();
        assert!(!tmp.exists(), "atomic replace must not leave the temp file");
        let parsed: ImportJournal =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(parsed.signature, "new");
        assert_eq!(parsed.pending_stage.as_deref(), Some("day_stats"));
        Runtime::persist_import_journal_at(Some(&path), None).unwrap();
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn overwrite_import_replaces_activity_for_every_covered_date() {
        use chrono::TimeZone;
        let minute = Local
            .with_ymd_and_hms(2000, 1, 10, 12, 0, 0)
            .single()
            .unwrap()
            .timestamp()
            .div_euclid(60)
            * 60;
        let day = Local
            .timestamp_opt(minute, 0)
            .single()
            .unwrap()
            .format("%Y-%m-%d")
            .to_string();
        let meta_only_day = "2000-01-11";
        let fg_day = "2000-01-12";
        let rt = runtime();
        {
            let mut activity = rt.activity.lock();
            activity
                .replace_import(&[
                    analytics::Bucket {
                        minute,
                        date: day.clone(),
                        app: "a.exe".into(),
                        keys: 5,
                        clicks: 0,
                        scrolls: 0,
                        active_mask: 1,
                    },
                    analytics::Bucket {
                        minute: minute + 60,
                        date: day.clone(),
                        app: "b.exe".into(),
                        keys: 20,
                        clicks: 0,
                        scrolls: 0,
                        active_mask: 1,
                    },
                    analytics::Bucket {
                        minute: minute + 86_400,
                        date: meta_only_day.into(),
                        app: "stale-meta.exe".into(),
                        keys: 1,
                        clicks: 0,
                        scrolls: 0,
                        active_mask: 1,
                    },
                    analytics::Bucket {
                        minute: minute + 172_800,
                        date: fg_day.into(),
                        app: "stale-fg.exe".into(),
                        keys: 1,
                        clicks: 0,
                        scrolls: 0,
                        active_mask: 1,
                    },
                ])
                .unwrap();
        }
        let backup = json!({
            "schema": "flowdesk-desktop/v1",
            "legacy": { "records": { &day: { "a": 5u64 } } },
            "metadata": [
                {
                    "date": &day,
                    "peak_kps": 1u64,
                    "peak_cps": 0u64,
                    "apps": { "a.exe": [5u64, 0u64] }
                },
                {
                    "date": meta_only_day,
                    "peak_kps": 0u64,
                    "peak_cps": 0u64,
                    "apps": {}
                }
            ],
            "activity": [{
                "minute": minute,
                "date": &day,
                "app": "a.exe",
                "keys": 5,
                "clicks": 0,
                "scrolls": 0,
                "active_mask": 1
            }],
            "foreground": [{ "date": fg_day, "app": "fg.exe", "seconds": 10u64 }]
        })
        .to_string();
        rt.import(&backup, ImportMode::Overwrite).unwrap();
        let rows = rt.activity.lock().range(&day, &day).unwrap();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].app, "a.exe");
        assert_eq!(rows[0].keys, 5);
        assert!(rt
            .activity
            .lock()
            .range(meta_only_day, meta_only_day)
            .unwrap()
            .is_empty());
        assert!(rt
            .activity
            .lock()
            .range(fg_day, fg_day)
            .unwrap()
            .is_empty());
        let report = rt.report(&day, &day).unwrap();
        assert_eq!(report["current"]["counts"]["a"], 5);
        let apps = report["current"]["activity"]["apps"].as_array().unwrap();
        assert_eq!(apps.len(), 1, "{apps:?}");
        assert_eq!(apps[0]["app"], "a.exe");
        assert_eq!(apps[0]["keys"], 5);
        // Repeating the identical overwrite is idempotent.
        rt.import(&backup, ImportMode::Overwrite).unwrap();
        let rows = rt.activity.lock().range(&day, &day).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].keys, 5);
    }

    #[cfg(windows)]
    #[test]
    fn portable_prepare_restricts_config_db_and_log_directories() {
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let dir = std::env::temp_dir().join(format!(
            "flowdesk-portable-acl-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let _cleanup = Cleanup(dir.clone());
        let (_config, db_dir, log_dir) =
            prepare_runtime_config(&dir, RuntimeMode::DesktopPortable).unwrap();
        assert_eq!(db_dir, dir.join("db"));
        assert_eq!(log_dir, dir.join("logs"));
        assert!(
            crate::security::has_private_dacl(&dir.join("config.json")),
            "newly created config.json must have a private DACL"
        );
        assert!(crate::security::has_private_dacl(&db_dir));
        assert!(crate::security::has_private_dacl(&log_dir));
    }
}
