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
