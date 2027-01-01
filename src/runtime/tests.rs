use super::*;
pub(crate) fn runtime_with_db(db: Database) -> Runtime {
    let data = MonitorData::new(&db).unwrap();
    let (changes, _) = watch::channel(());
    let (session_changes, _) = watch::channel(0_u64);
    let (shutdown, _) = watch::channel(false);
    let gate = Arc::new(CollectionGate::new());
    let fg_pause_gate = Arc::clone(&gate);
    let fg_ignore_gate = Arc::clone(&gate);
    let net_gate = Arc::clone(&gate);
    Runtime {
        input_feedback: Arc::new(listener::InputFeedback::default()),
        operation: Mutex::new(()),
        gate,
        pause_lock: Mutex::new(()),
        pause_observer: Mutex::new(None),
        privacy_save: Mutex::new(()),
        change_tx: changes,
        session_changes,
        client_count: Arc::new(AtomicUsize::new(0)),
        data: Arc::new(RwLock::new(data)),
        db: Arc::new(Mutex::new(db)),
        activity: Mutex::new(ActivityStore::open(Path::new(":memory:")).unwrap()),
        sessions: Mutex::new(crate::sessions::SessionStore::open_in_memory().unwrap()),
        app_monitor: Arc::new(AppMonitor::new()),
        foreground: crate::foreground_time::Sampler::new_with_policy(
            Path::new(":memory:"),
            Arc::new(AppMonitor::new()),
            Arc::new(move || fg_pause_gate.is_paused()),
            Arc::new(move |app| fg_ignore_gate.is_app_ignored(app)),
        )
        .unwrap(),
        fg_stop: Mutex::new(None),
        network: crate::network_monitor::NetworkMonitor::new(
            Path::new(":memory:"),
            Path::new(""),
            Config::default().network.enabled,
            Arc::new(move || net_gate.is_paused()),
        )
        .unwrap(),
        network_stop: Mutex::new(None),
        config: Config::default(),
        data_dir: PathBuf::new(),
        mode: RuntimeMode::TestIsolated,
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

pub(crate) fn runtime() -> Runtime {
    runtime_with_db(Database::new(":memory:"))
}

pub(crate) fn seed(rt: &Runtime) {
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

pub(crate) fn seed_old_activity(rt: &Runtime, app: &str) -> String {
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

pub(crate) fn config_test_dir(label: &str) -> PathBuf {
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
