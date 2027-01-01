use super::privacy::load_privacy_settings;
use super::*;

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
        let (
            config,
            db,
            data,
            activity,
            sessions,
            foreground_store_path,
            network_store_path,
            privacy,
        ) =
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
                if mode != RuntimeMode::TestIsolated {
                    reconcile_pending_target_change(&dir, &config);
                }
                let db = Database::connect(&config.database, Some(&dir))
                    .map_err(|e| format!("数据库配置无效: {}", e))?;
                let data = MonitorData::new(&db).map_err(|e| {
                    format!("读取今日基础统计失败，拒绝启动以避免覆盖已保存记录：{e}")
                })?;
                let activity = ActivityStore::open(&db_dir.join("activity.sqlite"))?;
                let sessions =
                    crate::sessions::SessionStore::open(&db_dir.join("sessions.sqlite"))?;
                let foreground_path = db_dir.join("foreground.sqlite");
                let network_path = db_dir.join("network.sqlite");
                let privacy = load_privacy_settings(&dir);
                Ok::<_, String>((
                    config,
                    db,
                    data,
                    activity,
                    sessions,
                    foreground_path,
                    network_path,
                    privacy,
                ))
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
        let gate = Arc::new(CollectionGate::new());
        gate.set_ignored_apps(privacy.ignored_apps);
        let data = Arc::new(RwLock::new(data));
        let fg_pause_gate = Arc::clone(&gate);
        let fg_ignore_gate = Arc::clone(&gate);
        let foreground = crate::foreground_time::Sampler::new_with_policy(
            &foreground_store_path,
            Arc::clone(&app_monitor),
            Arc::new(move || fg_pause_gate.is_paused()),
            Arc::new(move |app| fg_ignore_gate.is_app_ignored(app)),
        )?;
        foreground
            .store()
            .configure_segments(config.foreground_segments.keep_days as u32)?;
        let fg_stop = if capture {
            Some(foreground.spawn())
        } else {
            None
        };
        // Network traffic has no per-app attribution: use only the global
        // pause flags, never the app ignore list.
        let net_gate = Arc::clone(&gate);
        let network_enabled = config.network.enabled;
        let network = crate::network_monitor::NetworkMonitor::new(
            &network_store_path,
            &data_dir.join("network-settings.json"),
            network_enabled,
            Arc::new(move || net_gate.is_paused()),
        )?;
        let network_stop = if capture && network_enabled {
            Some(network.spawn())
        } else {
            None
        };
        let (shutdown, stop) = watch::channel(false);
        let (changes, _) = watch::channel(());
        let (session_changes, _) = watch::channel(0_u64);
        let client_count = Arc::new(AtomicUsize::new(0));
        let listener_gate = Arc::clone(&gate);
        let (session_tx, mut session_rx) =
            tokio::sync::mpsc::unbounded_channel::<SessionEvent>();
        let runtime = Arc::new(Self {
            input_feedback: Arc::new(listener::InputFeedback::default()),
            operation: Mutex::new(()),
            gate,
            pause_lock: Mutex::new(()),
            pause_observer: Mutex::new(None),
            privacy_save: Mutex::new(()),
            change_tx: changes.clone(),
            session_changes,
            client_count: client_count.clone(),
            data,
            db: Arc::new(Mutex::new(db)),
            activity: Mutex::new(activity),
            sessions: Mutex::new(sessions),
            app_monitor,
            foreground,
            fg_stop: Mutex::new(fg_stop),
            network,
            network_stop: Mutex::new(network_stop),
            config,
            data_dir,
            mode,
            config_save: Mutex::new(()),
            import_journal: Mutex::new(None),
            last_save_error: Mutex::new(None),
            last_saved: Mutex::new(None),
            archive_status: Mutex::new(ArchiveStatus::default()),
            shutdown,
            timer: Mutex::new(None),
            report_cache: Mutex::new(None),
            previous_cache: Mutex::new(None),
            history_cache: Mutex::new(Vec::new()),
            report_store: Mutex::new(()),
            persisted_day_cache: Mutex::new(HashMap::new()),
            persisted_day_changes: Mutex::new(HashMap::new()),
            effective_start_cache: Mutex::new(Vec::new()),
            #[cfg(test)]
            day_base_load_hook: Mutex::new(None),
            #[cfg(test)]
            journal_completion_failure: Mutex::new(None),
        });
        if capture {
            // Lock/session transitions arrive on the input listener's message
            // thread. The listener applies them to the gate immediately, and
            // this worker mirrors the new state to `data.paused`, the
            // foreground sampler and the tray/UI without blocking input.
            let worker_rt = Arc::downgrade(&runtime);
            std::thread::Builder::new()
                .name("flowdesk-session-sync".into())
                .spawn(move || {
                    while session_rx.blocking_recv().is_some() {
                        let Some(rt) = worker_rt.upgrade() else {
                            break;
                        };
                        rt.sync_gate_state();
                    }
                })
                .map_err(|error| format!("启动会话同步线程失败：{error}"))?;
            let session_tx = session_tx.clone();
            let on_session_event: listener::SessionEventCallback = Arc::new(move |event| {
                let _ = session_tx.send(event);
            });
            listener::start_with_control(
                listener::ListenerKind::from_str(&runtime.config.listener),
                runtime.data.clone(),
                changes,
                client_count,
                runtime.app_monitor.clone(),
                Some(runtime.input_feedback.clone()),
                listener_gate,
                Some(on_session_event),
            );
        }
        let rt = runtime.clone();
        let interval = std::time::Duration::from_secs(rt.config.save_interval_secs.clamp(1, 300));
        let timer = tokio::spawn(save_loop(rt, interval, stop));
        *runtime.timer.lock() = Some(timer);
        Ok(runtime)
    }
}
