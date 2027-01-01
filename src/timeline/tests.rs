use super::*;
use serde_json::json;

fn local_secs(y: i32, m: u32, d: u32, h: u32, min: u32, s: u32) -> i64 {
    Local
        .with_ymd_and_hms(y, m, d, h, min, s)
        .single()
        .or_else(|| Local.with_ymd_and_hms(y, m, d, h, min, s).earliest())
        .or_else(|| Local.with_ymd_and_hms(y, m, d, h, min, s).latest())
        .unwrap()
        .timestamp()
}

fn local_rfc(y: i32, m: u32, d: u32, h: u32, min: u32, s: u32) -> String {
    Local
        .with_ymd_and_hms(y, m, d, h, min, s)
        .single()
        .or_else(|| Local.with_ymd_and_hms(y, m, d, h, min, s).earliest())
        .or_else(|| Local.with_ymd_and_hms(y, m, d, h, min, s).latest())
        .unwrap()
        .to_rfc3339()
}

fn todo_from_json(value: serde_json::Value) -> TodoItem {
    serde_json::from_value(value).unwrap()
}

fn meeting_from_json(value: serde_json::Value) -> MeetingItem {
    serde_json::from_value(value).unwrap()
}

fn session(
    id: &str,
    todo_id: &str,
    start_ms: i64,
    end_ms: Option<i64>,
    computed_at_ms: i64,
    status: &str,
) -> TaskSession {
    TaskSession {
        id: id.into(),
        todo_id: todo_id.into(),
        status: status.into(),
        source: "timer".into(),
        started_at_ms: start_ms,
        ended_at_ms: end_ms,
        updated_at_ms: computed_at_ms,
        note: String::new(),
        raw_seconds: 0,
        confirmed_seconds: 0,
        pending_idle_seconds: 0,
        input_active_seconds: 0,
        idle_threshold_seconds: 300,
        segment_started_at_ms: None,
        computed_at_ms,
        idle_segments: Vec::new(),
    }
}

fn categories_with_work() -> Vec<CategoryDef> {
    let mut categories = builtin_categories();
    categories.push(CategoryDef {
        id: "work".into(),
        name: "工作".into(),
        color: "#a78bfa".into(),
        sort_order: 20,
        builtin: false,
    });
    categories
}

fn resolver(app: &str) -> String {
    match app {
        "code.exe" => "code",
        "chrome.exe" => "browse",
        "custom.exe" => "work",
        _ => "other",
    }
    .to_string()
}

fn empty_inputs<'a>(
    date: &'a str,
    today: &'a DaySources,
    previous: &'a [(String, DaySources)],
    todos: &'a [TodoItem],
    meetings: &'a [MeetingItem],
    sessions: &'a [TaskSession],
    categories: &'a [CategoryDef],
) -> OverviewInputs<'a> {
    OverviewInputs {
        date,
        today,
        previous_seven_days: previous,
        todos,
        meetings,
        sessions,
        categories,
        category_of: &resolver,
    }
}

#[test]
fn precise_segments_day_overlays_and_three_metrics() {
    let date = "2026-12-15";
    let bounds = day_bounds_secs(date).unwrap();
    let t9 = local_secs(2026, 12, 15, 9, 0, 0);
    let sources = DaySources {
        hourly: vec![
            HourlyBackupRow {
                date: date.into(),
                hour: 9,
                app: "code.exe".into(),
                seconds: 1800,
            },
            HourlyBackupRow {
                date: date.into(),
                hour: 9,
                app: "chrome.exe".into(),
                seconds: 1800,
            },
            HourlyBackupRow {
                date: date.into(),
                hour: 10,
                app: "chrome.exe".into(),
                seconds: 600,
            },
            // Another day must never leak into this day's timeline.
            HourlyBackupRow {
                date: "2026-12-14".into(),
                hour: 9,
                app: "code.exe".into(),
                seconds: 9999,
            },
        ],
        segments: vec![
            ForegroundSegment {
                start_secs: t9,
                end_secs: t9 + 1800,
                app: "code.exe".into(),
            },
            ForegroundSegment {
                start_secs: t9 + 1800,
                end_secs: t9 + 4200,
                app: "chrome.exe".into(),
            },
        ],
        buckets: vec![
            Bucket {
                minute: t9,
                date: date.into(),
                app: "code.exe".into(),
                keys: 10,
                clicks: 2,
                scrolls: 0,
                active_mask: 0b0011,
            },
            Bucket {
                minute: t9,
                date: date.into(),
                app: "chrome.exe".into(),
                keys: 5,
                clicks: 1,
                scrolls: 3,
                active_mask: 0b0110,
            },
            Bucket {
                minute: t9 + 60,
                date: date.into(),
                app: "code.exe".into(),
                keys: 4,
                clicks: 0,
                scrolls: 1,
                active_mask: 0b0001,
            },
            Bucket {
                minute: t9 + 120,
                date: "2026-12-14".into(),
                app: "code.exe".into(),
                keys: 99,
                clicks: 99,
                scrolls: 99,
                active_mask: u64::MAX,
            },
            Bucket {
                minute: t9 + 180,
                date: date.into(),
                app: "custom.exe".into(),
                keys: 0,
                clicks: 0,
                scrolls: 0,
                active_mask: 0,
            },
        ],
        network: Some(DailyTraffic {
            date: date.into(),
            up_bytes: 100,
            down_bytes: 200,
        }),
    };
    let todos = vec![
        todo_from_json(json!({
            "id": "t1",
            "title": "写周报",
            "done": false,
            "created_at": "2026-12-01T00:00:00+08:00",
            "planned_date": date,
            "due_date": date,
            "due_time": "18:00",
        })),
        todo_from_json(json!({
            "id": "t2",
            "title": "修复缺陷",
            "done": true,
            "created_at": "2026-12-01T00:00:00+08:00",
            "planned_date": date,
            "due_date": date,
            "due_time": "11:00",
            "done_at": local_rfc(2026, 12, 15, 10, 30, 0),
        })),
        todo_from_json(json!({
            "id": "archived",
            "title": "已归档",
            "done": true,
            "archived": true,
            "created_at": "2026-12-01T00:00:00+08:00",
            "planned_date": date,
            "done_at": local_rfc(2026, 12, 15, 10, 30, 0),
        })),
        todo_from_json(json!({
            "id": "other-day",
            "title": "明天的事",
            "done": false,
            "created_at": "2026-12-01T00:00:00+08:00",
            "planned_date": "2026-12-16",
        })),
    ];
    let meetings = vec![
        meeting_from_json(json!({
            "id": "m1",
            "title": "晨会",
            "date": date,
            "start_time": "09:30",
            "duration_minutes": 45,
            "created_at": "2026-12-01T00:00:00+08:00",
            "updated_at": "2026-12-01T00:00:00+08:00",
        })),
        meeting_from_json(json!({
            "id": "m2",
            "title": "明天的会",
            "date": "2026-12-16",
            "start_time": "10:00",
            "duration_minutes": 30,
            "created_at": "2026-12-01T00:00:00+08:00",
            "updated_at": "2026-12-01T00:00:00+08:00",
        })),
    ];
    let sessions = vec![
        session(
            "s1",
            "t1",
            t9 * 1000 + 600_000,
            Some(t9 * 1000 + 2_400_000),
            t9 * 1000 + 2_400_000,
            "completed",
        ),
        // Spans from the previous day into 00:00-00:10 today.
        session(
            "s2",
            "t2",
            (bounds.0 - 1800) * 1000,
            Some((bounds.0 + 600) * 1000),
            bounds.0 * 1000,
            "completed",
        ),
        // Entirely outside today.
        session(
            "s3",
            "t1",
            (bounds.1 + 60) * 1000,
            Some((bounds.1 + 120) * 1000),
            (bounds.1 + 120) * 1000,
            "completed",
        ),
    ];
    let categories = categories_with_work();
    let inputs = empty_inputs(date, &sources, &[], &todos, &meetings, &sessions, &categories);
    let overview = build_day_overview(&inputs).unwrap();
    let timeline = &overview.timeline;
    assert_eq!(timeline.date, date);
    assert_eq!(timeline.granularity, GRANULARITY_SEGMENTS);
    assert!(!timeline.aggregate_only);
    assert_eq!(timeline.day_start_secs, bounds.0);
    assert_eq!(timeline.day_end_secs, bounds.1);
    assert_eq!(timeline.foreground_seconds, 4200);
    assert_eq!(timeline.input_active_seconds, 4);
    assert_eq!(timeline.hourly.len(), 3);
    assert_eq!(timeline.hourly[0].hour, 9);
    assert_eq!(timeline.hourly[0].app, "chrome.exe");
    assert_eq!(timeline.hourly[0].seconds, 1800);
    assert_eq!(timeline.hourly[2].hour, 10);
    assert_eq!(timeline.hourly[2].seconds, 600);
    assert_eq!(timeline.segments.len(), 2);
    assert_eq!(timeline.segments[0].app, "code.exe");
    assert_eq!(timeline.segments[1].start_secs, t9 + 1800);
    assert_eq!(timeline.segments[1].end_secs, t9 + 4200);

    assert_eq!(timeline.apps.len(), 2);
    let chrome = &timeline.apps[0];
    assert_eq!(chrome.app, "chrome.exe");
    assert_eq!(chrome.foreground_seconds, 2400);
    assert_eq!(chrome.active_seconds, 2);
    assert_eq!(chrome.keys, 5);
    assert_eq!(chrome.clicks, 1);
    assert_eq!(chrome.scrolls, 3);
    assert_eq!(chrome.category, "browse");
    assert_eq!(chrome.category_name, "浏览");
    assert_eq!(chrome.color, "#60a5fa");
    let code = &timeline.apps[1];
    assert_eq!(code.app, "code.exe");
    assert_eq!(code.foreground_seconds, 1800);
    assert_eq!(code.active_seconds, 3);
    assert_eq!(code.keys, 14);
    assert_eq!(code.clicks, 2);
    assert_eq!(code.scrolls, 1);
    assert_eq!(code.category, "code");
    assert_eq!(code.category_name, "开发");

    let minutes: Vec<_> = timeline
        .minutes
        .iter()
        .map(|m| (m.minute_of_day, m.keys, m.clicks, m.scrolls, m.active_seconds))
        .collect();
    assert_eq!(minutes, vec![(540, 15, 3, 3, 3), (541, 4, 0, 1, 1)]);

    assert_eq!(timeline.meetings.len(), 1);
    assert_eq!(timeline.meetings[0].id, "m1");
    assert_eq!(timeline.meetings[0].start_minute, 570);
    assert_eq!(timeline.meetings[0].end_minute, 615);

    let marker = |kind: &str, id: &str| {
        timeline
            .todos
            .iter()
            .find(|marker| marker.kind == kind && marker.id == id)
            .unwrap_or_else(|| panic!("missing marker {kind}/{id}"))
    };
    assert_eq!(marker("planned", "t1").minute_of_day, None);
    assert_eq!(marker("planned", "t2").done, true);
    assert_eq!(marker("due", "t1").minute_of_day, Some(1080));
    assert_eq!(marker("due", "t2").minute_of_day, Some(660));
    assert_eq!(marker("done", "t2").minute_of_day, Some(630));
    assert!(timeline.todos.iter().all(|marker| marker.id != "archived"));
    assert!(timeline.todos.iter().all(|marker| marker.id != "other-day"));

    assert_eq!(timeline.sessions.len(), 2);
    assert_eq!(timeline.sessions[0].id, "s2");
    assert_eq!(timeline.sessions[0].todo_id, "t2");
    assert_eq!(timeline.sessions[0].title.as_deref(), Some("修复缺陷"));
    assert_eq!(timeline.sessions[0].start_secs, bounds.0);
    assert_eq!(timeline.sessions[0].end_secs, bounds.0 + 600);
    assert_eq!(timeline.sessions[0].start_minute, 0);
    assert_eq!(timeline.sessions[0].end_minute, 10);
    assert_eq!(timeline.sessions[0].seconds, 600);
    assert_eq!(timeline.sessions[1].id, "s1");
    assert_eq!(timeline.sessions[1].start_minute, 550);
    assert_eq!(timeline.sessions[1].end_minute, 580);
    assert!(timeline.has_data);

    let report = &overview.report;
    assert_eq!(report.date, date);
    assert!(report.has_any_data);
    assert_eq!(report.summary.keys, 19);
    assert_eq!(report.summary.clicks, 3);
    assert_eq!(report.summary.scrolls, 4);
    assert_eq!(report.summary.input_active_seconds, 4);
    assert_eq!(report.summary.foreground_seconds, 4200);
    assert_eq!(report.summary.session_seconds, 2400);
    assert_eq!(report.summary.planned_todo_count, 2);
    assert_eq!(report.summary.completed_todo_count, 1);
    assert_eq!(report.summary.meeting_count, 1);
    assert_eq!(report.summary.network_up_bytes, 100);
    assert_eq!(report.summary.network_down_bytes, 200);
    assert!(report.summary.has_data);
    assert_eq!(report.previous_seven_days.len(), 7);
    assert_eq!(
        report
            .previous_seven_days
            .iter()
            .map(|summary| summary.date.as_str())
            .collect::<Vec<_>>(),
        vec![
            "2026-12-08",
            "2026-12-09",
            "2026-12-10",
            "2026-12-11",
            "2026-12-12",
            "2026-12-13",
            "2026-12-14"
        ]
    );
    // The session crossing midnight also contributes clipped time to the
    // previous day; all other baseline days stay empty.
    assert!(report.previous_seven_days[..6]
        .iter()
        .all(|summary| !summary.has_data));
    assert!(report.previous_seven_days[6].has_data);
    assert_eq!(report.previous_seven_days[6].date, "2026-12-14");
    assert_eq!(report.previous_seven_days[6].session_seconds, 1800);
    assert_eq!(report.last_week_same_day, None);
    assert_eq!(report.apps, timeline.apps);
    assert_eq!(report.categories.len(), 2);
    assert_eq!(report.categories[0].id, "browse");
    assert_eq!(report.categories[0].seconds, 2400);
    assert_eq!(report.categories[1].id, "code");
    assert_eq!(report.categories[1].seconds, 1800);
    assert_eq!(report.planned_todos.len(), 2);
    assert_eq!(report.planned_todos[0].id, "t1");
    assert_eq!(report.planned_todos[0].due_time.as_deref(), Some("18:00"));
    assert_eq!(report.planned_todos[1].id, "t2");
    assert!(report.planned_todos[1].done);
    assert_eq!(report.planned_todos[1].done_time.as_deref(), Some("10:30"));
    assert_eq!(report.completed_todos.len(), 1);
    assert_eq!(report.completed_todos[0].id, "t2");
    assert_eq!(report.completed_todos[0].done_time.as_deref(), Some("10:30"));
    assert_eq!(report.meetings, timeline.meetings);
    assert_eq!(report.sessions, timeline.sessions);
    assert!(report.network.has_data);
    assert_eq!(report.network.up_bytes, 100);
    assert_eq!(report.network.down_bytes, 200);
}

#[test]
fn hourly_only_mismatch_and_empty_days_are_explicit() {
    let date = "2026-12-15";
    let resolver_ref = &resolver;
    let categories = categories_with_work();
    let categories_ref = &categories;

    let hourly_only = DaySources {
        hourly: vec![
            HourlyBackupRow {
                date: date.into(),
                hour: 9,
                app: "code.exe".into(),
                seconds: 120,
            },
            HourlyBackupRow {
                date: date.into(),
                hour: 10,
                app: "chrome.exe".into(),
                seconds: 60,
            },
        ],
        ..Default::default()
    };
    let overview = build_day_overview(&OverviewInputs {
        date,
        today: &hourly_only,
        previous_seven_days: &[],
        todos: &[],
        meetings: &[],
        sessions: &[],
        categories: categories_ref,
        category_of: resolver_ref,
    })
    .unwrap();
    assert_eq!(overview.timeline.granularity, GRANULARITY_HOURLY);
    assert!(overview.timeline.aggregate_only);
    assert!(overview.timeline.segments.is_empty());
    assert_eq!(overview.timeline.foreground_seconds, 180);
    assert_eq!(overview.timeline.apps[0].foreground_seconds, 120);
    assert!(overview.timeline.has_data);
    assert_eq!(overview.report.summary.foreground_seconds, 180);
    assert!(overview.report.has_any_data);

    let t9 = local_secs(2026, 12, 15, 9, 0, 0);
    let mismatch = DaySources {
        hourly: hourly_only.hourly.clone(),
        segments: vec![ForegroundSegment {
            start_secs: t9,
            end_secs: t9 + 60,
            app: "code.exe".into(),
        }],
        ..Default::default()
    };
    let overview = build_day_overview(&OverviewInputs {
        date,
        today: &mismatch,
        previous_seven_days: &[],
        todos: &[],
        meetings: &[],
        sessions: &[],
        categories: categories_ref,
        category_of: resolver_ref,
    })
    .unwrap();
    assert_eq!(overview.timeline.granularity, GRANULARITY_HOURLY);
    assert!(overview.timeline.aggregate_only);
    assert!(overview.timeline.segments.is_empty());
    assert_eq!(overview.timeline.foreground_seconds, 180);

    // Precise segments without hourly aggregates still form a segment day.
    let segments_only = DaySources {
        segments: vec![ForegroundSegment {
            start_secs: t9,
            end_secs: t9 + 30,
            app: "custom.exe".into(),
        }],
        ..Default::default()
    };
    let overview = build_day_overview(&OverviewInputs {
        date,
        today: &segments_only,
        previous_seven_days: &[],
        todos: &[],
        meetings: &[],
        sessions: &[],
        categories: categories_ref,
        category_of: resolver_ref,
    })
    .unwrap();
    assert_eq!(overview.timeline.granularity, GRANULARITY_SEGMENTS);
    assert!(!overview.timeline.aggregate_only);
    assert_eq!(overview.timeline.segments.len(), 1);
    assert_eq!(overview.timeline.foreground_seconds, 30);
    assert_eq!(overview.timeline.apps[0].category, "work");
    assert_eq!(overview.timeline.apps[0].category_name, "工作");

    let empty = DaySources::default();
    let overview = build_day_overview(&OverviewInputs {
        date,
        today: &empty,
        previous_seven_days: &[],
        todos: &[],
        meetings: &[],
        sessions: &[],
        categories: categories_ref,
        category_of: resolver_ref,
    })
    .unwrap();
    assert_eq!(overview.timeline.granularity, GRANULARITY_NONE);
    assert!(!overview.timeline.aggregate_only);
    assert!(!overview.timeline.has_data);
    assert!(overview.timeline.apps.is_empty());
    assert!(overview.timeline.segments.is_empty());
    assert!(overview.timeline.minutes.is_empty());
    assert!(!overview.report.has_any_data);
    assert!(!overview.report.summary.has_data);
    assert!(!overview.report.network.has_data);
    assert!(overview.report.previous_seven_days.iter().all(|s| !s.has_data));
    assert_eq!(overview.report.last_week_same_day, None);
}

#[test]
fn previous_seven_days_and_last_week_same_day_comparisons() {
    let date = "2026-12-15";
    let key_bucket = |day: &str, keys: u64| Bucket {
        minute: local_secs(2026, 12, 15, 8, 0, 0),
        date: day.into(),
        app: "code.exe".into(),
        keys,
        clicks: 1,
        scrolls: 0,
        active_mask: 0b1,
    };
    let hourly = |day: &str, seconds: u64| HourlyBackupRow {
        date: day.into(),
        hour: 9,
        app: "code.exe".into(),
        seconds,
    };
    let previous = vec![
        (
            "2026-12-08".to_string(),
            DaySources {
                hourly: vec![hourly("2026-12-08", 600)],
                buckets: vec![key_bucket("2026-12-08", 10)],
                network: Some(DailyTraffic {
                    date: "2026-12-08".into(),
                    up_bytes: 5,
                    down_bytes: 7,
                }),
                ..Default::default()
            },
        ),
        (
            "2026-12-14".to_string(),
            DaySources {
                hourly: vec![hourly("2026-12-14", 300)],
                buckets: vec![key_bucket("2026-12-14", 20)],
                ..Default::default()
            },
        ),
    ];
    let today = DaySources {
        hourly: vec![hourly(date, 120)],
        buckets: vec![key_bucket(date, 30)],
        ..Default::default()
    };
    let meetings = vec![meeting_from_json(json!({
        "id": "m1",
        "title": "周会",
        "date": date,
        "start_time": "09:00",
        "duration_minutes": 30,
        "created_at": "2026-12-01T00:00:00+08:00",
        "updated_at": "2026-12-01T00:00:00+08:00",
    }))];
    let todos = vec![todo_from_json(json!({
        "id": "t1",
        "title": "计划项",
        "done": false,
        "created_at": "2026-12-01T00:00:00+08:00",
        "planned_date": date,
    }))];
    let categories = builtin_categories();
    let overview = build_day_overview(&OverviewInputs {
        date,
        today: &today,
        previous_seven_days: &previous,
        todos: &todos,
        meetings: &meetings,
        sessions: &[],
        categories: &categories,
        category_of: &resolver,
    })
    .unwrap();
    let report = &overview.report;
    assert_eq!(report.summary.keys, 30);
    assert_eq!(report.summary.planned_todo_count, 1);
    assert_eq!(report.summary.meeting_count, 1);
    assert_eq!(report.previous_seven_days.len(), 7);
    let first = &report.previous_seven_days[0];
    assert_eq!(first.date, "2026-12-08");
    assert!(first.has_data);
    assert_eq!(first.keys, 10);
    assert_eq!(first.foreground_seconds, 600);
    assert_eq!(first.network_up_bytes, 5);
    assert_eq!(first.input_active_seconds, 1);
    let second = &report.previous_seven_days[1];
    assert_eq!(second.date, "2026-12-09");
    assert!(!second.has_data);
    let last = &report.previous_seven_days[6];
    assert_eq!(last.date, "2026-12-14");
    assert!(last.has_data);
    assert_eq!(last.keys, 20);
    assert_eq!(last.foreground_seconds, 300);
    let last_week = report.last_week_same_day.as_ref().unwrap();
    assert_eq!(last_week.date, "2026-12-08");
    assert_eq!(last_week.keys, 10);

    // A week without any comparable day reports no last-week baseline.
    let overview = build_day_overview(&OverviewInputs {
        date,
        today: &today,
        previous_seven_days: &[],
        todos: &todos,
        meetings: &[],
        sessions: &[],
        categories: &categories,
        category_of: &resolver,
    })
    .unwrap();
    assert_eq!(overview.report.last_week_same_day, None);
    assert!(overview.report.previous_seven_days.iter().all(|s| !s.has_data));
}

#[test]
fn dense_day_and_invalid_dates_are_handled_deterministically() {
    let date = "2026-12-15";
    let day_start = day_bounds_secs(date).unwrap().0;
    let buckets: Vec<Bucket> = (0..1440)
        .map(|offset| Bucket {
            minute: day_start + offset * 60,
            date: date.into(),
            app: "code.exe".into(),
            keys: 1,
            clicks: 0,
            scrolls: 0,
            active_mask: 0b1,
        })
        .collect();
    let segments: Vec<ForegroundSegment> = (0..200)
        .map(|index| ForegroundSegment {
            start_secs: day_start + index * 60,
            end_secs: day_start + index * 60 + 30,
            app: "code.exe".into(),
        })
        .collect();
    let categories = builtin_categories();
    let sources = DaySources {
        buckets,
        segments,
        ..Default::default()
    };
    let overview = build_day_overview(&OverviewInputs {
        date,
        today: &sources,
        previous_seven_days: &[],
        todos: &[],
        meetings: &[],
        sessions: &[],
        categories: &categories,
        category_of: &resolver,
    })
    .unwrap();
    assert_eq!(overview.timeline.minutes.len(), 1440);
    assert_eq!(overview.timeline.input_active_seconds, 1440);
    assert_eq!(overview.timeline.granularity, GRANULARITY_SEGMENTS);
    assert_eq!(overview.timeline.foreground_seconds, 200 * 30);
    assert_eq!(overview.timeline.minutes[0].minute_of_day, 0);
    assert_eq!(overview.timeline.minutes[1439].minute_of_day, 1439);

    assert!(day_bounds_secs("2026-2-3").is_err());
    assert!(day_bounds_secs("2026-02-30").is_err());
    assert!(report_dates("0001-01-03").is_err());
    assert_eq!(report_dates("0001-01-10").unwrap().len(), 7);
}

#[test]
fn invalid_done_at_and_zero_activity_are_ignored() {
    let date = "2026-12-15";
    let todos = vec![todo_from_json(json!({
        "id": "bad-done",
        "title": "坏完成时间",
        "done": true,
        "created_at": "2026-12-01T00:00:00+08:00",
        "planned_date": date,
        "done_at": "not-a-date",
    }))];
    let sources = DaySources {
        buckets: vec![Bucket {
            minute: local_secs(2026, 12, 15, 9, 0, 0),
            date: date.into(),
            app: "code.exe".into(),
            keys: 0,
            clicks: 0,
            scrolls: 0,
            active_mask: 0,
        }],
        ..Default::default()
    };
    let categories = builtin_categories();
    let overview = build_day_overview(&OverviewInputs {
        date,
        today: &sources,
        previous_seven_days: &[],
        todos: &todos,
        meetings: &[],
        sessions: &[],
        categories: &categories,
        category_of: &resolver,
    })
    .unwrap();
    assert!(overview.timeline.minutes.is_empty());
    assert!(overview.report.completed_todos.is_empty());
    assert_eq!(overview.report.summary.completed_todo_count, 0);
    // The planned marker still exists even though done_at was malformed.
    assert_eq!(overview.timeline.todos.len(), 1);
    assert_eq!(overview.timeline.todos[0].kind, "planned");
}

#[test]
fn day_facts_attribute_done_at_to_local_calendar_day_across_utc_offset() {
    let date = "2026-12-28";
    let local_midnight = Local
        .with_ymd_and_hms(2026, 12, 28, 0, 30, 0)
        .single()
        .or_else(|| Local.with_ymd_and_hms(2026, 12, 28, 0, 30, 0).earliest())
        .unwrap();
    let utc_stamp = local_midnight.with_timezone(&chrono::Utc).to_rfc3339();
    let todo = todo_from_json(json!({
        "id": "t-zone",
        "title": "跨时区完成",
        "done": true,
        "created_at": "2026-12-01T00:00:00+08:00",
        "done_at": utc_stamp,
    }));
    let categories = builtin_categories();
    let empty = DaySources::default();
    let inputs = DayFactsInputs {
        date,
        sources: &empty,
        todos: &[todo],
        meetings: &[],
        sessions: &[],
        categories: &categories,
        category_of: &resolver,
    };
    let day = build_day_facts(&inputs).unwrap();
    assert_eq!(day.summary.date, date);
    assert!(day.summary.has_data);
    assert_eq!(day.summary.completed_todo_count, 1);

    let previous = DayFactsInputs {
        date: "2026-12-27",
        sources: &empty,
        todos: &[todo_from_json(json!({
            "id": "t-zone",
            "title": "跨时区完成",
            "done": true,
            "created_at": "2026-12-01T00:00:00+08:00",
            "done_at": utc_stamp,
        }))],
        meetings: &[],
        sessions: &[],
        categories: &categories,
        category_of: &resolver,
    };
    let previous_day = build_day_facts(&previous).unwrap();
    assert_eq!(previous_day.summary.completed_todo_count, 0);
    assert!(!previous_day.summary.has_data);
}
