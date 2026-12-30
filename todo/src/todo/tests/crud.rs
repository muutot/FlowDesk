use super::*;

#[test]
fn create_trims_and_persists() {
    let dir = TempDir::new("create-trims");
    let s = store(&dir);
    let item = s.create(input("  写周报  ")).unwrap();
    assert_eq!(item.title, "写周报");
    assert!(!item.done);
    assert!(item.done_at.is_none());
    assert_eq!(item.priority, 0);
    assert!(item.tags.is_empty());
    assert!(item.progress.is_empty());
    assert!(item.id.starts_with('t'));
    assert_eq!(s.list().len(), 1);
    assert!(dir.file().is_file());
}

#[test]
fn new_items_require_manual_completion_by_default() {
    let dir = TempDir::new("manual-default");
    let s = store(&dir);
    // The wire payload the create dialog sends omits the field; omitted means
    // manual completion is on for every new item.
    let created: TodoInput = serde_json::from_str(r#"{"title":"默认手动完成"}"#).unwrap();
    assert_eq!(created.manual_complete, None);
    assert!(s.create(created).unwrap().manual_complete);

    let auto: TodoInput =
        serde_json::from_str(r#"{"title":"显式自动完成","manual_complete":false}"#).unwrap();
    assert!(!s.create(auto).unwrap().manual_complete);
}

#[test]
fn ids_are_unique_within_process() {
    let dir = TempDir::new("ids-unique");
    let s = store(&dir);
    let a = s.create(input("a")).unwrap();
    let b = s.create(input("b")).unwrap();
    assert_ne!(a.id, b.id);
}

#[test]
fn blank_title_is_rejected() {
    let dir = TempDir::new("blank-title");
    let s = store(&dir);
    assert_eq!(s.create(input("   ")).unwrap_err(), ERR_EMPTY_TITLE);
    assert_eq!(s.create(input("")).unwrap_err(), ERR_EMPTY_TITLE);
    assert!(s.list().is_empty());
}

#[test]
fn title_over_limit_is_rejected() {
    let dir = TempDir::new("long-title");
    let s = store(&dir);
    let ok = "待".repeat(MAX_TITLE_CHARS);
    assert!(s.create(input(&ok)).is_ok());
    let too_long = "待".repeat(MAX_TITLE_CHARS + 1);
    assert_eq!(s.create(input(&too_long)).unwrap_err(), ERR_TITLE_TOO_LONG);
}

#[test]
fn full_top_level_list_is_rejected() {
    let dir = TempDir::new("full-list");
    let s = store(&dir);
    for i in 0..MAX_ITEMS {
        s.create(input(&format!("item {i}"))).unwrap();
    }
    assert_eq!(s.list().len(), MAX_ITEMS);
    assert_eq!(s.create(input("one more")).unwrap_err(), ERR_FULL);
}

#[test]
fn notes_priority_tags_and_due_are_validated() {
    let dir = TempDir::new("field-validation");
    let s = store(&dir);

    let long_notes = "备".repeat(MAX_NOTES_CHARS + 1);
    assert_eq!(
        s.create(TodoInput { notes: Some(long_notes), ..input("a") })
            .unwrap_err(),
        ERR_NOTES_TOO_LONG
    );
    assert_eq!(
        s.create(TodoInput { priority: 4, ..input("a") }).unwrap_err(),
        ERR_BAD_PRIORITY
    );
    assert_eq!(
        s.create(TodoInput { due_date: Some("2026-02-30".into()), ..input("a") })
            .unwrap_err(),
        ERR_BAD_DATE
    );
    assert_eq!(
        s.create(TodoInput { due_time: Some("9:00".into()), ..input("a") })
            .unwrap_err(),
        ERR_TIME_NEEDS_DATE
    );
    assert_eq!(
        s.create(TodoInput {
            due_date: Some("2026-12-10".into()),
            due_time: Some("24:00".into()),
            ..input("a")
        })
        .unwrap_err(),
        ERR_BAD_TIME
    );
    assert_eq!(
        s.create(TodoInput {
            tags: vec!["标".repeat(MAX_TAG_CHARS + 1)],
            ..input("a")
        })
        .unwrap_err(),
        ERR_TAG_TOO_LONG
    );
    let many: Vec<String> = (0..=MAX_TAGS).map(|i| format!("t{i}")).collect();
    assert_eq!(
        s.create(TodoInput { tags: many, ..input("a") }).unwrap_err(),
        ERR_TOO_MANY_TAGS
    );

    // Deduplicate + drop empties, keeping first-seen order.
    let ok = s
        .create(TodoInput {
            tags: vec![" 工作 ".into(), "".into(), "工作".into(), "本周".into()],
            priority: 3,
            due_date: Some("2026-12-10".into()),
            due_time: Some("18:00".into()),
            ..input("a")
        })
        .unwrap();
    assert_eq!(ok.tags, vec!["工作".to_string(), "本周".to_string()]);
    assert_eq!(ok.priority, 3);
    assert_eq!(ok.due_time.as_deref(), Some("18:00:00"));
}

#[test]
fn patch_clears_due_pair_together() {
    let dir = TempDir::new("patch-clear");
    let s = store(&dir);
    let item = s
        .create(TodoInput {
            due_date: Some("2026-12-10".into()),
            due_time: Some("18:00".into()),
            ..input("a")
        })
        .unwrap();
    let cleared = s
        .update(&item.id, TodoPatch { due_date: Some(None), ..Default::default() })
        .unwrap();
    assert!(cleared.due_date.is_none());
    assert!(cleared.due_time.is_none(), "清空日期必须同时清空时间");
}

#[test]
fn patch_leaves_absent_fields_alone() {
    let dir = TempDir::new("patch-sparse");
    let s = store(&dir);
    let item = s
        .create(TodoInput {
            notes: Some("原始备注".into()),
            priority: 2,
            ..input("原样")
        })
        .unwrap();
    let updated = s
        .update(&item.id, TodoPatch { title: Some("改名".into()), ..Default::default() })
        .unwrap();
    assert_eq!(updated.title, "改名");
    assert_eq!(updated.notes, "原始备注");
    assert_eq!(updated.priority, 2);
}

#[test]
fn children_nest_up_to_the_depth_limit() {
    let dir = TempDir::new("multi-level-depth");
    let s = store(&dir);
    let root = s.create(input("第 1 层")).unwrap();
    let mut parent = root.clone();
    for level in 2..=MAX_DEPTH {
        let kid = child(&s, &parent, &format!("第 {level} 层"));
        assert_eq!(kid.parent_id.as_deref(), Some(parent.id.as_str()));
        parent = kid;
    }
    assert_eq!(s.list().len(), MAX_DEPTH);
    assert_eq!(
        s.create(TodoInput {
            title: "太深".into(),
            parent_id: Some(parent.id.clone()),
            ..Default::default()
        })
        .unwrap_err(),
        ERR_TOO_DEEP
    );
    assert_eq!(
        s.create(TodoInput {
            title: "孤儿".into(),
            parent_id: Some("t404".into()),
            ..Default::default()
        })
        .unwrap_err(),
        ERR_MISSING_PARENT
    );
    // The rejected rows were never written.
    assert_eq!(s.list().len(), MAX_DEPTH);
}

#[test]
fn children_count_is_capped() {
    let dir = TempDir::new("child-cap");
    let s = store(&dir);
    let parent = s.create(input("父")).unwrap();
    for i in 0..MAX_CHILDREN {
        child(&s, &parent, &format!("子 {i}"));
    }
    let before: Vec<(String, Option<usize>)> = s
        .list()
        .into_iter()
        .filter(|item| item.parent_id.as_deref() == Some(parent.id.as_str()))
        .map(|item| (item.id, item.sort_order))
        .collect();
    assert_eq!(
        s.create(TodoInput { title: "多一个".into(), parent_id: Some(parent.id.clone()), ..Default::default() })
            .unwrap_err(),
        ERR_TOO_MANY_CHILDREN
    );
    // A rejected create must not shift the existing siblings.
    let after: Vec<(String, Option<usize>)> = s
        .list()
        .into_iter()
        .filter(|item| item.parent_id.as_deref() == Some(parent.id.as_str()))
        .map(|item| (item.id, item.sort_order))
        .collect();
    assert_eq!(after, before);
}

#[test]
fn parent_patch_distinguishes_absent_null_and_value() {
    let absent: TodoPatch = serde_json::from_str(r#"{"title":"x"}"#).unwrap();
    assert_eq!(absent.parent_id, None);
    let cleared: TodoPatch = serde_json::from_str(r#"{"parent_id":null}"#).unwrap();
    assert_eq!(cleared.parent_id, Some(None));
    let moved: TodoPatch = serde_json::from_str(r#"{"parent_id":"p1"}"#).unwrap();
    assert_eq!(moved.parent_id, Some(Some("p1".into())));
}

#[test]
fn legacy_files_keep_their_child_order() {
    let dir = TempDir::new("legacy-child-order");
    let s = store(&dir);
    let parent = s.create(input("父")).unwrap();
    let parent_id = parent.id.clone();
    let a = child(&s, &parent, "A");
    let b = child(&s, &parent, "B");
    let legacy = serde_json::json!({
        "version": 4,
        "items": [
            parent,
            serde_json::json!({ "id": b.id, "title": "B", "done": false, "created_at": "2026-12-10T09:00:00+08:00", "parent_id": parent_id }),
            serde_json::json!({ "id": a.id, "title": "A", "done": false, "created_at": "2026-12-10T09:01:00+08:00", "parent_id": parent_id })
        ]
    });
    fs::write(dir.file(), legacy.to_string()).unwrap();
    let reopened = store(&dir);
    let ids: Vec<String> = reopened.list().iter().filter(|item| item.is_child()).map(|item| item.id.clone()).collect();
    assert_eq!(ids, vec![b.id, a.id]);
}

#[test]
fn deleting_parent_removes_children() {
    let dir = TempDir::new("delete-parent");
    let s = store(&dir);
    let parent = s.create(input("父")).unwrap();
    child(&s, &parent, "子 A");
    child(&s, &parent, "子 B");
    assert_eq!(s.delete(&parent.id).unwrap(), 3);
    assert!(s.list().is_empty());
    assert_eq!(s.delete(&parent.id).unwrap_err(), ERR_MISSING_ID);
}

#[test]
fn deleting_a_middle_node_removes_its_whole_subtree() {
    let dir = TempDir::new("nested-delete");
    let s = store(&dir);
    let root = s.create(input("根")).unwrap();
    let a = child(&s, &root, "A");
    let a1 = child(&s, &a, "A1");
    let a1a = child(&s, &a1, "A1a");
    let b = child(&s, &root, "B");

    assert_eq!(s.delete(&a.id).unwrap(), 3, "A 以及 A1、A1a 都应被删掉");
    let left = s.list();
    assert_eq!(left.len(), 2);
    assert!(left.iter().any(|item| item.id == root.id));
    assert!(left.iter().any(|item| item.id == b.id));
    assert!(left
        .iter()
        .all(|item| item.id != a.id && item.id != a1.id && item.id != a1a.id));
    assert_eq!(s.delete(&root.id).unwrap(), 2);
    assert!(s.list().is_empty());
}

#[test]
fn progress_can_be_added_and_removed() {
    let dir = TempDir::new("progress");
    let s = store(&dir);
    let item = s.create(input("带进展")).unwrap();
    let with_one = s.add_progress(&item.id, "  写完一半  ").unwrap();
    assert_eq!(with_one.progress.len(), 1);
    assert_eq!(with_one.progress[0].text, "写完一半");
    assert!(!with_one.progress[0].at.is_empty());
    s.add_progress(&item.id, "补了测试").unwrap();

    assert_eq!(s.add_progress(&item.id, "   ").unwrap_err(), ERR_EMPTY_PROGRESS);
    let long = "进".repeat(MAX_PROGRESS_CHARS + 1);
    assert_eq!(s.add_progress(&item.id, &long).unwrap_err(), ERR_PROGRESS_TOO_LONG);

    let after_delete = s.delete_progress(&item.id, 0).unwrap();
    assert_eq!(after_delete.progress.len(), 1);
    assert_eq!(after_delete.progress[0].text, "补了测试");
    assert_eq!(s.delete_progress(&item.id, 5).unwrap_err(), ERR_MISSING_PROGRESS);
}

#[test]
fn missing_id_is_reported_for_every_mutation() {
    let dir = TempDir::new("missing-id");
    let s = store(&dir);
    assert_eq!(s.set_done("t404", true).unwrap_err(), ERR_MISSING_ID);
    assert_eq!(s.delete("t404").unwrap_err(), ERR_MISSING_ID);
    assert_eq!(s.add_progress("t404", "x").unwrap_err(), ERR_MISSING_ID);
    assert_eq!(s.delete_progress("t404", 0).unwrap_err(), ERR_MISSING_ID);
    assert_eq!(s.update("t404", TodoPatch::default()).unwrap_err(), ERR_MISSING_ID);
}

#[test]
fn update_progress_edits_text_keeps_time() {
    let dir = TempDir::new("progress-edit");
    let s = store(&dir);
    let item = s.create(input("a")).unwrap();
    s.add_progress(&item.id, "old").unwrap();
    let before = s.list().into_iter().find(|i| i.id == item.id).unwrap();
    let at = before.progress[0].at.clone();
    let after = s.update_progress(&item.id, 0, "  new text  ").unwrap();
    assert_eq!(after.progress[0].text, "new text");
    assert_eq!(after.progress[0].at, at, "修改进展不应改时间戳");
    assert_eq!(
        s.update_progress(&item.id, 0, "   ").unwrap_err(),
        ERR_EMPTY_PROGRESS
    );
    assert_eq!(
        s.update_progress(&item.id, 9, "x").unwrap_err(),
        ERR_MISSING_PROGRESS
    );
}

#[test]
fn finished_parents_reject_new_and_moved_children() {
    let dir = TempDir::new("finished-parent-guard");
    let s = store(&dir);
    let done_parent = s.create(input("已完成父")).unwrap();
    s.set_done(&done_parent.id, true).unwrap();
    let archived_parent = s.create(input("已归档父")).unwrap();
    s.set_done(&archived_parent.id, true).unwrap();
    s.set_archived(&archived_parent.id, true).unwrap();
    let active_parent = s.create(input("活跃父")).unwrap();
    let moving = s.create(input("待移动")).unwrap();
    let before = s.list();

    for parent in [&done_parent, &archived_parent] {
        assert_eq!(
            s.create(TodoInput {
                title: "新子项".into(),
                parent_id: Some(parent.id.clone()),
                ..Default::default()
            })
            .unwrap_err(),
            ERR_FINISHED_PARENT
        );
        assert_eq!(s.list(), before);

        assert_eq!(
            s.update(
                &moving.id,
                TodoPatch {
                    parent_id: Some(Some(parent.id.clone())),
                    ..Default::default()
                },
            )
            .unwrap_err(),
            ERR_FINISHED_NEW_PARENT
        );
        assert_eq!(s.list(), before);
    }

    // An unfinished parent keeps accepting both new children and moves.
    let created = child(&s, &active_parent, "活跃子");
    assert_eq!(
        created.parent_id.as_deref(),
        Some(active_parent.id.as_str())
    );
    let moved = s
        .update(
            &moving.id,
            TodoPatch {
                parent_id: Some(Some(active_parent.id.clone())),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        moved.parent_id.as_deref(),
        Some(active_parent.id.as_str())
    );
}
