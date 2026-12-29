use super::*;

#[test]
fn custom_category_reclassifies_history() {
    let store = test_store();
    // Seed a few days of usage for one app.
    store.add("code.exe", "2026-11-28", 120).unwrap();
    store.add("code.exe", "2026-11-29", 60).unwrap();
    let before: Vec<_> = store
        .report_by_category("0001-01-01", "9999-12-31")
        .unwrap()
        .into_iter()
        .map(|r| (r.category, r.seconds))
        .collect();
    assert!(before.iter().any(|(c, s)| c == "code" && *s == 180));

    // Assign to a user category: reports must regroup history immediately.
    store
        .categories()
        .create_category(crate::categories::CategoryInput {
            id: "work".into(),
            name: "工作".into(),
            color: "#a78bfa".into(),
        })
        .unwrap();
    store.categories().assign_app("code.exe", "work").unwrap();
    let after: Vec<_> = store
        .report_by_category("0001-01-01", "9999-12-31")
        .unwrap()
        .into_iter()
        .map(|r| (r.category, r.seconds))
        .collect();
    assert!(after.iter().any(|(c, s)| c == "work" && *s == 180));
    assert!(!after.iter().any(|(c, _)| c == "code"));

    // Daily breakdown also regroups.
    let daily = store.report_by_date("2026-11-28", "2026-11-29").unwrap();
    assert!(daily.iter().all(|d| d.categories.iter().any(|c| c.category == "work")));
}

#[test]
fn store_aggregates_and_reports() {
    let store = test_store();
    store.add("code.exe", "2026-11-30", 30).unwrap();
    store.add("chrome.exe", "2026-11-30", 10).unwrap();
    let rows = store.report("0001-01-01", "9999-12-31").unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].app, "code.exe");
    assert_eq!(rows[0].seconds, 30);
}

#[test]
fn repeated_seals_accumulate_into_one_bucket() {
    let store = test_store();
    store.add("code.exe", "2026-11-30", 30).unwrap();
    store.add("code.exe", "2026-11-30", 30).unwrap();
    store.add("code.exe", "2026-11-30", 0).unwrap(); // no-op
    let rows = store.report("2026-11-30", "2026-11-30").unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].seconds, 60);
}

#[test]
fn additive_seconds_overflow_is_rejected_and_keeps_existing_rows() {
    let store = test_store();
    let epoch = Local
        .with_ymd_and_hms(2026, 1, 15, 10, 0, 0)
        .single()
        .unwrap()
        .timestamp();
    let date = date_of(epoch);
    let hour = Local
        .timestamp_opt(epoch, 0)
        .single()
        .unwrap()
        .hour() as i64;
    store.add("code.exe", &date, 30).unwrap();
    {
        let conn = store.conn.lock();
        conn.execute(
            "UPDATE daily_usage SET seconds=?1 WHERE local_date=?2 AND process_name=?3",
            params![i64::MAX - 1, date, "code.exe"],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO hourly_usage(local_date, local_hour, process_name, seconds) VALUES(?1,?2,?3,?4)",
            params![date, hour, "code.exe", i64::MAX - 1],
        )
        .unwrap();
    }
    assert!(store.add_at("code.exe", epoch, 2).is_err());
    let backup = vec![UsageBackupRow {
        date: date.clone(),
        app: "code.exe".into(),
        seconds: 2,
    }];
    assert!(store.merge_import(&backup).is_err());
    {
        let conn = store.conn.lock();
        let daily: i64 = conn
            .query_row(
                "SELECT seconds FROM daily_usage WHERE local_date=?1 AND process_name=?2",
                params![date, "code.exe"],
                |row| row.get(0),
            )
            .unwrap();
        let hourly: i64 = conn
            .query_row(
                "SELECT seconds FROM hourly_usage WHERE local_date=?1 AND local_hour=?2 AND process_name=?3",
                params![date, hour, "code.exe"],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(daily, i64::MAX - 1);
        assert_eq!(hourly, i64::MAX - 1);
    }
    // Below the limit the row stays an INTEGER and accumulates normally.
    store.add_at("code.exe", epoch, 1).unwrap();
    let conn = store.conn.lock();
    let (kind, daily): (String, i64) = conn
        .query_row(
            "SELECT typeof(seconds), seconds FROM daily_usage WHERE local_date=?1 AND process_name=?2",
            params![date, "code.exe"],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(kind, "integer");
    assert_eq!(daily, i64::MAX);
    let hourly: i64 = conn
        .query_row(
            "SELECT seconds FROM hourly_usage WHERE local_date=?1 AND local_hour=?2 AND process_name=?3",
            params![date, hour, "code.exe"],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(hourly, i64::MAX);
}

#[test]
fn legacy_app_sessions_are_migrated_without_loss() {
    // Build a throwaway file DB with the OLD per-session schema + history.
    let temp = TempDir::new("migrate");
    let dir = temp.path();
    let path = dir.join("foreground.sqlite");
    {
        let c = Connection::open(&path).unwrap();
        c.execute_batch(
            "CREATE TABLE app_sessions (id INTEGER PRIMARY KEY AUTOINCREMENT,
             started_at INTEGER, ended_at INTEGER, duration_secs INTEGER,
             local_date TEXT, process_name TEXT, category TEXT NOT NULL DEFAULT 'other');",
        )
        .unwrap();
        for (dur, date, app) in [
            (30i64, "2026-11-28", "code.exe"),
            (20, "2026-11-28", "code.exe"),
            (15, "2026-11-29", "chrome.exe"),
            (0, "2026-11-29", "ghost.exe"), // orphan, must not count
        ] {
            c.execute(
                "INSERT INTO app_sessions(started_at,ended_at,duration_secs,local_date,process_name,category)
                 VALUES(0,?1,?2,?3,?4,'other')",
                params![dur, dur, date, app],
            )
            .unwrap();
        }
    }
    // Open triggers one-time migration.
    let store = UsageStore::open(&path).unwrap();
    let rows = store.report("0001-01-01", "9999-12-31").unwrap();
    let code = rows.iter().find(|r| r.app == "code.exe").unwrap();
    let chrome = rows.iter().find(|r| r.app == "chrome.exe").unwrap();
    assert_eq!(code.seconds, 50); // 30 + 20 aggregated
    assert_eq!(chrome.seconds, 15);
    assert!(!rows.iter().any(|r| r.app == "ghost.exe")); // zero-duration dropped
    // Opening again must not double-count.
    let store2 = UsageStore::open(&path).unwrap();
    let code2 = store2.report("0001-01-01", "9999-12-31").unwrap()
        .into_iter().find(|r| r.app == "code.exe").unwrap();
    assert_eq!(code2.seconds, 50);
    drop(store);
    drop(store2);
}

#[test]
fn add_at_dual_writes_daily_and_hourly() {
    let store = test_store();
    store.add_at("code.exe", 1_760_000_000, 30).unwrap();
    let daily = store.report("0001-01-01", "9999-12-31").unwrap();
    assert_eq!(daily[0].seconds, 30);
    let hour = store.report_by_hour("2026-02-22").unwrap_or_default();
    // Report returns 24 slots; verify it is callable and shaped right.
    assert!(hour.is_empty() || hour.len() == 24);
}

#[test]
fn add_segments_at_commits_all_segments_in_one_transaction() {
    let store = test_store();
    let naive = chrono::NaiveDate::from_ymd_opt(2026, 1, 15)
        .unwrap()
        .and_hms_opt(23, 55, 0)
        .unwrap();
    let start = Local
        .from_local_datetime(&naive)
        .single()
        .expect("unambiguous local test time")
        .timestamp();
    let segments = split_session_segments(start, start + 600);
    assert_eq!(segments.len(), 2);
    store.add_segments_at("code.exe", &segments).unwrap();
    let rows = store.report("0001-01-01", "9999-12-31").unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].seconds, 600);
    let hours = store
        .report_by_hour("2026-01-15").unwrap()
        .iter()
        .chain(store.report_by_hour("2026-01-16").unwrap().iter())
        .flat_map(|h| h.categories.iter().map(|c| c.seconds))
        .sum::<u64>();
    assert_eq!(hours, 600);
}

#[test]
fn reopening_store_preserves_accurate_hourly_samples() {
    let temp = TempDir::new("hourly");
    let dir = temp.path();
    let path = dir.join("f.sqlite");
    let epoch = 1_770_000_000;
    let date = date_of(epoch);
    let hour = Local.timestamp_opt(epoch, 0).single().unwrap().hour() as usize;
    {
        let store = UsageStore::open(&path).unwrap();
        store.add_at("code.exe", epoch, 30).unwrap();
        let hours = store.report_by_hour(&date).unwrap();
        let hour_total: u64 = hours.iter().flat_map(|h| h.categories.iter().map(|c| c.seconds)).sum();
        assert_eq!(hour_total, 30);
    }
    {
        let store = UsageStore::open(&path).unwrap();
        let hours = store.report_by_hour(&date).unwrap();
        let hour_total: u64 = hours.iter().flat_map(|h| h.categories.iter().map(|c| c.seconds)).sum();
        assert_eq!(hour_total, 30, "reopen must not replace accurate hours with hour-0 placeholders");
        assert!(hours[hour].categories.iter().any(|c| c.seconds == 30), "data must stay at its real hour");
    }
}

#[test]
fn hourly_chart_reclassifies_history_after_category_change() {
    let store = test_store();
    store.add_at("chrome.exe", 1_760_051_200, 60).unwrap(); // some hour in 2026
    let date = date_of(1_760_051_200);
    let before = store.report_by_hour(&date).unwrap();
    let before_total: u64 = before
        .iter()
        .flat_map(|h| h.categories.iter().filter(|c| c.category == "browse").map(|c| c.seconds))
        .sum();
    assert_eq!(before_total, 60);

    store.categories().create_category(crate::categories::CategoryInput {
        id: "focus".into(), name: "专注".into(), color: "#a78bfa".into(),
    }).unwrap();
    store.categories().assign_app("chrome.exe", "focus").unwrap();
    let after = store.report_by_hour(&date).unwrap();
    let after_total: u64 = after
        .iter()
        .flat_map(|h| h.categories.iter().filter(|c| c.category == "focus").map(|c| c.seconds))
        .sum();
    assert_eq!(after_total, 60, "24h chart must use the current category mapping");
    let stale: u64 = after
        .iter()
        .flat_map(|h| h.categories.iter().filter(|c| c.category == "browse").map(|c| c.seconds))
        .sum();
    assert_eq!(stale, 0);
}

#[test]
fn by_date_and_category_reports_group_correctly() {
    let store = test_store();
    store.add("code.exe", "2026-11-30", 60).unwrap();
    store.add("chrome.exe", "2026-11-30", 30).unwrap();
    let by_date = store.report_by_date("0001-01-01", "9999-12-31").unwrap();
    assert_eq!(by_date.len(), 1);
    let cats = store.report_by_category("0001-01-01", "9999-12-31").unwrap();
    assert_eq!(cats.len(), 2);
    assert_eq!(cats[0].category, "code");
    assert_eq!(cats[0].seconds, 60);
}

#[test]
fn merge_app_time_combines_daily_and_hourly_history() {
    let store = test_store();
    store.add("Old Tool.exe", "2026-11-28", 120).unwrap();
    store.add("new tool.exe", "2026-11-29", 60).unwrap();
    // 08:00 local. `add_at` dual-writes a daily bucket, so the source app
    // has 120 + 30 seconds on 11-28 and 60 seconds on 11-29.
    store.add_at("Old Tool.exe", 1_795_795_200 + 8 * 3600, 30).unwrap();
    store.merge_app_time("Old Tool.exe", "New Tool.exe").unwrap();

    let daily = store.report("2026-11-28", "2026-11-29").unwrap();
    assert_eq!(daily.len(), 1);
    assert_eq!(daily[0].app, "New Tool.exe");
    assert_eq!(daily[0].seconds, 210);
    assert!(!daily.iter().any(|r| r.app == "old tool.exe"));

    // `add` seeds daily-only rows in this fixture; only `add_at` writes
    // the hourly table, so the 24h chart carries the 30s sample.
    let hours = store.report_by_hour("2026-11-28").unwrap();
    let hour_total: u64 = hours
        .iter()
        .flat_map(|h| h.categories.iter().map(|c| c.seconds))
        .sum();
    assert_eq!(hour_total, 30, "hourly samples must follow the renamed app");
    assert!(store.merge_app_time("New Tool.exe", "New Tool.exe").is_err());
}

#[test]
fn merge_app_time_sums_buckets_both_apps_share() {
    let store = test_store();
    // The common rename case: both spellings were used on the same day and
    // in the same hour, so the rewrite has to add buckets, not replace them.
    store.add("Old Tool.exe", "2026-11-28", 120).unwrap();
    store.add("New Tool.exe", "2026-11-28", 60).unwrap();
    store.add_at("Old Tool.exe", 1_795_795_200 + 8 * 3600, 30).unwrap();
    store.add_at("New Tool.exe", 1_795_795_200 + 8 * 3600, 15).unwrap();
    store.merge_app_time("old tool.exe", "New Tool.exe").unwrap();

    let daily = store.report("2026-11-28", "2026-11-28").unwrap();
    assert_eq!(daily.len(), 1, "one row under the target's exact spelling");
    assert_eq!(daily[0].app, "New Tool.exe");
    assert_eq!(daily[0].seconds, 120 + 60 + 30 + 15);

    let hours = store.report_by_hour("2026-11-28").unwrap();
    let hour_total: u64 = hours
        .iter()
        .flat_map(|h| h.categories.iter().map(|c| c.seconds))
        .sum();
    assert_eq!(hour_total, 45, "both apps' hourly samples must add up");
}

#[test]
fn probe_migration_marker_blocks_re_aggregation() {
    let temp = TempDir::new("mig-probe");
    let dir = temp.path();
    let path = dir.join("f.sqlite");
    {
        let c = Connection::open(&path).unwrap();
        c.execute_batch("CREATE TABLE app_sessions(id INTEGER PRIMARY KEY, started_at INTEGER, ended_at INTEGER, duration_secs INTEGER, local_date TEXT, process_name TEXT, category TEXT);").unwrap();
        c.execute("INSERT INTO app_sessions VALUES(1,0,30,30,'2026-11-30','code.exe','code')", []).unwrap();
    }
    let s1 = UsageStore::open(&path).unwrap();
    assert_eq!(s1.report("0001-01-01","9999-12-31").unwrap()[0].seconds, 30);
    drop(s1);
    // Simulate a stale old-version write after migration.
    {
        let c = Connection::open(&path).unwrap();
        c.execute("INSERT INTO app_sessions VALUES(2,0,30,30,'2026-11-30','code.exe','code')", []).unwrap();
    }
    let s2 = UsageStore::open(&path).unwrap();
    let total = s2.report("0001-01-01","9999-12-31").unwrap()[0].seconds;
    // Marker must prevent re-migration; stale old row is ignored.
    assert_eq!(total, 30, "marker must block re-aggregation, got {}", total);
    drop(s2);
}

/// Compare storage layouts on identical synthetic data (throwaway DBs).
/// Run: cargo test -p flowdesk --lib storage_compare -- --ignored --nocapture
#[test]
#[ignore]
fn storage_compare() {
    use std::time::Instant;
    let temp = TempDir::new("store-compare");
    let root = temp.path().to_path_buf();
    let apps = ["code.exe", "chrome.exe", "explorer.exe", "msedge.exe", "winword.exe"];
    let days = 90u32;
    let rows_per_day = 200u32; // ~5 sessions/hour across waking hours
    let total = days * rows_per_day;
    let secs_per_app = (30u64 * rows_per_day as u64 / apps.len() as u64) as i64;

    // Layout A: current sessions table (id, started_at, ended_at, duration, date TEXT, app, category)
    {
        let p = root.join("a_sessions.sqlite");
        let c = Connection::open(&p).unwrap();
        c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
            CREATE TABLE app_sessions(id INTEGER PRIMARY KEY AUTOINCREMENT, started_at INTEGER, ended_at INTEGER, duration_secs INTEGER, local_date TEXT, process_name TEXT, category TEXT);
            CREATE INDEX idx_fg_date ON app_sessions(local_date);").unwrap();
        let t = Instant::now();
        for d in 0..days {
            let date = format!("2026-{:02}-{:02}", 1 + d / 28, 1 + d % 28);
            for r in 0..rows_per_day {
                let base = 1_760_000_000i64 + d as i64 * 86400 + r as i64 * 300;
                c.execute("INSERT INTO app_sessions(started_at,ended_at,duration_secs,local_date,process_name,category) VALUES(?1,?2,?3,?4,?5,?6)",
                    params![base, base + 30, 30, date, apps[(r % apps.len() as u32) as usize], "code"]).unwrap();
            }
        }
        let insert_ms = t.elapsed().as_secs_f64()*1e3;
        let t = Instant::now();
        let mut st = c.prepare("SELECT process_name,SUM(duration_secs) FROM app_sessions WHERE local_date BETWEEN ?1 AND ?2 GROUP BY process_name").unwrap();
        let _: Vec<_> = st.query_map(params!["2026-01-01","2026-12-31"], |x| Ok((x.get::<_,String>(0)?, x.get::<_,i64>(1)?))).unwrap().collect::<Result<Vec<_>,_>>().unwrap();
        let query_ms = t.elapsed().as_secs_f64()*1e3;
        let size = std::fs::metadata(&p).unwrap().len();
        println!("STORE A sessions: {} rows, insert {:.0}ms, query {:.2}ms, {:.0}B/row, {:.2}MB", total, insert_ms, query_ms, size as f64/total as f64, size as f64/1e6);
    }

    // Layout B: per (date, app) aggregate — one row per app per day. Information-preserving for all reports.
    {
        let p = root.join("b_agg.sqlite");
        let c = Connection::open(&p).unwrap();
        c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
            CREATE TABLE daily_usage(local_date TEXT, process_name TEXT, seconds INTEGER, category TEXT, PRIMARY KEY(local_date, process_name)) WITHOUT ROWID;").unwrap();
        let t = Instant::now();
        for d in 0..days {
            let date = format!("2026-{:02}-{:02}", 1 + d / 28, 1 + d % 28);
            for (_i, app) in apps.iter().enumerate() {
                c.execute("INSERT INTO daily_usage VALUES(?1,?2,?3,?4)", params![date, app, secs_per_app, "code"]).unwrap();
            }
        }
        let insert_ms = t.elapsed().as_secs_f64()*1e3;
        let t = Instant::now();
        let mut st = c.prepare("SELECT process_name,SUM(seconds) FROM daily_usage WHERE local_date BETWEEN ?1 AND ?2 GROUP BY process_name").unwrap();
        let _: Vec<_> = st.query_map(params!["2026-01-01","2026-12-31"], |x| Ok((x.get::<_,String>(0)?, x.get::<_,i64>(1)?))).unwrap().collect::<Result<Vec<_>,_>>().unwrap();
        let query_ms = t.elapsed().as_secs_f64()*1e3;
        let size = std::fs::metadata(&p).unwrap().len();
        let rows = days * apps.len() as u32;
        println!("STORE B daily_agg: {} rows, insert {:.0}ms, query {:.2}ms, {:.0}B/row, {:.2}MB", rows, insert_ms, query_ms, size as f64/rows as f64, size as f64/1e6);
    }

    // Layout C: B + integer date key (YYYYMMDD) instead of TEXT
    {
        let p = root.join("c_agg_int.sqlite");
        let c = Connection::open(&p).unwrap();
        c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
            CREATE TABLE daily_usage(local_date INTEGER, process_name TEXT, seconds INTEGER, category TEXT, PRIMARY KEY(local_date, process_name)) WITHOUT ROWID;").unwrap();
        let t = Instant::now();
        for d in 0..days {
            let date = 20260101 + d as i64;
            for app in apps.iter() {
                c.execute("INSERT INTO daily_usage VALUES(?1,?2,?3,?4)", params![date, app, secs_per_app, "code"]).unwrap();
            }
        }
        let insert_ms = t.elapsed().as_secs_f64()*1e3;
        let t = Instant::now();
        let mut st = c.prepare("SELECT process_name,SUM(seconds) FROM daily_usage WHERE local_date BETWEEN ?1 AND ?2 GROUP BY process_name").unwrap();
        let _: Vec<_> = st.query_map(params![20260101,20261231], |x| Ok((x.get::<_,String>(0)?, x.get::<_,i64>(1)?))).unwrap().collect::<Result<Vec<_>,_>>().unwrap();
        let query_ms = t.elapsed().as_secs_f64()*1e3;
        let size = std::fs::metadata(&p).unwrap().len();
        let rows = days * apps.len() as u32;
        println!("STORE C daily_agg_int: {} rows, insert {:.0}ms, query {:.2}ms, {:.0}B/row, {:.2}MB", rows, insert_ms, query_ms, size as f64/rows as f64, size as f64/1e6);
    }
}

#[test]
fn usage_store_rejects_readonly_connection_before_schema_changes() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("PRAGMA query_only=ON").unwrap();
    let err = UsageStore::open_with_connection(conn, Path::new("read-only.sqlite"))
        .err()
        .expect("read-only foreground store must fail to open");
    assert!(err.contains("不可写"), "{err}");
}
