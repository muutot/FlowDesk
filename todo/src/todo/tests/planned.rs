use super::*;

#[test]
fn create_and_update_roundtrip_planned_date() {
    let dir = TempDir::new("planned-roundtrip");
    let s = store(&dir);
    let item = s
        .create(TodoInput {
            planned_date: Some(" 2026-12-22 ".into()),
            due_date: Some("2026-12-25".into()),
            ..input("写周报")
        })
        .unwrap();
    assert_eq!(item.planned_date.as_deref(), Some("2026-12-22"));
    assert_eq!(item.due_date.as_deref(), Some("2026-12-25"));

    // An absent patch key leaves the planned day alone.
    let renamed = s
        .update(
            &item.id,
            TodoPatch {
                title: Some("写周报 v2".into()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(renamed.planned_date.as_deref(), Some("2026-12-22"));

    // A value moves the plan; null clears only the planned day.
    let moved = s
        .update(
            &item.id,
            TodoPatch {
                planned_date: Some(Some("2026-12-23".into())),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(moved.planned_date.as_deref(), Some("2026-12-23"));
    let cleared = s
        .update(
            &item.id,
            TodoPatch {
                planned_date: Some(None),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(cleared.planned_date.is_none());
    assert_eq!(cleared.due_date.as_deref(), Some("2026-12-25"));

    // Clearing the deadline leaves the planned day intact.
    let replanned = s
        .update(
            &item.id,
            TodoPatch {
                planned_date: Some(Some("2026-12-24".into())),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(replanned.planned_date.as_deref(), Some("2026-12-24"));
    let no_due = s
        .update(
            &item.id,
            TodoPatch {
                due_date: Some(None),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(no_due.due_date.is_none());
    assert_eq!(no_due.planned_date.as_deref(), Some("2026-12-24"));

    // Persisted on disk with the current schema stamp.
    let text = fs::read_to_string(dir.file()).unwrap();
    assert!(text.contains(&format!("\"version\":{TODO_SCHEMA_VERSION}")));
    assert!(text.contains("\"planned_date\":\"2026-12-24\""));
    drop(s);
    let reloaded = store(&dir);
    assert_eq!(reloaded.list()[0].planned_date.as_deref(), Some("2026-12-24"));
}

#[test]
fn invalid_planned_date_is_rejected_on_create_and_update() {
    let dir = TempDir::new("planned-invalid");
    let s = store(&dir);
    for bad in [
        "2026-02-30",
        "2026/12/22",
        "2026-13-01",
        "2026-1-5",
        "2026- 1-5",
        "+2026-12-22",
        "2026-12-22T00:00:00",
    ] {
        assert_eq!(
            s.create(TodoInput {
                planned_date: Some(bad.into()),
                ..input("a")
            })
            .unwrap_err(),
            ERR_BAD_PLANNED_DATE
        );
    }
    assert!(s.list().is_empty());
    let item = s.create(input("a")).unwrap();
    assert_eq!(
        s.update(
            &item.id,
            TodoPatch {
                planned_date: Some(Some("bad".into())),
                ..Default::default()
            }
        )
        .unwrap_err(),
        ERR_BAD_PLANNED_DATE
    );
    // A blank value clears instead of storing an empty day.
    let blank = s
        .update(
            &item.id,
            TodoPatch {
                planned_date: Some(Some("  ".into())),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(blank.planned_date.is_none());
}

#[test]
fn list_planned_includes_active_and_completed_rows_but_not_archived() {
    let dir = TempDir::new("planned-list");
    let s = store(&dir);
    let open = s
        .create(TodoInput {
            planned_date: Some("2026-12-22".into()),
            ..input("进行中")
        })
        .unwrap();
    let child = s
        .create(TodoInput {
            title: "子项".into(),
            parent_id: Some(open.id.clone()),
            planned_date: Some("2026-12-22".into()),
            ..Default::default()
        })
        .unwrap();
    let done = s
        .create(TodoInput {
            planned_date: Some("2026-12-21".into()),
            ..input("已完成")
        })
        .unwrap();
    s.set_done(&done.id, true).unwrap();
    let archived = s
        .create(TodoInput {
            planned_date: Some("2026-12-20".into()),
            ..input("已归档")
        })
        .unwrap();
    s.set_done(&archived.id, true).unwrap();
    s.set_archived(&archived.id, true).unwrap();
    s.create(input("未计划")).unwrap();

    let planned = s.list_planned();
    let ids: Vec<&str> = planned.iter().map(|item| item.id.as_str()).collect();
    assert_eq!(
        ids,
        vec![open.id.as_str(), child.id.as_str(), done.id.as_str()]
    );
    // Completed rows keep their planned day so that day's plan can show them.
    assert_eq!(planned[2].planned_date.as_deref(), Some("2026-12-21"));
    assert!(planned[2].done);
}

#[test]
fn list_planned_keeps_sibling_order_when_the_parent_is_unplanned() {
    let dir = TempDir::new("planned-sibling-order");
    let s = store(&dir);
    let parent = s.create(input("未计划父项")).unwrap();
    let earlier = s
        .create(TodoInput {
            title: "先创建的子项".into(),
            parent_id: Some(parent.id.clone()),
            planned_date: Some("2026-12-22".into()),
            ..Default::default()
        })
        .unwrap();
    let later = s
        .create(TodoInput {
            title: "后创建的子项".into(),
            parent_id: Some(parent.id.clone()),
            planned_date: Some("2026-12-22".into()),
            ..Default::default()
        })
        .unwrap();
    // Manual order puts the later-created child first; without the parent in
    // the slice both children would fall back to view order (creation order).
    s.reorder_children(&parent.id, &[later.id.clone(), earlier.id.clone()])
        .unwrap();
    let planned = s.list_planned();
    let ids: Vec<&str> = planned.iter().map(|item| item.id.as_str()).collect();
    assert_eq!(ids, vec![later.id.as_str(), earlier.id.as_str()]);
}

#[test]
fn list_planned_keeps_order_with_archived_parent_and_sibling() {
    let dir = TempDir::new("planned-archived-family");
    let mut parent = row("p", "归档父", None);
    parent.done = true;
    parent.archived = true;
    parent.done_at = Some("2026-12-15T10:00:00+08:00".into());
    let mut archived_sibling = row("s", "归档兄弟", Some("p"));
    archived_sibling.done = true;
    archived_sibling.archived = true;
    archived_sibling.done_at = Some("2026-12-15T10:01:00+08:00".into());
    archived_sibling.planned_date = Some("2026-12-20".into());
    let mut later = row("c1", "计划子项二", Some("p"));
    later.planned_date = Some("2026-12-22".into());
    later.sort_order = Some(2);
    let mut earlier = row("c2", "计划子项一", Some("p"));
    earlier.planned_date = Some("2026-12-21".into());
    earlier.sort_order = Some(1);
    let mut planned_root = row("r", "计划根", None);
    planned_root.planned_date = Some("2026-12-22".into());
    let rows = [parent, archived_sibling, later, earlier, planned_root];
    let payload = serde_json::to_string(&TodoFileOut {
        version: TODO_SCHEMA_VERSION,
        items: &rows,
    })
    .unwrap();
    fs::write(dir.file(), payload).unwrap();
    let s = store(&dir);
    let planned = s.list_planned();
    let ids: Vec<&str> = planned.iter().map(|item| item.id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["r", "c2", "c1"],
        "归档父/兄弟不应出现在计划视图，但活跃计划子项保留兄弟顺序"
    );
    assert!(planned.iter().all(|item| !item.archived));
}

#[test]
fn completing_a_repeating_task_clears_the_next_occurrence_plan() {
    let dir = TempDir::new("planned-recurrence");
    let s = store(&dir);
    let item = s
        .create(TodoInput {
            title: "每日站会".into(),
            due_date: Some("2026-12-22".into()),
            planned_date: Some("2026-12-22".into()),
            repeat_rule: Some("daily".into()),
            ..Default::default()
        })
        .unwrap();
    let result = s.set_done(&item.id, true).unwrap();
    assert_eq!(result.item.planned_date.as_deref(), Some("2026-12-22"));
    let planned = s.list_planned();
    assert_eq!(planned.len(), 1, "只有已完成的当前周期保留计划日期");
    assert_eq!(planned[0].id, item.id);
    let active = s.list_active();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].due_date.as_deref(), Some("2026-12-23"));
    assert!(active[0].planned_date.is_none());
    // Reopening keeps the original plan day.
    let reopened = s.set_done(&item.id, false).unwrap();
    assert_eq!(reopened.item.planned_date.as_deref(), Some("2026-12-22"));
}

#[test]
fn import_validates_planned_date_and_legacy_v9_files_load_unplanned() {
    let dir = TempDir::new("planned-import");
    let s = store(&dir);
    let bad = serde_json::json!({
        "version": TODO_SCHEMA_VERSION,
        "items": [{
            "id": "t1-1",
            "title": "坏计划",
            "done": false,
            "created_at": "2026-12-01T09:00:00+08:00",
            "planned_date": "2026-13-01",
        }],
    })
    .to_string();
    assert_eq!(s.import_json(&bad).unwrap_err(), ERR_BAD_PLANNED_DATE);
    assert!(s.list().is_empty());

    // Padded days are trimmed on import and blank days load as unplanned,
    // matching create/update and the frontend's exact day-key comparison.
    let good = serde_json::json!({
        "version": TODO_SCHEMA_VERSION,
        "items": [
            {
                "id": "t1-1",
                "title": "计划项",
                "done": false,
                "created_at": "2026-12-01T09:00:00+08:00",
                "planned_date": " 2026-12-22 ",
            },
            {
                "id": "t1-2",
                "title": "空白计划",
                "done": false,
                "created_at": "2026-12-01T09:00:01+08:00",
                "planned_date": "   ",
            },
        ],
    })
    .to_string();
    assert_eq!(s.import_json(&good).unwrap(), 2);
    let planned = s.list_planned();
    assert_eq!(planned.len(), 1);
    assert_eq!(planned[0].planned_date.as_deref(), Some("2026-12-22"));
    let blank = s.list().into_iter().find(|item| item.id == "t1-2").unwrap();
    assert!(blank.planned_date.is_none());

    // A v9 file has no planned_date: rows load unplanned and the next save
    // stamps the current schema.
    let legacy_dir = TempDir::new("planned-legacy-v9");
    let legacy = r#"{"version":9,"items":[{"id":"t1-1","title":"旧计划","done":false,"created_at":"2026-12-01T09:00:00+08:00"}]}"#;
    fs::write(legacy_dir.file(), legacy).unwrap();
    let legacy_store = store(&legacy_dir);
    assert_eq!(legacy_store.list_active().len(), 1);
    assert!(legacy_store.list_active()[0].planned_date.is_none());
    assert!(legacy_store.list_planned().is_empty());
    legacy_store.create(input("新待办")).unwrap();
    let text = fs::read_to_string(legacy_dir.file()).unwrap();
    assert!(text.contains(&format!("\"version\":{TODO_SCHEMA_VERSION}")));
    assert!(text.contains("\"planned_date\":null"));
}

#[test]
fn non_canonical_due_dates_are_rejected_or_repaired_on_load() {
    let dir = TempDir::new("due-canonical");
    let s = store(&dir);
    for bad in [
        "2026-1-5",
        "2026-01-5",
        "+2026-01-05",
        "2026- 1-05",
        "2026-02-30",
        "2026-12-22T00:00:00",
    ] {
        assert_eq!(
            s.create(TodoInput {
                due_date: Some(bad.into()),
                ..input("a")
            })
            .unwrap_err(),
            ERR_BAD_DATE,
            "due date {bad:?} must be rejected"
        );
    }
    // Padded canonical dates are still accepted and stored trimmed.
    let ok = s
        .create(TodoInput {
            due_date: Some(" 2026-12-22 ".into()),
            ..input("a")
        })
        .unwrap();
    assert_eq!(ok.due_date.as_deref(), Some("2026-12-22"));

    // A hand-edited file heals parseable non-canonical shapes and trims
    // padded dates when loaded, and persists them on the next mutation.
    drop(s);
    fs::write(
        dir.file(),
        r#"{"version":10,"items":[
            {"id":"d1","title":"short","done":false,"created_at":"2026-12-01T09:00:00+08:00","due_date":"2026-1-5"},
            {"id":"d2","title":"padded","done":false,"created_at":"2026-12-01T09:00:00+08:00","due_date":" 2026-12-23 ","planned_date":"2026-2-3"}
        ]}"#,
    )
    .unwrap();
    let s = store(&dir);
    let items = s.list();
    assert_eq!(items.iter().find(|i| i.id == "d1").unwrap().due_date.as_deref(), Some("2026-01-05"));
    let d2 = items.iter().find(|i| i.id == "d2").unwrap();
    assert_eq!(d2.due_date.as_deref(), Some("2026-12-23"));
    assert_eq!(d2.planned_date.as_deref(), Some("2026-02-03"));
    s.create(input("trigger save")).unwrap();
    let text = fs::read_to_string(dir.file()).unwrap();
    assert!(text.contains("\"due_date\":\"2026-01-05\""), "{text}");
    assert!(text.contains("\"planned_date\":\"2026-02-03\""), "{text}");
}
