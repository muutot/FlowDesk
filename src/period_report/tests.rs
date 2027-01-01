use super::*;
use crate::timeline::{DayFacts, ReportCategory, TimelineApp};
use chrono::NaiveDate;

fn date(value: &str) -> NaiveDate {
    parse_date(value).unwrap()
}

fn calendar_date(value: &str) -> String {
    format_date(date(value))
}

fn app(name: &str, category: &str, category_name: &str, color: &str, fg: u64) -> TimelineApp {
    TimelineApp {
        app: name.into(),
        category: category.into(),
        category_name: category_name.into(),
        color: color.into(),
        foreground_seconds: fg,
        active_seconds: fg / 2,
        keys: fg / 10,
        clicks: fg / 20,
        scrolls: fg / 40,
    }
}

fn facts(date_value: &str, active: bool, fg: u64) -> DayFacts {
    let apps = if active {
        vec![app(
            "code.exe",
            "code",
            "开发",
            "#38bdf8",
            fg,
        )]
    } else {
        Vec::new()
    };
    let categories = if active {
        vec![ReportCategory {
            id: "code".into(),
            name: "开发".into(),
            color: "#38bdf8".into(),
            seconds: fg,
        }]
    } else {
        Vec::new()
    };
    DayFacts {
        summary: DayReportSummary {
            date: date_value.into(),
            keys: if active { fg / 10 } else { 0 },
            clicks: if active { fg / 20 } else { 0 },
            scrolls: if active { fg / 40 } else { 0 },
            input_active_seconds: if active { fg / 2 } else { 0 },
            foreground_seconds: if active { fg } else { 0 },
            session_seconds: if active { 300 } else { 0 },
            planned_todo_count: if active { 1 } else { 0 },
            completed_todo_count: if active { 1 } else { 0 },
            meeting_count: if active { 1 } else { 0 },
            network_up_bytes: if active { 100 } else { 0 },
            network_down_bytes: if active { 200 } else { 0 },
            has_data: active,
        },
        apps,
        categories,
    }
}

fn facts_map(dates: &[(&str, u64)]) -> BTreeMap<String, DayFacts> {
    let mut map = BTreeMap::new();
    for (day, fg) in dates {
        map.insert((*day).to_string(), facts(day, true, *fg));
    }
    map
}

#[test]
fn week_and_month_bounds_use_local_calendar_keys_across_year_and_leap_boundaries() {
    let week = resolve_window(PeriodKind::Week, date("2027-01-01"), date("2027-01-01")).unwrap();
    assert_eq!(week.period_key, "2026-W53");
    assert_eq!(calendar_date(&week.period_start.to_string()), "2026-12-28");
    assert_eq!(calendar_date(&week.period_end.to_string()), "2027-01-03");
    assert!(week.in_progress);
    assert_eq!(week.range_start.to_string(), "2026-12-28");
    assert_eq!(week.range_end.to_string(), "2027-01-01");
    assert_eq!(week.range_days, 5);
    assert_eq!(week.comparison_start.to_string(), "2026-12-21");
    assert_eq!(week.comparison_end.to_string(), "2026-12-25");

    let next_week = resolve_window(
        PeriodKind::Week,
        date("2027-01-04"),
        date("2027-01-04"),
    )
    .unwrap();
    assert_eq!(next_week.period_key, "2027-W01");

    let leap_feb = resolve_window(
        PeriodKind::Month,
        date("2028-02-29"),
        date("2028-02-29"),
    )
    .unwrap();
    assert_eq!(leap_feb.period_key, "2028-02");
    assert_eq!(leap_feb.period_start.to_string(), "2028-02-01");
    assert_eq!(leap_feb.period_end.to_string(), "2028-02-29");
    assert_eq!(leap_feb.range_days, 29);
    assert_eq!(leap_feb.comparison_start.to_string(), "2028-01-01");
    assert_eq!(leap_feb.comparison_end.to_string(), "2028-01-29");

    let dec = resolve_window(
        PeriodKind::Month,
        date("2026-12-31"),
        date("2026-12-31"),
    )
    .unwrap();
    assert_eq!(dec.period_key, "2026-12");
    assert_eq!(dec.period_end.to_string(), "2026-12-31");
    // December 31 is in progress with 31 elapsed days while November has 30,
    // so the equal-length comparison falls back to Oct 31 - Nov 30.
    assert_eq!(dec.comparison_start.to_string(), "2026-10-31");
    assert_eq!(dec.comparison_end.to_string(), "2026-11-30");

    assert!(resolve_window(PeriodKind::Week, date("2027-01-04"), date("2027-01-03")).is_err());
}

#[test]
fn in_progress_comparisons_are_always_ended_and_equal_length() {
    // Week: Wednesday elapsed 3 days compares last week's Monday-Wednesday.
    let week = resolve_window(PeriodKind::Week, date("2026-12-30"), date("2026-12-30")).unwrap();
    assert!(week.in_progress);
    assert_eq!(week.range_start.to_string(), "2026-12-28");
    assert_eq!(week.range_end.to_string(), "2026-12-30");
    assert_eq!(week.range_days, 3);
    assert_eq!(week.comparison_start.to_string(), "2026-12-21");
    assert_eq!(week.comparison_end.to_string(), "2026-12-23");
    assert_eq!(days_inclusive(week.comparison_start, week.comparison_end), 3);
    assert!(week.comparison_end < week.period_start);

    // Month prefix fits in the previous month.
    let month = resolve_window(PeriodKind::Month, date("2027-01-15"), date("2027-01-15")).unwrap();
    assert_eq!(month.range_days, 15);
    assert_eq!(month.comparison_start.to_string(), "2026-12-01");
    assert_eq!(month.comparison_end.to_string(), "2026-12-15");
    assert_eq!(days_inclusive(month.comparison_start, month.comparison_end), 15);
    assert!(month.comparison_end < month.period_start);

    // March 30 elapsed 30 days > February's 28 days: fall back to the ended
    // equal-length span Jan 30 - Feb 28.
    let long_month =
        resolve_window(PeriodKind::Month, date("2027-03-30"), date("2027-03-30")).unwrap();
    assert_eq!(long_month.range_days, 30);
    assert_eq!(long_month.comparison_start.to_string(), "2027-01-30");
    assert_eq!(long_month.comparison_end.to_string(), "2027-02-28");
    assert_eq!(
        days_inclusive(long_month.comparison_start, long_month.comparison_end),
        30
    );
    assert!(long_month.comparison_end < long_month.period_start);

    // Completed periods compare the full previous period.
    let ended_week =
        resolve_window(PeriodKind::Week, date("2026-12-30"), date("2027-01-04")).unwrap();
    assert!(!ended_week.in_progress);
    assert_eq!(ended_week.period_key, "2026-W53");
    assert_eq!(ended_week.comparison_start.to_string(), "2026-12-21");
    assert_eq!(ended_week.comparison_end.to_string(), "2026-12-27");

    let ended_month =
        resolve_window(PeriodKind::Month, date("2027-03-10"), date("2027-04-01")).unwrap();
    assert!(!ended_month.in_progress);
    assert_eq!(ended_month.range_start.to_string(), "2027-03-01");
    assert_eq!(ended_month.range_end.to_string(), "2027-03-31");
    assert_eq!(ended_month.comparison_start.to_string(), "2027-02-01");
    assert_eq!(ended_month.comparison_end.to_string(), "2027-02-28");
}

#[test]
fn week_threshold_three_and_month_threshold_ten_gate_full_reports() {
    let week_window =
        resolve_window(PeriodKind::Week, date("2026-12-30"), date("2027-01-02")).unwrap();
    let two_active = facts_map(&[("2026-12-28", 100), ("2026-12-29", 200)]);
    let short = build_period_snapshot(&week_window, "2027-01-02T10:00:00+08:00", 1, &two_active)
        .unwrap();
    assert_eq!(short.status, "insufficient");
    assert_eq!(short.active_days, 2);
    assert_eq!(short.threshold_active_days, 3);
    assert!(short.summary.is_none());
    assert!(short.days.is_empty());
    assert!(short.apps.is_empty());
    assert!(short.comparison.is_none());
    assert!(short.note.contains("2 个活跃日"));
    assert!(short.note.contains("3 个活跃日"));

    let three_active = facts_map(&[
        ("2026-12-28", 100),
        ("2026-12-29", 200),
        ("2026-12-30", 300),
    ]);
    let ready = build_period_snapshot(&week_window, "2027-01-02T10:00:00+08:00", 2, &three_active)
        .unwrap();
    assert_eq!(ready.status, "ready");
    assert_eq!(ready.active_days, 3);
    assert_eq!(ready.days.len(), 6);
    let summary = ready.summary.as_ref().unwrap();
    assert_eq!(summary.foreground_seconds, 600);
    assert_eq!(summary.keys, 60);
    assert_eq!(summary.session_seconds, 900);
    assert_eq!(summary.network_down_bytes, 600);
    let comparison = ready.comparison.as_ref().unwrap();
    assert_eq!(comparison.range_start, "2026-12-21");
    assert_eq!(comparison.range_end, "2026-12-26");
    assert_eq!(comparison.summary.foreground_seconds, 0);

    let month_window =
        resolve_window(PeriodKind::Month, date("2027-01-15"), date("2027-01-15")).unwrap();
    let nine_dates: Vec<String> = (1..=9)
        .map(|day| format!("2027-01-{day:02}"))
        .collect();
    let nine: BTreeMap<String, DayFacts> = nine_dates
        .iter()
        .map(|day| (day.clone(), facts(day, true, 10)))
        .collect();
    let month_short =
        build_period_snapshot(&month_window, "2027-01-15T10:00:00+08:00", 1, &nine).unwrap();
    assert_eq!(month_short.status, "insufficient");
    assert_eq!(month_short.active_days, 9);
    assert_eq!(month_short.threshold_active_days, 10);

    let mut ten = nine;
    ten.insert("2027-01-10".into(), facts("2027-01-10", true, 10));
    let month_ready =
        build_period_snapshot(&month_window, "2027-01-15T10:00:00+08:00", 1, &ten).unwrap();
    assert_eq!(month_ready.status, "ready");
    assert_eq!(month_ready.active_days, 10);
    assert_eq!(month_ready.summary.as_ref().unwrap().foreground_seconds, 100);
    assert_eq!(
        month_ready.comparison.as_ref().unwrap().range_end,
        "2026-12-15"
    );
}

#[test]
fn snapshot_freezes_app_names_categories_and_definitions() {
    let window = resolve_window(PeriodKind::Week, date("2026-12-30"), date("2027-01-02")).unwrap();
    let old_facts = BTreeMap::from([
        (
            "2026-12-28".to_string(),
            DayFacts {
                summary: facts("2026-12-28", true, 100).summary,
                apps: vec![app("code.exe", "work", "旧分类", "#111111", 100)],
                categories: vec![ReportCategory {
                    id: "work".into(),
                    name: "旧分类".into(),
                    color: "#111111".into(),
                    seconds: 100,
                }],
            },
        ),
        ("2026-12-29".into(), facts("2026-12-29", true, 50)),
        ("2026-12-30".into(), facts("2026-12-30", true, 50)),
    ]);
    let snapshot =
        build_period_snapshot(&window, "2027-01-02T10:00:00+08:00", 1, &old_facts).unwrap();
    let stored = serde_json::to_string(&snapshot).unwrap();
    assert!(stored.contains("旧分类"));
    assert!(stored.contains("#111111"));
    assert!(snapshot
        .definitions
        .iter()
        .any(|item| item.contains("门槛")));

    // Changing the live facts later never mutates the already-built snapshot.
    let mut new_facts = old_facts;
    new_facts.insert(
        "2026-12-29".into(),
        DayFacts {
            summary: facts("2026-12-29", true, 50).summary,
            apps: vec![app("code.exe", "work", "新分类", "#222222", 50)],
            categories: vec![ReportCategory {
                id: "work".into(),
                name: "新分类".into(),
                color: "#222222".into(),
                seconds: 50,
            }],
        },
    );
    let rebuilt =
        build_period_snapshot(&window, "2027-01-02T11:00:00+08:00", 2, &new_facts).unwrap();
    assert_eq!(snapshot.apps[0].category_name, "旧分类");
    assert_eq!(snapshot.categories[0].name, "旧分类");
    assert_eq!(snapshot.definitions.len(), 7);
    assert_eq!(rebuilt.revision, 2);
    assert_eq!(rebuilt.apps[0].category_name, "旧分类");
}

#[test]
fn store_keeps_old_snapshots_and_persists_weekly_reviews_separately() {
    let dir = crate::runtime::tests::config_test_dir("period-report-store");
    let window = resolve_window(PeriodKind::Week, date("2026-12-30"), date("2027-01-02")).unwrap();
    let facts = facts_map(&[
        ("2026-12-28", 100),
        ("2026-12-29", 200),
        ("2026-12-30", 300),
    ]);
    let mut store = PeriodReportsFile::default();
    for revision in 1..=2 {
        let snapshot = build_period_snapshot(
            &window,
            &format!("2027-01-02T1{revision}:00:00+08:00"),
            revision,
            &facts,
        )
        .unwrap();
        store.push_snapshot(snapshot);
        save_period_reports(&dir, &store).unwrap();
    }
    let loaded = load_period_reports(&dir).unwrap();
    assert_eq!(loaded.snapshots.len(), 2);
    assert_eq!(loaded.next_revision(PeriodKind::Week, "2026-W53"), 3);
    assert_eq!(
        loaded
            .latest_for_period(PeriodKind::Week, "2026-W53")
            .unwrap()
            .revision,
        2
    );
    let history = loaded.history_for_period(PeriodKind::Week, "2026-W53");
    assert_eq!(
        history.iter().map(|item| item.revision).collect::<Vec<_>>(),
        vec![2, 1]
    );

    let mut review_store = loaded;
    let record = WeeklyReviewRecord {
        week_start: normalize_week_start("2027-01-01").unwrap(),
        updated_at: "2027-01-02T10:30:00+08:00".into(),
        decisions: vec![WeeklyReviewDecisionRecord {
            id: "1-0".into(),
            at: "2027-01-02T10:30:00+08:00".into(),
            step: "next_week".into(),
            target_id: Some("todo-1".into()),
            target_title: Some("写周报".into()),
            decision: "选为重点".into(),
            note: "先做数据部分".into(),
        }],
    };
    assert_eq!(record.week_start, "2026-12-28");
    review_store.upsert_weekly_review(record);
    save_period_reports(&dir, &review_store).unwrap();

    let reloaded = load_period_reports(&dir).unwrap();
    let review = reloaded.weekly_review("2026-12-28");
    assert_eq!(review.decisions.len(), 1);
    assert_eq!(review.decisions[0].target_title.as_deref(), Some("写周报"));
    assert_eq!(review.decisions[0].decision, "选为重点");
    assert!(reloaded.weekly_review("2027-01-04").decisions.is_empty());

    // The independent report store must never create or change todos.json.
    assert!(dir.join("reports.json").exists());
    assert!(!dir.join("todos.json").exists());
    let raw: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("reports.json")).unwrap()).unwrap();
    assert_eq!(raw["schemaVersion"], 1);
}

#[test]
fn invalid_review_decisions_and_snapshot_files_are_rejected() {
    let mut record = WeeklyReviewRecord {
        week_start: "2026-12-28".into(),
        updated_at: "2027-01-02T10:30:00+08:00".into(),
        decisions: vec![WeeklyReviewDecisionRecord {
            id: "1".into(),
            at: "2027-01-02T10:30:00+08:00".into(),
            step: "unknown".into(),
            target_id: None,
            target_title: None,
            decision: "保持".into(),
            note: String::new(),
        }],
    };
    let mut file = PeriodReportsFile::default();
    file.weekly_reviews.push(record.clone());
    assert!(normalize_period_reports_file(file.clone()).is_err());

    record.decisions[0].step = "load".into();
    file.weekly_reviews = vec![record];
    assert!(normalize_period_reports_file(file.clone()).is_ok());

    file.schema_version = 2;
    assert!(normalize_period_reports_file(file).is_err());
    assert!(parse_period_reports_text("{not json").is_err());
}

#[test]
fn snapshot_history_is_capped_per_period() {
    let window = resolve_window(PeriodKind::Week, date("2026-12-30"), date("2027-01-02")).unwrap();
    let facts = facts_map(&[
        ("2026-12-28", 100),
        ("2026-12-29", 200),
        ("2026-12-30", 300),
    ]);
    let mut store = PeriodReportsFile::default();
    for revision in 1..=(MAX_SNAPSHOTS_PER_PERIOD as u32 + 3) {
        let snapshot = build_period_snapshot(&window, "2027-01-02T10:00:00+08:00", revision, &facts)
            .unwrap();
        store.push_snapshot(snapshot);
    }
    assert_eq!(store.snapshots.len(), MAX_SNAPSHOTS_PER_PERIOD);
    assert_eq!(store.next_revision(PeriodKind::Week, "2026-W53"), 24);
    assert!(store
        .history_for_period(PeriodKind::Week, "2026-W53")
        .iter()
        .all(|snapshot| snapshot.revision >= 4));
}
