use super::*;

use crate::runtime::tests::*;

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

fn runtime_with_paused_foreground(label: &str) -> (crate::runtime::Runtime, PathBuf) {
    let dir = config_test_dir(label);
    let fg_path = dir.join("foreground.sqlite");
    let mut rt = runtime();
    let data = Arc::clone(&rt.data);
    rt.foreground = crate::foreground_time::Sampler::new_with_pause(
        &fg_path,
        Arc::new(AppMonitor::new()),
        Arc::new(move || data.read().paused),
    )
    .unwrap();
    (rt, dir)
}

fn foreground_seconds(rt: &crate::runtime::Runtime, app: &str) -> u64 {
    rt.foreground
        .snapshot()
        .unwrap()
        .into_iter()
        .filter(|row| row.app == app)
        .map(|row| row.seconds)
        .sum()
}

#[test]
fn paused_collection_ignores_foreground_focus_and_ticks() {
    let (rt, dir) = runtime_with_paused_foreground("foreground-pause");
    let start = crate::foreground_time::now_secs() - 20;
    rt.foreground
        .on_focus_change(Arc::from("code.exe"), 0, start)
        .unwrap();
    rt.set_paused(true);
    let code_before = foreground_seconds(&rt, "code.exe");
    assert!(
        code_before >= 20,
        "pause must seal the open session at the pause instant: {code_before}"
    );
    let paused_at = crate::foreground_time::now_secs();
    rt.foreground
        .on_focus_change(Arc::from("privacy.exe"), 0, paused_at)
        .unwrap();
    rt.foreground
        .tick(Some("privacy.exe"), 0, paused_at + 1)
        .unwrap();
    assert_eq!(
        foreground_seconds(&rt, "privacy.exe"),
        0,
        "focus events while paused must not record app usage"
    );
    assert_eq!(
        foreground_seconds(&rt, "code.exe"),
        code_before,
        "paused ticks must not change existing totals"
    );

    rt.set_paused(false);
    let resume = crate::foreground_time::now_secs();
    rt.foreground
        .on_focus_change(Arc::from("privacy.exe"), 0, resume)
        .unwrap();
    rt.foreground
        .tick(Some("privacy.exe"), 0, resume + 5)
        .unwrap();
    rt.foreground.finish_at(resume + 10).unwrap();
    assert_eq!(
        foreground_seconds(&rt, "privacy.exe"),
        10,
        "resumed collection must start at the resume instant without backfill"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn import_pause_window_ignores_foreground_focus_and_resumes_after() {
    let (rt, dir) = runtime_with_paused_foreground("foreground-import-pause");
    let backup = rt.export_snapshot().unwrap();
    let start = crate::foreground_time::now_secs() - 20;
    rt.foreground
        .on_focus_change(Arc::from("code.exe"), 0, start)
        .unwrap();
    let rt = Arc::new(rt);
    // Block the import at its activity stage while its internal pause window
    // is active, then prove focus/tick events are ignored during that window.
    let activity_guard = rt.activity.lock();
    let worker = rt.clone();
    let backup_for_worker = backup.clone();
    let handle = std::thread::spawn(move || {
        worker.import(&backup_for_worker, ImportMode::Overwrite)
    });
    let wait_start = std::time::Instant::now();
    let mut code_before = 0;
    while code_before == 0 || !rt.data.read().paused {
        assert!(
            wait_start.elapsed() < std::time::Duration::from_secs(2),
            "import never entered its pause window after sealing foreground"
        );
        code_before = foreground_seconds(&rt, "code.exe");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(code_before >= 20, "{code_before}");
    let paused_at = crate::foreground_time::now_secs();
    rt.foreground
        .on_focus_change(Arc::from("privacy.exe"), 0, paused_at)
        .unwrap();
    rt.foreground
        .tick(Some("privacy.exe"), 0, paused_at + 1)
        .unwrap();
    assert_eq!(foreground_seconds(&rt, "privacy.exe"), 0);
    assert_eq!(foreground_seconds(&rt, "code.exe"), code_before);

    drop(activity_guard);
    handle.join().unwrap().expect("import must succeed");
    assert!(!rt.data.read().paused);
    assert_eq!(foreground_seconds(&rt, "privacy.exe"), 0);

    let resume = crate::foreground_time::now_secs();
    rt.foreground
        .on_focus_change(Arc::from("privacy.exe"), 0, resume)
        .unwrap();
    rt.foreground
        .tick(Some("privacy.exe"), 0, resume + 5)
        .unwrap();
    rt.foreground.finish_at(resume + 10).unwrap();
    assert_eq!(foreground_seconds(&rt, "privacy.exe"), 10);
    assert!(foreground_seconds(&rt, "code.exe") >= code_before);
    let _ = std::fs::remove_dir_all(&dir);
}
