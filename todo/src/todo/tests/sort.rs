use super::*;

#[test]
fn list_is_sorted_due_then_priority_then_done() {
    let dir = TempDir::new("sort");
    let s = store(&dir);
    let undated = s.create(input("无期")).unwrap();
    let later = s
        .create(TodoInput { due_date: Some("2026-12-20".into()), ..input("晚") })
        .unwrap();
    let soon_high = s
        .create(TodoInput { due_date: Some("2026-12-10".into()), priority: 3, ..input("近期高") })
        .unwrap();
    let soon_low = s
        .create(TodoInput { due_date: Some("2026-12-10".into()), priority: 1, ..input("近期低") })
        .unwrap();
    s.set_done(&later.id, true).unwrap();

    let ids: Vec<String> = s.list().into_iter().map(|i| i.id).collect();
    assert_eq!(
        ids,
        vec![soon_high.id, soon_low.id, undated.id, later.id],
        "未完成按截止日期升序（无期垫底）、同期按优先级降序；已完成在后"
    );
}

#[test]
fn done_items_sort_newest_first() {
    let dir = TempDir::new("sort-done");
    let s = store(&dir);
    let a = s.create(input("a")).unwrap();
    let b = s.create(input("b")).unwrap();
    s.set_done(&a.id, true).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    s.set_done(&b.id, true).unwrap();
    let ids: Vec<String> = s.list().iter().map(|i| i.id.clone()).collect();
    assert_eq!(ids, vec![b.id, a.id], "最近完成的排在最前");
}

#[test]
fn disk_order_matches_list_order() {
    let dir = TempDir::new("disk-order");
    let s = store(&dir);
    for (title, due) in [("c", None), ("a", Some("2026-12-11")), ("b", Some("2026-12-10"))] {
        s.create(TodoInput { due_date: due.map(str::to_string), ..input(title) })
            .unwrap();
    }
    let memory: Vec<String> = s.list().into_iter().map(|i| i.title).collect();
    let reloaded: Vec<String> = store(&dir).list().into_iter().map(|i| i.title).collect();
    assert_eq!(memory, reloaded);
    assert_eq!(memory, vec!["b".to_string(), "a".to_string(), "c".to_string()]);
}

#[test]
fn sort_items_puts_children_under_their_parent_even_when_view_order_differs() {
    let mut a = row("a", "子 A", Some("p1"));
    a.sort_order = Some(0);
    a.created_at = "2026-12-14T09:28:54+08:00".into();
    a.done = true;
    a.done_at = Some("2026-12-26T17:49:00+08:00".into());
    let mut b = row("b", "子 B", Some("p1"));
    b.sort_order = Some(1);
    b.due_date = Some("2026-12-23".into());
    b.created_at = "2026-12-14T16:50:03+08:00".into();
    let mut c = row("c", "子 C", Some("p2"));
    c.sort_order = Some(0);
    c.created_at = "2026-12-11T08:54:45+08:00".into();
    let mut p1 = row("p1", "父一", None);
    p1.created_at = "2026-12-14T09:00:00+08:00".into();
    let mut p2 = row("p2", "父二", None);
    p2.created_at = "2026-12-11T08:00:00+08:00".into();
    // Same-parent siblings follow sort_order even when their view order is
    // the opposite; roots follow the view order; each parent sits directly
    // before its children.
    let mut items = vec![a, b, c, p1, p2];
    sort_items(&mut items);
    let ids: Vec<&str> = items.iter().map(|item| item.id.as_str()).collect();
    assert_eq!(ids, vec!["p2", "c", "p1", "a", "b"]);
}

#[test]
fn sort_items_keeps_partial_slices_and_parent_loops_deterministic() {
    let mut orphan = row("o", "孤儿子项", Some("gone"));
    orphan.due_date = Some("2026-12-10".into());
    let mut root = row("r", "顶层", None);
    root.created_at = "2026-12-12T09:00:00+08:00".into();
    let mut a = row("a", "环 A", Some("b"));
    a.sort_order = Some(0);
    let mut b = row("b", "环 B", Some("a"));
    b.sort_order = Some(0);
    let mut items = vec![orphan, root, a, b];
    sort_items(&mut items);
    let ids: Vec<&str> = items.iter().map(|item| item.id.as_str()).collect();
    // A parent missing from a filtered slice behaves like a root in view
    // order, and a parent loop still emits every row exactly once.
    assert_eq!(ids, vec!["o", "r", "a", "b"]);
}

#[test]
fn completing_a_child_does_not_panic_when_sibling_and_view_order_conflict() {
    // Mirrors the reported crash: several parents whose children are ordered
    // by sort_order while their due dates (and the children of other
    // parents) put them in a different view order. Completing a child used
    // to feed a cyclic comparator to Rust's sort, which panicked with
    // "comparison function does not correctly implement a total order" and
    // aborted the app.
    let dir = TempDir::new("toggle-conflict-order");
    let s = store(&dir);
    fn add(
        items: &mut Vec<TodoItem>,
        id: &str,
        parent: Option<&str>,
        order: Option<usize>,
        created: &str,
    ) {
        let mut item = row(id, id, parent);
        item.sort_order = order;
        item.created_at = created.into();
        items.push(item);
    }
    let mut items: Vec<TodoItem> = Vec::new();
    add(&mut items, "p1", None, None, "2026-12-14T09:00:00+08:00");
    add(&mut items, "a", Some("p1"), Some(0), "2026-12-14T09:28:54+08:00");
    add(&mut items, "b", Some("p1"), Some(1), "2026-12-14T16:50:03+08:00");
    items.iter_mut().find(|item| item.id == "b").unwrap().due_date = Some("2026-12-23".into());
    add(&mut items, "p1c", Some("p1"), Some(2), "2026-12-16T14:47:39+08:00");
    add(&mut items, "p1d", Some("p1"), Some(3), "2026-12-16T14:47:52+08:00");
    add(&mut items, "p1e", Some("p1"), Some(4), "2026-12-21T11:21:04+08:00");
    add(&mut items, "p1f", Some("p1"), Some(5), "2026-12-21T11:21:08+08:00");
    add(&mut items, "p2", None, None, "2026-12-11T08:00:00+08:00");
    add(&mut items, "c", Some("p2"), Some(0), "2026-12-11T08:54:45+08:00");
    add(&mut items, "p2b", Some("p2"), Some(1), "2026-12-11T08:54:49+08:00");
    add(&mut items, "p2c", Some("p2"), Some(2), "2026-12-11T08:56:41+08:00");
    add(&mut items, "p2d", Some("p2"), Some(3), "2026-12-11T09:04:21+08:00");
    for r in 3..=6 {
        let parent = format!("p{r}");
        add(&mut items, &parent, None, None, &format!("2026-12-1{r}T08:00:00+08:00"));
        for k in 0..3 {
            let id = format!("p{r}c{k}");
            add(
                &mut items,
                &id,
                Some(&parent),
                Some(k),
                &format!("2026-12-1{r}T0{}:00:00+08:00", k + 1),
            );
            if k == 1 {
                let done = items.iter_mut().find(|item| item.id == id).unwrap();
                done.done = true;
                done.done_at = Some(format!("2026-12-2{r}T10:00:00+08:00"));
            }
        }
    }
    let payload =
        serde_json::json!({ "version": TODO_SCHEMA_VERSION, "items": &items }).to_string();
    assert_eq!(s.import_json(&payload).unwrap(), items.len());
    assert_eq!(s.list().len(), items.len());

    let result = s.set_done("a", true).unwrap();
    assert!(result.item.done);
    let listed = s.list();
    let ids: Vec<&str> = listed.iter().map(|item| item.id.as_str()).collect();
    let root_ids: Vec<&str> = listed
        .iter()
        .filter(|item| item.parent_id.is_none())
        .map(|item| item.id.as_str())
        .collect();
    assert_eq!(
        root_ids,
        vec!["p2", "p3", "p4", "p1", "p5", "p6"],
        "顶层仍按视图顺序"
    );
    let expected_groups: [(&str, Vec<&str>); 6] = [
        ("p1", vec!["a", "b", "p1c", "p1d", "p1e", "p1f"]),
        ("p2", vec!["c", "p2b", "p2c", "p2d"]),
        ("p3", vec!["p3c0", "p3c1", "p3c2"]),
        ("p4", vec!["p4c0", "p4c1", "p4c2"]),
        ("p5", vec!["p5c0", "p5c1", "p5c2"]),
        ("p6", vec!["p6c0", "p6c1", "p6c2"]),
    ];
    for (parent, children) in expected_groups {
        let start = ids.iter().position(|id| *id == parent).unwrap();
        assert_eq!(
            &ids[start + 1..start + 1 + children.len()],
            children.as_slice(),
            "子项紧跟父项并按保存顺序排列: {parent}"
        );
    }

    let active = s.list_active();
    let completed = s.list_completed();
    assert!(active.iter().all(|item| !item.done && !item.archived));
    assert!(completed.iter().all(|item| item.done && !item.archived));
    assert_eq!(active.len() + completed.len(), items.len());
    assert!(s.list_archived().is_empty());
    let active_p1: Vec<&str> = active
        .iter()
        .filter(|item| item.parent_id.as_deref() == Some("p1"))
        .map(|item| item.id.as_str())
        .collect();
    assert_eq!(
        active_p1,
        vec!["b", "p1c", "p1d", "p1e", "p1f"],
        "过滤掉已完成子项后其余兄弟顺序不变"
    );
    assert_eq!(completed.iter().filter(|item| item.id == "a").count(), 1);
    let reloaded: Vec<String> = store(&dir).list().into_iter().map(|item| item.id).collect();
    assert_eq!(
        reloaded,
        ids.iter().map(|id| id.to_string()).collect::<Vec<_>>(),
        "写回磁盘的顺序与列表一致"
    );
}

#[test]
fn sort_items_covers_duplicate_ids_self_links_ties_and_deep_trees() {
    fn assert_same_rows(before: &[TodoItem], after: &[TodoItem]) {
        let mut expected: Vec<(String, String)> = before
            .iter()
            .map(|item| (item.id.clone(), item.title.clone()))
            .collect();
        let mut actual: Vec<(String, String)> = after
            .iter()
            .map(|item| (item.id.clone(), item.title.clone()))
            .collect();
        expected.sort();
        actual.sort();
        assert_eq!(actual, expected, "排序不能丢项或重复");
    }

    // Duplicate ids: both rows survive, the first input row owns the parent
    // link, and fully tied view fields keep the original input order.
    let mut dup_a = row("dup", "重复 A", None);
    dup_a.created_at = "2026-12-15T09:00:00+08:00".into();
    let mut dup_b = row("dup", "重复 B", None);
    dup_b.created_at = "2026-12-15T09:00:00+08:00".into();
    let mut dup_child = row("kid", "子", Some("dup"));
    dup_child.sort_order = Some(0);
    let mut normal = row("norm", "普通根", None);
    normal.created_at = "2026-12-01T09:00:00+08:00".into();
    let before = vec![dup_a, dup_b, dup_child, normal];
    let mut items = before.clone();
    sort_items(&mut items);
    assert_same_rows(&before, &items);
    let titles: Vec<&str> = items.iter().map(|item| item.title.as_str()).collect();
    assert_eq!(
        titles,
        vec!["普通根", "重复 A", "子", "重复 B"],
        "首行优先持有子项，重复 id 保留原索引 tie-break"
    );

    // A self-referencing parent_id is treated as a root and emitted once.
    let mut self_ref = row("self", "自引用", Some("self"));
    self_ref.created_at = "2026-12-10T09:00:00+08:00".into();
    let mut other = row("other", "普通", None);
    other.created_at = "2026-12-12T09:00:00+08:00".into();
    let before = vec![self_ref, other];
    let mut items = before.clone();
    sort_items(&mut items);
    assert_same_rows(&before, &items);
    let ids: Vec<&str> = items.iter().map(|item| item.id.as_str()).collect();
    assert_eq!(ids, vec!["self", "other"]);

    // Tied sort_order falls back to view order, then original index.
    let parent = row("p", "父", None);
    let mut child_b = row("cb", "子 B", Some("p"));
    child_b.sort_order = Some(0);
    child_b.created_at = "2026-12-09T09:00:00+08:00".into();
    let mut child_a = row("ca", "子 A", Some("p"));
    child_a.sort_order = Some(0);
    child_a.created_at = "2026-12-10T09:00:00+08:00".into();
    let mut tie_first = row("ct", "并列 1", Some("p"));
    tie_first.sort_order = Some(0);
    tie_first.created_at = "2026-12-15T09:00:00+08:00".into();
    let mut tie_second = row("ct", "并列 2", Some("p"));
    tie_second.sort_order = Some(0);
    tie_second.created_at = "2026-12-15T09:00:00+08:00".into();
    // Put the second duplicate before the first so the index tie-break is
    // observable: equal sort_order and equal view fields.
    let before = vec![parent, tie_second, child_b, tie_first, child_a];
    let mut items = before.clone();
    sort_items(&mut items);
    assert_same_rows(&before, &items);
    let titles: Vec<&str> = items.iter().map(|item| item.title.as_str()).collect();
    assert_eq!(titles, vec!["父", "子 B", "子 A", "并列 2", "并列 1"]);

    // A shuffled 5-level tree comes out in complete depth-first order with
    // every parent directly before its subtree.
    let mut root = row("r", "根", None);
    root.created_at = "2026-12-01T09:00:00+08:00".into();
    let mut l2 = row("l2", "二层", Some("r"));
    l2.sort_order = Some(0);
    let mut l2b = row("l2b", "二层 B", Some("r"));
    l2b.sort_order = Some(1);
    let mut l3 = row("l3", "三层", Some("l2"));
    l3.sort_order = Some(0);
    let mut l4 = row("l4", "四层", Some("l3"));
    l4.sort_order = Some(0);
    let mut l5 = row("l5", "五层", Some("l4"));
    l5.sort_order = Some(0);
    let mut ladder_other = row("other", "另一根", None);
    ladder_other.created_at = "2026-12-02T09:00:00+08:00".into();
    let before = vec![
        l4.clone(),
        ladder_other.clone(),
        l5.clone(),
        l2b.clone(),
        l3.clone(),
        l2.clone(),
        root.clone(),
    ];
    let mut items = before.clone();
    sort_items(&mut items);
    assert_same_rows(&before, &items);
    let ids: Vec<&str> = items.iter().map(|item| item.id.as_str()).collect();
    assert_eq!(ids, vec!["r", "l2", "l3", "l4", "l5", "l2b", "other"]);
}

#[test]
fn sort_items_orders_normal_trees_before_promoted_loops() {
    let mut normal_root = row("zroot", "正常根", None);
    normal_root.created_at = "2026-12-20T09:00:00+08:00".into();
    let mut normal_mid = row("zmid", "中间", Some("zroot"));
    normal_mid.sort_order = Some(0);
    let mut normal_leaf = row("zleaf", "叶子", Some("zmid"));
    normal_leaf.sort_order = Some(0);
    let mut loop_a = row("a", "环 A", Some("b"));
    loop_a.sort_order = Some(0);
    loop_a.created_at = "2026-12-01T09:00:00+08:00".into();
    let mut loop_b = row("b", "环 B", Some("a"));
    loop_b.sort_order = Some(0);
    loop_b.created_at = "2026-12-02T09:00:00+08:00".into();
    let before = vec![loop_a, normal_leaf, loop_b, normal_mid, normal_root];
    let mut items = before.clone();
    sort_items(&mut items);
    let mut expected: Vec<(String, String)> = before
        .iter()
        .map(|item| (item.id.clone(), item.title.clone()))
        .collect();
    let mut actual: Vec<(String, String)> = items
        .iter()
        .map(|item| (item.id.clone(), item.title.clone()))
        .collect();
    expected.sort();
    actual.sort();
    assert_eq!(actual, expected, "正常树和环中的行都不能丢失或重复");
    let ids: Vec<&str> = items.iter().map(|item| item.id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["zroot", "zmid", "zleaf", "a", "b"],
        "正常多级树整体先输出，环在剩余行中按视图顺序提升"
    );
}
