use super::*;

#[test]
fn finishing_parent_cascades_to_children() {
    let dir = TempDir::new("cascade-down");
    let s = store(&dir);
    let parent = s.create(input("父")).unwrap();
    child(&s, &parent, "子 A");
    child(&s, &parent, "子 B");

    let result = s.set_done(&parent.id, true).unwrap();
    assert!(result.item.done);
    assert_eq!(result.cascaded.len(), 2);
    assert!(s.list().iter().all(|item| item.done));
    assert!(s.list().iter().filter(|item| item.is_child()).all(|item| item.done_at.is_some()));

    let reopened = s.set_done(&parent.id, false).unwrap();
    assert!(!reopened.item.done);
    assert_eq!(reopened.cascaded.len(), 2);
    assert!(s.list().iter().all(|item| !item.done && item.done_at.is_none()));
}

#[test]
fn finishing_last_child_finishes_parent() {
    let dir = TempDir::new("cascade-up");
    let s = store(&dir);
    let parent = s
        .create(TodoInput {
            manual_complete: Some(false),
            ..input("父")
        })
        .unwrap();
    let a = child(&s, &parent, "子 A");
    let b = child(&s, &parent, "子 B");

    let first = s.set_done(&a.id, true).unwrap();
    assert!(first.cascaded.is_empty(), "还有子项未完成，父项不应完成");
    assert!(!s.list().iter().find(|i| i.id == parent.id).unwrap().done);

    let second = s.set_done(&b.id, true).unwrap();
    assert_eq!(second.cascaded.len(), 1);
    assert_eq!(second.cascaded[0].id, parent.id);
    assert!(second.cascaded[0].done);
}

#[test]
fn reopening_one_child_reopens_parent() {
    let dir = TempDir::new("reopen-child");
    let s = store(&dir);
    let parent = s.create(input("父")).unwrap();
    let a = child(&s, &parent, "子 A");
    let b = child(&s, &parent, "子 B");
    s.set_done(&parent.id, true).unwrap();

    let reopened = s.set_done(&a.id, false).unwrap();
    assert!(!reopened.item.done);
    let parent_after = s.list().into_iter().find(|i| i.id == parent.id).unwrap();
    assert!(!parent_after.done, "子项被重新打开时父项必须跟着打开");
    assert!(s.list().iter().find(|i| i.id == b.id).unwrap().done);
}

#[test]
fn manual_parent_waits_for_explicit_completion() {
    let dir = TempDir::new("manual-parent");
    let s = store(&dir);
    let parent = s
        .create(TodoInput {
            title: "父".to_string(),
            manual_complete: Some(true),
            ..Default::default()
        })
        .unwrap();
    assert!(parent.manual_complete);
    let a = child(&s, &parent, "子 A");
    let b = child(&s, &parent, "子 B");

    let first = s.set_done(&a.id, true).unwrap();
    assert!(first.cascaded.is_empty());
    let second = s.set_done(&b.id, true).unwrap();
    assert!(
        second.cascaded.is_empty(),
        "开启手动完成后，最后子项完成也不应自动完成父项"
    );
    let after_children = s.list().into_iter().find(|i| i.id == parent.id).unwrap();
    assert!(!after_children.done);
    assert!(after_children.done_at.is_none());
    assert!(s.list().iter().filter(|i| i.is_child()).all(|i| i.done));

    let explicit = s.set_done(&parent.id, true).unwrap();
    assert!(explicit.item.done);
    assert!(explicit.cascaded.is_empty(), "子项都已完成，显式完成父项不再级联");
    assert!(s.list().iter().find(|i| i.id == parent.id).unwrap().done);

    // 重开任一子项仍会重开已手动完成的父项。
    let reopened = s.set_done(&a.id, false).unwrap();
    assert!(!reopened.item.done);
    assert_eq!(reopened.cascaded.len(), 1);
    assert_eq!(reopened.cascaded[0].id, parent.id);
    assert!(!reopened.cascaded[0].done);
}

#[test]
fn manual_middle_node_blocks_upward_cascade_until_clicked() {
    let dir = TempDir::new("manual-middle");
    let s = store(&dir);
    let root = s
        .create(TodoInput {
            manual_complete: Some(false),
            ..input("根")
        })
        .unwrap();
    let a = child(&s, &root, "A");
    let a1 = child(&s, &a, "A1");
    let b = child(&s, &root, "B");
    s.update(
        &a.id,
        TodoPatch {
            manual_complete: Some(true),
            ..Default::default()
        },
    )
    .unwrap();

    // 孙项完成：A 需手动完成，根也不能被带上。
    let done_a1 = s.set_done(&a1.id, true).unwrap();
    assert!(done_a1.cascaded.is_empty());
    let listed = s.list();
    assert!(!listed.iter().find(|i| i.id == a.id).unwrap().done);
    assert!(!listed.iter().find(|i| i.id == root.id).unwrap().done);

    // 显式完成 A 后，根还差 B；完成 B 才会自动完成根。
    let done_a = s.set_done(&a.id, true).unwrap();
    assert!(done_a.item.done);
    assert!(done_a.cascaded.is_empty());
    let done_b = s.set_done(&b.id, true).unwrap();
    assert_eq!(done_b.cascaded.len(), 1);
    assert_eq!(done_b.cascaded[0].id, root.id);
    assert!(done_b.cascaded[0].done);
}

#[test]
fn clearing_manual_flag_does_not_retroactively_complete_parent() {
    let dir = TempDir::new("manual-toggle");
    let s = store(&dir);
    let parent = s
        .create(TodoInput {
            title: "父".to_string(),
            manual_complete: Some(true),
            ..Default::default()
        })
        .unwrap();
    let a = child(&s, &parent, "子 A");
    s.set_done(&a.id, true).unwrap();
    assert!(!s.list().iter().find(|i| i.id == parent.id).unwrap().done);

    // 关闭开关不会立刻补完成；下一次子项完成时才恢复自动完成。
    let cleared = s
        .update(
            &parent.id,
            TodoPatch {
                manual_complete: Some(false),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(!cleared.manual_complete);
    assert!(!s.list().iter().find(|i| i.id == parent.id).unwrap().done);

    let b = child(&s, &parent, "子 B");
    let done_b = s.set_done(&b.id, true).unwrap();
    assert!(done_b.cascaded.iter().any(|i| i.id == parent.id && i.done));
}

#[test]
fn manual_repeating_parent_only_schedules_next_when_clicked() {
    let dir = TempDir::new("manual-repeat");
    let s = store(&dir);
    let parent = s
        .create(TodoInput {
            title: "每周清理".to_string(),
            due_date: Some("2026-12-09".to_string()),
            repeat_rule: Some("weekly".to_string()),
            manual_complete: Some(true),
            ..Default::default()
        })
        .unwrap();
    let only = child(&s, &parent, "子项");
    s.set_done(&only.id, true).unwrap();
    assert_eq!(s.list().len(), 2, "父项未手动完成时不应生成下一实例");
    assert!(s
        .list()
        .iter()
        .find(|i| i.id == parent.id)
        .is_some_and(|i| !i.done));

    let done = s.set_done(&parent.id, true).unwrap();
    assert!(done.item.done);
    let items = s.list();
    let next: Vec<_> = items
        .iter()
        .filter(|i| i.id != parent.id && i.title == "每周清理")
        .collect();
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].due_date.as_deref(), Some("2026-12-16"));
    assert!(next[0].manual_complete, "下一实例沿用父项的手动完成设置");
    assert!(!next[0].done);
}

#[test]
fn manual_complete_roundtrips_through_disk_and_import() {
    let dir = TempDir::new("manual-roundtrip");
    let s = store(&dir);
    let parent = s
        .create(TodoInput {
            title: "手动父项".to_string(),
            manual_complete: Some(true),
            ..Default::default()
        })
        .unwrap();
    let exported = s.export_json().unwrap();
    assert!(exported.contains("\"manual_complete\": true"));

    let reloaded = store(&dir);
    assert!(reloaded
        .list()
        .iter()
        .find(|i| i.id == parent.id)
        .unwrap()
        .manual_complete);

    let other_dir = TempDir::new("manual-import");
    let other = store(&other_dir);
    assert_eq!(other.import_json(&exported).unwrap(), 1);
    assert!(other.list()[0].manual_complete);
}

#[test]
fn repeated_toggle_is_idempotent() {
    let dir = TempDir::new("idempotent");
    let s = store(&dir);
    let parent = s.create(input("父")).unwrap();
    child(&s, &parent, "子");
    let first = s.set_done(&parent.id, true).unwrap();
    let again = s.set_done(&parent.id, true).unwrap();
    assert!(again.cascaded.is_empty());
    assert_eq!(again.item.done_at, first.item.done_at, "重复设置不得刷新完成时间");
}

#[test]
fn nested_completion_cascades_down_and_up_the_whole_chain() {
    let dir = TempDir::new("nested-cascade");
    let s = store(&dir);
    let root = s
        .create(TodoInput {
            manual_complete: Some(false),
            ..input("根")
        })
        .unwrap();
    let a = child(&s, &root, "A");
    let a1 = child(&s, &a, "A1");
    let a2 = child(&s, &a, "A2");
    let b = child(&s, &root, "B");

    let done_a = s.set_done(&a.id, true).unwrap();
    assert!(done_a.item.done);
    assert_eq!(done_a.cascaded.len(), 2, "完成中间节点要带上全部孙项");
    assert!(s.list().iter().find(|i| i.id == a1.id).unwrap().done);
    assert!(s.list().iter().find(|i| i.id == a2.id).unwrap().done);
    assert!(
        !s.list().iter().find(|i| i.id == root.id).unwrap().done,
        "B 未完成，根节点不应完成"
    );
    assert!(!s.list().iter().find(|i| i.id == b.id).unwrap().done);

    let done_b = s.set_done(&b.id, true).unwrap();
    assert_eq!(done_b.cascaded.len(), 1);
    assert_eq!(done_b.cascaded[0].id, root.id);
    assert!(s.list().iter().all(|item| item.done));

    let reopened = s.set_done(&root.id, false).unwrap();
    assert!(!reopened.item.done);
    assert_eq!(reopened.cascaded.len(), 4, "重开根节点要打开整棵子树");
    assert!(s
        .list()
        .iter()
        .all(|item| !item.done && item.done_at.is_none()));
}

#[test]
fn reopening_a_deep_child_reopens_its_ancestors() {
    let dir = TempDir::new("nested-reopen");
    let s = store(&dir);
    let root = s.create(input("根")).unwrap();
    let a = child(&s, &root, "A");
    let a1 = child(&s, &a, "A1");
    let a2 = child(&s, &a, "A2");
    let b = child(&s, &root, "B");
    s.set_done(&root.id, true).unwrap();

    let reopened = s.set_done(&a1.id, false).unwrap();
    assert!(!reopened.item.done);
    assert_eq!(reopened.cascaded.len(), 2, "A 和根节点都要重新打开");
    let listed = s.list();
    assert!(!listed.iter().find(|i| i.id == a.id).unwrap().done);
    assert!(!listed.iter().find(|i| i.id == root.id).unwrap().done);
    assert!(listed.iter().find(|i| i.id == a2.id).unwrap().done);
    assert!(listed.iter().find(|i| i.id == b.id).unwrap().done);

    // Reopening the middle node opens its whole subtree too.
    let mid = s.set_done(&a.id, false).unwrap();
    assert!(mid.cascaded.iter().any(|item| item.id == a2.id && !item.done));
    let listed = s.list();
    assert!(listed
        .iter()
        .filter(|item| item.id == a.id || item.id == a1.id || item.id == a2.id)
        .all(|item| !item.done));
    assert!(listed.iter().find(|item| item.id == b.id).unwrap().done);
}

#[test]
fn clear_done_removes_nested_done_rows() {
    let dir = TempDir::new("nested-clear-done");
    let s = store(&dir);
    let root = s.create(input("根")).unwrap();
    let a = child(&s, &root, "A");
    child(&s, &a, "A1");
    child(&s, &root, "B");
    s.set_done(&a.id, true).unwrap();
    assert_eq!(s.clear_done().unwrap(), 2, "A 与 A1 一起清掉，根和 B 留下");
    let left = s.list();
    assert_eq!(left.len(), 2);
    assert!(left.iter().all(|item| !item.done));
}

#[test]
fn clear_done_removes_children_too() {
    let dir = TempDir::new("clear-done");
    let s = store(&dir);
    let parent = s.create(input("父")).unwrap();
    let a = child(&s, &parent, "子 A");
    child(&s, &parent, "子 B");
    s.set_done(&a.id, false).unwrap();
    s.set_done(&parent.id, true).unwrap();
    assert_eq!(s.clear_done().unwrap(), 3, "父项及其子项都已完成，应一起清掉");
    assert!(s.list().is_empty());

    // A parent with one finished and one open child stays: only the
    // finished child row goes. (Finishing the *only* child would cascade
    // the parent closed, which is the case covered above.)
    let keep = s.create(input("留下")).unwrap();
    let done_kid = child(&s, &keep, "已完成子项");
    child(&s, &keep, "未完成子项");
    s.set_done(&done_kid.id, true).unwrap();
    assert_eq!(s.clear_done().unwrap(), 1);
    let left = s.list();
    assert_eq!(left.len(), 2, "未完成的父项与其未完成子项必须留下");
    assert!(left.iter().any(|i| i.id == keep.id && !i.done));
}

#[test]
fn clear_done_with_snapshot_counts_done_children_too() {
    let dir = TempDir::new("clear-snapshot-count");
    let s = store(&dir);
    let parent = s.create(input("父")).unwrap();
    let done_child = child(&s, &parent, "已完成子项");
    child(&s, &parent, "未完成子项");
    s.set_done(&done_child.id, true).unwrap();
    assert_eq!(s.clear_done_with_snapshot().unwrap(), 1);
    let left = s.list();
    assert_eq!(left.len(), 2);
    assert!(left.iter().any(|i| i.id == parent.id && !i.done));
    assert!(left.iter().all(|i| i.id != done_child.id));
}

#[test]
fn clear_done_with_snapshot_is_a_noop_when_nothing_is_done() {
    let dir = TempDir::new("clear-snapshot-zero");
    let s = store(&dir);
    s.create(input("未完成")).unwrap();
    let live_before = fs::read(dir.file()).unwrap();
    let rx = s.subscribe();
    let snapshot = dir.0.join("todos.json.import-snapshot");
    let tmp = dir.0.join("todos.json.import-snapshot.tmp");

    assert_eq!(s.clear_done_with_snapshot().unwrap(), 0);
    assert!(!snapshot.exists());
    assert!(!tmp.exists());
    assert_eq!(fs::read(dir.file()).unwrap(), live_before);
    assert!(!rx.has_changed().unwrap());
}

#[test]
fn clear_done_snapshot_is_exact_and_restore_is_idempotent() {
    let dir = TempDir::new("clear-snapshot-restore");
    let s = store(&dir);
    let keep = s.create(input("未完成")).unwrap();
    let done = s.create(input("已完成")).unwrap();
    s.set_done(&done.id, true).unwrap();
    let before = s.list();
    let before_bytes = fs::read(dir.file()).unwrap();
    let snapshot = dir.0.join("todos.json.import-snapshot");

    assert_eq!(s.clear_done_with_snapshot().unwrap(), 1);
    assert_eq!(fs::read(&snapshot).unwrap(), before_bytes);
    assert_eq!(s.list().len(), 1);
    assert!(s.list().iter().all(|i| i.id != done.id));

    assert_eq!(s.restore_todos_snapshot().unwrap(), 2);
    assert_eq!(s.list(), before);
    let restored_bytes = fs::read(dir.file()).unwrap();
    assert_eq!(fs::read(&snapshot).unwrap(), restored_bytes);
    assert_eq!(s.restore_todos_snapshot().unwrap(), 2);
    assert_eq!(s.list(), before);
    assert_eq!(fs::read(dir.file()).unwrap(), restored_bytes);
    assert!(s.list().iter().any(|i| i.id == keep.id));
}

#[test]
fn clear_done_snapshot_failure_aborts_the_clear() {
    let dir = TempDir::new("clear-snapshot-failure");
    let s = store(&dir);
    s.create(input("未完成")).unwrap();
    let done = s.create(input("已完成")).unwrap();
    s.set_done(&done.id, true).unwrap();
    let before = s.list();
    let before_bytes = fs::read(dir.file()).unwrap();
    let rx = s.subscribe();
    // A directory at the snapshot destination makes the atomic rename fail
    // on every platform without relying on permissions or ACL tricks.
    fs::create_dir(dir.0.join("todos.json.import-snapshot")).unwrap();

    assert!(s.clear_done_with_snapshot().is_err());
    assert_eq!(s.list(), before);
    assert_eq!(fs::read(dir.file()).unwrap(), before_bytes);
    assert!(!rx.has_changed().unwrap());
}
