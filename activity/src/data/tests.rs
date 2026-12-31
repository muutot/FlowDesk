use super::*;

#[test]
fn pause_stops_every_input_class() {
    let mut d = make_empty();
    d.paused = true;
    d.record_event("a", EventKind::Keyboard, &Arc::from("test.exe"));
    d.record_event("m_left", EventKind::MouseClick, &Arc::from("test.exe"));
    d.record_event("m_scroll_up", EventKind::Other, &Arc::from("test.exe"));
    assert!(d.get_key_counts().is_empty());
    assert!(d.activity.pending.is_empty());
}
#[test]
fn visit_live_dates_scans_nonzero_pending_days_today_and_activity() {
    let mut d = make_empty();
    d.today = "2026-01-05".into();
    d.incremental_counts.insert("b".into(), 2);
    d.pending_days.push(DaySnapshot {
        date: "2026-01-01".into(),
        counts: HashMap::from([("a".into(), 0)]),
        apps: HashMap::new(),
        peaks: (0, 0),
    });
    d.pending_days.push(DaySnapshot {
        date: "2026-01-02".into(),
        counts: HashMap::from([("a".into(), 3)]),
        apps: HashMap::new(),
        peaks: (0, 0),
    });
    d.activity.pending.insert(
        (300, Arc::from("x")),
        crate::analytics::Bucket {
            minute: 300,
            date: "2026-01-03".into(),
            app: "x".into(),
            keys: 0,
            clicks: 0,
            scrolls: 0,
            active_mask: 1,
        },
    );
    d.activity.pending.insert(
        (360, Arc::from("x")),
        crate::analytics::Bucket {
            minute: 360,
            date: "2026-01-04".into(),
            app: "x".into(),
            keys: 0,
            clicks: 0,
            scrolls: 0,
            active_mask: 0,
        },
    );

    let mut dates = Vec::new();
    d.visit_live_dates("2026-01-01", "2026-01-05", |date| {
        dates.push(date.to_string())
    });
    dates.sort();
    dates.dedup();
    assert_eq!(dates, vec!["2026-01-02", "2026-01-03", "2026-01-05"]);

    let mut narrowed = Vec::new();
    d.visit_live_dates("2026-01-03", "2026-01-03", |date| {
        narrowed.push(date.to_string())
    });
    assert_eq!(narrowed, vec!["2026-01-03"]);
}

#[test]
fn dirty_state_tracks_all_input_classes_and_flush_ack() {
    for (key, kind) in [
        ("a", EventKind::Keyboard),
        ("m_left", EventKind::MouseClick),
        ("m_scroll_up", EventKind::Other),
    ] {
        let mut d = make_empty();
        assert!(!d.has_pending_changes());
        d.record_event(key, kind, &Arc::from("test.exe"));
        assert!(d.has_pending_changes());
        let batch = d.prepare_flush();
        d.acknowledge_flush(&batch);
        assert!(!d.has_pending_changes());
    }
}
#[test]
fn flush_ack_preserves_input_arriving_during_save() {
    let mut d = make_empty();
    let mut db = make_db();
    d.record_event("a", EventKind::Keyboard, &Arc::from("test.exe"));
    let batch = d.prepare_flush();
    d.record_event("a", EventKind::Keyboard, &Arc::from("test.exe"));
    batch.persist(&mut db).unwrap();
    d.acknowledge_flush(&batch);
    assert_eq!(d.get_key_counts()["a"], 2);
    assert_eq!(d.incremental_counts["a"], 1);
    assert!(d.has_pending_changes());
    assert_eq!(d.activity.pending.values().map(|b| b.keys).sum::<u64>(), 1);
}
#[test]
fn app_counts_resume_after_restart() {
    let mut db = make_db();
    let mut d = MonitorData::new(&db).unwrap();
    d.record_event("a", EventKind::Keyboard, &Arc::from("test.exe"));
    d.flush_checked(&mut db).unwrap();
    let mut loaded = MonitorData::new(&db).unwrap();
    loaded.record_event("a", EventKind::Keyboard, &Arc::from("test.exe"));
    assert_eq!(loaded.app_counts()["test.exe"].0, 2);
}
#[test]
fn midnight_flush_includes_unsaved_previous_day_events() {
    let mut d = make_empty();
    let mut db = make_db();
    d.today = "2026-01-01".into();
    d.today_minute = -1; // force re-resolution on next event
    d.base_counts.insert("a".into(), 10);
    d.incremental_counts.insert("a".into(), 2);
    d.record_event("b", EventKind::Keyboard, &Arc::from("test.exe"));
    d.flush_checked(&mut db).unwrap();
    assert_eq!(db.get_stats_for_day("2026-01-01")["a"], 12);
    assert_eq!(db.get_stats_for_day(&make_today())["b"], 1);
}
fn make_empty() -> MonitorData {
    let today = Local::now().format("%Y-%m-%d").to_string();
    MonitorData {
        base_counts: HashMap::new(),
        incremental_counts: HashMap::new(),
        today,
        peak_kps: 0,
        peak_cps: 0,
        cur_sec_keys: 0,
        cur_sec_clicks: 0,
        cur_sec_epoch: now_secs(),
        app_base: HashMap::new(),
        app_incr: HashMap::new(),
        today_minute: now_secs_i64().div_euclid(60),
        activity: Default::default(),
        paused: false,
        pending_days: Vec::new(),
        pending_need_base: HashSet::new(),
        current_need_base: false,
        revision: Arc::new(AtomicU64::new(0)),
        persist_revision: Arc::new(AtomicU64::new(0)),
    }
}

fn make_today() -> String {
    Local::now().format("%Y-%m-%d").to_string()
}

fn make_db() -> Database {
    Database::new(":memory:")
}

#[test]
fn test_increase_count_new_key() {
    let mut data = make_empty();
    data.increase_count("a");
    assert_eq!(data.incremental_counts.get("a"), Some(&1));
}

#[test]
fn test_increase_count_existing_key() {
    let mut data = make_empty();
    data.increase_count("a");
    data.increase_count("a");
    data.increase_count("a");
    assert_eq!(data.incremental_counts.get("a"), Some(&3));
}

#[test]
fn test_increase_count_multiple_keys() {
    let mut data = make_empty();
    data.increase_count("a");
    data.increase_count("b");
    data.increase_count("a");
    assert_eq!(data.incremental_counts.get("a"), Some(&2));
    assert_eq!(data.incremental_counts.get("b"), Some(&1));
}

#[test]
fn test_get_key_counts_empty() {
    let data = make_empty();
    let counts = data.get_key_counts();
    assert!(counts.is_empty());
}

#[test]
fn test_get_key_counts_incremental_only() {
    let mut data = make_empty();
    data.increase_count("x");
    data.increase_count("x");
    let counts = data.get_key_counts();
    assert_eq!(counts.get("x"), Some(&2));
    assert_eq!(counts.len(), 1);
}

#[test]
fn test_get_key_counts_merges_base_and_incremental() {
    let mut data = make_empty();
    data.base_counts.insert("existing".to_string(), 10);
    data.increase_count("new");
    data.increase_count("existing");

    let counts = data.get_key_counts();
    assert_eq!(counts.get("existing"), Some(&11));
    assert_eq!(counts.get("new"), Some(&1));
}

#[test]
fn test_get_key_counts_does_not_mutate_base() {
    let mut data = make_empty();
    data.base_counts.insert("k".to_string(), 5);
    data.increase_count("k");
    let _ = data.get_key_counts();
    assert_eq!(data.base_counts.get("k"), Some(&5));
}

#[test]
fn test_flush_merges_and_clears_incremental() {
    let mut db = make_db();
    let today = make_today();

    // Pre-populate DB with base data
    let mut base = HashMap::new();
    base.insert("a".to_string(), 10);
    let _ = db.upsert_day_stats(&today, &base);

    // Load from DB and add incremental
    let mut data = MonitorData {
        base_counts: db.get_stats_for_day(&today),
        incremental_counts: HashMap::new(),
        today: today.clone(),
        peak_kps: 0,
        peak_cps: 0,
        cur_sec_keys: 0,
        cur_sec_clicks: 0,
        cur_sec_epoch: now_secs(),
        app_base: HashMap::new(),
        app_incr: HashMap::new(),
        today_minute: now_secs_i64().div_euclid(60),
        activity: Default::default(),
        paused: false,
        pending_days: Vec::new(),
        pending_need_base: HashSet::new(),
        current_need_base: false,
        revision: Arc::new(AtomicU64::new(0)),
        persist_revision: Arc::new(AtomicU64::new(0)),
    };
    data.increase_count("a");
    data.increase_count("b");

    data.flush_checked(&mut db).unwrap();

    assert!(data.incremental_counts.is_empty());
    assert_eq!(data.base_counts.get("a"), Some(&11));
    assert_eq!(data.base_counts.get("b"), Some(&1));

    // DB should reflect merged values (base from earlier + delta now)
    let saved = db.get_stats_for_day(&today);
    assert_eq!(saved.get("a"), Some(&11));
    assert_eq!(saved.get("b"), Some(&1));
}

#[test]
fn test_flush_empty_incremental_does_nothing() {
    let mut db = make_db();
    let mut data = make_empty();
    data.base_counts.insert("k".to_string(), 7);

    data.flush_checked(&mut db).unwrap();

    assert_eq!(data.base_counts.get("k"), Some(&7));
    let saved = db.get_stats_for_day("2026-06-22");
    assert!(saved.is_empty());
}

#[test]
fn test_flush_day_rollover_clears_base() {
    let mut db = make_db();
    let mut data = make_empty();
    let today = make_today();
    // Use real (mappable) static labels. Under the wide-table storage model
    // only slots.rs-mappable labels are persisted; the old long-table version
    // of this test used synthetic "old"/"new_day" strings that are no longer
    // representable and were silently dropped by the backend.
    data.base_counts.insert("a".to_string(), 99);
    data.today = "2000-01-01".to_string();
    data.today_minute = -1; // force re-resolution on next event
    data.increase_count("b");

    // flush_checked handles both saves: flushes yesterday, persists today
    data.flush_checked(&mut db).unwrap();

    assert_eq!(data.today, today);
    assert!(data.incremental_counts.is_empty());
    assert_eq!(
        data.base_counts.get("b"),
        Some(&1),
        "new day's data in base"
    );
    assert!(
        !data.base_counts.contains_key("a"),
        "yesterday's data cleared on rollover"
    );

    let saved = db.get_stats_for_day(&today);
    assert_eq!(saved.get("b"), Some(&1), "new data in today's db entry");
    let old_saved = db.get_stats_for_day("2000-01-01");
    assert_eq!(
        old_saved.get("a"),
        Some(&99),
        "old base saved to yesterday's date"
    );
}

#[test]
fn test_wide_table_only_persists_mappable_labels() {
    // Under the wide-table model only slots.rs-mappable labels are stored.
    // Static labels and `unknown_{vk}` (option C) persist; arbitrary strings
    // are dropped because they cannot map to a fixed column. This documents
    // why the rollover test above must use real labels.
    let mut db = make_db();
    let today = make_today();
    let mut stats = HashMap::new();
    stats.insert("a".to_string(), 5);
    stats.insert("unknown_65".to_string(), 7);
    stats.insert("totally_made_up".to_string(), 99);
    let _ = db.upsert_day_stats(&today, &stats);

    let saved = db.get_stats_for_day(&today);
    assert_eq!(saved.get("a"), Some(&5));
    assert_eq!(saved.get("unknown_65"), Some(&7));
    assert_eq!(
        saved.get("totally_made_up"),
        None,
        "unmappable label must be dropped"
    );
    assert_eq!(saved.len(), 2);
}

#[test]
fn test_flush_merges_incrementally() {
    let mut db = make_db();
    let today = make_today();

    // Pre-populate DB with base data (simulates previous session)
    let mut base = HashMap::new();
    base.insert("a".to_string(), 10);
    let _ = db.upsert_day_stats(&today, &base);

    // Load from DB (simulates MonitorData::new)
    let mut data = MonitorData {
        base_counts: db.get_stats_for_day(&today),
        incremental_counts: HashMap::new(),
        today: today.clone(),
        peak_kps: 0,
        peak_cps: 0,
        cur_sec_keys: 0,
        cur_sec_clicks: 0,
        cur_sec_epoch: now_secs(),
        app_base: HashMap::new(),
        app_incr: HashMap::new(),
        today_minute: now_secs_i64().div_euclid(60),
        activity: Default::default(),
        paused: false,
        pending_days: Vec::new(),
        pending_need_base: HashSet::new(),
        current_need_base: false,
        revision: Arc::new(AtomicU64::new(0)),
        persist_revision: Arc::new(AtomicU64::new(0)),
    };
    assert_eq!(data.base_counts.get("a"), Some(&10));

    // New keypresses since last save
    data.increase_count("a");
    data.increase_count("b");
    data.flush_checked(&mut db).unwrap();

    // Verify: incremental merge should have added to existing
    let saved = db.get_stats_for_day(&today);
    assert_eq!(
        saved.get("a"),
        Some(&11),
        "a was 10, incremented by 1 -> 11"
    );
    assert_eq!(saved.get("b"), Some(&1), "b new -> 1");

    // Another round of diffs
    data.increase_count("a");
    data.increase_count("c");
    data.flush_checked(&mut db).unwrap();

    let saved = db.get_stats_for_day(&today);
    assert_eq!(
        saved.get("a"),
        Some(&12),
        "a was 11, incremented by 1 -> 12"
    );
    assert_eq!(saved.get("b"), Some(&1), "b unchanged");
    assert_eq!(saved.get("c"), Some(&1), "c new -> 1");
}

#[test]
fn test_record_event_attributes_by_app() {
    let mut data = make_empty();
    let today = make_today();

    // Keys in app A, clicks in app B, a scroll (Other) in app A.
    data.record_event("a", EventKind::Keyboard, &Arc::from("code.exe"));
    data.record_event("a", EventKind::Keyboard, &Arc::from("code.exe"));
    data.record_event("left", EventKind::MouseClick, &Arc::from("explorer.exe"));
    data.record_event("m_scroll_up", EventKind::Other, &Arc::from("code.exe"));

    let mut db = make_db();
    data.flush_checked(&mut db).unwrap();

    let app_stats = db.get_daily_app_stats_range(&today, &today);
    assert_eq!(
        app_stats.get("code.exe"),
        Some(&(2u64, 0u64)),
        "code.exe: 2 keys, 0 clicks"
    );
    assert_eq!(
        app_stats.get("explorer.exe"),
        Some(&(0u64, 1u64)),
        "explorer.exe: 0 keys, 1 click"
    );
    // Scroll (Other) does NOT contribute to keys/clicks per app.
    assert_eq!(app_stats.get("code.exe").map(|(_, c)| c), Some(&0u64));
}

fn seed_day(
    db: &mut Database,
    date: &str,
    counts: &[(&str, u64)],
    peaks: (u64, u64),
    apps: &[(&str, (u64, u64))],
) {
    let counts: HashMap<String, u64> = counts
        .iter()
        .map(|(k, v)| ((*k).to_string(), *v))
        .collect();
    let apps: HashMap<String, (u64, u64)> = apps
        .iter()
        .map(|(k, v)| ((*k).to_string(), *v))
        .collect();
    db.upsert_day_snapshot(date, &counts, peaks, &apps)
        .unwrap();
}

#[test]
fn clock_rollback_restores_pending_and_persisted_bases_without_duplicates() {
    let mut db = make_db();
    let today = make_today();
    let future = "2099-01-01";
    let earlier = "2000-01-01";
    seed_day(
        &mut db,
        &today,
        &[("a", 10)],
        (3, 4),
        &[("code.exe", (10, 2))],
    );
    seed_day(
        &mut db,
        earlier,
        &[("b", 5)],
        (2, 2),
        &[("early.exe", (5, 2))],
    );

    let mut data = MonitorData::new(&db).unwrap();
    assert_eq!(data.base_counts.get("a"), Some(&10));
    data.incremental_counts.insert("a".into(), 1);
    data.app_incr.insert(Arc::from("code.exe"), (1, 0));

    // Leave today without flushing, accumulate a delta on the next day,
    // then return to today. The pending today snapshot must be restored
    // (base included) rather than duplicated.
    data.rotate_day(future);
    assert_eq!(data.pending_days.len(), 1);
    assert_eq!(data.pending_days[0].date, today);
    assert!(data.current_need_base);
    data.incremental_counts.insert("c".into(), 2);
    data.app_incr.insert(Arc::from("future.exe"), (2, 0));
    data.rotate_day(&today);
    assert_eq!(data.today, today);
    assert!(!data.current_need_base);
    assert_eq!(data.base_counts.get("a"), Some(&11));
    assert_eq!(data.app_base.get("code.exe"), Some(&(11, 2)));
    assert_eq!(data.peaks(), (3, 4));
    assert_eq!(data.pending_days.len(), 1);
    assert_eq!(data.pending_days[0].date, future);
    assert!(data.pending_need_base.contains(future));
    assert!(
        data.pending_days.iter().filter(|d| d.date == today).count() == 0,
        "restored day must not stay duplicated in pending_days"
    );

    data.flush_checked(&mut db).unwrap();
    assert_eq!(db.get_stats_for_day(&today).get("a"), Some(&11));
    assert_eq!(
        db.get_daily_app_stats_range(&today, &today)
            .get("code.exe"),
        Some(&(11, 2))
    );
    assert_eq!(db.get_stats_for_day(future).get("c"), Some(&2));
    assert!(data.pending_days.is_empty());

    // Roll back to an earlier persisted day and back again. The earlier
    // day's persisted base must survive when its pending delta flushes.
    data.rotate_day(earlier);
    assert_eq!(data.today, earlier);
    assert!(data.current_need_base);
    data.incremental_counts.insert("b".into(), 1);
    data.app_incr.insert(Arc::from("early.exe"), (1, 0));
    data.rotate_day(&today);
    assert_eq!(data.base_counts.get("a"), Some(&11));
    assert_eq!(data.pending_days.len(), 1);
    assert_eq!(data.pending_days[0].date, earlier);
    assert!(data.pending_need_base.contains(earlier));

    data.flush_checked(&mut db).unwrap();
    assert_eq!(db.get_stats_for_day(earlier).get("b"), Some(&6));
    assert_eq!(
        db.get_daily_app_stats_range(earlier, earlier)
            .get("early.exe"),
        Some(&(6, 2))
    );
    assert_eq!(db.get_stats_for_day(&today).get("a"), Some(&11));
    assert!(data.pending_days.is_empty());
    assert!(data.pending_need_base.is_empty());
}

#[test]
fn day_rollover_loads_target_base_before_merging_new_events() {
    let mut db = make_db();
    let today = make_today();
    seed_day(
        &mut db,
        &today,
        &[("a", 10)],
        (3, 4),
        &[("code.exe", (10, 2))],
    );
    let mut data = make_empty();
    data.today = "2000-01-01".into();
    data.today_minute = -1;
    data.base_counts.insert("a".into(), 99);

    // Force a rollover to the real local today, then flush.
    data.increase_count("b");
    assert_eq!(data.today, today);
    assert!(data.current_need_base);
    data.flush_checked(&mut db).unwrap();

    assert_eq!(data.base_counts.get("a"), Some(&10));
    assert_eq!(data.base_counts.get("b"), Some(&1));
    assert_eq!(data.app_base.get("code.exe"), Some(&(10, 2)));
    let saved = db.get_stats_for_day(&today);
    assert_eq!(saved.get("a"), Some(&10));
    assert_eq!(saved.get("b"), Some(&1));
    assert_eq!(
        db.get_daily_app_stats_range(&today, &today)
            .get("code.exe"),
        Some(&(10, 2))
    );
    assert_eq!(db.get_stats_for_day("2000-01-01").get("a"), Some(&99));
    assert!(data.pending_days.is_empty());
}

#[test]
fn read_error_refuses_to_seed_base_and_preserves_day() {
    let today = make_today();
    let path = std::env::temp_dir().join(format!(
        "flowdesk-c1-probe-{}-{}.sqlite",
        std::process::id(),
        now_secs()
    ));
    let path_str = path.to_string_lossy().to_string();
    let mut db = Database::new(&path_str);
    let mut base = HashMap::new();
    base.insert("a".to_string(), 10);
    base.insert("b".to_string(), 7);
    db.upsert_day_stats(&today, &base).unwrap();
    db.upsert_daily_summary(&today, 20, 30).unwrap();
    db.upsert_daily_app_stats(
        &today,
        &HashMap::from([("test.exe".to_string(), (10u64, 5u64))]),
    )
    .unwrap();

    // Corrupt one integer cell so reading today's wide row fails.
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute(
            "UPDATE daily_stats SET c41 = 'broken' WHERE date = ?1",
            [&today],
        )
        .unwrap();
    }

    // A read failure must refuse to construct a snapshot instead of
    // silently starting from an empty base whose next flush would replace
    // the stored day with only post-startup events.
    let err = MonitorData::new(&db)
        .err()
        .expect("corrupt day must fail to load");
    assert!(err.contains("基础统计"), "{err}");

    // No snapshot write may have happened: the seeded day is untouched.
    let conn = rusqlite::Connection::open(&path).unwrap();
    let (a, b, peaks): (String, i64, i64) = conn
        .query_row(
            "SELECT s.c41, s.c42, m.peak_kps FROM daily_stats s \
             JOIN daily_stats_summary m ON m.date = s.date WHERE s.date = ?1",
            [&today],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(a, "broken");
    assert_eq!(b, 7, "seeded key counts must remain intact");
    assert_eq!(peaks, 20);

    // Repairing the cell makes the persisted base loadable again.
    conn.execute("UPDATE daily_stats SET c41 = 10 WHERE date = ?1", [&today])
        .unwrap();
    drop(conn);
    let loaded = MonitorData::new(&db).unwrap();
    assert_eq!(loaded.get_key_counts().get("a"), Some(&10));
    assert_eq!(loaded.get_key_counts().get("b"), Some(&7));
    assert_eq!((loaded.peak_kps, loaded.peak_cps), (20, 30));
    assert_eq!(loaded.app_counts().get("test.exe"), Some(&(10, 5)));

    drop(loaded);
    drop(db);
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("sqlite-wal"));
    let _ = std::fs::remove_file(path.with_extension("sqlite-shm"));
}
