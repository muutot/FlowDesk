use super::*;
use crate::categories::CategoryInput;
use crate::foreground_time::{SegmentBackupRow, UsageBackupRow};
use crate::meeting::{MeetingInput, MeetingStore};
use crate::network_monitor::{format_traffic_monitor_history, DailyTraffic};
use crate::runtime::tests::{config_test_dir, runtime_with_db};
use crate::sessions::ManualTaskSessionInput;
use crate::todo::{TodoInput, TodoStore};
use chrono::TimeZone;
use std::collections::HashSet;

fn runtime_at(data_dir: &Path) -> Runtime {
    let db_dir = data_dir.join("db");
    std::fs::create_dir_all(&db_dir).unwrap();
    let db = Database::new(db_dir.join("monitor.sqlite").to_str().unwrap());
    let mut rt = runtime_with_db(db);
    rt.data_dir = data_dir.to_path_buf();
    rt.config = Config::default();
    rt.activity = Mutex::new(ActivityStore::open(&db_dir.join("activity.sqlite")).unwrap());
    rt.sessions = Mutex::new(
        crate::sessions::SessionStore::open(&db_dir.join("sessions.sqlite")).unwrap(),
    );
    let fg_pause_gate = Arc::clone(&rt.gate);
    let fg_ignore_gate = Arc::clone(&rt.gate);
    rt.foreground = crate::foreground_time::Sampler::new_with_policy(
        &db_dir.join("foreground.sqlite"),
        Arc::new(AppMonitor::new()),
        Arc::new(move || fg_pause_gate.is_paused()),
        Arc::new(move |app| fg_ignore_gate.is_app_ignored(app)),
    )
    .unwrap();
    let net_gate = Arc::clone(&rt.gate);
    rt.network = crate::network_monitor::NetworkMonitor::new(
        &db_dir.join("network.sqlite"),
        &data_dir.join("network-settings.json"),
        true,
        Arc::new(move || net_gate.is_paused()),
    )
    .unwrap();
    rt
}

fn seed_fixture(dir: &Path) -> Runtime {
    let rt = runtime_at(dir);
    crate::runtime::tests::seed(&rt);
    rt.flush().unwrap();
    crate::runtime::tests::seed_old_activity(&rt, "old.exe");

    rt.foreground
        .import_backup(
            &[UsageBackupRow {
                date: "2026-12-01".into(),
                app: "code.exe".into(),
                seconds: 120,
            }],
            ImportMode::Overwrite,
        )
        .unwrap();
    rt.foreground
        .replace_hourly(&[HourlyBackupRow {
            date: "2026-12-01".into(),
            hour: 9,
            app: "code.exe".into(),
            seconds: 120,
        }])
        .unwrap();
    let segment_start = Local
        .with_ymd_and_hms(2026, 12, 1, 9, 0, 0)
        .single()
        .unwrap()
        .timestamp();
    rt.foreground
        .store()
        .replace_segments(&[
            SegmentBackupRow {
                date: "2026-12-01".into(),
                start_secs: segment_start,
                end_secs: segment_start + 60,
                app: "code.exe".into(),
            },
            SegmentBackupRow {
                date: "2026-12-01".into(),
                start_secs: segment_start + 60,
                end_secs: segment_start + 120,
                app: "code.exe".into(),
            },
        ])
        .unwrap();
    let categories = rt.foreground.store().categories();
    categories
        .create_category(CategoryInput {
            id: "work".into(),
            name: "工作".into(),
            color: "#a78bfa".into(),
        })
        .unwrap();
    categories.assign_app("code.exe", "work").unwrap();

    rt.network
        .import_backup(
            &[DailyTraffic {
                date: "2026-12-01".into(),
                up_bytes: 100,
                down_bytes: 200,
            }],
            ImportMode::Overwrite,
        )
        .unwrap();

    let todo = TodoStore::load(dir.join("todos.json"));
    todo.create(TodoInput {
        title: "归档待办".into(),
        notes: Some("待办备注".into()),
        due_date: Some("2026-12-01".into()),
        ..Default::default()
    })
    .unwrap();
    let meetings = MeetingStore::load(dir.join("meetings.json"));
    meetings
        .create(MeetingInput {
            title: "周会".into(),
            date: "2026-12-02".into(),
            start_time: "09:30".into(),
            duration_minutes: 30,
            ..Default::default()
        })
        .unwrap();
    std::fs::write(
        dir.join("reminders.json"),
        br#"{"enabled":true,"lead_minutes":15}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("tray-settings.json"),
        br#"{"single_click_overview":false,"double_click_main":true}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("panel-placement.json"),
        br#"{"remember":true,"x":100,"y":120,"width":440,"height":620}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("reminder-snoozes.json"),
        r#"{"entries":[{"key":"todo:archive-todo","until":4102444800,"reminder":{"title":"稍后提醒：归档待办","body":"归档待办正文","todo_id":"archive-todo","meeting_id":null,"meeting_date":null,"snooze_until":null}}]}"#.as_bytes(),
    )
    .unwrap();
    std::fs::write(
        dir.join("quick-capture.json"),
        br#"{"enabled":true,"shortcut":"Ctrl+Shift+Space"}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("break-reminders.json"),
        br#"{"settings":{"enabled":true,"workMinutes":45,"breakMinutes":10,"idleResetSeconds":300,"suppressDuringTaskSession":true},"restDate":"2026-12-01","restCount":2}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("reports.json"),
        r#"{"schemaVersion":1,"snapshots":[{"id":"week:2026-W53:r1","kind":"week","periodKey":"2026-W53","periodStart":"2026-12-28","periodEnd":"2027-01-03","capturedAt":"2026-12-30T10:00:00+08:00","reportingDate":"2026-12-30","inProgress":true,"status":"insufficient","revision":1,"thresholdActiveDays":3,"activeDays":1,"rangeStart":"2026-12-28","rangeEnd":"2026-12-30","rangeDays":3,"comparisonStart":"2026-12-21","comparisonEnd":"2026-12-23","summary":null,"days":[],"apps":[],"categories":[],"comparison":null,"definitions":["活跃日：当日任一统计口径有数据即计为活跃日。"],"note":"数据不足，仅保留短笺。"}],"weeklyReviews":[{"weekStart":"2026-12-28","updatedAt":"2026-12-30T10:00:00+08:00","decisions":[{"id":"1-0","at":"2026-12-30T10:00:00+08:00","step":"next_week","targetId":"archive-todo","targetTitle":"归档待办","decision":"选为重点","note":"下周先做"}]}]}"#.as_bytes(),
    )
    .unwrap();

    rt.set_ignored_apps(vec!["ignored.exe".into()]).unwrap();
    rt.set_network_selection("specific", Some("guid-1".into()))
        .unwrap();
    let mut cfg = Config::default();
    cfg.listener = "native".into();
    cfg.save_interval_secs = 45;
    cfg.activity_archive.enabled = true;
    cfg.activity_archive.keep_days = 90;
    cfg.network.enabled = false;
    rt.save_persisted_config_inner(&cfg).unwrap();
    let now = Local::now().timestamp_millis();
    rt.sessions
        .lock()
        .add_manual_session(
            &ManualTaskSessionInput {
                todo_id: "archive-todo".into(),
                started_at_ms: now - 600_000,
                ended_at_ms: now - 60_000,
                note: Some("归档会话".into()),
            },
            now,
            &BTreeMap::new(),
        )
        .unwrap();
    rt
}

fn snapshot_parts(rt: &Runtime) -> Value {
    let text = rt.export_snapshot().unwrap();
    let value: Value = serde_json::from_str(&text).unwrap();
    json!({
        "metadata": value["metadata"],
        "activity": value["activity"],
        "foreground": value["foreground"],
        "network": value["network"],
    })
}

fn read_text(dir: &Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name)).unwrap()
}

fn archive_parts(bytes: &[u8]) -> (ArchiveManifest, BTreeMap<String, Vec<u8>>) {
    let mut manifest = None;
    let mut files = BTreeMap::new();
    for entry in zip::decode(bytes).unwrap() {
        if entry.name == "manifest.json" {
            manifest = Some(serde_json::from_slice(&entry.data).unwrap());
        } else {
            files.insert(entry.name, entry.data);
        }
    }
    (manifest.unwrap(), files)
}

fn assemble_archive(manifest: &ArchiveManifest, files: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    let manifest_bytes = serde_json::to_vec_pretty(manifest).unwrap();
    let mut entries = vec![zip::ZipEntry {
        name: "manifest.json".into(),
        data: manifest_bytes,
    }];
    for (name, data) in files {
        entries.push(zip::ZipEntry {
            name: name.clone(),
            data: data.clone(),
        });
    }
    zip::encode(&entries).unwrap()
}

fn refreshed_archive(manifest: &ArchiveManifest, files: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    let mut manifest = manifest.clone();
    for file in &mut manifest.files {
        if let Some(data) = files.get(&file.path) {
            file.bytes = data.len() as u64;
            file.sha256 = sha256_hex(data);
        }
    }
    assemble_archive(&manifest, files)
}

fn normalized_todos(dir: &Path) -> String {
    crate::todo::normalize_import_text(&read_text(dir, "todos.json"))
        .unwrap()
        .1
}

fn normalized_meetings(dir: &Path) -> String {
    crate::meeting::normalize_archive_text(
        &read_text(dir, "meetings.json"),
        Local::now().date_naive(),
    )
    .unwrap()
    .2
}

#[test]
fn archive_roundtrip_preserves_modules_and_key_values() {
    let src_dir = config_test_dir("archive-src");
    let dst_dir = config_test_dir("archive-dst");
    let src = seed_fixture(&src_dir);
    let bytes = src.export_archive().unwrap();

    let preview = preview_archive(&bytes).unwrap();
    assert_eq!(preview.format, ARCHIVE_FORMAT);
    assert_eq!(preview.format_version, ARCHIVE_FORMAT_VERSION);
    assert!(!preview.secrets_included);
    assert!(preview.compatible, "{:?}", preview.blocked_reason);
    assert!(preview.unknown_modules.is_empty());
    assert!(preview.missing_modules.is_empty(), "{:?}", preview.missing_modules);
    assert!(preview.data_date_range.is_some());
    assert_eq!(preview.modules.len(), KNOWN_MODULES.len());
    let module_names: Vec<&str> = preview.modules.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(
        module_names,
        KNOWN_MODULES.iter().map(|(name, _)| *name).collect::<Vec<_>>()
    );
    assert!(preview.modules.iter().all(|module| module.status == "ok"));
    let todos_preview = preview
        .modules
        .iter()
        .find(|module| module.name == "todos")
        .unwrap();
    assert_eq!(todos_preview.count, Some(1));
    assert_eq!(todos_preview.schema_version, Some(TODO_SCHEMA_VERSION));
    let meetings_preview = preview
        .modules
        .iter()
        .find(|module| module.name == "meetings")
        .unwrap();
    assert_eq!(meetings_preview.count, Some(1));
    let prefs_preview = preview
        .modules
        .iter()
        .find(|module| module.name == "preferences")
        .unwrap();
    assert_eq!(prefs_preview.schema_version, Some(1));
    let sessions_preview = preview
        .modules
        .iter()
        .find(|module| module.name == "task_sessions")
        .unwrap();
    assert_eq!(sessions_preview.schema_version, Some(1));
    assert_eq!(sessions_preview.count, Some(1));
    assert!(sessions_preview.detail.as_deref().unwrap().contains("会话 1 条"));
    let segments_preview = preview
        .modules
        .iter()
        .find(|module| module.name == "foreground_segments")
        .unwrap();
    assert_eq!(segments_preview.schema_version, Some(1));
    assert_eq!(segments_preview.count, Some(1));
    assert_eq!(
        segments_preview.detail.as_deref(),
        Some("前台区段 1 条")
    );
    assert_eq!(
        segments_preview.date_range,
        Some(ArchiveDateRange {
            start: "2026-12-01".into(),
            end: "2026-12-01".into(),
        })
    );
    let snoozes_preview = preview
        .modules
        .iter()
        .find(|module| module.name == "reminder_snoozes")
        .unwrap();
    assert_eq!(snoozes_preview.count, Some(1));
    assert!(snoozes_preview
        .detail
        .as_deref()
        .unwrap()
        .contains("稍后提醒 1 条"));
    let quick_capture_preview = preview
        .modules
        .iter()
        .find(|module| module.name == "quick_capture")
        .unwrap();
    assert_eq!(quick_capture_preview.count, Some(1));
    assert_eq!(
        quick_capture_preview.detail.as_deref(),
        Some("已启用 · Ctrl+Shift+Space")
    );
    let break_preview = preview
        .modules
        .iter()
        .find(|module| module.name == "break_reminders")
        .unwrap();
    assert_eq!(break_preview.count, Some(1));
    assert_eq!(
        break_preview.detail.as_deref(),
        Some("已开启 · 45 分钟工作 / 10 分钟休息")
    );
    let reports_preview = preview
        .modules
        .iter()
        .find(|module| module.name == "period_reports")
        .unwrap();
    assert_eq!(reports_preview.count, Some(2));
    assert_eq!(
        reports_preview.detail.as_deref(),
        Some("报告快照 1 个 · 周回顾 1 周")
    );
    assert_eq!(
        reports_preview.date_range,
        Some(ArchiveDateRange {
            start: "2026-12-28".into(),
            end: "2027-01-03".into(),
        })
    );

    let dst = runtime_at(&dst_dir);
    let result = dst.restore_archive_bytes(&bytes).unwrap();
    assert_eq!(result.failed_count, 0, "{:?}", result.modules);
    assert_eq!(result.modules.len(), KNOWN_MODULES.len());
    assert!(result.modules.iter().all(|module| module.status == "restored"));
    assert!(result.skipped_unknown.is_empty());
    assert!(result.skipped_missing.is_empty());
    assert!(result.restart_required);
    let point = result.restore_point.expect("restore point before restore");
    assert_eq!(point.kind, "archive");
    assert_eq!(point.reason, "before-restore");
    let points = dst.list_restore_points().unwrap();
    assert!(points.iter().any(|entry| entry.id == point.id));

    assert_eq!(snapshot_parts(&dst), snapshot_parts(&src));
    assert_eq!(
        dst.foreground.snapshot_hourly().unwrap(),
        src.foreground.snapshot_hourly().unwrap()
    );
    assert_eq!(
        dst.foreground.store().snapshot_segments().unwrap(),
        src.foreground.store().snapshot_segments().unwrap()
    );
    assert_eq!(
        dst.foreground
            .store()
            .segments_for_day("2026-12-01")
            .unwrap()
            .len(),
        1
    );
    let dst_categories = dst.foreground.store().categories();
    let src_categories = src.foreground.store().categories();
    assert_eq!(
        dst_categories.list_categories().unwrap(),
        src_categories.list_categories().unwrap()
    );
    assert_eq!(
        dst_categories.list_assignments().unwrap(),
        src_categories.list_assignments().unwrap()
    );
    assert_eq!(normalized_todos(&dst_dir), normalized_todos(&src_dir));
    assert_eq!(normalized_meetings(&dst_dir), normalized_meetings(&src_dir));
    for name in [
        "reminders.json",
        "tray-settings.json",
        "panel-placement.json",
        "reminder-snoozes.json",
        "quick-capture.json",
        "break-reminders.json",
        "reports.json",
    ] {
        let dst_value: Value = serde_json::from_str(&read_text(&dst_dir, name)).unwrap();
        let src_value: Value = serde_json::from_str(&read_text(&src_dir, name)).unwrap();
        assert_eq!(dst_value, src_value, "{name}");
    }
    assert_eq!(
        dst.get_privacy_settings().ignored_apps,
        vec!["ignored.exe".to_string()]
    );
    let privacy_file: PrivacySettings =
        serde_json::from_str(&read_text(&dst_dir, "privacy-settings.json")).unwrap();
    assert_eq!(privacy_file.ignored_apps, vec!["ignored.exe".to_string()]);
    let persisted = dst.persisted_config().unwrap();
    assert_eq!(persisted.listener, "native");
    assert_eq!(persisted.save_interval_secs, 45);
    assert!(persisted.activity_archive.enabled);
    assert_eq!(persisted.activity_archive.keep_days, 90);
    assert!(!persisted.network.enabled);
    assert_eq!(dst.network.selection().mode, "specific");
    assert_eq!(dst.network.selection().adapter.as_deref(), Some("guid-1"));
    assert_eq!(
        serde_json::to_value(dst.sessions.lock().export_archive().unwrap()).unwrap(),
        serde_json::to_value(src.sessions.lock().export_archive().unwrap()).unwrap()
    );
}

#[test]
fn repeated_restore_is_idempotent() {
    let src_dir = config_test_dir("archive-idem-src");
    let dst_dir = config_test_dir("archive-idem-dst");
    let src = seed_fixture(&src_dir);
    let bytes = src.export_archive().unwrap();
    let dst = runtime_at(&dst_dir);

    let first = dst.restore_archive_bytes(&bytes).unwrap();
    assert_eq!(first.failed_count, 0);
    let first_snapshot = snapshot_parts(&dst);
    let first_todos = normalized_todos(&dst_dir);
    let first_hourly = dst.foreground.snapshot_hourly().unwrap();
    let first_categories = dst
        .foreground
        .store()
        .categories()
        .list_categories()
        .unwrap();

    let second = dst.restore_archive_bytes(&bytes).unwrap();
    assert_eq!(second.failed_count, 0, "{:?}", second.modules);
    assert_eq!(snapshot_parts(&dst), first_snapshot);
    assert_eq!(normalized_todos(&dst_dir), first_todos);
    assert_eq!(dst.foreground.snapshot_hourly().unwrap(), first_hourly);
    assert_eq!(
        dst.foreground
            .store()
            .categories()
            .list_categories()
            .unwrap(),
        first_categories
    );
    let archive_points = dst
        .list_restore_points()
        .unwrap()
        .into_iter()
        .filter(|point| point.kind == "archive")
        .count();
    assert!(archive_points <= RESTORE_POINTS_KEEP);
    assert!(archive_points >= 2);
}

#[test]
fn older_todo_schema_is_upgraded_on_restore() {
    let src_dir = config_test_dir("archive-old-src");
    let src = seed_fixture(&src_dir);
    let bytes = src.export_archive().unwrap();
    let (mut manifest, mut files) = archive_parts(&bytes);

    let todos_path = manifest.modules["todos"].file.clone();
    let mut todo_value: Value = serde_json::from_slice(&files[&todos_path]).unwrap();
    let old_version = TODO_SCHEMA_VERSION - 1;
    todo_value["version"] = json!(old_version);
    if let Some(items) = todo_value["items"].as_array_mut() {
        for item in items {
            if let Some(object) = item.as_object_mut() {
                object.remove("planned_date");
            }
        }
    }
    files.insert(
        todos_path.clone(),
        serde_json::to_vec_pretty(&todo_value).unwrap(),
    );
    manifest.modules.get_mut("todos").unwrap().schema_version = old_version;
    let old_bytes = refreshed_archive(&manifest, &files);

    let preview = preview_archive(&old_bytes).unwrap();
    assert!(preview.compatible);
    let todos_preview = preview
        .modules
        .iter()
        .find(|module| module.name == "todos")
        .unwrap();
    assert_eq!(todos_preview.status, "ok");
    assert_eq!(todos_preview.schema_version, Some(old_version));

    let dst_dir = config_test_dir("archive-old-dst");
    let dst = runtime_at(&dst_dir);
    let report = dst.restore_archive_bytes(&old_bytes).unwrap();
    assert_eq!(report.failed_count, 0, "{:?}", report.modules);
    let restored: Value = serde_json::from_str(&read_text(&dst_dir, "todos.json")).unwrap();
    assert_eq!(restored["version"], json!(TODO_SCHEMA_VERSION));
    assert_eq!(restored["items"].as_array().unwrap().len(), 1);
    assert_eq!(restored["items"][0]["title"], json!("归档待办"));
}

#[test]
fn archive_roundtrip_preserves_v11_recurrence_series_fields() {
    let src_dir = config_test_dir("archive-rec-src");
    let store = TodoStore::load(src_dir.join("todos.json"));
    let weekly = store
        .create(TodoInput {
            title: "每周复盘".into(),
            notes: Some("保留模板备注".into()),
            due_date: Some("2026-01-05".into()),
            due_time: Some("09:30".into()),
            planned_date: Some("2026-01-05".into()),
            repeat_rule: Some("weekly".into()),
            repeat_interval: Some(2),
            repeat_weekdays: Some(vec![5, 1, 3]),
            repeat_basis: Some("completion".into()),
            repeat_catch_up: Some("wait_done".into()),
            repeat_until: Some("2026-12-31".into()),
            repeat_count: Some(8),
            repeat_paused: Some(true),
            duration_minutes: Some(45),
            reminder_lead_seconds: Some(600),
            priority: 2,
            tags: vec!["工作".into()],
            manual_complete: Some(true),
            ..Default::default()
        })
        .unwrap();
    let monthly = store
        .create(TodoInput {
            title: "月末结算".into(),
            due_date: Some("2026-01-31".into()),
            repeat_rule: Some("monthly".into()),
            repeat_month_mode: Some("last_day".into()),
            repeat_catch_up: Some("latest_only".into()),
            ..Default::default()
        })
        .unwrap();
    let src = runtime_at(&src_dir);
    let bytes = src.export_archive().unwrap();
    let preview = preview_archive(&bytes).unwrap();
    assert!(preview.compatible, "{:?}", preview.blocked_reason);
    let todos_preview = preview
        .modules
        .iter()
        .find(|module| module.name == "todos")
        .unwrap();
    assert_eq!(todos_preview.count, Some(2));
    assert_eq!(todos_preview.schema_version, Some(TODO_SCHEMA_VERSION));

    let dst_dir = config_test_dir("archive-rec-dst");
    let dst = runtime_at(&dst_dir);
    let report = dst.restore_archive_bytes(&bytes).unwrap();
    assert_eq!(report.failed_count, 0, "{:?}", report.modules);
    assert_eq!(normalized_todos(&dst_dir), normalized_todos(&src_dir));

    let restored: Value = serde_json::from_str(&read_text(&dst_dir, "todos.json")).unwrap();
    assert_eq!(restored["version"], json!(TODO_SCHEMA_VERSION));
    let items = restored["items"].as_array().unwrap();
    let weekly_json = items
        .iter()
        .find(|item| item["id"] == json!(weekly.id))
        .unwrap();
    assert_eq!(weekly_json["repeat_rule"], json!("weekly"));
    assert_eq!(weekly_json["repeat_interval"], json!(2));
    assert_eq!(weekly_json["repeat_weekdays"], json!([1, 3, 5]));
    assert_eq!(weekly_json["repeat_basis"], json!("completion"));
    assert_eq!(weekly_json["repeat_catch_up"], json!("wait_done"));
    assert_eq!(weekly_json["repeat_until"], json!("2026-12-31"));
    assert_eq!(weekly_json["repeat_count"], json!(8));
    assert_eq!(weekly_json["repeat_paused"], json!(true));
    assert_eq!(weekly_json["recurrence_series_id"], json!(weekly.id));
    assert_eq!(weekly_json["recurrence_index"], json!(1));
    assert_eq!(weekly_json["recurrence_cursor_date"], json!("2026-01-05"));
    let template = &weekly_json["recurrence_template"];
    assert_eq!(template["title"], json!("每周复盘"));
    assert_eq!(template["notes"], json!("保留模板备注"));
    assert_eq!(template["repeat_rule"], json!("weekly"));
    assert_eq!(template["repeat_interval"], json!(2));
    assert_eq!(template["repeat_weekdays"], json!([1, 3, 5]));
    assert_eq!(template["repeat_basis"], json!("completion"));
    assert_eq!(template["repeat_catch_up"], json!("wait_done"));
    assert_eq!(template["repeat_until"], json!("2026-12-31"));
    assert_eq!(template["repeat_count"], json!(8));
    assert_eq!(template["repeat_paused"], json!(true));
    assert_eq!(template["duration_minutes"], json!(45));
    assert_eq!(template["reminder_lead_seconds"], json!(600));
    assert_eq!(template["priority"], json!(2));
    assert_eq!(template["tags"], json!(["工作"]));
    assert_eq!(template["manual_complete"], json!(true));

    let monthly_json = items
        .iter()
        .find(|item| item["id"] == json!(monthly.id))
        .unwrap();
    assert_eq!(monthly_json["repeat_month_mode"], json!("last_day"));
    assert_eq!(monthly_json["repeat_catch_up"], json!("latest_only"));
    // A last-day rule stores no day-of-month anchor.
    assert_eq!(monthly_json["recurrence_anchor_day"], Value::Null);
    assert_eq!(monthly_json["recurrence_series_id"], json!(monthly.id));
    assert_eq!(monthly_json["recurrence_index"], json!(1));
}

#[test]
fn older_archive_seeds_v11_series_metadata_from_legacy_repeat() {
    let src_dir = config_test_dir("archive-rec-old-src");
    let src = seed_fixture(&src_dir);
    let bytes = src.export_archive().unwrap();
    let (mut manifest, mut files) = archive_parts(&bytes);

    let todos_path = manifest.modules["todos"].file.clone();
    let mut todo_value: Value = serde_json::from_slice(&files[&todos_path]).unwrap();
    todo_value["version"] = json!(10);
    let items = todo_value["items"].as_array_mut().unwrap();
    let item = items[0].as_object_mut().unwrap();
    item.insert("repeat_rule".into(), json!("weekly"));
    for key in [
        "recurrence_anchor_day",
        "repeat_interval",
        "repeat_weekdays",
        "repeat_month_mode",
        "repeat_month_nth",
        "repeat_month_weekday",
        "repeat_basis",
        "repeat_catch_up",
        "repeat_until",
        "repeat_count",
        "repeat_paused",
        "recurrence_series_id",
        "recurrence_index",
        "recurrence_cursor_date",
        "recurrence_template",
    ] {
        item.remove(key);
    }
    let item_id = item["id"].as_str().unwrap().to_string();
    files.insert(
        todos_path.clone(),
        serde_json::to_vec_pretty(&todo_value).unwrap(),
    );
    manifest.modules.get_mut("todos").unwrap().schema_version = 10;
    let old_bytes = refreshed_archive(&manifest, &files);

    let preview = preview_archive(&old_bytes).unwrap();
    assert!(preview.compatible, "{:?}", preview.blocked_reason);
    let todos_preview = preview
        .modules
        .iter()
        .find(|module| module.name == "todos")
        .unwrap();
    assert_eq!(todos_preview.status, "ok");
    assert_eq!(todos_preview.schema_version, Some(10));

    let dst_dir = config_test_dir("archive-rec-old-dst");
    let dst = runtime_at(&dst_dir);
    let report = dst.restore_archive_bytes(&old_bytes).unwrap();
    assert_eq!(report.failed_count, 0, "{:?}", report.modules);
    let restored: Value = serde_json::from_str(&read_text(&dst_dir, "todos.json")).unwrap();
    assert_eq!(restored["version"], json!(TODO_SCHEMA_VERSION));
    let item = &restored["items"][0];
    assert_eq!(item["repeat_rule"], json!("weekly"));
    assert_eq!(item["repeat_interval"], json!(1));
    assert_eq!(item["recurrence_series_id"], json!(item_id));
    assert_eq!(item["recurrence_index"], json!(1));
    assert_eq!(item["recurrence_cursor_date"], json!("2026-12-01"));
    let template = &item["recurrence_template"];
    assert_eq!(template["title"], json!("归档待办"));
    assert_eq!(template["repeat_rule"], json!("weekly"));
    assert_eq!(template["repeat_interval"], json!(1));
    assert_eq!(template["repeat_weekdays"], json!([]));
}

#[test]
fn newer_schema_is_rejected_without_touching_data() {
    let src_dir = config_test_dir("archive-newer-src");
    let dst_dir = config_test_dir("archive-newer-dst");
    let src = seed_fixture(&src_dir);
    let bytes = src.export_archive().unwrap();
    let dst = seed_fixture(&dst_dir);
    let before_snapshot = snapshot_parts(&dst);
    let before_todos = normalized_todos(&dst_dir);
    let before_points = dst.list_restore_points().unwrap().len();

    // Content declares a newer todo schema even though the manifest does not.
    let (mut manifest, mut files) = archive_parts(&bytes);
    let todos_path = manifest.modules["todos"].file.clone();
    let mut todo_value: Value = serde_json::from_slice(&files[&todos_path]).unwrap();
    todo_value["version"] = json!(TODO_SCHEMA_VERSION + 1);
    files.insert(
        todos_path.clone(),
        serde_json::to_vec_pretty(&todo_value).unwrap(),
    );
    let content_newer = refreshed_archive(&manifest, &files);
    let preview = preview_archive(&content_newer).unwrap();
    assert!(!preview.compatible);
    assert!(preview.blocked_reason.unwrap().contains("todos"));
    let error = dst.restore_archive_bytes(&content_newer).unwrap_err();
    assert!(error.contains("todos"), "{error}");

    // Manifest declares a newer module schema.
    manifest.modules.get_mut("stats").unwrap().schema_version = 2;
    let manifest_newer = refreshed_archive(&manifest, &files);
    let preview = preview_archive(&manifest_newer).unwrap();
    assert!(!preview.compatible);
    let stats = preview
        .modules
        .iter()
        .find(|module| module.name == "stats")
        .unwrap();
    assert_eq!(stats.status, "newer");
    let error = dst.restore_archive_bytes(&manifest_newer).unwrap_err();
    assert!(error.contains("stats"), "{error}");

    // A future archive format version is also rejected from preview/restore.
    let mut future = manifest.clone();
    future.format_version = ARCHIVE_FORMAT_VERSION + 1;
    let future_bytes = assemble_archive(&future, &files);
    let preview = preview_archive(&future_bytes).unwrap();
    assert!(!preview.compatible);
    assert!(preview.blocked_reason.unwrap().contains("归档格式版本"));
    let error = dst.restore_archive_bytes(&future_bytes).unwrap_err();
    assert!(error.contains("归档格式版本"), "{error}");

    assert_eq!(snapshot_parts(&dst), before_snapshot);
    assert_eq!(normalized_todos(&dst_dir), before_todos);
    assert_eq!(dst.list_restore_points().unwrap().len(), before_points);
}

#[test]
fn corrupted_truncated_or_missing_archives_fail_closed() {
    let src_dir = config_test_dir("archive-bad-src");
    let dst_dir = config_test_dir("archive-bad-dst");
    let src = seed_fixture(&src_dir);
    let bytes = src.export_archive().unwrap();
    let dst = seed_fixture(&dst_dir);
    let before_snapshot = snapshot_parts(&dst);
    let before_todos = normalized_todos(&dst_dir);
    let before_points = dst.list_restore_points().unwrap().len();

    let truncated = &bytes[..bytes.len() / 2];
    let error = preview_archive(truncated).unwrap_err();
    assert!(error.contains("截断") || error.contains("ZIP"), "{error}");
    assert!(dst.restore_archive_bytes(truncated).is_err());

    let (manifest, files) = archive_parts(&bytes);
    let stats_path = manifest.modules["stats"].file.clone();
    let mut corrupt_files = files.clone();
    let mut corrupted_stats = files[&stats_path].clone();
    let last = corrupted_stats.len() - 1;
    corrupted_stats[last] ^= 1;
    corrupt_files.insert(stats_path.clone(), corrupted_stats);
    let checksum_bad = assemble_archive(&manifest, &corrupt_files);
    let error = preview_archive(&checksum_bad).unwrap_err();
    assert!(error.contains("SHA-256"), "{error}");
    assert!(dst.restore_archive_bytes(&checksum_bad).is_err());

    let mut missing_files = files.clone();
    missing_files.remove(&stats_path);
    let missing_file = assemble_archive(&manifest, &missing_files);
    let error = preview_archive(&missing_file).unwrap_err();
    assert!(error.contains("缺少文件"), "{error}");
    assert!(dst.restore_archive_bytes(&missing_file).is_err());

    let mut secret_manifest = manifest.clone();
    secret_manifest.secrets_included = true;
    let secret_archive = assemble_archive(&secret_manifest, &files);
    let error = preview_archive(&secret_archive).unwrap_err();
    assert!(error.contains("密钥"), "{error}");
    assert!(dst.restore_archive_bytes(&secret_archive).is_err());

    let only_files = {
        let mut entries = Vec::new();
        for (name, data) in &files {
            entries.push(zip::ZipEntry {
                name: name.clone(),
                data: data.clone(),
            });
        }
        zip::encode(&entries).unwrap()
    };
    let error = preview_archive(&only_files).unwrap_err();
    assert!(error.contains("manifest.json"), "{error}");
    assert!(dst.restore_archive_bytes(&only_files).is_err());

    assert_eq!(snapshot_parts(&dst), before_snapshot);
    assert_eq!(normalized_todos(&dst_dir), before_todos);
    assert_eq!(dst.list_restore_points().unwrap().len(), before_points);
    assert!(!dst_dir.join("restore-points").exists());
}

#[test]
fn archive_excludes_secrets_and_preserves_existing_config_secrets() {
    let src_dir = config_test_dir("archive-secret-src");
    let dst_dir = config_test_dir("archive-secret-dst");
    let src = runtime_at(&src_dir);
    let mut config_value = serde_json::to_value(Config::default()).unwrap();
    config_value["api_token"] = json!("SECRET-API-TOKEN-123");
    config_value["database"]["mongodb"]["username"] = json!("SECRET-MONGO-USER-456");
    config_value["database"]["mongodb"]["password"] = json!("SECRET-MONGO-PASS-789");
    config_value["database"]["mongodb"]["hosts"] = json!(["10.20.30.40:27017"]);
    config_value["database"]["mongodb"]["sync"] = json!({
        "device_id": "SECRET-DEVICE-ID-111"
    });
    config_value["host"] = json!("127.0.0.1");
    std::fs::write(
        src_dir.join("config.json"),
        serde_json::to_string_pretty(&config_value).unwrap(),
    )
    .unwrap();
    std::fs::write(src_dir.join(".device_id"), "SECRET-FILE-DEVICE-222").unwrap();

    let bytes = src.export_archive().unwrap();
    let preview = preview_archive(&bytes).unwrap();
    assert!(!preview.secrets_included);
    let (_manifest, files) = archive_parts(&bytes);
    let all_text: String = files
        .values()
        .map(|data| String::from_utf8_lossy(data).into_owned())
        .collect::<Vec<_>>()
        .join("\n");
    for secret in [
        "SECRET-API-TOKEN-123",
        "SECRET-MONGO-USER-456",
        "SECRET-MONGO-PASS-789",
        "10.20.30.40",
        "SECRET-DEVICE-ID-111",
        "SECRET-FILE-DEVICE-222",
    ] {
        assert!(!all_text.contains(secret), "archive leaked secret {secret}");
    }
    let prefs: Value = serde_json::from_slice(&files["modules/preferences.json"]).unwrap();
    let keys: BTreeMap<String, ()> = prefs
        .as_object()
        .unwrap()
        .keys()
        .map(|key| (key.clone(), ()))
        .collect();
    assert_eq!(
        keys.keys().cloned().collect::<Vec<_>>(),
        vec!["activity_archive", "listener", "network", "save_interval_secs"]
    );
    assert!(prefs.get("api_token").is_none());
    assert!(prefs.get("database").is_none());
    assert!(prefs.get("sync").is_none());

    let dst = runtime_at(&dst_dir);
    let mut dst_config = serde_json::to_value(Config::default()).unwrap();
    dst_config["api_token"] = json!("KEEP-DST-TOKEN");
    std::fs::write(
        dst_dir.join("config.json"),
        serde_json::to_string_pretty(&dst_config).unwrap(),
    )
    .unwrap();
    let report = dst.restore_archive_bytes(&bytes).unwrap();
    assert_eq!(report.failed_count, 0, "{:?}", report.modules);
    let restored: Value =
        serde_json::from_str(&read_text(&dst_dir, "config.json")).unwrap();
    assert_eq!(restored["api_token"], json!("KEEP-DST-TOKEN"));
    assert_eq!(restored["listener"], json!("rawinput"));
}

#[test]
fn failed_module_is_reported_and_other_modules_still_restore() {
    let src_dir = config_test_dir("archive-fail-src");
    let dst_dir = config_test_dir("archive-fail-dst");
    let src = seed_fixture(&src_dir);
    let bytes = src.export_archive().unwrap();
    let dst = seed_fixture(&dst_dir);
    // A corrupt config.json makes the preferences module fail to apply while
    // the restore point can still be created from runtime/default data.
    std::fs::write(dst_dir.join("config.json"), b"{ not json").unwrap();

    let report = dst.restore_archive_bytes(&bytes).unwrap();
    assert_eq!(report.failed_count, 1, "{:?}", report.modules);
    let prefs = report
        .modules
        .iter()
        .find(|module| module.name == "preferences")
        .unwrap();
    assert_eq!(prefs.status, "failed");
    assert!(prefs.error.as_deref().unwrap().contains("config.json"));
    assert!(report.restore_point.is_some());
    assert!(report
        .modules
        .iter()
        .filter(|module| module.name != "preferences")
        .all(|module| module.status == "restored"));
    assert_eq!(read_text(&dst_dir, "config.json"), "{ not json");
}

#[test]
fn restore_points_keep_latest_three_and_include_legacy_snapshot() {
    let dir = config_test_dir("archive-points");
    let rt = runtime_at(&dir);
    for index in 0..4 {
        rt.create_restore_point(&format!("manual-{index}")).unwrap();
    }
    let points = rt.list_restore_points().unwrap();
    let archive_points: Vec<_> = points
        .iter()
        .filter(|point| point.kind == "archive")
        .collect();
    assert_eq!(archive_points.len(), RESTORE_POINTS_KEEP);
    assert!(archive_points.iter().all(|point| point.size_bytes > 0));
    assert!(archive_points
        .iter()
        .all(|point| point.created_at_ms > 0));
    let files: Vec<String> = std::fs::read_dir(dir.join("restore-points"))
        .unwrap()
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.ends_with(ARCHIVE_SUFFIX))
        .collect();
    assert_eq!(files.len(), RESTORE_POINTS_KEEP);

    std::fs::write(dir.join("todos.json.import-snapshot"), b"{}").unwrap();
    let points = rt.list_restore_points().unwrap();
    let legacy = points
        .iter()
        .find(|point| point.kind == "legacy-todo-snapshot")
        .expect("legacy snapshot is listed");
    assert_eq!(legacy.id, "legacy-todo-snapshot");
    assert_eq!(legacy.reason, "todo-import-snapshot");
    let error = rt.restore_restore_point("legacy-todo-snapshot").unwrap_err();
    assert!(error.contains("待办恢复入口"), "{error}");
    assert!(rt.restore_restore_point("../escape").is_err());
}

#[test]
fn destructive_operations_create_restore_points_and_wrong_archive_can_be_undone() {
    let dir = config_test_dir("archive-auto");
    let rt = seed_fixture(&dir);
    rt.create_restore_point("seed").unwrap();
    // The initial point above is only for establishing a clean baseline.
    let snapshot_text = rt.export().unwrap();
    let before_import = rt.list_restore_points().unwrap().len();
    rt.import(&snapshot_text, ImportMode::Overwrite).unwrap();
    let points = rt.list_restore_points().unwrap();
    assert_eq!(points.len(), before_import + 1);
    assert_eq!(points[0].reason, "stats-import");

    let yesterday = (Local::now() - chrono::Duration::days(1))
        .format("%Y-%m-%d")
        .to_string();
    let traffic = format_traffic_monitor_history(&[DailyTraffic {
        date: yesterday.clone(),
        up_bytes: 2048,
        down_bytes: 4096,
    }]);
    rt.import_traffic_monitor_history(&traffic).unwrap();
    let points = rt.list_restore_points().unwrap();
    assert_eq!(points[0].reason, "traffic-import");

    let mut cfg = rt.persisted_config().unwrap();
    cfg.database.sqlite.path = "other.sqlite".into();
    rt.save_persisted_config(&cfg).unwrap();
    let points = rt.list_restore_points().unwrap();
    assert_eq!(points[0].reason, "sync-target-switch");
    assert_eq!(rt.persisted_config().unwrap().database.sqlite.path, "other.sqlite");

    // Restore a wrong archive (different todo + stats) and undo it with the
    // automatic restore point created just before that restore.
    let wrong_dir = config_test_dir("archive-wrong");
    let wrong = seed_fixture(&wrong_dir);
    std::fs::write(
        wrong_dir.join("todos.json"),
        serde_json::to_string_pretty(&json!({
            "version": TODO_SCHEMA_VERSION,
            "items": [{
                "id": "wrong-1",
                "title": "错误的待办",
                "done": false,
                "created_at": "2026-12-01T10:00:00+08:00"
            }]
        }))
        .unwrap(),
    )
    .unwrap();
    let wrong_bytes = wrong.export_archive().unwrap();
    let current_snapshot = snapshot_parts(&rt);
    let current_todos = normalized_todos(&dir);
    let report = rt.restore_archive_bytes(&wrong_bytes).unwrap();
    assert_eq!(report.failed_count, 0, "{:?}", report.modules);
    assert_ne!(normalized_todos(&dir), current_todos);
    assert!(normalized_todos(&dir).contains("错误的待办"));
    let undo_id = report.restore_point.unwrap().id;
    let undo = rt.restore_restore_point(&undo_id).unwrap();
    assert_eq!(undo.failed_count, 0, "{:?}", undo.modules);
    assert_eq!(normalized_todos(&dir), current_todos);
    assert_eq!(snapshot_parts(&rt)["activity"], current_snapshot["activity"]);
    assert_eq!(snapshot_parts(&rt)["metadata"], current_snapshot["metadata"]);
}

#[test]
fn archive_snapshot_byte_scan_has_no_journal_or_device_files() {
    let dir = config_test_dir("archive-scan");
    let rt = seed_fixture(&dir);
    std::fs::write(dir.join(".device_id"), "dev-123").unwrap();
    std::fs::write(dir.join("sync_journal.json"), b"{\"secret\":true}").unwrap();
    let bytes = rt.export_archive().unwrap();
    let (_manifest, files) = archive_parts(&bytes);
    let names: HashSet<&str> = files.keys().map(String::as_str).collect();
    assert!(!names.contains(".device_id"));
    assert!(!names.contains("sync_journal.json"));
    assert!(!names.contains("todos.json.import-snapshot"));
    let archive_text = String::from_utf8_lossy(&bytes);
    assert!(!archive_text.contains("dev-123"));
    assert!(!archive_text.contains("sync_journal"));
}


#[test]
fn old_archive_without_task_sessions_keeps_local_sessions() {
    let src_dir = config_test_dir("archive-old-sessions-src");
    let dst_dir = config_test_dir("archive-old-sessions-dst");
    let src = seed_fixture(&src_dir);
    let bytes = src.export_archive().unwrap();
    let (mut manifest, mut files) = archive_parts(&bytes);
    assert!(manifest.modules.remove("task_sessions").is_some());
    files.remove("modules/task-sessions.json");
    manifest
        .files
        .retain(|file| file.path != "modules/task-sessions.json");
    let old_bytes = assemble_archive(&manifest, &files);

    let preview = preview_archive(&old_bytes).unwrap();
    assert!(preview.compatible, "{:?}", preview.blocked_reason);
    assert!(preview.missing_modules.contains(&"task_sessions".to_string()));
    let module = preview
        .modules
        .iter()
        .find(|module| module.name == "task_sessions")
        .unwrap();
    assert_eq!(module.status, "missing");

    let dst = runtime_at(&dst_dir);
    let now = Local::now().timestamp_millis();
    let local = dst
        .sessions
        .lock()
        .add_manual_session(
            &ManualTaskSessionInput {
                todo_id: "local-todo".into(),
                started_at_ms: now - 300_000,
                ended_at_ms: now - 120_000,
                note: Some("本机会话".into()),
            },
            now,
            &BTreeMap::new(),
        )
        .unwrap();
    let local_before =
        serde_json::to_value(dst.sessions.lock().export_archive().unwrap()).unwrap();
    let report = dst.restore_archive_bytes(&old_bytes).unwrap();
    assert_eq!(report.failed_count, 0, "{:?}", report.modules);
    assert_eq!(report.skipped_missing, vec!["task_sessions".to_string()]);
    assert!(!report
        .modules
        .iter()
        .any(|module| module.name == "task_sessions"));
    let local_after =
        serde_json::to_value(dst.sessions.lock().export_archive().unwrap()).unwrap();
    assert_eq!(local_after, local_before);
    let listed = dst.list_task_sessions(Some("local-todo")).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, local.id);
    assert_eq!(listed[0].note, "本机会话");
}

#[test]
fn newer_task_sessions_module_blocks_restore() {
    let src_dir = config_test_dir("archive-newer-sessions-src");
    let src = seed_fixture(&src_dir);
    let bytes = src.export_archive().unwrap();
    let (mut manifest, mut files) = archive_parts(&bytes);
    let data = files.get_mut("modules/task-sessions.json").unwrap();
    let mut value: Value = serde_json::from_slice(data).unwrap();
    value["version"] = json!(crate::sessions::SESSIONS_ARCHIVE_VERSION + 1);
    *data = serde_json::to_vec_pretty(&value).unwrap();
    let manifest_file = manifest
        .files
        .iter_mut()
        .find(|file| file.path == "modules/task-sessions.json")
        .unwrap();
    manifest_file.bytes = data.len() as u64;
    manifest_file.sha256 = sha256_hex(data);
    let newer = assemble_archive(&manifest, &files);
    let preview = preview_archive(&newer).unwrap();
    assert!(!preview.compatible);
    let module = preview
        .modules
        .iter()
        .find(|module| module.name == "task_sessions")
        .unwrap();
    assert_eq!(module.status, "newer");
    assert!(src.restore_archive_bytes(&newer).is_err());
}

#[test]
fn old_archive_without_foreground_segments_restores_aggregates_only() {
    let src_dir = config_test_dir("archive-old-segments-src");
    let dst_dir = config_test_dir("archive-old-segments-dst");
    let src = seed_fixture(&src_dir);
    let bytes = src.export_archive().unwrap();
    let (mut manifest, mut files) = archive_parts(&bytes);
    assert!(manifest.modules.remove("foreground_segments").is_some());
    files.remove("modules/foreground-segments.json");
    manifest
        .files
        .retain(|file| file.path != "modules/foreground-segments.json");
    let old_bytes = assemble_archive(&manifest, &files);

    let preview = preview_archive(&old_bytes).unwrap();
    assert!(preview.compatible, "{:?}", preview.blocked_reason);
    assert!(preview
        .missing_modules
        .contains(&"foreground_segments".to_string()));
    let module = preview
        .modules
        .iter()
        .find(|module| module.name == "foreground_segments")
        .unwrap();
    assert_eq!(module.status, "missing");

    let dst = runtime_at(&dst_dir);
    let stale_start = Local
        .with_ymd_and_hms(2026, 12, 1, 9, 0, 0)
        .single()
        .unwrap()
        .timestamp();
    dst.foreground
        .store()
        .replace_segments(&[SegmentBackupRow {
            date: "2026-12-01".into(),
            start_secs: stale_start,
            end_secs: stale_start + 30,
            app: "stale.exe".into(),
        }])
        .unwrap();
    let report = dst.restore_archive_bytes(&old_bytes).unwrap();
    assert_eq!(report.failed_count, 0, "{:?}", report.modules);
    assert_eq!(
        report.skipped_missing,
        vec!["foreground_segments".to_string()]
    );
    assert!(!report
        .modules
        .iter()
        .any(|module| module.name == "foreground_segments"));
    // Hourly restore clears stale segments for restored dates so aggregate-only
    // days never mix old precise segments into a timeline.
    assert!(dst
        .foreground
        .store()
        .segments_for_day("2026-12-01")
        .unwrap()
        .is_empty());
    assert_eq!(
        dst.foreground.snapshot_hourly().unwrap(),
        src.foreground.snapshot_hourly().unwrap()
    );
}

#[test]
fn newer_foreground_segments_module_blocks_restore() {
    let src_dir = config_test_dir("archive-newer-segments-src");
    let src = seed_fixture(&src_dir);
    let bytes = src.export_archive().unwrap();
    let (mut manifest, mut files) = archive_parts(&bytes);
    let data = files.get_mut("modules/foreground-segments.json").unwrap();
    let mut value: Value = serde_json::from_slice(data).unwrap();
    value["version"] = json!(2);
    *data = serde_json::to_vec_pretty(&value).unwrap();
    let manifest_file = manifest
        .files
        .iter_mut()
        .find(|file| file.path == "modules/foreground-segments.json")
        .unwrap();
    manifest_file.bytes = data.len() as u64;
    manifest_file.sha256 = sha256_hex(data);
    let newer = assemble_archive(&manifest, &files);
    let preview = preview_archive(&newer).unwrap();
    assert!(!preview.compatible);
    let module = preview
        .modules
        .iter()
        .find(|module| module.name == "foreground_segments")
        .unwrap();
    assert_eq!(module.status, "newer");
    assert!(src.restore_archive_bytes(&newer).is_err());
}

#[test]
fn archive_round_trips_network_budget_configuration() {
    let src_dir = config_test_dir("archive-budget-src");
    let dst_dir = config_test_dir("archive-budget-dst");
    let src = runtime_at(&src_dir);
    src.set_network_budget(true, 50 * 1024 * 1024 * 1024, 5, "upload", "current_rate")
        .unwrap();
    let bytes = src.export_archive().unwrap();

    let dst = runtime_at(&dst_dir);
    dst.set_network_budget(true, 1 * 1024 * 1024 * 1024, 1, "total", "off")
        .unwrap();
    let report = dst.restore_archive_bytes(&bytes).unwrap();
    assert_eq!(report.failed_count, 0, "{:?}", report.modules);
    let budget = dst.network.budget_settings();
    assert!(budget.enabled);
    assert_eq!(budget.limit_bytes, 50 * 1024 * 1024 * 1024);
    assert_eq!(budget.cycle_start_day, 5);
    assert_eq!(budget.basis.as_str(), "upload");
    assert_eq!(budget.forecast_mode.as_str(), "current_rate");
    let report = dst.network_report("2000-01-01", "2000-12-31").unwrap();
    assert_eq!(report["budget"]["limit_bytes"], 50 * 1024u64 * 1024 * 1024);
    assert_eq!(report["budget"]["basis"], "upload");
}
