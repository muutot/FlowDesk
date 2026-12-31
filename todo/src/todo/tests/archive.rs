use super::*;

#[test]
fn active_completed_and_archived_lists_split_without_losing_rows() {
    let dir = TempDir::new("split-active-archived");
    let s = store(&dir);
    let parent = s
        .create(TodoInput {
            manual_complete: Some(false),
            ..input("父")
        })
        .unwrap();
    let a = child(&s, &parent, "子 A");
    let b = child(&s, &parent, "子 B");
    s.set_done(&a.id, true).unwrap();

    let active = s.list_active();
    assert!(active.iter().all(|item| !item.done));
    assert!(active.iter().any(|item| item.id == parent.id));
    assert!(active.iter().any(|item| item.id == b.id));
    assert!(!active.iter().any(|item| item.id == a.id));
    // Completing is not archiving: the row waits in the completed view.
    let completed = s.list_completed();
    assert_eq!(completed.len(), 1);
    assert_eq!(completed[0].id, a.id);
    assert!(completed[0].done && !completed[0].archived);
    assert!(s.list_archived().is_empty());
    // `list` stays complete for export and the reminder scheduler.
    assert_eq!(s.list().len(), 3);

    // Only an explicit archive action moves completed rows to the archive.
    assert_eq!(s.archive_completed().unwrap(), 1);
    assert!(s.list_completed().is_empty());
    let archived = s.list_archived();
    assert_eq!(archived.len(), 1);
    assert_eq!(archived[0].id, a.id);
    assert!(archived[0].done && archived[0].archived);
    assert_eq!(s.archive_completed().unwrap(), 0, "重复归档不应再改动");

    // Finishing the last open child completes the whole tree; it still
    // needs another explicit archive action to join the archive.
    s.set_done(&b.id, true).unwrap();
    assert!(s.list_active().is_empty());
    let completed = s.list_completed();
    assert_eq!(completed.len(), 2);
    assert!(completed.iter().all(|item| item.done && !item.archived));
    assert_eq!(s.list_archived().len(), 1);
    assert_eq!(s.archive_completed().unwrap(), 2);
    let archived = s.list_archived();
    assert_eq!(archived.len(), 3);
    assert!(archived.iter().all(|item| item.done && item.archived));
}

#[test]
fn set_archived_moves_single_rows_and_rejects_unfinished_rows() {
    let dir = TempDir::new("set-archived");
    let s = store(&dir);
    let done = s.create(input("完成")).unwrap();
    let open = s.create(input("进行中")).unwrap();
    s.set_done(&done.id, true).unwrap();
    assert_eq!(
        s.set_archived(&open.id, true).unwrap_err(),
        ERR_NOT_DONE
    );
    let archived = s.set_archived(&done.id, true).unwrap();
    assert!(archived.done && archived.archived);
    assert_eq!(s.list_completed().len(), 0);
    assert_eq!(s.list_archived().len(), 1);
    let back = s.set_archived(&done.id, false).unwrap();
    assert!(back.done && !back.archived);
    assert_eq!(s.list_completed().len(), 1);
    assert_eq!(s.list_archived().len(), 0);
    // Unarchiving keeps the completion time; it only leaves the archive.
    assert_eq!(back.done_at, archived.done_at);
}

#[test]
fn reopening_an_archived_row_returns_it_to_the_active_list() {
    let dir = TempDir::new("reopen-archived");
    let s = store(&dir);
    let item = s.create(input("归档后重开")).unwrap();
    s.set_done(&item.id, true).unwrap();
    s.archive_completed().unwrap();
    assert!(s.list_active().is_empty());
    assert_eq!(s.list_archived().len(), 1);
    let reopened = s.set_done(&item.id, false).unwrap();
    assert!(!reopened.item.done);
    assert!(!reopened.item.archived);
    assert!(reopened.item.done_at.is_none());
    assert_eq!(s.list_active().len(), 1);
    assert!(s.list_completed().is_empty());
    assert!(s.list_archived().is_empty());
}

#[test]
fn legacy_v8_done_rows_load_as_completed_not_archived() {
    let dir = TempDir::new("legacy-v8-completed");
    let original = r#"{"version":8,"items":[{"id":"t1-1","title":"旧完成项","done":true,"created_at":"2026-12-01T09:00:00+08:00","done_at":"2026-12-02T10:00:00+08:00"}]}"#;
    fs::write(dir.file(), original).unwrap();
    let s = store(&dir);
    assert!(s.list_active().is_empty());
    let completed = s.list_completed();
    assert_eq!(completed.len(), 1);
    assert!(completed[0].done && !completed[0].archived);
    assert!(s.list_archived().is_empty());
    let summary = s.summary();
    assert_eq!((summary.completed, summary.archived), (1, 0));
    // The next save stamps v9 and keeps the row completed.
    s.create(input("新待办")).unwrap();
    let text = fs::read_to_string(dir.file()).unwrap();
    assert!(text.contains(&format!("\"version\":{TODO_SCHEMA_VERSION}")));
    assert!(text.contains("\"archived\":false"));
}

#[test]
fn archived_flag_on_unfinished_row_is_repaired_on_load() {
    let dir = TempDir::new("archived-without-done");
    let original = r#"{"version":9,"items":[{"id":"t1-1","title":"手改","done":false,"archived":true,"created_at":"2026-12-01T09:00:00+08:00"}]}"#;
    fs::write(dir.file(), original).unwrap();
    let s = store(&dir);
    let active = s.list_active();
    assert_eq!(active.len(), 1);
    assert!(!active[0].archived);
    assert!(s.list_archived().is_empty());
}

#[test]
fn clear_done_keeps_archived_rows_and_clear_archived_keeps_completed_rows() {
    let dir = TempDir::new("clear-split");
    let s = store(&dir);
    let completed = s.create(input("已完成")).unwrap();
    let archived = s.create(input("已归档")).unwrap();
    let open = s.create(input("进行中")).unwrap();
    s.set_done(&completed.id, true).unwrap();
    s.set_done(&archived.id, true).unwrap();
    s.set_archived(&archived.id, true).unwrap();

    assert_eq!(s.clear_done().unwrap(), 1);
    let remaining = s.list();
    assert!(remaining.iter().any(|item| item.id == archived.id));
    assert!(remaining.iter().any(|item| item.id == open.id));
    assert!(!remaining.iter().any(|item| item.id == completed.id));

    assert_eq!(s.clear_archived().unwrap(), 1);
    let remaining = s.list();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, open.id);
}

#[test]
fn clear_archived_with_snapshot_can_restore_archived_rows() {
    let dir = TempDir::new("clear-archived-snapshot");
    let s = store(&dir);
    let archived = s.create(input("归档保留")).unwrap();
    let completed = s.create(input("已完成保留")).unwrap();
    s.set_done(&archived.id, true).unwrap();
    s.archive_completed().unwrap();
    s.set_done(&completed.id, true).unwrap();
    assert_eq!(s.clear_archived_with_snapshot().unwrap(), 1);
    assert!(s.list_archived().is_empty());
    assert_eq!(s.list_completed().len(), 1);
    assert_eq!(s.restore_todos_snapshot().unwrap(), 2);
    assert_eq!(s.list_archived().len(), 1);
    assert_eq!(s.list_completed().len(), 1);
}

#[test]
fn summary_counts_active_completed_archived_today_and_child_progress() {
    let dir = TempDir::new("todo-summary");
    let s = store(&dir);
    let parent = s
        .create(TodoInput {
            manual_complete: Some(false),
            ..input("父")
        })
        .unwrap();
    let a = child(&s, &parent, "子 A");
    let b = child(&s, &parent, "子 B");
    s.set_done(&a.id, true).unwrap();

    let summary = s.summary();
    assert_eq!(summary.active, 2);
    assert_eq!(summary.completed, 1);
    assert_eq!(summary.archived, 0);
    assert_eq!(summary.done_today, 1);
    assert_eq!(summary.top_level, 1, "children do not consume the top-level quota");
    assert_eq!(
        summary.children.get(&parent.id),
        Some(&TodoChildStat { total: 2, done: 1 })
    );
    assert!(!summary.children.contains_key(&a.id));

    s.archive_completed().unwrap();
    let summary = s.summary();
    assert_eq!(summary.completed, 0);
    assert_eq!(summary.archived, 1);
    assert_eq!(summary.done_today, 1);
    assert_eq!(summary.top_level, 1, "archived rows do not consume the top-level quota");

    s.set_done(&b.id, true).unwrap();
    let summary = s.summary();
    assert_eq!(summary.active, 0);
    assert_eq!(summary.completed, 2);
    assert_eq!(summary.archived, 1);
    assert_eq!(summary.done_today, 3);
    assert_eq!(
        summary.children.get(&parent.id),
        Some(&TodoChildStat { total: 2, done: 2 })
    );

    s.archive_completed().unwrap();
    let summary = s.summary();
    assert_eq!(summary.completed, 0);
    assert_eq!(summary.archived, 3);
    assert_eq!(summary.top_level, 0, "only archived roots remain");
}

#[test]
fn subtrees_by_ids_returns_the_requested_family_only() {
    let dir = TempDir::new("todo-subtrees");
    let s = store(&dir);
    let root = s.create(input("根")).unwrap();
    let branch = child(&s, &root, "分支");
    let leaf = child(&s, &branch, "叶子");
    let sibling = child(&s, &root, "兄弟");
    let other = s.create(input("另一棵树")).unwrap();

    let got = s.subtrees_by_ids(&[leaf.id.clone()]);
    let ids: HashSet<&str> = got.iter().map(|item| item.id.as_str()).collect();
    assert!(ids.contains(root.id.as_str()));
    assert!(ids.contains(branch.id.as_str()));
    assert!(ids.contains(leaf.id.as_str()));
    assert!(ids.contains(sibling.id.as_str()));
    assert!(!ids.contains(other.id.as_str()));

    let only_other = s.subtrees_by_ids(&[other.id.clone(), "missing".to_string()]);
    assert_eq!(only_other.len(), 1);
    assert_eq!(only_other[0].id, other.id);
    assert!(s.subtrees_by_ids(&[]).is_empty());
}

#[test]
fn subtrees_by_ids_includes_completed_and_archived_children_of_an_active_parent() {
    let dir = TempDir::new("todo-subtrees-finished");
    let s = store(&dir);
    let parent = s.create(input("父")).unwrap();
    let active = child(&s, &parent, "进行中");
    let completed = child(&s, &parent, "已完成");
    let archived = child(&s, &parent, "已归档");
    s.set_done(&completed.id, true).unwrap();
    s.set_done(&archived.id, true).unwrap();
    s.set_archived(&archived.id, true).unwrap();

    // The normal list still carries only open rows, so the detail panel
    // needs the family closure to show finished children.
    let active_ids: HashSet<String> =
        s.list_active().into_iter().map(|item| item.id).collect();
    assert!(active_ids.contains(&parent.id));
    assert!(active_ids.contains(&active.id));
    assert!(!active_ids.contains(&completed.id));
    assert!(!active_ids.contains(&archived.id));

    let got = s.subtrees_by_ids(&[parent.id.clone()]);
    let by_id: HashMap<&str, &TodoItem> =
        got.iter().map(|item| (item.id.as_str(), item)).collect();
    assert_eq!(got.len(), 4);
    assert!(by_id.contains_key(active.id.as_str()));
    assert_eq!(
        by_id
            .get(completed.id.as_str())
            .map(|item| (item.done, item.archived)),
        Some((true, false))
    );
    assert_eq!(
        by_id
            .get(archived.id.as_str())
            .map(|item| (item.done, item.archived)),
        Some((true, true))
    );
}

#[test]
fn subtrees_by_ids_handles_a_deep_hand_edited_chain() {
    let dir = TempDir::new("todo-subtrees-deep");
    let depth = 1500usize;
    let rows: Vec<TodoItem> = (0..depth)
        .map(|index| {
            let parent = (index > 0).then(|| format!("n{}", index - 1));
            row(
                &format!("n{index}"),
                &format!("节点 {index}"),
                parent.as_deref(),
            )
        })
        .collect();
    let payload = serde_json::to_string(&TodoFileOut {
        version: TODO_SCHEMA_VERSION,
        items: &rows,
    })
    .unwrap();
    fs::write(dir.file(), payload).unwrap();
    let s = store(&dir);
    let started = std::time::Instant::now();
    let got = s.subtrees_by_ids(&["n1499".to_string()]);
    let elapsed = started.elapsed();
    assert_eq!(got.len(), depth);
    assert!(got.iter().any(|item| item.id == "n0"));
    assert!(got.iter().any(|item| item.id == "n1499"));
    assert!(
        elapsed < std::time::Duration::from_secs(2),
        "1500 层链路子树查询过慢: {elapsed:?}"
    );
}

#[test]
fn clear_done_promotes_archived_orphans_and_allows_create() {
    let dir = TempDir::new("clear-done-promote");
    let s = store(&dir);
    let parent = s
        .create(TodoInput {
            manual_complete: Some(false),
            ..input("父")
        })
        .unwrap();
    let c1 = child(&s, &parent, "C1");
    let c2 = child(&s, &parent, "C2");
    s.set_done(&c1.id, true).unwrap();
    assert_eq!(s.archive_completed().unwrap(), 1);
    let finished = s.set_done(&c2.id, true).unwrap();
    assert_eq!(finished.cascaded.len(), 1);
    assert_eq!(finished.cascaded[0].id, parent.id);
    assert_eq!(s.clear_done_with_snapshot().unwrap(), 2);

    let archived = s.list_archived();
    assert_eq!(archived.len(), 1);
    assert_eq!(archived[0].id, c1.id);
    assert_eq!(archived[0].parent_id, None);
    assert_eq!(archived[0].sort_order, None);
    assert!(s
        .list()
        .iter()
        .all(|item| item.id != parent.id && item.id != c2.id));

    // The promoted orphan is persisted, so later writes no longer fail with
    // ERR_MISSING_PARENT.
    let created = s.create(input("新待办")).unwrap();
    assert_eq!(created.title, "新待办");
    drop(s);
    let reopened = store(&dir);
    assert_eq!(reopened.list_active().len(), 1);
    let archived = reopened.list_archived();
    assert_eq!(archived.len(), 1);
    assert_eq!(archived[0].parent_id, None);
}

#[test]
fn clear_done_promotes_orphan_after_parent_unarchived() {
    let dir = TempDir::new("clear-done-unarchived-parent");
    let s = store(&dir);
    let parent = s.create(input("归档父")).unwrap();
    let c = child(&s, &parent, "归档子");
    s.set_done(&parent.id, true).unwrap();
    assert_eq!(s.archive_completed().unwrap(), 2);
    let back = s.set_archived(&parent.id, false).unwrap();
    assert!(back.done && !back.archived);

    assert_eq!(s.clear_done().unwrap(), 1);
    let archived = s.list_archived();
    assert_eq!(archived.len(), 1);
    assert_eq!(archived[0].id, c.id);
    assert_eq!(archived[0].parent_id, None);
    assert_eq!(archived[0].sort_order, None);
    assert_eq!(s.create(input("新待办")).unwrap().title, "新待办");
}

#[test]
fn clear_archived_promotes_active_children_of_an_archived_parent() {
    let dir = TempDir::new("clear-archived-promote");
    let s = store(&dir);
    let payload = serde_json::json!({
        "version": TODO_SCHEMA_VERSION,
        "items": [
            {
                "id": "p", "title": "归档父", "done": true, "archived": true,
                "created_at": "2026-12-15T09:00:00+08:00",
                "done_at": "2026-12-15T10:00:00+08:00",
            },
            {
                "id": "c", "title": "活跃子", "done": false,
                "created_at": "2026-12-15T09:01:00+08:00",
                "parent_id": "p",
            },
        ],
    })
    .to_string();
    assert_eq!(s.import_json(&payload).unwrap(), 2);
    assert_eq!(s.clear_archived_with_snapshot().unwrap(), 1);
    let active = s.list_active();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].id, "c");
    assert_eq!(active[0].parent_id, None);
    assert_eq!(active[0].sort_order, None);
    assert_eq!(s.create(input("新待办")).unwrap().title, "新待办");

    assert_eq!(s.import_json(&payload).unwrap(), 2);
    assert_eq!(s.clear_archived().unwrap(), 1);
    let active = s.list_active();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].id, "c");
    assert_eq!(active[0].parent_id, None);
    assert_eq!(active[0].sort_order, None);
}

#[test]
fn archived_top_level_rows_do_not_consume_active_quota() {
    let dir = TempDir::new("archived-quota");
    let s = store(&dir);
    let mut archived_rows: Vec<TodoItem> = (0..MAX_ITEMS)
        .map(|i| {
            let mut item = row(&format!("arch-{i}"), &format!("归档 {i}"), None);
            item.done = true;
            item.archived = true;
            item.done_at = Some("2026-12-15T10:00:00+08:00".into());
            item
        })
        .collect();
    let payload = serde_json::to_string(&TodoFileOut {
        version: TODO_SCHEMA_VERSION,
        items: &archived_rows,
    })
    .unwrap();
    assert_eq!(s.import_json(&payload).unwrap(), MAX_ITEMS);
    assert_eq!(s.list_archived().len(), MAX_ITEMS);
    assert_eq!(s.create(input("新顶层")).unwrap().title, "新顶层");
    assert_eq!(s.list_active().len(), 1);
    assert_eq!(s.list_archived().len(), MAX_ITEMS);

    // 499 archived top-level rows plus one active repeating root: completing
    // the root may schedule its next occurrence without tripping the cap.
    let mut rows: Vec<TodoItem> = archived_rows.drain(..(MAX_ITEMS - 1)).collect();
    let mut repeating = row("repeat", "重复", None);
    repeating.due_date = Some("2026-12-09".into());
    repeating.repeat_rule = Some("daily".into());
    rows.push(repeating);
    let payload = serde_json::to_string(&TodoFileOut {
        version: TODO_SCHEMA_VERSION,
        items: &rows,
    })
    .unwrap();
    assert_eq!(s.import_json(&payload).unwrap(), MAX_ITEMS);
    let done = s.set_done("repeat", true).unwrap();
    assert!(done.item.done);
    let listed = s.list();
    assert_eq!(listed.len(), MAX_ITEMS + 1);
    let occurrence = listed
        .iter()
        .find(|item| item.id != "repeat" && item.title == "重复")
        .expect("完成重复任务应生成下一次实例");
    assert!(!occurrence.done);
    assert_eq!(occurrence.due_date.as_deref(), Some("2026-12-10"));
    assert_eq!(occurrence.parent_id, None);
    assert_eq!(s.list_archived().len(), MAX_ITEMS - 1);
    assert!(
        ERR_FULL.contains("归档"),
        "上限文案应说明归档不占配额: {ERR_FULL}"
    );
}
