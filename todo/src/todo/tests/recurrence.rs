use super::*;

#[test]
fn next_occurrence_keeps_monthly_anchor_and_short_month_end() {
    assert_eq!(
        next_occurrence("2026-01-31", "monthly", Some(31)),
        Some("2026-02-28".to_string())
    );
    assert_eq!(
        next_occurrence("2024-01-31", "monthly", Some(31)),
        Some("2024-02-29".to_string())
    );
    assert_eq!(
        next_occurrence("2026-11-30", "monthly", Some(30)),
        Some("2026-12-30".to_string())
    );
    assert_eq!(
        next_occurrence("2026-12-31", "monthly", Some(31)),
        Some("2027-01-31".to_string())
    );
    assert_eq!(
        next_occurrence("2026-02-28", "monthly", Some(31)),
        Some("2026-03-31".to_string())
    );
    assert_eq!(
        next_occurrence("2026-04-30", "monthly", Some(31)),
        Some("2026-05-31".to_string())
    );
}

#[test]
fn monthly_series_returns_to_anchor_after_short_month() {
    let dir = TempDir::new("monthly-anchor-series");
    let s = store(&dir);
    let created = s
        .create(TodoInput {
            title: "月底对账".to_string(),
            due_date: Some("2026-01-31".to_string()),
            repeat_rule: Some("monthly".to_string()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(created.recurrence_anchor_day, Some(31));
    let mut current = created;
    for expected in ["2026-02-28", "2026-03-31", "2026-04-30", "2026-05-31"] {
        s.set_done(&current.id, true).unwrap();
        let next = s
            .list()
            .into_iter()
            .find(|item| {
                !item.done
                    && item.title == "月底对账"
                    && item.due_date.as_deref() == Some(expected)
            })
            .unwrap_or_else(|| panic!("missing occurrence {expected}"));
        assert_eq!(next.recurrence_anchor_day, Some(31));
        current = next;
    }
}

#[test]
fn monthly_series_anchor_survives_leap_february() {
    let dir = TempDir::new("monthly-anchor-leap");
    let s = store(&dir);
    let created = s
        .create(TodoInput {
            title: "闰年对账".to_string(),
            due_date: Some("2024-01-31".to_string()),
            repeat_rule: Some("monthly".to_string()),
            ..Default::default()
        })
        .unwrap();
    s.set_done(&created.id, true).unwrap();
    let feb = s
        .list()
        .into_iter()
        .find(|item| !item.done && item.due_date.as_deref() == Some("2024-02-29"))
        .unwrap();
    assert_eq!(feb.recurrence_anchor_day, Some(31));
    s.set_done(&feb.id, true).unwrap();
    let mar = s
        .list()
        .into_iter()
        .find(|item| !item.done && item.due_date.as_deref() == Some("2024-03-31"))
        .unwrap();
    assert_eq!(mar.recurrence_anchor_day, Some(31));
}

#[test]
fn import_rejects_invalid_monthly_anchor() {
    let dir = TempDir::new("monthly-anchor-invalid");
    let s = store(&dir);
    let payload = |rule: &str, day: u32| {
        serde_json::json!({
            "version": TODO_SCHEMA_VERSION,
            "items": [{
                "id": "bad-anchor",
                "title": "坏锚点",
                "done": false,
                "created_at": "2026-01-01T09:00:00+08:00",
                "due_date": "2026-01-31",
                "repeat_rule": rule,
                "recurrence_anchor_day": day
            }]
        })
        .to_string()
    };
    assert_eq!(
        s.import_json(&payload("monthly", 32)).unwrap_err(),
        "重复锚点日期无效"
    );
    assert_eq!(
        s.import_json(&payload("daily", 15)).unwrap_err(),
        "重复锚点只能用于有截止日期的每月重复待办"
    );
    assert!(s.list().is_empty());
}

#[test]
fn monthly_anchor_is_derived_for_legacy_import_and_load() {
    let legacy = serde_json::json!({
        "version": 6,
        "items": [{
            "id": "legacy",
            "title": "旧每月任务",
            "done": false,
            "created_at": "2026-01-01T09:00:00+08:00",
            "due_date": "2026-01-31",
            "repeat_rule": "monthly"
        }]
    })
    .to_string();
    let dir = TempDir::new("monthly-anchor-legacy-import");
    let s = store(&dir);
    s.import_json(&legacy).unwrap();
    let imported = s.list();
    assert_eq!(imported[0].recurrence_anchor_day, Some(31));
    assert!(s.export_json().unwrap().contains("\"recurrence_anchor_day\": 31"));

    let dir = TempDir::new("monthly-anchor-legacy-load");
    fs::write(dir.file(), legacy).unwrap();
    let loaded = store(&dir).list();
    assert_eq!(loaded[0].recurrence_anchor_day, Some(31));
}

#[test]
fn update_recomputes_anchor_only_when_schedule_changes() {
    let dir = TempDir::new("monthly-anchor-update");
    let s = store(&dir);
    let item = s
        .create(TodoInput {
            title: "每月任务".to_string(),
            due_date: Some("2026-01-31".to_string()),
            repeat_rule: Some("monthly".to_string()),
            ..Default::default()
        })
        .unwrap();
    let titled = s
        .update(
            &item.id,
            TodoPatch {
                title: Some("改名".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(titled.recurrence_anchor_day, Some(31));

    let moved = s
        .update(
            &item.id,
            TodoPatch {
                due_date: Some(Some("2026-02-15".to_string())),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(moved.recurrence_anchor_day, Some(15));

    let daily = s
        .update(
            &item.id,
            TodoPatch {
                repeat_rule: Some(Some("daily".to_string())),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(daily.recurrence_anchor_day, None);

    let monthly_again = s
        .update(
            &item.id,
            TodoPatch {
                repeat_rule: Some(Some("monthly".to_string())),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(monthly_again.recurrence_anchor_day, Some(15));
}

#[test]
fn repeating_task_schedules_next_occurrence() {
    let dir = TempDir::new("repeat-task");
    let s = store(&dir);
    let item = s.create(TodoInput {
        title: "每日站会".to_string(),
        due_date: Some("2026-12-09".to_string()),
        repeat_rule: Some("daily".to_string()),
        ..Default::default()
    }).unwrap();
    s.set_done(&item.id, true).unwrap();
    let items = s.list();
    let next = items.iter().find(|i| i.id != item.id && i.title == "每日站会").unwrap();
    assert_eq!(next.due_date.as_deref(), Some("2026-12-10"));
    assert!(!next.done);
    assert_eq!(s.list().len(), 2);
}

#[test]
fn repeating_completion_is_idempotent() {
    let dir = TempDir::new("repeat-idempotent");
    let s = store(&dir);
    let item = s.create(TodoInput {
        title: "每日站会".to_string(),
        due_date: Some("2026-12-09".to_string()),
        repeat_rule: Some("daily".to_string()),
        ..Default::default()
    }).unwrap();
    let first = s.set_done(&item.id, true).unwrap();
    let again = s.set_done(&item.id, true).unwrap();
    let items = s.list();
    let next: Vec<_> = items.iter().filter(|i| i.id != item.id && i.title == "每日站会").collect();
    assert_eq!(items.len(), 2, "重复完成不得生成多个后续实例");
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].due_date.as_deref(), Some("2026-12-10"));
    assert_eq!(again.item.done_at, first.item.done_at, "重复完成不得刷新完成时间");
}

#[test]
fn repeated_completion_still_cascades_to_new_children() {
    let dir = TempDir::new("repeat-cascade");
    let s = store(&dir);
    let parent = s.create(TodoInput {
        title: "每周清理".to_string(),
        due_date: Some("2026-12-09".to_string()),
        repeat_rule: Some("weekly".to_string()),
        ..Default::default()
    }).unwrap();
    let first = s.set_done(&parent.id, true).unwrap();
    // Completed parents no longer accept new children through the public
    // API; a child present in an imported/legacy list must still follow a
    // repeated completion toggle.
    let mut listed = s.list();
    let mut late_child = row("late-child", "后加的子项", Some(&parent.id));
    late_child.sort_order = Some(0);
    listed.push(late_child.clone());
    let payload = serde_json::to_string(&TodoFileOut {
        version: TODO_SCHEMA_VERSION,
        items: &listed,
    })
    .unwrap();
    assert_eq!(s.import_json(&payload).unwrap(), 3);
    let again = s.set_done(&parent.id, true).unwrap();
    assert_eq!(again.cascaded.len(), 1);
    assert_eq!(again.cascaded[0].id, late_child.id);
    assert!(again.cascaded[0].done);
    assert_eq!(s.list().len(), 3);
    assert_eq!(first.item.done_at, again.item.done_at);
}

#[test]
fn repeating_parent_auto_completion_generates_next_occurrence() {
    let dir = TempDir::new("repeat-parent-cascade");
    let s = store(&dir);
    let parent = s.create(TodoInput {
        title: "每周清理".to_string(),
        due_date: Some("2026-12-09".to_string()),
        repeat_rule: Some("weekly".to_string()),
        manual_complete: Some(false),
        ..Default::default()
    }).unwrap();
    let first = child(&s, &parent, "子项一");
    let second = child(&s, &parent, "子项二");

    // Finishing one child leaves the parent open and schedules nothing.
    s.set_done(&first.id, true).unwrap();
    assert_eq!(s.list().len(), 3);
    assert!(s
        .list()
        .iter()
        .find(|item| item.id == parent.id)
        .is_some_and(|item| !item.done));

    // Finishing the last child auto-completes the parent and opens the
    // next weekly cycle exactly once.
    let done = s.set_done(&second.id, true).unwrap();
    assert!(done
        .cascaded
        .iter()
        .any(|item| item.id == parent.id && item.done));
    let items = s.list();
    let occurrences: Vec<_> = items
        .iter()
        .filter(|item| item.id != parent.id && item.title == "每周清理")
        .collect();
    assert_eq!(occurrences.len(), 1);
    assert_eq!(occurrences[0].due_date.as_deref(), Some("2026-12-16"));
    assert!(!occurrences[0].done);
    assert!(occurrences[0].parent_id.is_none());
    assert_eq!(items.len(), 4);

    // Repeated completion of the last child is idempotent.
    let again = s.set_done(&second.id, true).unwrap();
    assert_eq!(done.item.done_at, again.item.done_at);
    assert_eq!(s.list().len(), 4);
}

#[test]
fn repeating_parent_auto_completion_preserves_monthly_anchor() {
    let dir = TempDir::new("repeat-parent-monthly");
    let s = store(&dir);
    let parent = s.create(TodoInput {
        title: "月底对账".to_string(),
        due_date: Some("2026-01-31".to_string()),
        repeat_rule: Some("monthly".to_string()),
        manual_complete: Some(false),
        ..Default::default()
    }).unwrap();
    let only_child = child(&s, &parent, "子项");
    s.set_done(&only_child.id, true).unwrap();
    let occurrence = s
        .list()
        .into_iter()
        .find(|item| item.id != parent.id && item.title == "月底对账")
        .expect("parent auto-completion must generate the next cycle");
    assert_eq!(occurrence.due_date.as_deref(), Some("2026-02-28"));
    assert_eq!(occurrence.recurrence_anchor_day, Some(31));
}

#[test]
fn repeat_rules_reject_children_and_missing_due_dates() {
    let dir = TempDir::new("repeat-eligibility");
    let s = store(&dir);
    let parent = s.create(input("父项")).unwrap();
    let err = s
        .create(TodoInput {
            title: "子项重复".to_string(),
            parent_id: Some(parent.id.clone()),
            due_date: Some("2026-12-09".to_string()),
            repeat_rule: Some("daily".to_string()),
            ..Default::default()
        })
        .unwrap_err();
    assert_eq!(err, ERR_REPEAT_CHILD);

    let err = s
        .create(TodoInput {
            title: "无日期重复".to_string(),
            repeat_rule: Some("daily".to_string()),
            ..Default::default()
        })
        .unwrap_err();
    assert_eq!(err, ERR_REPEAT_NEEDS_DATE);

    let repeating = s
        .create(TodoInput {
            title: "重复任务".to_string(),
            due_date: Some("2026-12-09".to_string()),
            repeat_rule: Some("daily".to_string()),
            ..Default::default()
        })
        .unwrap();
    let err = s
        .update(
            &repeating.id,
            TodoPatch {
                due_date: Some(None),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(err, ERR_REPEAT_NEEDS_DATE);
    let err = s
        .update(
            &parent.id,
            TodoPatch {
                repeat_rule: Some(Some("weekly".to_string())),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(err, ERR_REPEAT_NEEDS_DATE);
    let child = child(&s, &parent, "普通子项");
    let err = s
        .update(
            &child.id,
            TodoPatch {
                repeat_rule: Some(Some("daily".to_string())),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(err, ERR_REPEAT_CHILD);

    let base = serde_json::to_value(&parent).unwrap();
    let mut bad = base.clone();
    bad["repeat_rule"] = serde_json::json!("daily");
    let payload = serde_json::json!({
        "version": TODO_SCHEMA_VERSION,
        "items": [bad],
    })
    .to_string();
    assert_eq!(s.import_json(&payload).unwrap_err(), ERR_REPEAT_NEEDS_DATE);
    let mut bad_child = serde_json::to_value(&child).unwrap();
    bad_child["repeat_rule"] = serde_json::json!("daily");
    let payload = serde_json::json!({
        "version": TODO_SCHEMA_VERSION,
        "items": [base, bad_child],
    })
    .to_string();
    assert_eq!(s.import_json(&payload).unwrap_err(), ERR_REPEAT_CHILD);
}

fn local_today() -> NaiveDate {
    Local::now().date_naive()
}

fn today_string() -> String {
    local_today().format("%Y-%m-%d").to_string()
}

fn offset_day(days: i64) -> String {
    (local_today() + chrono::Duration::days(days))
        .format("%Y-%m-%d")
        .to_string()
}

fn active_with_index(store: &TodoStore, series_id: &str, index: u32) -> Option<TodoItem> {
    store.list().into_iter().find(|item| {
        item.recurrence_series_id.as_deref() == Some(series_id)
            && item.recurrence_index == Some(index)
    })
}

#[test]
fn monthly_last_day_and_nth_weekday_series_advance() {
    let dir = TempDir::new("monthly-layouts");
    let s = store(&dir);
    let last = s
        .create(TodoInput {
            title: "月末总结".to_string(),
            due_date: Some("2026-01-31".to_string()),
            repeat_rule: Some("monthly".to_string()),
            repeat_month_mode: Some("last_day".to_string()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(last.recurrence_anchor_day, None);
    s.set_done(&last.id, true).unwrap();
    let series = last.recurrence_series_id.clone().unwrap();
    let feb = active_with_index(&s, &series, 2).expect("february occurrence");
    assert_eq!(feb.due_date.as_deref(), Some("2026-02-28"));
    s.set_done(&feb.id, true).unwrap();
    let mar = active_with_index(&s, &series, 3).expect("march occurrence");
    assert_eq!(mar.due_date.as_deref(), Some("2026-03-31"));

    let nth = s
        .create(TodoInput {
            title: "第二个周二".to_string(),
            due_date: Some("2026-01-13".to_string()),
            repeat_rule: Some("monthly".to_string()),
            repeat_month_mode: Some("nth_weekday".to_string()),
            repeat_month_nth: Some(2),
            repeat_month_weekday: Some(2),
            ..Default::default()
        })
        .unwrap();
    s.set_done(&nth.id, true).unwrap();
    let series = nth.recurrence_series_id.clone().unwrap();
    let feb = active_with_index(&s, &series, 2).expect("february second tuesday");
    assert_eq!(feb.due_date.as_deref(), Some("2026-02-10"));
    s.set_done(&feb.id, true).unwrap();
    let mar = active_with_index(&s, &series, 3).expect("march second tuesday");
    assert_eq!(mar.due_date.as_deref(), Some("2026-03-10"));
}

#[test]
fn weekly_multi_weekday_preview_matches_generation() {
    let dir = TempDir::new("weekly-multi");
    let s = store(&dir);
    let item = s
        .create(TodoInput {
            title: "一三五".to_string(),
            due_date: Some("2026-01-05".to_string()),
            repeat_rule: Some("weekly".to_string()),
            repeat_weekdays: Some(vec![5, 1, 3]),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(item.repeat_weekdays, vec![1, 3, 5]);
    assert_eq!(
        item_preview_dates(&item, local_today(), 3),
        vec!["2026-01-05", "2026-01-07", "2026-01-09"]
    );
    s.set_done(&item.id, true).unwrap();
    let series = item.recurrence_series_id.clone().unwrap();
    let wed = active_with_index(&s, &series, 2).unwrap();
    assert_eq!(wed.due_date.as_deref(), Some("2026-01-07"));
    s.set_done(&wed.id, true).unwrap();
    let fri = active_with_index(&s, &series, 3).unwrap();
    assert_eq!(fri.due_date.as_deref(), Some("2026-01-09"));
    s.set_done(&fri.id, true).unwrap();
    let mon = active_with_index(&s, &series, 4).unwrap();
    assert_eq!(mon.due_date.as_deref(), Some("2026-01-12"));
}

#[test]
fn end_conditions_stop_by_count_and_until() {
    let dir = TempDir::new("repeat-end");
    let s = store(&dir);
    let counted = s
        .create(TodoInput {
            title: "只做两次".to_string(),
            due_date: Some("2026-01-01".to_string()),
            repeat_rule: Some("daily".to_string()),
            repeat_count: Some(2),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        item_preview_dates(&counted, local_today(), 3),
        vec!["2026-01-01", "2026-01-02"]
    );
    s.set_done(&counted.id, true).unwrap();
    let second = active_with_index(
        &s,
        counted.recurrence_series_id.as_deref().unwrap(),
        2,
    )
    .unwrap();
    s.set_done(&second.id, true).unwrap();
    assert!(active_with_index(
        &s,
        counted.recurrence_series_id.as_deref().unwrap(),
        3
    )
    .is_none());

    let bounded = s
        .create(TodoInput {
            title: "到一号为止".to_string(),
            due_date: Some("2026-01-01".to_string()),
            repeat_rule: Some("daily".to_string()),
            repeat_until: Some("2026-01-02".to_string()),
            ..Default::default()
        })
        .unwrap();
    s.set_done(&bounded.id, true).unwrap();
    let second = active_with_index(
        &s,
        bounded.recurrence_series_id.as_deref().unwrap(),
        2,
    )
    .unwrap();
    assert_eq!(second.due_date.as_deref(), Some("2026-01-02"));
    s.set_done(&second.id, true).unwrap();
    assert!(active_with_index(
        &s,
        bounded.recurrence_series_id.as_deref().unwrap(),
        3
    )
    .is_none());
}

#[test]
fn paused_series_stops_generation_and_resumes_after_unpause() {
    let dir = TempDir::new("repeat-paused");
    let s = store(&dir);
    let item = s
        .create(TodoInput {
            title: "暂停的系列".to_string(),
            due_date: Some("2026-01-01".to_string()),
            repeat_rule: Some("daily".to_string()),
            repeat_paused: Some(true),
            ..Default::default()
        })
        .unwrap();
    assert!(item_preview_dates(&item, local_today(), 3).is_empty());
    s.set_done(&item.id, true).unwrap();
    assert!(active_with_index(
        &s,
        item.recurrence_series_id.as_deref().unwrap(),
        2
    )
    .is_none());

    let resumed = s
        .update(
            &item.id,
            TodoPatch {
                repeat_paused: Some(false),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(!resumed.repeat_paused);
    s.set_done(&item.id, false).unwrap();
    s.set_done(&item.id, true).unwrap();
    let second = active_with_index(
        &s,
        item.recurrence_series_id.as_deref().unwrap(),
        2,
    )
    .unwrap();
    assert_eq!(second.due_date.as_deref(), Some("2026-01-02"));
}

#[test]
fn completion_basis_uses_local_completion_day() {
    let dir = TempDir::new("repeat-completion");
    let s = store(&dir);
    let item = s
        .create(TodoInput {
            title: "完成后三天".to_string(),
            due_date: Some("2026-01-01".to_string()),
            repeat_rule: Some("daily".to_string()),
            repeat_interval: Some(3),
            repeat_basis: Some("completion".to_string()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        item_preview_dates(&item, local_today(), 2),
        vec![offset_day(3), offset_day(6)]
    );
    s.set_done(&item.id, true).unwrap();
    let next = active_with_index(
        &s,
        item.recurrence_series_id.as_deref().unwrap(),
        2,
    )
    .unwrap();
    assert_eq!(next.due_date, Some(offset_day(3)));
    assert_eq!(next.recurrence_cursor_date, Some(offset_day(3)));
}

#[test]
fn late_completion_generates_one_occurrence_per_catch_up_policy() {
    let expected = [
        ("keep_all", "2026-01-02"),
        ("latest_only", &today_string()),
        ("wait_done", &offset_day(1)),
    ];
    for (policy, due) in expected {
        let dir = TempDir::new(&format!("repeat-catch-up-{policy}"));
        let s = store(&dir);
        let item = s
            .create(TodoInput {
                title: "迟完成".to_string(),
                due_date: Some("2026-01-01".to_string()),
                repeat_rule: Some("daily".to_string()),
                repeat_catch_up: Some(policy.to_string()),
                ..Default::default()
            })
            .unwrap();
        s.set_done(&item.id, true).unwrap();
        let active: Vec<_> = s.list().into_iter().filter(|row| !row.done).collect();
        assert_eq!(active.len(), 1, "{policy}: exactly one next occurrence");
        assert_eq!(active[0].due_date.as_deref(), Some(due), "{policy}");
        assert_eq!(active[0].recurrence_index, Some(2));
    }
}

#[test]
fn reopen_and_recomplete_does_not_duplicate_next_cycle() {
    let dir = TempDir::new("repeat-reopen-idempotent");
    let s = store(&dir);
    let item = s
        .create(TodoInput {
            title: "重开再完成".to_string(),
            due_date: Some("2026-01-01".to_string()),
            repeat_rule: Some("daily".to_string()),
            ..Default::default()
        })
        .unwrap();
    s.set_done(&item.id, true).unwrap();
    let series = item.recurrence_series_id.clone().unwrap();
    assert_eq!(active_with_index(&s, &series, 2).unwrap().due_date.as_deref(), Some("2026-01-02"));
    s.set_done(&item.id, false).unwrap();
    s.set_done(&item.id, true).unwrap();
    let all = s.list();
    assert_eq!(all.iter().filter(|row| row.recurrence_index == Some(2)).count(), 1);
    assert_eq!(s.summary().active, 1);
}

#[test]
fn this_only_edit_keeps_series_template_and_cursor() {
    let dir = TempDir::new("repeat-this-only");
    let s = store(&dir);
    let item = s
        .create(TodoInput {
            title: "原标题".to_string(),
            due_date: Some("2026-01-01".to_string()),
            repeat_rule: Some("daily".to_string()),
            ..Default::default()
        })
        .unwrap();
    s.set_done(&item.id, true).unwrap();
    let series = item.recurrence_series_id.clone().unwrap();
    let second = active_with_index(&s, &series, 2).unwrap();
    let edited = s
        .update(
            &second.id,
            TodoPatch {
                title: Some("仅本次改名".to_string()),
                due_date: Some(Some("2026-01-05".to_string())),
                recurrence_scope: Some("this".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(edited.title, "仅本次改名");
    assert_eq!(edited.due_date.as_deref(), Some("2026-01-05"));
    assert_eq!(edited.recurrence_cursor_date.as_deref(), Some("2026-01-02"));
    assert_eq!(
        edited.recurrence_template.as_ref().unwrap().title,
        "原标题"
    );
    s.set_done(&second.id, true).unwrap();
    let third = active_with_index(&s, &series, 3).unwrap();
    assert_eq!(third.title, "原标题");
    assert_eq!(third.due_date.as_deref(), Some("2026-01-03"));
}

#[test]
fn future_edit_updates_pending_occurrences_and_template() {
    let dir = TempDir::new("repeat-future-edit");
    let s = store(&dir);
    let item = s
        .create(TodoInput {
            title: "旧标题".to_string(),
            due_date: Some("2026-01-01".to_string()),
            repeat_rule: Some("daily".to_string()),
            ..Default::default()
        })
        .unwrap();
    let series = item.recurrence_series_id.clone().unwrap();
    s.set_done(&item.id, true).unwrap();
    let second = active_with_index(&s, &series, 2).unwrap();
    s.set_done(&second.id, true).unwrap();
    let third = active_with_index(&s, &series, 3).unwrap();
    assert_eq!(third.title, "旧标题");

    let edited = s
        .update(
            &item.id,
            TodoPatch {
                title: Some("新标题".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(edited.title, "新标题");
    let pending = active_with_index(&s, &series, 3).unwrap();
    assert_eq!(pending.title, "新标题");
    assert_eq!(pending.recurrence_template.as_ref().unwrap().title, "新标题");
    s.set_done(&pending.id, true).unwrap();
    let fourth = active_with_index(&s, &series, 4).unwrap();
    assert_eq!(fourth.title, "新标题");

    // A future schedule edit reschedules pending later occurrences too.
    s.set_done(&fourth.id, true).unwrap();
    let fifth = active_with_index(&s, &series, 5).unwrap();
    assert_eq!(fifth.due_date.as_deref(), Some("2026-01-05"));
    s.update(
        &fourth.id,
        TodoPatch {
            due_date: Some(Some("2026-02-01".to_string())),
            recurrence_scope: Some("future".to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    let shifted = active_with_index(&s, &series, 5).unwrap();
    assert_eq!(shifted.due_date.as_deref(), Some("2026-02-02"));
}

#[test]
fn old_v10_file_gets_series_metadata_and_matches_preview() {
    let dir = TempDir::new("repeat-legacy-v10");
    let legacy = serde_json::json!({
        "version": 10,
        "items": [{
            "id": "legacy-repeat",
            "title": "旧重复",
            "done": false,
            "created_at": "2026-01-01T09:00:00+08:00",
            "due_date": "2026-01-31",
            "repeat_rule": "monthly"
        }]
    })
    .to_string();
    let s = store(&dir);
    s.import_json(&legacy).unwrap();
    let imported = s.list();
    assert_eq!(imported[0].recurrence_series_id.as_deref(), Some("legacy-repeat"));
    assert_eq!(imported[0].recurrence_index, Some(1));
    assert_eq!(imported[0].recurrence_cursor_date.as_deref(), Some("2026-01-31"));
    assert!(imported[0].recurrence_template.is_some());
    let preview = item_preview_dates(&imported[0], local_today(), 3);
    assert_eq!(
        preview,
        vec!["2026-01-31", "2026-02-28", "2026-03-31"]
    );
    s.set_done(&imported[0].id, true).unwrap();
    let next = active_with_index(&s, "legacy-repeat", 2).unwrap();
    assert_eq!(next.due_date, Some(preview[1].clone()));
}

#[test]
fn recurrence_validation_rejects_bad_options_and_this_scope_rule_edits() {
    let dir = TempDir::new("repeat-validation");
    let s = store(&dir);
    let base = TodoInput {
        title: "校验".to_string(),
        due_date: Some("2026-01-01".to_string()),
        repeat_rule: Some("daily".to_string()),
        ..Default::default()
    };
    let err = s
        .create(TodoInput {
            repeat_interval: Some(0),
            ..base.clone()
        })
        .unwrap_err();
    assert!(err.contains("重复间隔"));
    let err = s
        .create(TodoInput {
            repeat_interval: Some(100),
            ..base.clone()
        })
        .unwrap_err();
    assert!(err.contains("重复间隔"));
    let err = s
        .create(TodoInput {
            repeat_weekdays: Some(vec![1, 8]),
            ..base.clone()
        })
        .unwrap_err();
    assert!(err.contains("周一到周日"));
    let err = s
        .create(TodoInput {
            repeat_rule: Some("monthly".to_string()),
            repeat_month_mode: Some("nth_weekday".to_string()),
            repeat_month_nth: Some(2),
            ..base.clone()
        })
        .unwrap_err();
    assert!(err.contains("序号和星期"));
    let err = s
        .create(TodoInput {
            repeat_month_mode: Some("nth_weekday".to_string()),
            repeat_month_nth: Some(2),
            repeat_month_weekday: Some(2),
            ..base.clone()
        })
        .unwrap_err();
    assert!(err.contains("每月重复选项只能用于每月重复待办"));
    let err = s
        .create(TodoInput {
            repeat_until: Some("2025-12-31".to_string()),
            ..base.clone()
        })
        .unwrap_err();
    assert!(err.contains("结束日期不能早于截止日期"));
    let err = s
        .create(TodoInput {
            repeat_count: Some(0),
            ..base.clone()
        })
        .unwrap_err();
    assert!(err.contains("重复次数"));

    let item = s.create(base).unwrap();
    let err = s
        .update(
            &item.id,
            TodoPatch {
                repeat_rule: Some(Some("weekly".to_string())),
                recurrence_scope: Some("this".to_string()),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert!(err.contains("仅本次编辑不能修改重复规则"));
    let err = s
        .update(
            &item.id,
            TodoPatch {
                recurrence_scope: Some("everything".to_string()),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert!(err.contains("编辑范围"));
}

#[test]
fn export_import_and_snapshot_keep_v11_recurrence_fields() {
    let dir = TempDir::new("repeat-roundtrip");
    let s = store(&dir);
    let created = s
        .create(TodoInput {
            title: "一三五".to_string(),
            notes: Some("系列备注".to_string()),
            due_date: Some("2026-01-05".to_string()),
            due_time: Some("09:30".to_string()),
            repeat_rule: Some("weekly".to_string()),
            repeat_interval: Some(2),
            repeat_weekdays: Some(vec![5, 1, 3]),
            repeat_basis: Some("completion".to_string()),
            repeat_catch_up: Some("wait_done".to_string()),
            repeat_until: Some("2026-12-31".to_string()),
            repeat_count: Some(12),
            repeat_paused: Some(true),
            duration_minutes: Some(45),
            reminder_lead_seconds: Some(900),
            priority: 2,
            tags: vec!["周".to_string()],
            manual_complete: Some(true),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(created.repeat_weekdays, vec![1, 3, 5]);
    let original = s.list();
    assert_eq!(original.len(), 1);
    assert_eq!(original[0], created);

    let exported = s.export_json().unwrap();
    for needle in [
        "\"repeat_interval\": 2",
        "\"repeat_weekdays\": [",
        "\"repeat_basis\": \"completion\"",
        "\"repeat_catch_up\": \"wait_done\"",
        "\"repeat_until\": \"2026-12-31\"",
        "\"repeat_count\": 12",
        "\"repeat_paused\": true",
        "\"recurrence_series_id\":",
        "\"recurrence_index\": 1",
        "\"recurrence_cursor_date\": \"2026-01-05\"",
        "\"recurrence_template\": {",
    ] {
        assert!(exported.contains(needle), "missing {needle}: {exported}");
    }

    let roundtrip_dir = TempDir::new("repeat-roundtrip-import");
    let roundtrip = store(&roundtrip_dir);
    assert_eq!(roundtrip.import_json(&exported).unwrap(), 1);
    assert_eq!(roundtrip.list(), original);

    // The pre-import snapshot also round-trips every recurrence field exactly.
    let other_dir = TempDir::new("repeat-roundtrip-other");
    let other = store(&other_dir);
    other.create(input("替换项")).unwrap();
    let incoming = other.export_json().unwrap();
    assert_eq!(s.import_json_with_snapshot(&incoming).unwrap(), 1);
    assert_eq!(s.list()[0].title, "替换项");
    assert_eq!(s.restore_todos_snapshot().unwrap(), 1);
    assert_eq!(s.list(), original);
}

#[test]
fn old_v10_export_normalizes_to_v11_series_metadata() {
    let legacy = serde_json::json!({
        "version": 10,
        "items": [{
            "id": "legacy-export",
            "title": "旧重复导出",
            "done": false,
            "created_at": "2026-01-01T09:00:00+08:00",
            "due_date": "2026-01-31",
            "repeat_rule": "monthly"
        }]
    })
    .to_string();
    let (preview, normalized) = normalize_import_text(&legacy).unwrap();
    assert_eq!(preview.version, 10);
    let file: serde_json::Value = serde_json::from_str(&normalized).unwrap();
    assert_eq!(file["version"], TODO_SCHEMA_VERSION);
    let item = &file["items"][0];
    assert_eq!(item["recurrence_series_id"], "legacy-export");
    assert_eq!(item["recurrence_index"], 1);
    assert_eq!(item["recurrence_cursor_date"], "2026-01-31");
    assert_eq!(item["recurrence_anchor_day"], 31);
    assert_eq!(item["repeat_interval"], 1);
    assert_eq!(item["repeat_paused"], false);
    let template = &item["recurrence_template"];
    assert_eq!(template["title"], "旧重复导出");
    assert_eq!(template["repeat_rule"], "monthly");
    assert_eq!(template["repeat_interval"], 1);
    assert_eq!(template["recurrence_anchor_day"], 31);
}

#[test]
fn import_and_preview_reject_invalid_v11_recurrence_options() {
    let dir = TempDir::new("repeat-import-validation");
    let s = store(&dir);
    let payload = |extra: serde_json::Value| {
        let mut item = serde_json::json!({
            "id": "bad",
            "title": "坏重复",
            "done": false,
            "created_at": "2026-01-01T09:00:00+08:00",
            "due_date": "2026-01-01",
            "repeat_rule": "daily"
        });
        for (key, value) in extra.as_object().unwrap() {
            item[key] = value.clone();
        }
        serde_json::json!({
            "version": TODO_SCHEMA_VERSION,
            "items": [item],
        })
        .to_string()
    };
    let cases = [
        (serde_json::json!({"repeat_interval": 0}), "重复间隔"),
        (serde_json::json!({"repeat_interval": 100}), "重复间隔"),
        (
            serde_json::json!({"repeat_weekdays": [1, 8]}),
            "每周重复日期必须是周一到周日",
        ),
        (
            serde_json::json!({"repeat_weekdays": [1]}),
            "每周重复日期只能用于每周重复待办",
        ),
        (
            serde_json::json!({
                "repeat_rule": "monthly",
                "repeat_month_mode": "nth_weekday",
                "repeat_month_nth": 2
            }),
            "序号和星期",
        ),
        (
            serde_json::json!({"repeat_month_mode": "last_day"}),
            "每月重复选项只能用于每月重复待办",
        ),
        (
            serde_json::json!({
                "repeat_rule": "monthly",
                "repeat_month_mode": "last_day",
                "recurrence_anchor_day": 31
            }),
            "不能设置锚点日期",
        ),
        (
            serde_json::json!({"repeat_until": "2025-12-31"}),
            "结束日期不能早于截止日期",
        ),
        (serde_json::json!({"repeat_count": 0}), "重复次数"),
        (serde_json::json!({"repeat_count": 1000}), "重复次数"),
        (serde_json::json!({"repeat_basis": "weekly"}), "重复基准"),
        (serde_json::json!({"repeat_catch_up": "never"}), "落后策略"),
    ];
    for (extra, expected) in cases {
        let text = payload(extra.clone());
        let error = s.import_json(&text).unwrap_err();
        assert!(
            error.contains(expected),
            "{extra}: {error} should contain {expected}"
        );
        let preview_error = s.preview_import_json(&text).unwrap_err();
        assert!(
            preview_error.contains(expected),
            "{extra}: preview {preview_error} should contain {expected}"
        );
        let normalized_error = normalize_import_text(&text).unwrap_err();
        assert!(
            normalized_error.contains(expected),
            "{extra}: normalized {normalized_error} should contain {expected}"
        );
        assert!(s.list().is_empty());
    }
}
