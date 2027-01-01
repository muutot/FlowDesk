use super::protocol::{handle_line_at, run_stdio_io};
use super::snapshot::{load_json_module, JsonParseFailure};
use super::tools::{self, ToolClock};
use super::{MAX_RANGE_DAYS, MAX_RESPONSE_BYTES};
use crate::analytics::{ActivityStore, Bucket};
use crate::meeting::MEETING_SCHEMA_VERSION;
use crate::sessions::SessionStore;
use crate::todo::TODO_SCHEMA_VERSION;
use chrono::{Datelike, Local, NaiveDate, TimeZone};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "flowdesk-mcp-{}-{}-{}",
            tag,
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn parse_date(text: &str) -> NaiveDate {
    NaiveDate::parse_from_str(text, "%Y-%m-%d").unwrap()
}

fn day_start(date: &str) -> i64 {
    crate::timeline::day_bounds_secs(date).unwrap().0
}

fn local_ms(date: &str, hour: u32, minute: u32) -> i64 {
    let day = parse_date(date);
    Local
        .with_ymd_and_hms(day.year(), day.month(), day.day(), hour, minute, 0)
        .single()
        .unwrap()
        .timestamp_millis()
}

fn clock_at(date: &str) -> ToolClock {
    ToolClock {
        today: parse_date(date),
        now_ms: local_ms(date, 12, 0),
    }
}

fn write_activity_fixture(db_dir: &Path) {
    let path = db_dir.join("activity.sqlite");
    let mut store = ActivityStore::open(&path).unwrap();
    let mut rows: BTreeMap<(i64, Arc<str>), Bucket> = BTreeMap::new();
    let mut add = |date: &str,
                   minute_of_day: i64,
                   app: &str,
                   keys: u64,
                   clicks: u64,
                   scrolls: u64,
                   active_mask: u64| {
        let minute = day_start(date) + minute_of_day;
        let app_arc: Arc<str> = Arc::from(app);
        rows.insert(
            (minute, app_arc),
            Bucket {
                minute,
                date: date.to_string(),
                app: app.to_string(),
                keys,
                clicks,
                scrolls,
                active_mask,
            },
        );
    };
    add("2026-12-30", 9 * 3600, "Code.exe", 60, 3, 1, 0b1111);
    add("2026-12-30", 9 * 3600 + 60, "Code.exe", 30, 2, 0, 0b11);
    add("2026-12-30", 9 * 3600, "Browser.exe", 10, 1, 5, 0b0011);
    add(
        "2026-12-30",
        10 * 3600,
        "HiddenApp.EXE",
        999,
        99,
        9,
        0xFF,
    );
    add("2026-12-29", 9 * 3600, "Code.exe", 50, 2, 0, 0b11);
    add(
        "2026-12-27",
        11 * 3600,
        "HiddenApp.EXE",
        1000,
        100,
        10,
        0xFFF,
    );
    add("2026-12-01", 12 * 3600, "OldApp.exe", 7, 1, 0, 0b1);
    store.flush(&rows).unwrap();
    let old_minute = day_start("2026-12-01") + 12 * 3600;
    let cutoff_utc_day = crate::activity_archive::utc_day(old_minute) + 1;
    let outcome = store.archive_one_day(cutoff_utc_day).unwrap().unwrap();
    assert_eq!(outcome.rows, 1);
}

fn write_foreground_fixture(db_dir: &Path) {
    let path = db_dir.join("foreground.sqlite");
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        "CREATE TABLE daily_usage (
            local_date TEXT NOT NULL,
            process_name TEXT NOT NULL,
            seconds INTEGER NOT NULL,
            category TEXT NOT NULL,
            PRIMARY KEY(local_date, process_name)
         ) WITHOUT ROWID;
         CREATE TABLE hourly_usage (
            local_date TEXT NOT NULL,
            local_hour INTEGER NOT NULL,
            process_name TEXT NOT NULL,
            seconds INTEGER NOT NULL,
            PRIMARY KEY(local_date, local_hour, process_name)
         ) WITHOUT ROWID;
         CREATE TABLE foreground_segments (
            local_date TEXT NOT NULL,
            start_secs INTEGER NOT NULL,
            end_secs INTEGER NOT NULL,
            process_name TEXT NOT NULL,
            PRIMARY KEY(local_date, start_secs, process_name)
         ) WITHOUT ROWID;
         CREATE TABLE custom_categories (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            color TEXT NOT NULL,
            sort_order INTEGER NOT NULL DEFAULT 0
         );
         CREATE TABLE app_category (
            process_name TEXT PRIMARY KEY,
            category_id TEXT NOT NULL
         );",
    )
    .unwrap();
    for (date, app, seconds, category) in [
        ("2026-12-30", "Code.exe", 300, "code"),
        ("2026-12-30", "Browser.exe", 180, "browse"),
        ("2026-12-30", "HiddenApp.EXE", 999, "other"),
        ("2026-12-29", "Code.exe", 120, "code"),
        ("2026-12-27", "HiddenApp.EXE", 120, "other"),
    ] {
        conn.execute(
            "INSERT INTO daily_usage(local_date, process_name, seconds, category)
             VALUES(?1, ?2, ?3, ?4)",
            params![date, app, seconds, category],
        )
        .unwrap();
    }
    for (date, hour, app, seconds) in [
        ("2026-12-30", 9, "Code.exe", 300),
        ("2026-12-30", 10, "Browser.exe", 180),
        ("2026-12-30", 10, "HiddenApp.EXE", 999),
        ("2026-12-29", 9, "Code.exe", 120),
    ] {
        conn.execute(
            "INSERT INTO hourly_usage(local_date, local_hour, process_name, seconds)
             VALUES(?1, ?2, ?3, ?4)",
            params![date, hour, app, seconds],
        )
        .unwrap();
    }
    let start = day_start("2026-12-30");
    for (offset, length, app) in [
        (9 * 3600, 300, "Code.exe"),
        (10 * 3600, 180, "Browser.exe"),
        (10 * 3600 + 180, 999, "HiddenApp.EXE"),
    ] {
        conn.execute(
            "INSERT INTO foreground_segments(local_date, start_secs, end_secs, process_name)
             VALUES('2026-12-30', ?1, ?2, ?3)",
            params![start + offset, start + offset + length, app],
        )
        .unwrap();
    }
    conn.execute(
        "INSERT INTO custom_categories(id, name, color, sort_order)
         VALUES('research', '调研', '#123456', 10)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO app_category(process_name, category_id) VALUES('Browser.exe', 'research')",
        [],
    )
    .unwrap();
}

fn write_network_fixture(db_dir: &Path) {
    let path = db_dir.join("network.sqlite");
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        "CREATE TABLE daily_traffic (
            date TEXT PRIMARY KEY,
            up_bytes INTEGER NOT NULL DEFAULT 0,
            down_bytes INTEGER NOT NULL DEFAULT 0,
            updated_at INTEGER NOT NULL DEFAULT 0
         ) WITHOUT ROWID;",
    )
    .unwrap();
    for (date, up, down) in [
        ("2026-12-29", 200i64, 800i64),
        ("2026-12-30", 1000, 5000),
    ] {
        conn.execute(
            "INSERT INTO daily_traffic(date, up_bytes, down_bytes, updated_at)
             VALUES(?1, ?2, ?3, 0)",
            params![date, up, down],
        )
        .unwrap();
    }
}

fn write_sessions_fixture(db_dir: &Path) {
    let path = db_dir.join("sessions.sqlite");
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        "CREATE TABLE task_sessions(
            id TEXT PRIMARY KEY,
            todo_id TEXT NOT NULL,
            status TEXT NOT NULL,
            source TEXT NOT NULL,
            started_at_ms INTEGER NOT NULL,
            ended_at_ms INTEGER,
            note TEXT NOT NULL DEFAULT '',
            idle_threshold_seconds INTEGER NOT NULL,
            idle_generated INTEGER NOT NULL DEFAULT 0,
            created_at_ms INTEGER NOT NULL,
            updated_at_ms INTEGER NOT NULL,
            active_slot INTEGER UNIQUE
         );
         CREATE INDEX task_sessions_todo ON task_sessions(todo_id);
         CREATE TABLE task_session_segments(
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            session_id TEXT NOT NULL REFERENCES task_sessions(id) ON DELETE CASCADE,
            start_ms INTEGER NOT NULL,
            end_ms INTEGER,
            CHECK(end_ms IS NULL OR end_ms >= start_ms)
         );
         CREATE INDEX task_session_segments_session ON task_session_segments(session_id);
         CREATE TABLE task_session_idle_segments(
            id TEXT PRIMARY KEY,
            session_id TEXT NOT NULL REFERENCES task_sessions(id) ON DELETE CASCADE,
            start_ms INTEGER NOT NULL,
            end_ms INTEGER NOT NULL,
            seconds INTEGER NOT NULL,
            status TEXT NOT NULL,
            resolved_at_ms INTEGER,
            UNIQUE(session_id, start_ms, end_ms)
         );
         CREATE INDEX task_session_idle_session ON task_session_idle_segments(session_id);
         CREATE TABLE task_session_settings(
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
         );
         INSERT INTO task_session_settings(key, value) VALUES('idle_threshold_seconds', '300');",
    )
    .unwrap();
    let start = local_ms("2026-12-30", 9, 0);
    let end = start + 600_000;
    conn.execute(
        "INSERT INTO task_sessions(id, todo_id, status, source, started_at_ms, ended_at_ms,
            note, idle_threshold_seconds, idle_generated, created_at_ms, updated_at_ms, active_slot)
         VALUES('sess-1', 't-actual', 'completed', 'timer', ?1, ?2,
            'PRIVATE_NOTE_XYZ', 300, 0, ?1, ?2, NULL)",
        params![start, end],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO task_session_segments(session_id, start_ms, end_ms)
         VALUES('sess-1', ?1, ?2)",
        params![start, end],
    )
    .unwrap();
}

fn todo_item(id: &str, title: &str, extra: Value) -> Value {
    let mut item = json!({
        "id": id,
        "title": title,
        "notes": "PRIVATE_NOTE_XYZ",
        "done": false,
        "archived": false,
        "created_at": "2026-12-01T08:00:00+08:00",
        "priority": 0,
        "tags": ["PRIVATE_TAG_XYZ"],
        "progress": [],
    });
    let object = item.as_object_mut().unwrap();
    if let Value::Object(extra) = extra {
        for (key, value) in extra {
            object.insert(key, value);
        }
    }
    item
}

fn write_json_fixtures(root: &Path) {
    let todos = json!({
        "version": TODO_SCHEMA_VERSION,
        "items": [
            todo_item("t-done-week", "PRIVATE_TITLE_XYZ done", json!({
                "done": true,
                "done_at": "2026-12-30T10:00:00+08:00",
                "priority": 2
            })),
            todo_item("t-overdue", "PRIVATE_TITLE_XYZ overdue", json!({
                "due_date": "2026-12-25"
            })),
            todo_item("t-actual", "PRIVATE_TITLE_XYZ actual", json!({
                "due_date": "2026-12-31",
                "duration_minutes": 60
            })),
            todo_item("t-planned", "PRIVATE_TITLE_XYZ planned", json!({
                "due_date": "2027-01-01",
                "planned_date": "2027-01-01",
                "duration_minutes": 45
            })),
            todo_item("t-stale", "PRIVATE_TITLE_XYZ stale", json!({
                "due_date": "2027-01-10",
                "priority": 1,
                "progress": [{"at": "2026-12-01T09:00:00+08:00", "text": "PRIVATE_PROGRESS_XYZ"}]
            })),
            todo_item("t-inbox", "PRIVATE_TITLE_XYZ inbox", json!({})),
            todo_item("t-next", "PRIVATE_TITLE_XYZ next", json!({
                "due_date": "2027-01-15",
                "priority": 3
            })),
            todo_item("t-parent", "PRIVATE_TITLE_XYZ parent", json!({
                "due_date": "2027-01-20",
                "progress": [{"at": "2026-12-01T09:00:00+08:00", "text": "PRIVATE_PROGRESS_XYZ"}]
            })),
            todo_item("t-child", "PRIVATE_TITLE_XYZ child", json!({
                "parent_id": "t-parent",
                "progress": [{"at": "2026-12-02T09:00:00+08:00", "text": "PRIVATE_PROGRESS_XYZ"}]
            })),
            todo_item("t-archived", "PRIVATE_TITLE_XYZ archived", json!({
                "done": true,
                "archived": true,
                "done_at": "2026-12-22T10:00:00+08:00"
            })),
        ]
    });
    fs::write(
        root.join("todos.json"),
        serde_json::to_string_pretty(&todos).unwrap(),
    )
    .unwrap();
    let meetings = json!({
        "version": MEETING_SCHEMA_VERSION,
        "items": [
            {
                "id": "m-one",
                "title": "PRIVATE_MEETING_XYZ one",
                "date": "2026-12-30",
                "start_time": "10:00",
                "duration_minutes": 30,
                "repeat": "none",
                "repeat_interval": 1,
                "repeat_weekdays": [],
                "occurrences": {},
                "created_at": "2026-12-01T08:00:00+08:00",
                "updated_at": "2026-12-01T08:00:00+08:00"
            },
            {
                "id": "m-weekly",
                "title": "PRIVATE_MEETING_XYZ weekly",
                "date": "2026-12-28",
                "start_time": "15:00",
                "duration_minutes": 20,
                "repeat": "weekly",
                "repeat_interval": 1,
                "repeat_weekdays": [1, 3, 5],
                "occurrences": {},
                "created_at": "2026-12-01T08:00:00+08:00",
                "updated_at": "2026-12-01T08:00:00+08:00"
            }
        ]
    });
    fs::write(
        root.join("meetings.json"),
        serde_json::to_string_pretty(&meetings).unwrap(),
    )
    .unwrap();
    fs::write(
        root.join("privacy-settings.json"),
        r#"{"ignored_apps":["hiddenapp.exe"]}"#,
    )
    .unwrap();
    fs::write(
        root.join("config.json"),
        r#"{"api_token":"SECRET_TOKEN_XYZ","listener":"rawinput"}"#,
    )
    .unwrap();
    fs::write(
        root.join("network-settings.json"),
        r#"{"mode":"specific","adapter":"SECRET_ADAPTER_XYZ"}"#,
    )
    .unwrap();
}

fn write_fixture(root: &Path) {
    let db_dir = root.join("db");
    fs::create_dir_all(&db_dir).unwrap();
    write_activity_fixture(&db_dir);
    write_foreground_fixture(&db_dir);
    write_network_fixture(&db_dir);
    write_sessions_fixture(&db_dir);
    write_json_fixtures(root);
}


fn tool_ok(name: &str, args: Value, root: &Path, clock: ToolClock) -> Value {
    tools::call_tool(name, &args, root, clock).unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn tool_err(name: &str, args: Value, root: &Path, clock: ToolClock) -> super::McpError {
    tools::call_tool(name, &args, root, clock).expect_err("expected tool error")
}

fn rpc(root: &Path, clock: ToolClock, message: Value) -> Value {
    let line = serde_json::to_string(&message).unwrap();
    let response = handle_line_at(&line, root, clock).expect("expected a response");
    serde_json::from_str(&response).unwrap()
}

fn hour_entry(
    hour: usize,
    foreground_seconds: Value,
    input_active_seconds: Value,
    keys: Value,
    clicks: Value,
    scrolls: Value,
) -> Value {
    json!({
        "hour": hour,
        "foreground_seconds": foreground_seconds,
        "input_active_seconds": input_active_seconds,
        "keys": keys,
        "clicks": clicks,
        "scrolls": scrolls,
    })
}

fn golden_hours(foreground: [(usize, u64); 2], input: [(usize, (u64, u64, u64, u64)); 1]) -> Vec<Value> {
    (0..24)
        .map(|hour| {
            let fg = foreground
                .iter()
                .find(|(h, _)| *h == hour)
                .map(|(_, seconds)| *seconds)
                .unwrap_or(0);
            let (active, keys, clicks, scrolls) = input
                .iter()
                .find(|(h, _)| *h == hour)
                .map(|(_, values)| *values)
                .unwrap_or((0, 0, 0, 0));
            hour_entry(
                hour,
                json!(fg),
                json!(active),
                json!(keys),
                json!(clicks),
                json!(scrolls),
            )
        })
        .collect()
}

#[test]
fn golden_day_summary() {
    let temp = TempDir::new("golden-day");
    write_fixture(temp.path());
    let clock = clock_at("2027-01-02");
    let actual = tool_ok("get_day_summary", json!({"date": "2026-12-30"}), temp.path(), clock);
    let expected = json!({
        "date": "2026-12-30",
        "status": "ok",
        "no_data": false,
        "unknown_seconds": 0,
        "input": {
            "status": "ok",
            "keys": 100,
            "clicks": 6,
            "scrolls": 6,
            "active_seconds": 6,
            "unknown_seconds": 0,
        },
        "foreground": {
            "status": "ok",
            "seconds": 480,
            "unknown_seconds": 0,
            "top_n": 5,
            "app_total_count": 2,
            "apps_truncated": false,
            "apps": [
                {"app": "Code.exe", "category": "code", "category_name": "开发", "seconds": 300},
                {"app": "Browser.exe", "category": "research", "category_name": "调研", "seconds": 180},
            ],
            "categories": [
                {"id": "code", "name": "开发", "seconds": 300},
                {"id": "research", "name": "调研", "seconds": 180},
            ],
        },
        "network": {"status": "ok", "up_bytes": 1000, "down_bytes": 5000, "unknown_seconds": 0},
        "todos": {"status": "ok", "planned_count": 0, "completed_count": 1},
        "meetings": {"status": "ok", "count": 2},
    });
    assert_eq!(actual, expected);
}

#[test]
fn golden_timeline_summary_segments_and_hourly_only() {
    let temp = TempDir::new("golden-timeline");
    write_fixture(temp.path());
    let clock = clock_at("2027-01-02");
    let actual = tool_ok("get_timeline_summary", json!({"date": "2026-12-30"}), temp.path(), clock);
    let expected = json!({
        "date": "2026-12-30",
        "status": "ok",
        "no_data": false,
        "unknown_seconds": 0,
        "granularity": "segments",
        "aggregate_only": false,
        "window_titles_included": false,
        "input": {
            "status": "ok",
            "keys": 100,
            "clicks": 6,
            "scrolls": 6,
            "active_seconds": 6,
            "unknown_seconds": 0,
        },
        "foreground": {
            "status": "ok",
            "seconds": 480,
            "unknown_seconds": 0,
            "top_n": 10,
            "app_total_count": 2,
            "apps_truncated": false,
            "apps": [
                {
                    "app": "Code.exe",
                    "category": "code",
                    "category_name": "开发",
                    "foreground_seconds": 300,
                    "active_seconds": 6,
                    "keys": 90,
                    "clicks": 5,
                    "scrolls": 1,
                },
                {
                    "app": "Browser.exe",
                    "category": "research",
                    "category_name": "调研",
                    "foreground_seconds": 180,
                    "active_seconds": 2,
                    "keys": 10,
                    "clicks": 1,
                    "scrolls": 5,
                },
            ],
            "categories": [
                {"id": "code", "name": "开发", "seconds": 300},
                {"id": "research", "name": "调研", "seconds": 180},
            ],
        },
        "hours": golden_hours([(9, 300), (10, 180)], [(9, (6, 100, 6, 6))]),
    });
    assert_eq!(actual, expected);

    // 2026-12-29 only has hourly aggregates and no precise segments.
    let hourly = tool_ok("get_timeline_summary", json!({"date": "2026-12-29"}), temp.path(), clock);
    assert_eq!(hourly["granularity"], "hourly");
    assert_eq!(hourly["aggregate_only"], true);
    assert_eq!(hourly["foreground"]["seconds"], 120);
    assert_eq!(hourly["input"]["keys"], 50);
    assert_eq!(hourly["input"]["clicks"], 2);
    assert_eq!(hourly["input"]["active_seconds"], 2);
    assert_eq!(hourly["hours"][9]["foreground_seconds"], 120);
    assert_eq!(hourly["hours"][9]["keys"], 50);
    assert_eq!(hourly["foreground"]["apps"][0]["app"], "Code.exe");
    assert_eq!(hourly["foreground"]["apps"][0]["active_seconds"], 2);
}

#[test]
fn golden_range_summary_comparison_and_partial_coverage() {
    let temp = TempDir::new("golden-range");
    write_fixture(temp.path());
    let clock = clock_at("2027-01-02");

    let single = tool_ok(
        "get_range_summary",
        json!({"start": "2026-12-30", "end": "2026-12-30"}),
        temp.path(),
        clock,
    );
    let expected_single = json!({
        "start": "2026-12-30",
        "end": "2026-12-30",
        "days": 1,
        "status": "ok",
        "no_data": false,
        "unknown_seconds": 0,
        "coverage": {
            "expected_seconds": 86400,
            "activity": {"status": "ok", "covered_days": 1, "unknown_seconds": 0, "missing_dates": []},
            "foreground": {"status": "ok", "covered_days": 1, "unknown_seconds": 0, "missing_dates": []},
            "network": {"status": "ok", "covered_days": 1, "unknown_seconds": 0, "missing_dates": []},
        },
        "input": {
            "status": "ok",
            "keys": 100,
            "clicks": 6,
            "scrolls": 6,
            "active_seconds": 6,
            "unknown_seconds": 0,
        },
        "foreground": {
            "status": "ok",
            "seconds": 480,
            "top_n": 5,
            "app_total_count": 2,
            "apps_truncated": false,
            "apps": [
                {"app": "Code.exe", "category": "code", "category_name": "开发", "seconds": 300},
                {"app": "Browser.exe", "category": "research", "category_name": "调研", "seconds": 180},
            ],
            "categories": [
                {"id": "code", "name": "开发", "seconds": 300},
                {"id": "research", "name": "调研", "seconds": 180},
            ],
            "covered_days": 1,
            "unknown_seconds": 0,
        },
        "network": {"status": "ok", "up_bytes": 1000, "down_bytes": 5000, "covered_days": 1, "unknown_seconds": 0},
        "comparison": {
            "available": true,
            "reason": null,
            "previous_start": "2026-12-29",
            "previous_end": "2026-12-29",
            "previous": {
                "status": "ok",
                "keys": 50,
                "clicks": 2,
                "scrolls": 0,
                "active_seconds": 2,
                "foreground_seconds": 120,
                "network_up_bytes": 200,
                "network_down_bytes": 800,
            },
            "input": {
                "keys_delta": 50,
                "clicks_delta": 4,
                "scrolls_delta": 6,
                "active_seconds_delta": 4,
            },
            "foreground": {"seconds_delta": 360},
            "network": {"up_bytes_delta": 800, "down_bytes_delta": 4200},
        },
    });
    assert_eq!(single, expected_single);

    let two_days = tool_ok(
        "get_range_summary",
        json!({"start": "2026-12-29", "end": "2026-12-30"}),
        temp.path(),
        clock,
    );
    assert_eq!(two_days["days"], 2);
    assert_eq!(two_days["status"], "ok");
    assert_eq!(two_days["input"]["keys"], 150);
    assert_eq!(two_days["input"]["clicks"], 8);
    assert_eq!(two_days["input"]["scrolls"], 6);
    assert_eq!(two_days["input"]["active_seconds"], 8);
    assert_eq!(two_days["foreground"]["seconds"], 600);
    assert_eq!(two_days["foreground"]["apps"][0]["seconds"], 420);
    assert_eq!(two_days["foreground"]["apps"][1]["seconds"], 180);
    assert_eq!(two_days["network"]["up_bytes"], 1200);
    assert_eq!(two_days["network"]["down_bytes"], 5800);
    assert_eq!(two_days["coverage"]["expected_seconds"], 172800);
    // The previous two days only contain an ignored app on 12-27.
    assert_eq!(two_days["comparison"]["available"], false);
    assert_eq!(two_days["comparison"]["reason"], "no_data");
    assert_eq!(two_days["comparison"]["previous"]["status"], "no_data");
    assert_eq!(two_days["comparison"]["previous"]["keys"], Value::Null);
    assert_eq!(two_days["comparison"]["input"], Value::Null);

    let partial = tool_ok(
        "get_range_summary",
        json!({"start": "2026-12-25", "end": "2026-12-30"}),
        temp.path(),
        clock,
    );
    assert_eq!(partial["status"], "partial");
    assert_eq!(partial["no_data"], false);
    assert_eq!(partial["unknown_seconds"], 4 * 86400);
    assert_eq!(partial["coverage"]["activity"]["covered_days"], 2);
    assert_eq!(partial["coverage"]["activity"]["unknown_seconds"], 4 * 86400);
    assert_eq!(
        partial["coverage"]["activity"]["missing_dates"],
        json!([{"start": "2026-12-25", "end": "2026-12-28"}])
    );
    assert_eq!(
        partial["coverage"]["foreground"]["missing_dates"],
        json!([{"start": "2026-12-25", "end": "2026-12-28"}])
    );
    assert_eq!(partial["input"]["status"], "partial");
    assert_eq!(partial["input"]["keys"], 150);
    assert_eq!(partial["comparison"]["available"], false);
    assert_eq!(partial["comparison"]["reason"], "no_data");
}

#[test]
fn golden_todo_review_context() {
    let temp = TempDir::new("golden-todo");
    write_fixture(temp.path());
    let clock = clock_at("2027-01-02");
    let actual = tool_ok(
        "get_todo_review_context",
        json!({"date": "2026-12-30"}),
        temp.path(),
        clock,
    );
    let by_day = json!([
        {"date": "2026-12-28", "minutes": 0, "count": 0, "actual_minutes": 0, "estimate_minutes": 0},
        {"date": "2026-12-29", "minutes": 0, "count": 0, "actual_minutes": 0, "estimate_minutes": 0},
        {"date": "2026-12-30", "minutes": 10, "count": 1, "actual_minutes": 10, "estimate_minutes": 0},
        {"date": "2026-12-31", "minutes": 0, "count": 0, "actual_minutes": 0, "estimate_minutes": 0},
        {"date": "2027-01-01", "minutes": 45, "count": 1, "actual_minutes": 0, "estimate_minutes": 45},
        {"date": "2027-01-02", "minutes": 0, "count": 0, "actual_minutes": 0, "estimate_minutes": 0},
        {"date": "2027-01-03", "minutes": 0, "count": 0, "actual_minutes": 0, "estimate_minutes": 0},
    ]);
    let expected = json!({
        "reference_date": "2026-12-30",
        "week_start": "2026-12-28",
        "week_end": "2027-01-03",
        "status": "ok",
        "no_data": false,
        "todos": {
            "status": "ok",
            "total_count": 10,
            "active_count": 8,
            "archived_count": 1,
            "completed_count": 1,
            "overdue_count": 1,
            "inbox_count": 1,
            "stale_count": 2,
            "next_week_count": 1,
            "planned_count": 1,
        },
        "load": {
            "status": "ok",
            "actual_available": true,
            "sessions_status": "ok",
            "total_minutes": 55,
            "task_count": 2,
            "by_day": by_day,
        },
        "titles_included": false,
        "notes_included": false,
    });
    assert_eq!(actual, expected);
}

#[test]
fn golden_data_inventory() {
    let temp = TempDir::new("golden-inventory");
    write_fixture(temp.path());
    let clock = clock_at("2027-01-02");
    let actual = tool_ok("get_data_inventory", json!({}), temp.path(), clock);
    let expected = json!({
        "today": "2027-01-02",
        "status": "ok",
        "no_data": false,
        "stale": true,
        "stale_days": 3,
        "latest_data_date": "2026-12-30",
        "available_dates": [
            {"start": "2026-12-01", "end": "2026-12-01"},
            {"start": "2026-12-29", "end": "2026-12-30"},
        ],
        "modules": {
            "activity": {"status": "ok", "day_count": 3, "first_date": "2026-12-01", "last_date": "2026-12-30"},
            "foreground": {"status": "ok", "day_count": 2, "first_date": "2026-12-29", "last_date": "2026-12-30"},
            "network": {"status": "ok", "day_count": 2, "first_date": "2026-12-29", "last_date": "2026-12-30"},
            "sessions": {"status": "ok", "session_count": 1},
            "todos": {"status": "ok", "item_count": 10, "active_count": 8, "archived_count": 1, "file_version": 11, "supported_version": 11},
            "meetings": {"status": "ok", "item_count": 2, "file_version": 4, "supported_version": 4},
        },
        "schemas": {
            "sqlite_max_user_version": 1,
            "activity": {"status": "ok", "user_version": 0},
            "foreground": {"status": "ok", "user_version": 0},
            "network": {"status": "ok", "user_version": 0},
            "sessions": {"status": "ok", "user_version": 0},
            "todos": {"status": "ok", "format": "json", "file_version": 11, "supported_version": 11},
            "meetings": {"status": "ok", "format": "json", "file_version": 4, "supported_version": 4},
        },
        "gaps": {
            "span": {"start": "2026-12-01", "end": "2026-12-30", "days": 30},
            "missing_dates": {
                "activity": [{"start": "2026-12-02", "end": "2026-12-28"}],
                "foreground": [{"start": "2026-12-01", "end": "2026-12-28"}],
                "network": [{"start": "2026-12-01", "end": "2026-12-28"}],
            },
            "aggregate_only_dates": [{"start": "2026-12-29", "end": "2026-12-29"}],
            "causes": {
                "pause": "not_recorded_separately",
                "ignored_apps_count": 1,
                "activity_archive": {"archived_days": 1, "min_date": "2026-12-01", "max_date": "2026-12-01"},
                "foreground_segments": {"days_with_segments": 1, "aggregate_only_days": 1},
                "notes": [
                    "暂停或关机时段不会被单独记录；缺少采集记录的日期以缺失区间和 unknown_seconds 表示。",
                    "被忽略应用的记录已从所有工具输出和统计中排除。",
                    "活动归档中的 UTC 日期与原始分钟记录一起参与统计。",
                ],
            },
        },
        "privacy": {
            "read_only": true,
            "listens_on_ports": false,
            "uses_webview": false,
            "accesses_network": false,
            "flowdesk_network_access": false,
            "mcp_client_may_share_with_model_provider": true,
            "titles_included": false,
            "ignored_apps_count": 1,
            "privacy_note": "FlowDesk 自身不联网，但 MCP 客户端可能把工具结果发给模型提供方。",
        },
    });
    assert_eq!(actual, expected);
}

#[test]
fn fail_closed_missing_or_partial_data_returns_unknown_and_null() {
    let temp = TempDir::new("fail-closed-day");
    write_fixture(temp.path());
    let clock = clock_at("2027-01-02");

    // Archived activity day with no foreground/network data.
    let archived = tool_ok("get_day_summary", json!({"date": "2026-12-01"}), temp.path(), clock);
    assert_eq!(archived["status"], "partial");
    assert_eq!(archived["no_data"], false);
    assert_eq!(archived["unknown_seconds"], 0);
    assert_eq!(archived["input"]["status"], "ok");
    assert_eq!(archived["input"]["keys"], 7);
    assert_eq!(archived["input"]["active_seconds"], 1);
    assert_eq!(archived["foreground"]["status"], "no_data");
    assert_eq!(archived["foreground"]["seconds"], Value::Null);
    assert_eq!(archived["foreground"]["unknown_seconds"], 86400);
    assert_eq!(archived["foreground"]["apps"], json!([]));
    assert_eq!(archived["network"]["status"], "no_data");
    assert_eq!(archived["network"]["up_bytes"], Value::Null);
    assert_eq!(archived["network"]["down_bytes"], Value::Null);
    assert_eq!(archived["network"]["unknown_seconds"], 86400);

    // No capture rows at all: zero is never reported as a conclusion.
    let empty_day = tool_ok("get_day_summary", json!({"date": "2026-12-15"}), temp.path(), clock);
    assert_eq!(empty_day["status"], "no_data");
    assert_eq!(empty_day["no_data"], true);
    assert_eq!(empty_day["unknown_seconds"], 86400);
    assert_eq!(empty_day["input"]["status"], "no_data");
    assert_eq!(empty_day["input"]["keys"], Value::Null);
    assert_eq!(empty_day["input"]["clicks"], Value::Null);
    assert_eq!(empty_day["input"]["scrolls"], Value::Null);
    assert_eq!(empty_day["input"]["active_seconds"], Value::Null);
    assert_eq!(empty_day["input"]["unknown_seconds"], 86400);
    assert_eq!(empty_day["foreground"]["status"], "no_data");
    assert_eq!(empty_day["foreground"]["seconds"], Value::Null);
    assert_eq!(empty_day["foreground"]["apps"], json!([]));
    assert_eq!(empty_day["network"]["status"], "no_data");
    assert_eq!(empty_day["network"]["up_bytes"], Value::Null);
    assert_eq!(empty_day["network"]["unknown_seconds"], 86400);

    // Empty existing data root: every module is absent.
    let empty_root = TempDir::new("empty-root");
    let empty = tool_ok("get_day_summary", json!({"date": "2026-12-30"}), empty_root.path(), clock);
    assert_eq!(empty["status"], "no_data");
    assert_eq!(empty["todos"]["status"], "no_data");
    assert_eq!(empty["todos"]["planned_count"], Value::Null);
    assert_eq!(empty["todos"]["completed_count"], Value::Null);
    assert_eq!(empty["meetings"]["status"], "no_data");
    assert_eq!(empty["meetings"]["count"], Value::Null);
    let inventory = tool_ok("get_data_inventory", json!({}), empty_root.path(), clock);
    assert_eq!(inventory["status"], "no_data");
    assert_eq!(inventory["no_data"], true);
    assert_eq!(inventory["stale"], true);
    assert_eq!(inventory["stale_days"], Value::Null);
    assert_eq!(inventory["latest_data_date"], Value::Null);
    assert_eq!(inventory["available_dates"], json!([]));
    assert_eq!(inventory["modules"]["activity"]["status"], "missing");
    assert_eq!(inventory["modules"]["todos"]["status"], "missing");
}

#[test]
fn ignored_apps_and_sensitive_fields_never_appear_in_outputs() {
    let temp = TempDir::new("privacy-outputs");
    write_fixture(temp.path());
    let clock = clock_at("2027-01-02");
    let calls = [
        ("get_day_summary", json!({"date": "2026-12-30"})),
        ("get_timeline_summary", json!({"date": "2026-12-30"})),
        ("get_range_summary", json!({"start": "2026-12-29", "end": "2026-12-30"})),
        ("get_todo_review_context", json!({"date": "2026-12-30"})),
        ("get_data_inventory", json!({})),
    ];
    let root_text = temp.path().to_string_lossy().to_lowercase();
    for (name, args) in calls {
        let output = serde_json::to_string(&tool_ok(name, args, temp.path(), clock)).unwrap();
        let lower = output.to_lowercase();
        assert!(!lower.contains("hiddenapp"), "{name} leaked ignored app: {output}");
        for forbidden in [
            "private_title_xyz",
            "private_note_xyz",
            "private_progress_xyz",
            "private_tag_xyz",
            "private_meeting_xyz",
            "secret_token_xyz",
            "secret_adapter_xyz",
            &root_text,
        ] {
            assert!(
                !lower.contains(forbidden),
                "{name} leaked forbidden text {forbidden}: {output}"
            );
        }
    }
}

#[test]
fn top_n_truncates_with_total_count() {
    let temp = TempDir::new("top-n");
    write_fixture(temp.path());
    let clock = clock_at("2027-01-02");
    let day = tool_ok(
        "get_day_summary",
        json!({"date": "2026-12-30", "top_n": 1}),
        temp.path(),
        clock,
    );
    assert_eq!(day["foreground"]["top_n"], 1);
    assert_eq!(day["foreground"]["app_total_count"], 2);
    assert_eq!(day["foreground"]["apps_truncated"], true);
    assert_eq!(day["foreground"]["apps"].as_array().unwrap().len(), 1);
    assert_eq!(day["foreground"]["apps"][0]["app"], "Code.exe");
    // Categories are aggregated independently of the app top-N cut.
    assert_eq!(day["foreground"]["categories"].as_array().unwrap().len(), 2);

    let timeline = tool_ok(
        "get_timeline_summary",
        json!({"date": "2026-12-30", "top_n": 1}),
        temp.path(),
        clock,
    );
    assert_eq!(timeline["foreground"]["top_n"], 1);
    assert_eq!(timeline["foreground"]["app_total_count"], 2);
    assert_eq!(timeline["foreground"]["apps_truncated"], true);
    assert_eq!(timeline["foreground"]["apps"].as_array().unwrap().len(), 1);

    let range = tool_ok(
        "get_range_summary",
        json!({"start": "2026-12-29", "end": "2026-12-30", "top_n": 1}),
        temp.path(),
        clock,
    );
    assert_eq!(range["foreground"]["app_total_count"], 2);
    assert_eq!(range["foreground"]["apps_truncated"], true);
    assert_eq!(range["foreground"]["apps"].as_array().unwrap().len(), 1);
}

#[test]
fn argument_validation_and_range_limits() {
    let temp = TempDir::new("args");
    write_fixture(temp.path());
    let clock = clock_at("2027-01-02");

    assert_eq!(
        tool_err("get_range_summary", json!({"start": "2026-09-30", "end": "2026-12-31"}), temp.path(), clock).code,
        "invalid_params"
    );
    assert_eq!(MAX_RANGE_DAYS, 92);
    // Exactly 92 days is accepted.
    let max_range = tool_ok(
        "get_range_summary",
        json!({"start": "2026-10-01", "end": "2026-12-31"}),
        temp.path(),
        clock,
    );
    assert_eq!(max_range["days"], 92);
    assert_eq!(max_range["status"], "partial");

    for (name, args) in [
        ("get_day_summary", json!({"date": "2026-1-1"})),
        ("get_day_summary", json!({"date": "2026-02-30"})),
        ("get_day_summary", json!({"top_n": 0})),
        ("get_day_summary", json!({"top_n": 21})),
        ("get_day_summary", json!({"top_n": 2.5})),
        ("get_day_summary", json!({"date": "2026-12-30", "extra": true})),
        ("get_range_summary", json!({"start": "2026-12-30"})),
        ("get_range_summary", json!({"start": "2026-12-31", "end": "2026-12-30"})),
        ("get_range_summary", json!({"start": "2026-12-30", "end": "2026-12-30", "top_n": 21})),
        ("get_timeline_summary", json!({"date": 123})),
        ("get_todo_review_context", json!({"date": "bad"})),
        ("get_data_inventory", json!({"unexpected": 1})),
    ] {
        assert_eq!(
            tool_err(name, args.clone(), temp.path(), clock).code,
            "invalid_params",
            "{name} {args} should be rejected"
        );
    }
}

#[test]
fn schema_too_new_and_corrupt_files_fail_closed() {
    let clock = clock_at("2027-01-02");

    // JSON schema versions newer than supported.
    let temp = TempDir::new("too-new-todos");
    write_fixture(temp.path());
    fs::write(temp.path().join("todos.json"), r#"{"version":12,"items":[]}"#).unwrap();
    assert_eq!(
        tool_err("get_day_summary", json!({"date": "2026-12-30"}), temp.path(), clock).code,
        "schema_too_new"
    );
    // Protocol returns tool error result rather than pretending success.
    let response = rpc(
        temp.path(),
        clock,
        json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"get_day_summary","arguments":{}}}),
    );
    assert!(response.get("error").is_none());
    assert_eq!(response["result"]["isError"], true);
    assert!(response["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("schema_too_new"));

    let temp = TempDir::new("too-new-meetings");
    write_fixture(temp.path());
    fs::write(temp.path().join("meetings.json"), r#"{"version":5,"items":[]}"#).unwrap();
    assert_eq!(
        tool_err("get_day_summary", json!({"date": "2026-12-30"}), temp.path(), clock).code,
        "schema_too_new"
    );

    // SQLite PRAGMA user_version newer than supported.
    let temp = TempDir::new("too-new-sqlite");
    write_fixture(temp.path());
    {
        let conn = Connection::open(temp.path().join("db/network.sqlite")).unwrap();
        conn.pragma_update(None, "user_version", 2).unwrap();
    }
    assert_eq!(
        tool_err("get_data_inventory", json!({}), temp.path(), clock).code,
        "schema_too_new"
    );

    // Archive format version newer than supported.
    let temp = TempDir::new("too-new-archive");
    write_fixture(temp.path());
    {
        let conn = Connection::open(temp.path().join("db/activity.sqlite")).unwrap();
        conn.execute("UPDATE activity_archive SET version=99", []).unwrap();
    }
    assert!(matches!(
        tool_err("get_data_inventory", json!({}), temp.path(), clock).code,
        "schema_too_new" | "schema_corrupt"
    ));

    // Corrupt SQLite bytes.
    let temp = TempDir::new("corrupt-db");
    write_fixture(temp.path());
    fs::write(temp.path().join("db/foreground.sqlite"), b"not a sqlite database").unwrap();
    assert_eq!(
        tool_err("get_day_summary", json!({"date": "2026-12-30"}), temp.path(), clock).code,
        "schema_corrupt"
    );

    // Missing required tables in a non-empty SQLite file.
    let temp = TempDir::new("bad-tables");
    write_fixture(temp.path());
    {
        let path = temp.path().join("db/network.sqlite");
        let _ = fs::remove_file(&path);
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("CREATE TABLE unrelated(x INTEGER); INSERT INTO unrelated VALUES(1);")
            .unwrap();
    }
    assert_eq!(
        tool_err("get_data_inventory", json!({}), temp.path(), clock).code,
        "schema_corrupt"
    );

    // Corrupt JSON documents fail closed after the bounded retry budget.
    let temp = TempDir::new("corrupt-todos");
    write_fixture(temp.path());
    fs::write(temp.path().join("todos.json"), "{not json").unwrap();
    assert_eq!(
        tool_err("get_todo_review_context", json!({}), temp.path(), clock).code,
        "schema_corrupt"
    );
    let temp = TempDir::new("corrupt-meetings");
    write_fixture(temp.path());
    fs::write(temp.path().join("meetings.json"), "{not json").unwrap();
    assert_eq!(
        tool_err("get_day_summary", json!({"date": "2026-12-30"}), temp.path(), clock).code,
        "schema_corrupt"
    );

    // A corrupt privacy file must fail closed rather than treating the ignore
    // list as empty (which would expose ignored apps).
    let temp = TempDir::new("corrupt-privacy");
    write_fixture(temp.path());
    fs::write(temp.path().join("privacy-settings.json"), "{not json").unwrap();
    assert_eq!(
        tool_err("get_day_summary", json!({"date": "2026-12-30"}), temp.path(), clock).code,
        "privacy_settings_invalid"
    );
    let temp = TempDir::new("unreadable-privacy");
    write_fixture(temp.path());
    let _ = fs::remove_file(temp.path().join("privacy-settings.json"));
    fs::create_dir(temp.path().join("privacy-settings.json")).unwrap();
    assert_eq!(
        tool_err("get_day_summary", json!({"date": "2026-12-30"}), temp.path(), clock).code,
        "privacy_settings_unreadable"
    );
}

#[test]
fn missing_modules_degrade_without_fabricating_zero() {
    let clock = clock_at("2027-01-02");

    // Missing sessions: todo review reports partial + estimate-only load.
    let temp = TempDir::new("missing-sessions");
    write_fixture(temp.path());
    fs::remove_file(temp.path().join("db/sessions.sqlite")).unwrap();
    let review = tool_ok(
        "get_todo_review_context",
        json!({"date": "2026-12-30"}),
        temp.path(),
        clock,
    );
    assert_eq!(review["status"], "partial");
    assert_eq!(review["no_data"], false);
    assert_eq!(review["load"]["status"], "partial");
    assert_eq!(review["load"]["sessions_status"], "no_data");
    assert_eq!(review["load"]["actual_available"], false);
    assert_eq!(review["load"]["total_minutes"], 105);
    assert_eq!(review["load"]["task_count"], 2);
    let day_1030 = &review["load"]["by_day"][2];
    assert_eq!(day_1030["date"], "2026-12-30");
    assert_eq!(day_1030["minutes"], 0);
    assert_eq!(day_1030["actual_minutes"], Value::Null);
    assert_eq!(day_1030["estimate_minutes"], Value::Null);
    // 2026-12-31 now uses the t-actual estimate.
    assert_eq!(review["load"]["by_day"][3]["minutes"], 60);
    assert_eq!(review["load"]["by_day"][3]["estimate_minutes"], Value::Null);

    // Missing todos: fail closed with null counts and no fabricated load.
    let temp = TempDir::new("missing-todos");
    write_fixture(temp.path());
    fs::remove_file(temp.path().join("todos.json")).unwrap();
    let review = tool_ok(
        "get_todo_review_context",
        json!({"date": "2026-12-30"}),
        temp.path(),
        clock,
    );
    assert_eq!(review["status"], "no_data");
    assert_eq!(review["no_data"], true);
    assert_eq!(review["todos"]["total_count"], Value::Null);
    assert_eq!(review["todos"]["completed_count"], Value::Null);
    assert_eq!(review["load"]["total_minutes"], Value::Null);
    assert_eq!(review["load"]["by_day"], json!([]));
    let day = tool_ok("get_day_summary", json!({"date": "2026-12-30"}), temp.path(), clock);
    assert_eq!(day["todos"]["status"], "no_data");
    assert_eq!(day["todos"]["planned_count"], Value::Null);
    assert_eq!(day["todos"]["completed_count"], Value::Null);

    // Missing meetings: count is null, not zero.
    let temp = TempDir::new("missing-meetings");
    write_fixture(temp.path());
    fs::remove_file(temp.path().join("meetings.json")).unwrap();
    let day = tool_ok("get_day_summary", json!({"date": "2026-12-30"}), temp.path(), clock);
    assert_eq!(day["meetings"]["status"], "no_data");
    assert_eq!(day["meetings"]["count"], Value::Null);

    // Missing activity: input is null/no_data while foreground still works.
    let temp = TempDir::new("missing-activity");
    write_fixture(temp.path());
    fs::remove_file(temp.path().join("db/activity.sqlite")).unwrap();
    let day = tool_ok("get_day_summary", json!({"date": "2026-12-30"}), temp.path(), clock);
    assert_eq!(day["status"], "partial");
    assert_eq!(day["input"]["status"], "no_data");
    assert_eq!(day["input"]["keys"], Value::Null);
    assert_eq!(day["input"]["unknown_seconds"], 86400);
    assert_eq!(day["unknown_seconds"], 86400);
    assert_eq!(day["foreground"]["status"], "ok");
    assert_eq!(day["foreground"]["seconds"], 480);
    let timeline = tool_ok("get_timeline_summary", json!({"date": "2026-12-30"}), temp.path(), clock);
    assert_eq!(timeline["status"], "partial");
    assert_eq!(timeline["input"]["status"], "no_data");
    assert_eq!(timeline["input"]["keys"], Value::Null);
    assert_eq!(timeline["hours"][9]["keys"], Value::Null);
    assert_eq!(timeline["hours"][9]["input_active_seconds"], Value::Null);
    assert_eq!(timeline["hours"][9]["foreground_seconds"], 300);
    assert_eq!(timeline["foreground"]["apps"][0]["active_seconds"], Value::Null);
    assert_eq!(timeline["foreground"]["apps"][0]["foreground_seconds"], 300);
}

#[test]
fn tool_list_contains_only_read_only_tools() {
    let temp = TempDir::new("tools-list");
    let clock = clock_at("2027-01-02");
    let response = rpc(
        temp.path(),
        clock,
        json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}),
    );
    let tools = response["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        vec![
            "get_day_summary",
            "get_range_summary",
            "get_timeline_summary",
            "get_todo_review_context",
            "get_data_inventory",
        ]
    );
    for tool in tools {
        let name = tool["name"].as_str().unwrap();
        for forbidden in ["write", "create", "update", "delete", "set_", "remove"] {
            assert!(!name.contains(forbidden), "unexpected write-like tool {name}");
        }
        let annotations = &tool["annotations"];
        assert_eq!(annotations["readOnlyHint"], true, "{name}");
        assert_eq!(annotations["destructiveHint"], false, "{name}");
        assert_eq!(annotations["idempotentHint"], true, "{name}");
        assert_eq!(annotations["openWorldHint"], false, "{name}");
        assert_eq!(tool["inputSchema"]["type"], "object");
        assert_eq!(tool["inputSchema"]["additionalProperties"], false);
    }
}

#[test]
fn protocol_framing_initialize_notifications_and_errors() {
    let temp = TempDir::new("protocol");
    write_fixture(temp.path());
    let clock = clock_at("2027-01-02");

    let init = rpc(
        temp.path(),
        clock,
        json!({
            "jsonrpc":"2.0","id":1,"method":"initialize",
            "params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"test","version":"1"}}
        }),
    );
    assert_eq!(init["jsonrpc"], "2.0");
    assert_eq!(init["id"], 1);
    assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(init["result"]["capabilities"]["tools"]["listChanged"], false);
    assert_eq!(init["result"]["serverInfo"]["name"], "flowdesk-mcp");
    assert!(init["result"]["instructions"]
        .as_str()
        .unwrap()
        .contains("FlowDesk 自身不联网，但 MCP 客户端可能把工具结果发给模型提供方。"));

    let fallback = rpc(
        temp.path(),
        clock,
        json!({"jsonrpc":"2.0","id":"init","method":"initialize","params":{"protocolVersion":"2099-01-01"}}),
    );
    assert_eq!(fallback["result"]["protocolVersion"], "2025-06-18");

    assert!(handle_line_at(
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        temp.path(),
        clock
    )
    .is_none());
    assert!(handle_line_at(
        r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}}"#,
        temp.path(),
        clock
    )
    .is_none());

    let ping = rpc(temp.path(), clock, json!({"jsonrpc":"2.0","id":2,"method":"ping"}));
    assert_eq!(ping["result"], json!({}));

    let parse_error: Value =
        serde_json::from_str(&handle_line_at("{bad", temp.path(), clock).unwrap()).unwrap();
    assert_eq!(parse_error["error"]["code"], -32700);
    assert_eq!(parse_error["id"], Value::Null);

    let invalid: Value = serde_json::from_str(
        &handle_line_at(r#"{"jsonrpc":"2.0","id":3}"#, temp.path(), clock).unwrap(),
    )
    .unwrap();
    assert_eq!(invalid["error"]["code"], -32600);

    let unknown_method = rpc(
        temp.path(),
        clock,
        json!({"jsonrpc":"2.0","id":4,"method":"unknown/method"}),
    );
    assert_eq!(unknown_method["error"]["code"], -32601);

    let unknown_tool = rpc(
        temp.path(),
        clock,
        json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"write_todo","arguments":{}}}),
    );
    assert_eq!(unknown_tool["error"]["code"], -32602);

    let invalid_params = rpc(
        temp.path(),
        clock,
        json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"get_day_summary","arguments":{"date":"bad"}}}),
    );
    assert_eq!(invalid_params["error"]["code"], -32602);

    let call = rpc(
        temp.path(),
        clock,
        json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"get_day_summary","arguments":{"date":"2026-12-30"}}}),
    );
    assert_eq!(call["result"]["isError"], false);
    let structured = &call["result"]["structuredContent"];
    let text = call["result"]["content"][0]["text"].as_str().unwrap();
    assert_eq!(serde_json::from_str::<Value>(text).unwrap(), *structured);
    assert_eq!(structured["input"]["keys"], 100);

    // Missing data root is a tool error result, not a crash.
    let missing_root = TempDir::new("missing-root");
    let missing_path = missing_root.path().join("does-not-exist");
    let missing = rpc(
        &missing_path,
        clock,
        json!({"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"get_data_inventory","arguments":{}}}),
    );
    assert_eq!(missing["result"]["isError"], true);
    assert!(missing["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("data_unreadable"));
}

#[test]
fn stdio_loop_streams_responses_and_exits_cleanly_on_eof() {
    let temp = TempDir::new("stdio");
    write_fixture(temp.path());
    let clock = clock_at("2027-01-02");
    let input = [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"get_timeline_summary","arguments":{"date":"2026-12-30"}}}"#,
    ]
    .join("\n")
        + "\n";
    let mut output = Vec::new();
    let code = run_stdio_io(
        Cursor::new(input.into_bytes()),
        &mut output,
        temp.path(),
        || clock,
    );
    assert_eq!(code, 0);
    let text = String::from_utf8(output).unwrap();
    let lines: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0]["id"], 1);
    assert_eq!(lines[1]["id"], 2);
    assert_eq!(lines[2]["id"], 3);
    assert_eq!(lines[2]["result"]["isError"], false);
    assert_eq!(lines[2]["result"]["structuredContent"]["granularity"], "segments");
}

#[test]
fn response_size_cap_returns_tool_error() {
    let temp = TempDir::new("too-large");
    fs::create_dir_all(temp.path().join("db")).unwrap();
    {
        let path = temp.path().join("db/foreground.sqlite");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE daily_usage (
                local_date TEXT NOT NULL,
                process_name TEXT NOT NULL,
                seconds INTEGER NOT NULL,
                category TEXT NOT NULL,
                PRIMARY KEY(local_date, process_name)
             ) WITHOUT ROWID;",
        )
        .unwrap();
        for index in 0..20 {
            let app = format!("{index:02}-{}", "x".repeat(5000));
            conn.execute(
                "INSERT INTO daily_usage(local_date, process_name, seconds, category)
                 VALUES('2026-12-30', ?1, ?2, 'other')",
                params![app, 100 + index],
            )
            .unwrap();
        }
    }
    let clock = clock_at("2027-01-02");
    let response = rpc(
        temp.path(),
        clock,
        json!({
            "jsonrpc":"2.0","id":1,"method":"tools/call",
            "params":{"name":"get_day_summary","arguments":{"date":"2026-12-30","top_n":20}}
        }),
    );
    assert_eq!(response["result"]["isError"], true);
    let text = response["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("response_too_large"));
    assert!(text.len() < MAX_RESPONSE_BYTES);
}

fn file_state(path: &Path) -> Option<(u64, Option<std::time::SystemTime>, [u8; 32])> {
    if !path.exists() {
        return None;
    }
    let metadata = fs::metadata(path).ok()?;
    let bytes = fs::read(path).ok()?;
    let digest = Sha256::digest(&bytes);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    Some((metadata.len(), metadata.modified().ok(), out))
}

fn directory_entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    names
}

fn tree_state(root: &Path) -> Vec<(String, u64, Option<std::time::SystemTime>, [u8; 32])> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, u64, Option<std::time::SystemTime>, [u8; 32])>) {
        let mut entries: Vec<_> = fs::read_dir(dir).unwrap().map(|entry| entry.unwrap()).collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let path = entry.path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let (len, modified, digest) = file_state(&path).unwrap();
                out.push((
                    path.strip_prefix(root).unwrap().to_string_lossy().to_string(),
                    len,
                    modified,
                    digest,
                ));
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out
}

#[test]
fn tool_calls_leave_source_files_and_sidecars_unchanged() {
    let temp = TempDir::new("source-immutable");
    write_fixture(temp.path());
    let clock = clock_at("2027-01-02");
    let before_tree = tree_state(temp.path());
    let before_entries = directory_entries(&temp.path().join("db"));
    let calls = [
        ("get_day_summary", json!({"date": "2026-12-30"})),
        ("get_timeline_summary", json!({"date": "2026-12-30"})),
        ("get_range_summary", json!({"start": "2026-12-29", "end": "2026-12-30"})),
        ("get_todo_review_context", json!({"date": "2026-12-30"})),
        ("get_data_inventory", json!({})),
    ];
    for (name, args) in calls {
        let _ = tool_ok(name, args, temp.path(), clock);
    }
    assert_eq!(tree_state(temp.path()), before_tree);
    assert_eq!(directory_entries(&temp.path().join("db")), before_entries);
}

#[test]
fn live_wal_writer_source_is_untouched_and_latest_commits_are_visible() {
    let temp = TempDir::new("live-wal");
    let db_dir = temp.path().join("db");
    fs::create_dir_all(&db_dir).unwrap();
    let db_path = db_dir.join("activity.sqlite");
    let conn = Connection::open(&db_path).unwrap();
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
         PRAGMA wal_autocheckpoint=0;
         CREATE TABLE minute_activity (
            minute INTEGER NOT NULL, date TEXT NOT NULL, app TEXT NOT NULL,
            keys INTEGER NOT NULL, clicks INTEGER NOT NULL, scrolls INTEGER NOT NULL,
            active_mask INTEGER NOT NULL, PRIMARY KEY(minute, app));
         CREATE INDEX activity_date ON minute_activity(date);",
    )
    .unwrap();
    let date = "2026-12-30";
    let minute = day_start(date) + 9 * 3600;
    let insert = |keys: i64, clicks: i64, mask: i64| {
        conn.execute(
            "INSERT INTO minute_activity(minute, date, app, keys, clicks, scrolls, active_mask)
             VALUES(?1, ?2, 'Code.exe', ?3, ?4, 0, ?5)",
            params![minute, date, keys, clicks, mask],
        )
        .unwrap();
    };
    insert(5, 2, 0b111);
    let wal_path = db_dir.join("activity.sqlite-wal");
    let shm_path = db_dir.join("activity.sqlite-shm");
    assert!(wal_path.exists(), "live WAL writer should hold a WAL file");
    let clock = clock_at("2027-01-02");

    let watched = [
        db_path.clone(),
        wal_path.clone(),
        shm_path.clone(),
        db_dir.join("activity.sqlite-journal"),
    ];
    let states_before: Vec<_> = watched.iter().map(|path| file_state(path)).collect();
    let entries_before = directory_entries(&db_dir);
    let first = tool_ok("get_day_summary", json!({"date": date}), temp.path(), clock);
    assert_eq!(first["input"]["status"], "ok");
    assert_eq!(first["input"]["keys"], 5);
    assert_eq!(first["input"]["clicks"], 2);
    assert_eq!(first["input"]["active_seconds"], 3);
    let states_after: Vec<_> = watched.iter().map(|path| file_state(path)).collect();
    assert_eq!(states_after, states_before, "source DB/WAL/SHM must not change");
    assert_eq!(directory_entries(&db_dir), entries_before);

    // Uncommitted frames present in WAL must not leak into the snapshot.
    conn.execute_batch("BEGIN IMMEDIATE").unwrap();
    conn.execute(
        "INSERT INTO minute_activity(minute, date, app, keys, clicks, scrolls, active_mask)
         VALUES(?1, ?2, 'HiddenApp.EXE', 900, 9, 0, 255)",
        params![minute, date],
    )
    .unwrap();
    let states_before_uncommitted: Vec<_> = watched.iter().map(|path| file_state(path)).collect();
    let uncommitted = tool_ok("get_day_summary", json!({"date": date}), temp.path(), clock);
    assert_eq!(uncommitted["input"]["keys"], 5);
    assert_eq!(uncommitted["input"]["clicks"], 2);
    assert_eq!(uncommitted["input"]["active_seconds"], 3);
    let states_after_uncommitted: Vec<_> = watched.iter().map(|path| file_state(path)).collect();
    assert_eq!(
        states_after_uncommitted, states_before_uncommitted,
        "reading an uncommitted WAL snapshot must not alter source files"
    );
    conn.execute_batch("ROLLBACK").unwrap();

    // A later committed row becomes visible on the next tool call.
    conn.execute(
        "INSERT INTO minute_activity(minute, date, app, keys, clicks, scrolls, active_mask)
         VALUES(?1, ?2, 'Browser.exe', 7, 3, 0, 1)",
        params![minute + 60, date],
    )
    .unwrap();
    let states_before_latest: Vec<_> = watched.iter().map(|path| file_state(path)).collect();
    let latest = tool_ok("get_day_summary", json!({"date": date}), temp.path(), clock);
    assert_eq!(latest["input"]["keys"], 12);
    assert_eq!(latest["input"]["clicks"], 5);
    assert_eq!(latest["input"]["active_seconds"], 4);
    let states_after_latest: Vec<_> = watched.iter().map(|path| file_state(path)).collect();
    assert_eq!(states_after_latest, states_before_latest);
    assert_eq!(directory_entries(&db_dir), entries_before);

    // Closing the writer (normal desktop shutdown) leaves a readable DB.
    drop(conn);
    let closed_states_before: Vec<_> = watched.iter().map(|path| file_state(path)).collect();
    let closed_entries_before = directory_entries(&db_dir);
    let closed = tool_ok("get_day_summary", json!({"date": date}), temp.path(), clock);
    assert_eq!(closed["input"]["keys"], 12);
    assert_eq!(closed["input"]["active_seconds"], 4);
    let closed_states_after: Vec<_> = watched.iter().map(|path| file_state(path)).collect();
    assert_eq!(closed_states_after, closed_states_before);
    assert_eq!(directory_entries(&db_dir), closed_entries_before);
}

#[test]
fn json_loading_retries_partial_or_shared_reads_within_budget() {
    let temp = TempDir::new("json-retry");
    let path = temp.path().join("todos.json");
    fs::write(&path, r#"{"version":10,"items":[]}"#).unwrap();
    let attempts = std::cell::Cell::new(0u32);
    let loaded = load_json_module(
        &path,
        |_text| {
            let attempt = attempts.get() + 1;
            attempts.set(attempt);
            if attempt < 3 {
                Err(JsonParseFailure::Corrupt)
            } else {
                Ok("ok")
            }
        },
        "too new",
        "corrupt",
    )
    .unwrap();
    assert_eq!(loaded, Some("ok"));
    assert_eq!(attempts.get(), 3);

    let attempts = std::cell::Cell::new(0u32);
    let error = load_json_module(
        &path,
        |_text| {
            attempts.set(attempts.get() + 1);
            Err::<(), _>(JsonParseFailure::Corrupt)
        },
        "too new",
        "corrupt",
    )
    .unwrap_err();
    assert_eq!(error.code, "schema_corrupt");
    assert_eq!(attempts.get(), 3);

    let attempts = std::cell::Cell::new(0u32);
    let error = load_json_module(
        &path,
        |_text| {
            attempts.set(attempts.get() + 1);
            Err::<(), _>(JsonParseFailure::TooNew)
        },
        "too new",
        "corrupt",
    )
    .unwrap_err();
    assert_eq!(error.code, "schema_too_new");
    assert_eq!(attempts.get(), 1);

    let absent = load_json_module::<()>(
        &temp.path().join("missing.json"),
        |_| unreachable!(),
        "too new",
        "corrupt",
    )
    .unwrap();
    assert_eq!(absent, None);
}

#[test]
fn concurrent_atomic_todo_replacement_never_breaks_reads() {
    let temp = TempDir::new("atomic-todos");
    let path = temp.path().join("todos.json");
    let write_variant = |count: usize| {
        let items: Vec<Value> = (0..count)
            .map(|index| {
                json!({
                    "id": format!("t{index}"),
                    "title": format!("item {index}"),
                    "done": false,
                    "created_at": "2026-01-01T00:00:00+08:00"
                })
            })
            .collect();
        serde_json::to_string(&json!({"version": 10, "items": items})).unwrap()
    };
    fs::write(&path, write_variant(1)).unwrap();
    let clock = clock_at("2027-01-02");
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let writer_done = done.clone();
    let writer_path = path.clone();
    let writer = thread::spawn(move || {
        let mut index = 0usize;
        while !writer_done.load(Ordering::Relaxed) || index < 40 {
            let text = write_variant(1 + (index % 2));
            let tmp = writer_path.with_extension("json.tmp");
            fs::write(&tmp, &text).unwrap();
            let mut renamed = false;
            for _ in 0..200 {
                match fs::rename(&tmp, &writer_path) {
                    Ok(()) => {
                        renamed = true;
                        break;
                    }
                    Err(_) => thread::sleep(Duration::from_millis(1)),
                }
            }
            assert!(renamed, "atomic rename should eventually succeed");
            index += 1;
            if index >= 300 {
                break;
            }
        }
    });
    let mut observations = 0usize;
    for _ in 0..80 {
        let result = tools::call_tool(
            "get_todo_review_context",
            &json!({"date": "2026-12-30"}),
            temp.path(),
            clock,
        )
        .expect("atomic replacement should not surface as corrupt data");
        let total = result["todos"]["total_count"].as_u64().unwrap();
        assert!(total == 1 || total == 2, "unexpected total_count {total}");
        observations += 1;
    }
    done.store(true, Ordering::Relaxed);
    writer.join().unwrap();
    assert_eq!(observations, 80);
}

#[test]
fn session_snapshot_preserves_running_session_and_elapsed_time() {
    let temp = TempDir::new("session-snapshot");
    let db_dir = temp.path().join("db");
    fs::create_dir_all(&db_dir).unwrap();
    write_sessions_fixture(&db_dir);
    let path = db_dir.join("sessions.sqlite");
    let start = local_ms("2026-12-30", 11, 0);
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute(
            "INSERT INTO task_sessions(id, todo_id, status, source, started_at_ms, ended_at_ms,
                note, idle_threshold_seconds, idle_generated, created_at_ms, updated_at_ms, active_slot)
             VALUES('sess-run', 't-actual', 'running', 'timer', ?1, NULL,
                '', 300, 0, ?1, ?1, 1)",
            params![start],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO task_session_segments(session_id, start_ms, end_ms)
             VALUES('sess-run', ?1, NULL)",
            params![start],
        )
        .unwrap();
    }
    let now = start + 125_000;
    let snapshot = SessionStore::open_snapshot(&path).unwrap();
    let sessions = snapshot.list_sessions(None, now, &BTreeMap::new()).unwrap();
    let running = sessions
        .iter()
        .find(|session| session.id == "sess-run")
        .expect("running session present");
    assert_eq!(running.status, "running");
    assert_eq!(running.computed_at_ms, now);
    assert_eq!(running.raw_seconds, 125);
    assert!(running.ended_at_ms.is_none());
    drop(snapshot);
    // open_snapshot must not mark the running session interrupted on disk.
    let conn = Connection::open(&path).unwrap();
    let status: String = conn
        .query_row(
            "SELECT status FROM task_sessions WHERE id='sess-run'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(status, "running");
    let open_segments: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM task_session_segments
             WHERE session_id='sess-run' AND end_ms IS NULL",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(open_segments, 1);
}
