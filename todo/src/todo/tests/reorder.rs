use super::*;

#[test]
fn children_can_be_reordered_persistently() {
    let dir = TempDir::new("child-reorder");
    let s = store(&dir);
    let parent = s.create(input("父")).unwrap();
    let a = child(&s, &parent, "A");
    let b = child(&s, &parent, "B");
    let c = child(&s, &parent, "C");
    let wanted = vec![c.id.clone(), a.id.clone(), b.id.clone()];
    s.reorder_children(&parent.id, &wanted).unwrap();
    let actual: Vec<String> = s.list().iter().filter(|item| item.is_child()).map(|item| item.id.clone()).collect();
    assert_eq!(actual, wanted);
    assert_eq!(store(&dir).list().iter().filter(|item| item.is_child()).map(|item| item.id.clone()).collect::<Vec<_>>(), wanted);
    assert_eq!(s.reorder_children(&parent.id, &[a.id.clone()]).unwrap_err(), ERR_BAD_ORDER);
    assert_eq!(s.reorder_children(&parent.id, &[a.id.clone(), a.id.clone(), b.id.clone()]).unwrap_err(), ERR_BAD_ORDER);
}

#[test]
fn reorder_children_accepts_completed_and_archived_siblings() {
    let dir = TempDir::new("child-reorder-finished");
    let s = store(&dir);
    let parent = s.create(input("父")).unwrap();
    let active = child(&s, &parent, "进行中");
    let done = child(&s, &parent, "已完成");
    let archived = child(&s, &parent, "已归档");
    s.set_done(&done.id, true).unwrap();
    s.set_done(&archived.id, true).unwrap();
    s.set_archived(&archived.id, true).unwrap();

    // The detail subs tab lists finished children too, so a drag carries
    // every direct child id, finished ones included.
    let wanted = vec![archived.id.clone(), active.id.clone(), done.id.clone()];
    s.reorder_children(&parent.id, &wanted).unwrap();
    let actual: Vec<String> = s
        .list()
        .into_iter()
        .filter(|item| item.parent_id.as_deref() == Some(parent.id.as_str()))
        .map(|item| item.id)
        .collect();
    assert_eq!(actual, wanted);

    // Leaving a finished sibling out is still rejected as a partial order.
    assert_eq!(
        s.reorder_children(&parent.id, &[active.id.clone(), done.id.clone()])
            .unwrap_err(),
        ERR_BAD_ORDER
    );
}

#[test]
fn roots_can_be_reordered_persistently() {
    let dir = TempDir::new("root-reorder");
    let s = store(&dir);
    let dated = s
        .create(TodoInput {
            title: "有截止".into(),
            due_date: Some("2026-12-01".into()),
            ..Default::default()
        })
        .unwrap();
    let later = s.create(input("无截止甲")).unwrap();
    let _other = s.create(input("无截止乙")).unwrap();
    let before: Vec<String> = s.list_active().iter().map(|item| item.id.clone()).collect();
    assert_eq!(before[0], dated.id, "view order puts the dated root first");
    let mut wanted = before.clone();
    wanted.reverse();
    let returned = s.reorder_roots(&wanted).unwrap();
    assert_eq!(
        returned.iter().map(|item| item.id.clone()).collect::<Vec<_>>(),
        wanted
    );
    assert_eq!(
        returned.iter().map(|item| item.sort_order).collect::<Vec<_>>(),
        vec![Some(0), Some(1), Some(2)]
    );
    let listed: Vec<String> = s
        .list_active()
        .into_iter()
        .map(|item| item.id)
        .collect();
    assert_eq!(listed, wanted);
    assert_eq!(
        store(&dir)
            .list_active()
            .into_iter()
            .map(|item| item.id)
            .collect::<Vec<_>>(),
        wanted,
        "manual root order survives a reload"
    );
    assert_eq!(
        s.reorder_roots(&[wanted[0].clone()]).unwrap_err(),
        ERR_BAD_ROOT_ORDER
    );
    assert_eq!(
        s.reorder_roots(&[wanted[0].clone(), wanted[0].clone(), wanted[1].clone()])
            .unwrap_err(),
        ERR_BAD_ROOT_ORDER
    );
    assert_eq!(
        s.reorder_roots(&[wanted[0].clone(), wanted[1].clone(), "t404".into()])
            .unwrap_err(),
        ERR_BAD_ROOT_ORDER
    );
    let kid = child(&s, &later, "子项");
    assert_eq!(
        s.reorder_roots(&[wanted[0].clone(), wanted[1].clone(), kid.id.clone()])
            .unwrap_err(),
        ERR_BAD_ROOT_ORDER
    );
}

#[test]
fn finished_roots_stay_outside_the_manual_order() {
    let dir = TempDir::new("root-reorder-finished");
    let s = store(&dir);
    let a = s.create(input("A")).unwrap();
    let b = s.create(input("B")).unwrap();
    let c = s.create(input("C")).unwrap();
    let wanted = vec![c.id.clone(), a.id.clone(), b.id.clone()];
    s.reorder_roots(&wanted).unwrap();
    // Completing a root clears its manual slot; the completed view stays
    // newest-finish-first and the remaining active roots keep their slots.
    s.set_done(&a.id, true).unwrap();
    assert_eq!(
        s.list_completed()
            .iter()
            .find(|item| item.id == a.id)
            .unwrap()
            .sort_order,
        None
    );
    assert_eq!(
        s.list_active()
            .into_iter()
            .map(|item| item.id)
            .collect::<Vec<_>>(),
        vec![c.id.clone(), b.id.clone()]
    );
    // Mixed full-list sorting keeps active slots first and finished rows
    // after them in view order, without tripping over slot/view cycles.
    assert_eq!(
        s.list()
            .into_iter()
            .filter(|item| item.parent_id.is_none())
            .map(|item| item.id)
            .collect::<Vec<_>>(),
        vec![c.id.clone(), b.id.clone(), a.id.clone()]
    );
    // A finished root is not part of the active top-level order.
    assert_eq!(
        s.reorder_roots(&[b.id.clone(), c.id.clone(), a.id.clone()])
            .unwrap_err(),
        ERR_BAD_ROOT_ORDER
    );
    s.reorder_roots(&[b.id.clone(), c.id.clone()]).unwrap();
    assert_eq!(
        s.list_active()
            .into_iter()
            .map(|item| item.id)
            .collect::<Vec<_>>(),
        vec![b.id.clone(), c.id.clone()]
    );
    // Reopening falls back to the view order after the ordered active rows.
    s.set_done(&a.id, false).unwrap();
    assert_eq!(
        s.list_active()
            .into_iter()
            .map(|item| item.id)
            .collect::<Vec<_>>(),
        vec![b.id.clone(), c.id.clone(), a.id.clone()]
    );
}

#[test]
fn nested_siblings_keep_independent_orders() {
    let dir = TempDir::new("nested-reorder");
    let s = store(&dir);
    let root = s.create(input("根")).unwrap();
    let a = child(&s, &root, "A");
    let b = child(&s, &root, "B");
    let a1 = child(&s, &a, "A1");
    let a2 = child(&s, &a, "A2");
    // Creation prepends, so the stored order is [a2, a1]; reorder to the
    // reverse so the call below is a real change, not a no-op.
    let wanted = vec![a1.id.clone(), a2.id.clone()];
    assert_eq!(s.reorder_children(&a.id, &wanted).unwrap().len(), 2);
    assert_eq!(
        s.reorder_children(&a.id, &[a1.id.clone()]).unwrap_err(),
        ERR_BAD_ORDER,
        "重排只接受该父项下的全部直接子项"
    );
    assert_eq!(
        s.reorder_children("t404", &wanted).unwrap_err(),
        ERR_MISSING_PARENT
    );

    let listed = store(&dir).list();
    let deep: Vec<String> = listed
        .iter()
        .filter(|item| item.parent_id.as_deref() == Some(a.id.as_str()))
        .map(|item| item.id.clone())
        .collect();
    assert_eq!(deep, wanted);
    let top: Vec<String> = listed
        .iter()
        .filter(|item| item.parent_id.as_deref() == Some(root.id.as_str()))
        .map(|item| item.id.clone())
        .collect();
    // New children prepend, so the later-created B now sits above A.
    assert_eq!(top, vec![b.id.clone(), a.id.clone()]);
}

#[test]
fn new_children_are_inserted_at_the_top() {
    let dir = TempDir::new("child-prepend");
    let s = store(&dir);
    let parent = s.create(input("父")).unwrap();
    let a = child(&s, &parent, "A");
    let b = child(&s, &parent, "B");
    let c = child(&s, &parent, "C");
    let order = |items: &[TodoItem], parent_id: &str| -> Vec<String> {
        items
            .iter()
            .filter(|item| item.parent_id.as_deref() == Some(parent_id))
            .map(|item| item.id.clone())
            .collect()
    };
    assert_eq!(
        order(&s.list(), &parent.id),
        vec![c.id.clone(), b.id.clone(), a.id.clone()]
    );
    // The slots stay dense so a later drag reorder starts from a clean list.
    let slots: Vec<Option<usize>> = s
        .list()
        .into_iter()
        .filter(|item| item.parent_id.as_deref() == Some(parent.id.as_str()))
        .map(|item| item.sort_order)
        .collect();
    assert_eq!(slots, vec![Some(0), Some(1), Some(2)]);

    // A user-chosen order survives: the next new child still lands first
    // and the reordered siblings shift down one slot together.
    let wanted = vec![a.id.clone(), b.id.clone(), c.id.clone()];
    s.reorder_children(&parent.id, &wanted).unwrap();
    let d = child(&s, &parent, "D");
    assert_eq!(
        order(&s.list(), &parent.id),
        vec![d.id.clone(), a.id.clone(), b.id.clone(), c.id.clone()]
    );
    // Nested levels prepend independently of their parent's siblings.
    let a1 = child(&s, &a, "A1");
    let a2 = child(&s, &a, "A2");
    assert_eq!(
        order(&s.list(), &a.id),
        vec![a2.id.clone(), a1.id.clone()]
    );
    // And the order survives a reload from disk.
    drop(s);
    let reopened = store(&dir);
    assert_eq!(
        order(&reopened.list(), &parent.id),
        vec![d.id.clone(), a.id.clone(), b.id.clone(), c.id.clone()]
    );
    assert_eq!(order(&reopened.list(), &a.id), vec![a2.id, a1.id]);
}

#[test]
fn reparent_moves_subtree_and_prepends_to_new_parent() {
    let dir = TempDir::new("reparent-move");
    let s = store(&dir);
    let source = s.create(input("来源")).unwrap();
    let target = s.create(input("目标")).unwrap();
    let moved = child(&s, &source, "待移动");
    let grandchild = child(&s, &moved, "孙项");
    let b = child(&s, &target, "B");
    let c = child(&s, &target, "C");
    let order = |items: &[TodoItem], parent_id: &str| -> Vec<String> {
        items
            .iter()
            .filter(|item| item.parent_id.as_deref() == Some(parent_id))
            .map(|item| item.id.clone())
            .collect()
    };
    assert_eq!(order(&s.list(), &target.id), vec![c.id.clone(), b.id.clone()]);

    let updated = s
        .update(
            &moved.id,
            TodoPatch {
                parent_id: Some(Some(target.id.clone())),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(updated.parent_id.as_deref(), Some(target.id.as_str()));
    assert_eq!(updated.sort_order, Some(0));
    let listed = s.list();
    // The moved row takes slot 0 and the old siblings shift down together.
    assert_eq!(
        order(&listed, &target.id),
        vec![moved.id.clone(), c.id.clone(), b.id.clone()]
    );
    assert!(order(&listed, &source.id).is_empty());
    // The whole subtree travels with it.
    assert_eq!(
        listed
            .iter()
            .find(|item| item.id == grandchild.id)
            .unwrap()
            .parent_id
            .as_deref(),
        Some(moved.id.as_str())
    );
    let slots: Vec<Option<usize>> = listed
        .iter()
        .filter(|item| item.parent_id.as_deref() == Some(target.id.as_str()))
        .map(|item| item.sort_order)
        .collect();
    assert_eq!(slots, vec![Some(0), Some(1), Some(2)]);

    // Updating another field leaves the parent and sibling slots untouched.
    s.update(
        &moved.id,
        TodoPatch {
            title: Some("改名".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let after_title = s.list();
    assert_eq!(
        order(&after_title, &target.id),
        vec![moved.id.clone(), c.id.clone(), b.id.clone()]
    );
    assert_eq!(
        after_title
            .iter()
            .find(|item| item.id == moved.id)
            .unwrap()
            .sort_order,
        Some(0)
    );

    drop(s);
    let reopened = store(&dir);
    let listed = reopened.list();
    assert_eq!(
        order(&listed, &target.id),
        vec![moved.id.clone(), c.id, b.id]
    );
    assert_eq!(
        listed
            .iter()
            .find(|item| item.id == moved.id)
            .unwrap()
            .parent_id
            .as_deref(),
        Some(target.id.as_str())
    );
}

#[test]
fn reparent_to_top_level_clears_parent_and_order() {
    let dir = TempDir::new("reparent-root");
    let s = store(&dir);
    let parent = s.create(input("父")).unwrap();
    let a = child(&s, &parent, "A");
    let b = child(&s, &parent, "B");
    let updated = s
        .update(
            &a.id,
            TodoPatch {
                parent_id: Some(None),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(updated.parent_id, None);
    assert_eq!(updated.sort_order, None);
    let listed = s.list();
    assert!(listed.iter().any(|item| item.id == a.id && !item.is_child()));
    let remaining: Vec<String> = listed
        .iter()
        .filter(|item| item.parent_id.as_deref() == Some(parent.id.as_str()))
        .map(|item| item.id.clone())
        .collect();
    assert_eq!(remaining, vec![b.id.clone()]);

    // An empty parent string is the same request as an explicit null.
    let b_rooted = s
        .update(
            &b.id,
            TodoPatch {
                parent_id: Some(Some("  ".into())),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(b_rooted.parent_id, None);
    assert_eq!(b_rooted.sort_order, None);

    // Asking an already top-level row to stay top-level is a no-op.
    let unchanged = s
        .update(
            &parent.id,
            TodoPatch {
                parent_id: Some(None),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(unchanged.parent_id, None);
    assert_eq!(unchanged.sort_order, None);

    drop(s);
    let reopened = store(&dir);
    assert!(reopened
        .list()
        .iter()
        .filter(|item| item.id == a.id || item.id == b.id)
        .all(|item| !item.is_child() && item.sort_order.is_none()));
}

#[test]
fn reparent_rejects_self_descendant_and_missing_parent() {
    let dir = TempDir::new("reparent-invalid");
    let s = store(&dir);
    let root = s.create(input("根")).unwrap();
    let a = child(&s, &root, "A");
    let a1 = child(&s, &a, "A1");
    let before = s.list();

    assert_eq!(
        s.update(
            &root.id,
            TodoPatch {
                parent_id: Some(Some(root.id.clone())),
                ..Default::default()
            },
        )
        .unwrap_err(),
        ERR_PARENT_LOOP
    );
    assert_eq!(
        s.update(
            &root.id,
            TodoPatch {
                parent_id: Some(Some(a1.id.clone())),
                ..Default::default()
            },
        )
        .unwrap_err(),
        ERR_PARENT_LOOP
    );
    assert_eq!(
        s.update(
            &a.id,
            TodoPatch {
                parent_id: Some(Some(a1.id.clone())),
                ..Default::default()
            },
        )
        .unwrap_err(),
        ERR_PARENT_LOOP
    );
    assert_eq!(
        s.update(
            &a.id,
            TodoPatch {
                parent_id: Some(Some("missing-parent".into())),
                ..Default::default()
            },
        )
        .unwrap_err(),
        ERR_MISSING_PARENT
    );
    assert_eq!(s.list(), before);
}

#[test]
fn reparent_counts_the_whole_subtree_against_the_depth_limit() {
    let dir = TempDir::new("reparent-depth");
    let s = store(&dir);
    let target = s.create(input("目标 1")).unwrap();
    let t2 = child(&s, &target, "目标 2");
    let t3 = child(&s, &t2, "目标 3");
    let t4 = child(&s, &t3, "目标 4");
    let moving = s.create(input("待移动")).unwrap();
    let leaf = child(&s, &moving, "叶子");

    // Target parent is at depth 4; the moved subtree is 2 levels tall.
    assert_eq!(
        s.update(
            &moving.id,
            TodoPatch {
                parent_id: Some(Some(t4.id.clone())),
                ..Default::default()
            },
        )
        .unwrap_err(),
        ERR_TOO_DEEP
    );
    assert!(s.list().iter().any(|item| item.id == moving.id && !item.is_child()));

    // A leaf fits exactly at the 5th level.
    let placed = s
        .update(
            &leaf.id,
            TodoPatch {
                parent_id: Some(Some(t4.id.clone())),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(placed.parent_id.as_deref(), Some(t4.id.as_str()));
    let listed = s.list();
    assert_eq!(
        TodoIndex::new(&listed).item_depth(&leaf.id).unwrap(),
        MAX_DEPTH
    );
}

#[test]
fn reparent_respects_the_children_cap() {
    let dir = TempDir::new("reparent-cap");
    let s = store(&dir);
    let parent = s.create(input("父")).unwrap();
    for i in 0..MAX_CHILDREN {
        child(&s, &parent, &format!("子 {i}"));
    }
    let extra = s.create(input("多一个")).unwrap();
    assert_eq!(
        s.update(
            &extra.id,
            TodoPatch {
                parent_id: Some(Some(parent.id.clone())),
                ..Default::default()
            },
        )
        .unwrap_err(),
        ERR_TOO_MANY_CHILDREN
    );
    assert!(s.list().iter().any(|item| item.id == extra.id && !item.is_child()));
}

#[test]
fn repeating_task_cannot_become_a_child() {
    let dir = TempDir::new("reparent-repeat");
    let s = store(&dir);
    let parent = s.create(input("父")).unwrap();
    let repeating = s
        .create(TodoInput {
            title: "重复".into(),
            due_date: Some("2026-12-26".into()),
            repeat_rule: Some("daily".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        s.update(
            &repeating.id,
            TodoPatch {
                parent_id: Some(Some(parent.id.clone())),
                ..Default::default()
            },
        )
        .unwrap_err(),
        ERR_REPEAT_CHILD
    );
    let listed = s.list();
    let stored = listed.iter().find(|item| item.id == repeating.id).unwrap();
    assert_eq!(stored.parent_id, None);
    assert_eq!(stored.sort_order, None);
}
