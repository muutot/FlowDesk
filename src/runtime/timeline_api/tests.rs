use super::*;
use crate::foreground_time::HourlyBackupRow;
use crate::meeting::{MeetingInput, MeetingItem, MeetingStore};
use crate::network_monitor::DailyTraffic;
use crate::sessions::ManualTaskSessionInput;
use crate::timeline::{GRANULARITY_HOURLY, GRANULARITY_NONE, GRANULARITY_SEGMENTS};
use crate::todo::{TodoInput, TodoItem, TodoStore};
use chrono::{Datelike, TimeZone};

fn local_secs(y: i32, m: u32, d: u32, h: u32, min: u32, s: u32) -> i64 {
    Local
        .with_ymd_and_hms(y, m, d, h, min, s)
        .single()
        .or_else(|| Local.with_ymd_and_hms(y, m, d, h, min, s).earliest())
        .or_else(|| Local.with_ymd_and_hms(y, m, d, h, min, s).latest())
        .unwrap()
        .timestamp()
}

#[test]
fn day_overview_merges_activity_segments_sessions_todos_and_meetings() {
    let rt = crate::runtime::tests::runtime();
    let today = Local::now().date_naive();
    let date = today.format("%Y-%m-%d").to_string();
    let last_week = today.checked_sub_days(chrono::Days::new(7)).unwrap();
    let last_week_date = last_week.format("%Y-%m-%d").to_string();
    let t9 = local_secs(today.year(), today.month(), today.day(), 9, 0, 0);
    rt.foreground
        .on_focus_change(Arc::from("code.exe"), 0, t9)
        .unwrap();
    rt.foreground
        .on_focus_change(Arc::from("chrome.exe"), 0, t9 + 10)
        .unwrap();
    rt.foreground.finish_at(t9 + 20).unwrap();

    // Pending (unflushed) activity buckets are included and deduplicated.
    {
        let mut data = rt.data.write();
        data.record_event_on_day_for_test(
            &date,
            t9 + 10,
            "a",
            crate::data::EventKind::Keyboard,
            &Arc::from("code.exe"),
        );
        data.record_event_on_day_for_test(
            &date,
            t9 + 20,
            "left",
            crate::data::EventKind::MouseClick,
            &Arc::from("code.exe"),
        );
        data.record_event_on_day_for_test(
            &date,
            t9 + 70,
            "b",
            crate::data::EventKind::Keyboard,
            &Arc::from("chrome.exe"),
        );
        // A previous-day bucket feeds the 7-day baseline and last-week slot.
        data.record_event_on_day_for_test(
            &last_week_date,
            local_secs(
                last_week.year(),
                last_week.month(),
                last_week.day(),
                10,
                0,
                0,
            ) + 5,
            "c",
            crate::data::EventKind::Keyboard,
            &Arc::from("code.exe"),
        );
    }
    rt.network
        .import_backup(
            &[DailyTraffic {
                date: date.clone(),
                up_bytes: 123,
                down_bytes: 456,
            }],
            ImportMode::Overwrite,
        )
        .unwrap();

    let dir = crate::runtime::tests::config_test_dir("timeline-overview");
    let todo_store = TodoStore::load(dir.join("todos.json"));
    let planned = todo_store
        .create(TodoInput {
            title: "写日报".into(),
            planned_date: Some(date.clone()),
            due_date: Some(date.clone()),
            due_time: Some("18:00".into()),
            ..Default::default()
        })
        .unwrap();
    let done = todo_store
        .create(TodoInput {
            title: "完成任务".into(),
            planned_date: Some(date.clone()),
            ..Default::default()
        })
        .unwrap();
    let done_id = done.id.clone();
    // Mark done through the store so done_at is a real local RFC3339 stamp.
    todo_store.set_done(&done_id, true).unwrap();
    let mut todos: Vec<TodoItem> = todo_store.list_active();
    todos.extend(todo_store.list_completed());
    let meeting_store = MeetingStore::load(dir.join("meetings.json"));
    let meeting: MeetingItem = meeting_store
        .create(MeetingInput {
            title: "站会".into(),
            date: date.clone(),
            start_time: "09:30".into(),
            duration_minutes: 30,
            ..Default::default()
        })
        .unwrap();

    let start_ms = t9 * 1000 + 600_000;
    let end_ms = t9 * 1000 + 900_000;
    rt.sessions
        .lock()
        .add_manual_session(
            &ManualTaskSessionInput {
                todo_id: planned.id.clone(),
                started_at_ms: start_ms,
                ended_at_ms: end_ms,
                note: Some("timeline".into()),
            },
            end_ms,
            &BTreeMap::new(),
        )
        .unwrap();

    let overview = rt.day_overview(&date, &todos, &[meeting]).unwrap();
    let timeline = &overview.timeline;
    assert_eq!(timeline.date, date);
    assert_eq!(timeline.granularity, GRANULARITY_SEGMENTS);
    assert!(!timeline.aggregate_only);
    assert_eq!(timeline.foreground_seconds, 20);
    assert_eq!(timeline.segments.len(), 2);
    assert_eq!(timeline.segments[0].app, "code.exe");
    assert_eq!(timeline.segments[0].end_secs, t9 + 10);
    assert_eq!(timeline.segments[1].app, "chrome.exe");
    assert_eq!(timeline.segments[1].end_secs, t9 + 20);
    assert_eq!(timeline.hourly.len(), 2, "{:?}", timeline.hourly);
    assert_eq!(timeline.apps.len(), 2);
    assert_eq!(timeline.input_active_seconds, 3);
    assert!(timeline.minutes.len() >= 1);
    assert_eq!(timeline.meetings.len(), 1);
    assert_eq!(timeline.meetings[0].title, "站会");
    assert_eq!(timeline.meetings[0].start_minute, 570);
    assert_eq!(timeline.sessions.len(), 1);
    assert_eq!(timeline.sessions[0].todo_id, planned.id);
    assert_eq!(timeline.sessions[0].title.as_deref(), Some("写日报"));
    assert_eq!(timeline.sessions[0].seconds, 300);
    assert!(timeline.has_data);

    let report = &overview.report;
    assert!(report.has_any_data);
    assert_eq!(report.summary.foreground_seconds, 20);
    assert_eq!(report.summary.session_seconds, 300);
    assert_eq!(report.summary.network_up_bytes, 123);
    assert_eq!(report.summary.network_down_bytes, 456);
    assert!(report.network.has_data);
    assert!(report.summary.keys >= 2);
    assert_eq!(report.summary.planned_todo_count, 2);
    assert!(report.summary.completed_todo_count >= 1);
    assert_eq!(report.summary.meeting_count, 1);
    assert_eq!(report.previous_seven_days.len(), 7);
    let last_week = report.last_week_same_day.as_ref().expect("2026-12-08 has data");
    assert_eq!(last_week.date, last_week_date);
    assert!(last_week.keys >= 1);
    assert!(report
        .planned_todos
        .iter()
        .any(|item| item.id == planned.id && item.title == "写日报"));
    assert!(report
        .completed_todos
        .iter()
        .any(|item| item.id == done_id && item.done));
    assert_eq!(report.meetings.len(), 1);
    assert_eq!(report.sessions.len(), 1);
    assert_eq!(report.apps.first().unwrap().app, "code.exe");
    assert!(!report.categories.is_empty());
}

#[test]
fn day_overview_reports_hourly_only_for_old_or_restored_days() {
    let rt = crate::runtime::tests::runtime();
    let date = "2026-11-20";
    rt.foreground
        .import_backup(
            &[crate::foreground_time::UsageBackupRow {
                date: date.into(),
                app: "code.exe".into(),
                seconds: 180,
            }],
            ImportMode::Overwrite,
        )
        .unwrap();
    rt.foreground
        .replace_hourly(&[HourlyBackupRow {
            date: date.into(),
            hour: 10,
            app: "code.exe".into(),
            seconds: 180,
        }])
        .unwrap();
    let overview = rt.day_overview(date, &[], &[]).unwrap();
    assert_eq!(overview.timeline.granularity, GRANULARITY_HOURLY);
    assert!(overview.timeline.aggregate_only);
    assert!(overview.timeline.segments.is_empty());
    assert_eq!(overview.timeline.hourly.len(), 1);
    assert_eq!(overview.timeline.apps[0].foreground_seconds, 180);
    assert_eq!(overview.report.summary.foreground_seconds, 180);
    assert!(overview.report.has_any_data);
}

#[test]
fn day_overview_empty_and_invalid_dates() {
    let rt = crate::runtime::tests::runtime();
    let today = Local::now().format("%Y-%m-%d").to_string();
    let overview = rt.day_overview(&today, &[], &[]).unwrap();
    assert_eq!(overview.timeline.has_data, false);
    assert_eq!(overview.report.has_any_data, false);
    assert_eq!(overview.timeline.granularity, GRANULARITY_NONE);
    assert_eq!(overview.report.previous_seven_days.len(), 7);
    assert!(rt.day_overview("2026-2-3", &[], &[]).is_err());
    assert!(rt.day_overview("2026-02-30", &[], &[]).is_err());
    assert!(rt.day_overview("0001-01-03", &[], &[]).is_err());
}
