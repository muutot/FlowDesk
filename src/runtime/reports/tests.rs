use super::*;
use crate::categories::{CategoryInput, CategoryPatch};
use crate::foreground_time::HourlyBackupRow;
use chrono::NaiveDate;

fn local_date(value: &str) -> NaiveDate {
    period_report::parse_date(value).unwrap()
}

fn seed_hourly(rt: &Runtime, dates: &[&str]) {
    let rows: Vec<HourlyBackupRow> = dates
        .iter()
        .map(|date| HourlyBackupRow {
            date: (*date).to_string(),
            hour: 9,
            app: "code.exe".into(),
            seconds: 600,
        })
        .collect();
    rt.foreground.replace_hourly(&rows).unwrap();
}

#[test]
fn snapshot_generation_freezes_names_and_regeneration_keeps_old_snapshots() {
    let dir = crate::runtime::tests::config_test_dir("period-report-runtime");
    let mut rt = crate::runtime::tests::runtime();
    rt.data_dir = dir.clone();
    seed_hourly(&rt, &["2026-12-28", "2026-12-29", "2026-12-30"]);
    let categories = rt.foreground.store().categories();
    categories
        .create_category(CategoryInput {
            id: "work".into(),
            name: "旧分类".into(),
            color: "#111111".into(),
        })
        .unwrap();
    categories.assign_app("code.exe", "work").unwrap();

    let first = rt
        .open_period_report(
            "week",
            "2026-12-30",
            false,
            local_date("2026-12-30"),
            "2026-12-30T18:00:00+08:00",
            &[],
            &[],
        )
        .unwrap();
    assert_eq!(first.current.status, "ready");
    assert_eq!(first.current.revision, 1);
    assert_eq!(first.current.active_days, 3);
    assert_eq!(first.current.range_start, "2026-12-28");
    assert_eq!(first.current.range_end, "2026-12-30");
    assert_eq!(first.current.comparison_start, "2026-12-21");
    assert_eq!(first.current.comparison_end, "2026-12-23");
    assert_eq!(first.current.apps[0].category_name, "旧分类");
    assert_eq!(first.current.categories[0].color, "#111111");
    assert_eq!(first.history.len(), 1);

    categories
        .update_category(
            "work",
            CategoryPatch {
                name: Some("新分类".into()),
                color: Some("#222222".into()),
            },
        )
        .unwrap();

    // Opening without regeneration returns the frozen snapshot untouched even
    // after the live category name changed and a later day elapsed.
    let frozen = rt
        .open_period_report(
            "week",
            "2026-12-30",
            false,
            local_date("2027-01-01"),
            "2027-01-01T09:00:00+08:00",
            &[],
            &[],
        )
        .unwrap();
    assert_eq!(frozen.current.id, first.current.id);
    assert_eq!(frozen.current.revision, 1);
    assert_eq!(frozen.current.range_end, "2026-12-30");
    assert_eq!(frozen.current.apps[0].category_name, "旧分类");
    assert_eq!(frozen.history.len(), 1);

    let regenerated = rt
        .open_period_report(
            "week",
            "2026-12-30",
            true,
            local_date("2027-01-01"),
            "2027-01-01T09:00:00+08:00",
            &[],
            &[],
        )
        .unwrap();
    assert_eq!(regenerated.current.revision, 2);
    assert_eq!(regenerated.current.range_end, "2027-01-01");
    assert_eq!(regenerated.current.apps[0].category_name, "新分类");
    assert_eq!(regenerated.current.categories[0].color, "#222222");
    assert_eq!(regenerated.history.len(), 2);
    let old = regenerated
        .history
        .iter()
        .find(|snapshot| snapshot.revision == 1)
        .unwrap();
    assert_eq!(old.apps[0].category_name, "旧分类");
    assert_eq!(old.range_end, "2026-12-30");

    assert!(dir.join("reports.json").exists());
    assert!(!dir.join("todos.json").exists());
}

#[test]
fn insufficient_week_returns_short_note_without_full_stats() {
    let dir = crate::runtime::tests::config_test_dir("period-report-short");
    let mut rt = crate::runtime::tests::runtime();
    rt.data_dir = dir;
    seed_hourly(&rt, &["2026-12-28", "2026-12-29"]);
    let bundle = rt
        .open_period_report(
            "week",
            "2026-12-30",
            false,
            local_date("2026-12-30"),
            "2026-12-30T18:00:00+08:00",
            &[],
            &[],
        )
        .unwrap();
    assert_eq!(bundle.current.status, "insufficient");
    assert_eq!(bundle.current.active_days, 2);
    assert!(bundle.current.summary.is_none());
    assert!(bundle.current.days.is_empty());
    assert!(bundle.current.comparison.is_none());
    assert!(bundle.current.note.contains("3 个活跃日"));
}

#[test]
fn weekly_review_decisions_persist_and_invalid_decisions_do_not_overwrite() {
    let dir = crate::runtime::tests::config_test_dir("period-review-runtime");
    let mut rt = crate::runtime::tests::runtime();
    rt.data_dir = dir.clone();
    assert_eq!(
        rt.get_weekly_review("2027-01-01").unwrap().week_start,
        "2026-12-28"
    );

    let decisions = vec![WeeklyReviewDecisionRecord {
        id: "1-0".into(),
        at: "2027-01-02T10:00:00+08:00".into(),
        step: "overdue".into(),
        target_id: Some("todo-1".into()),
        target_title: Some("补交周报".into()),
        decision: "补做".into(),
        note: "周六上午完成".into(),
    }];
    let saved = rt
        .save_weekly_review("2027-01-01", decisions.clone(), "2027-01-02T10:00:00+08:00")
        .unwrap();
    assert_eq!(saved.week_start, "2026-12-28");
    assert_eq!(saved.decisions, decisions);
    assert!(dir.join("reports.json").exists());
    assert!(!dir.join("todos.json").exists());

    let loaded = rt.get_weekly_review("2026-12-28").unwrap();
    assert_eq!(loaded.decisions.len(), 1);
    assert_eq!(loaded.decisions[0].target_title.as_deref(), Some("补交周报"));
    assert_eq!(loaded.updated_at, "2027-01-02T10:00:00+08:00");

    let invalid = vec![WeeklyReviewDecisionRecord {
        id: "2-0".into(),
        at: "2027-01-02T11:00:00+08:00".into(),
        step: "nonsense".into(),
        target_id: None,
        target_title: None,
        decision: "保持".into(),
        note: String::new(),
    }];
    assert!(rt
        .save_weekly_review("2026-12-28", invalid, "2027-01-02T11:00:00+08:00")
        .is_err());
    assert_eq!(rt.get_weekly_review("2026-12-28").unwrap().decisions, decisions);

    let replaced = rt
        .save_weekly_review("2026-12-28", Vec::new(), "2027-01-02T12:00:00+08:00")
        .unwrap();
    assert!(replaced.decisions.is_empty());
    assert_eq!(replaced.updated_at, "2027-01-02T12:00:00+08:00");
}
