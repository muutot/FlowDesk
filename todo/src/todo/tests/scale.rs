use super::*;

#[test]
fn large_five_level_tree_operations_scale_linearly() {
    fn children_by_parent(rows: &[TodoItem]) -> HashMap<String, Vec<usize>> {
        let mut children: HashMap<String, Vec<usize>> = HashMap::new();
        for (index, item) in rows.iter().enumerate() {
            if let Some(parent) = item.parent_id.as_deref() {
                children.entry(parent.to_string()).or_default().push(index);
            }
        }
        for indices in children.values_mut() {
            indices.sort_by_key(|&index| rows[index].sort_order.unwrap_or(usize::MAX));
        }
        children
    }
    fn preorder(rows: &[TodoItem]) -> Vec<String> {
        fn walk(
            rows: &[TodoItem],
            children: &HashMap<String, Vec<usize>>,
            parent: &str,
            out: &mut Vec<String>,
        ) {
            let Some(indices) = children.get(parent) else {
                return;
            };
            for &index in indices {
                out.push(rows[index].id.clone());
                walk(rows, children, rows[index].id.as_str(), out);
            }
        }
        let children = children_by_parent(rows);
        let mut out = Vec::new();
        for item in rows.iter().filter(|item| item.parent_id.is_none()) {
            out.push(item.id.clone());
            walk(rows, &children, item.id.as_str(), &mut out);
        }
        out
    }
    fn bfs_descendants(rows: &[TodoItem], start: &str) -> Vec<String> {
        let children = children_by_parent(rows);
        let mut out = Vec::new();
        let mut frontier = vec![start.to_string()];
        let mut seen: HashSet<String> = HashSet::new();
        seen.insert(start.to_string());
        let mut cursor = 0;
        while cursor < frontier.len() {
            let parent = frontier[cursor].clone();
            cursor += 1;
            if let Some(indices) = children.get(&parent) {
                for &index in indices {
                    let child = &rows[index];
                    if seen.insert(child.id.clone()) {
                        out.push(child.id.clone());
                        frontier.push(child.id.clone());
                    }
                }
            }
        }
        out
    }

    const L2: usize = 10;
    const L3: usize = 10;
    const L4: usize = 10;
    const L5: usize = 9;
    let mut rows: Vec<TodoItem> = Vec::with_capacity(
        1 + L2 + L2 * L3 + L2 * L3 * L4 + L2 * L3 * L4 * L5,
    );
    rows.push(row("root", "根", None));
    for c in 0..L2 {
        let mut item = row(&format!("c{c}"), &format!("二级 {c}"), Some("root"));
        item.sort_order = Some(c);
        rows.push(item);
    }
    for c in 0..L2 {
        let parent = format!("c{c}");
        for g in 0..L3 {
            let mut item = row(
                &format!("{parent}-g{g}"),
                &format!("三级 {c}-{g}"),
                Some(&parent),
            );
            item.sort_order = Some(g);
            rows.push(item);
        }
    }
    for c in 0..L2 {
        for g in 0..L3 {
            let parent = format!("c{c}-g{g}");
            for h in 0..L4 {
                let mut item = row(
                    &format!("{parent}-h{h}"),
                    &format!("四级 {c}-{g}-{h}"),
                    Some(&parent),
                );
                item.sort_order = Some(h);
                rows.push(item);
            }
        }
    }
    for c in 0..L2 {
        for g in 0..L3 {
            for h in 0..L4 {
                let parent = format!("c{c}-g{g}-h{h}");
                for l in 0..L5 {
                    let mut item = row(
                        &format!("{parent}-l{l}"),
                        &format!("五级 {c}-{g}-{h}-{l}"),
                        Some(&parent),
                    );
                    item.sort_order = Some(l);
                    rows.push(item);
                }
            }
        }
    }
    let total = 1 + L2 + L2 * L3 + L2 * L3 * L4 + L2 * L3 * L4 * L5;
    assert_eq!(rows.len(), total);

    let started = std::time::Instant::now();
    let dir = TempDir::new("large-five-level-tree");
    let s = store(&dir);
    let payload = serde_json::to_string(&TodoFileOut {
        version: TODO_SCHEMA_VERSION,
        items: &rows,
    })
    .unwrap();
    assert_eq!(s.import_json(&payload).unwrap(), total);
    let expected_order = preorder(&rows);
    assert_eq!(
        s.list().into_iter().map(|item| item.id).collect::<Vec<_>>(),
        expected_order
    );

    let descendants = bfs_descendants(&rows, "root");
    assert_eq!(descendants.len(), total - 1);
    let done = s.set_done("root", true).unwrap();
    assert_eq!(done.item.id, "root");
    assert!(done.item.done);
    assert_eq!(
        done.cascaded
            .iter()
            .map(|item| item.id.clone())
            .collect::<Vec<_>>(),
        descendants
    );
    assert!(done.cascaded.iter().all(|item| item.done));
    assert_eq!(
        s.list().into_iter().map(|item| item.id).collect::<Vec<_>>(),
        expected_order
    );

    let reopened = s.set_done("root", false).unwrap();
    assert!(!reopened.item.done);
    assert!(reopened.item.done_at.is_none());
    assert_eq!(
        reopened
            .cascaded
            .iter()
            .map(|item| item.id.clone())
            .collect::<Vec<_>>(),
        descendants
    );
    assert!(reopened
        .cascaded
        .iter()
        .all(|item| !item.done && !item.archived));
    assert_eq!(
        s.list().into_iter().map(|item| item.id).collect::<Vec<_>>(),
        expected_order
    );

    let moved_id = "c0-g0-h0";
    let target_parent = "c0-g1";
    for item in rows.iter_mut() {
        if item.parent_id.as_deref() == Some(target_parent) {
            item.sort_order = Some(item.sort_order.unwrap_or(0) + 1);
        }
    }
    let moved_row = rows.iter_mut().find(|item| item.id == moved_id).unwrap();
    moved_row.parent_id = Some(target_parent.to_string());
    moved_row.sort_order = Some(0);
    let moved = s
        .update(
            moved_id,
            TodoPatch {
                parent_id: Some(Some(target_parent.to_string())),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(moved.parent_id.as_deref(), Some(target_parent));
    assert_eq!(moved.sort_order, Some(0));
    let listed = s.list();
    assert_eq!(listed.len(), total);
    assert_eq!(
        listed
            .iter()
            .filter(|item| item.parent_id.as_deref() == Some(moved_id))
            .count(),
        L5
    );
    assert_eq!(
        listed.into_iter().map(|item| item.id).collect::<Vec<_>>(),
        preorder(&rows)
    );

    let before_reject = s.list();
    assert_eq!(
        s.update(
            "c0-g2",
            TodoPatch {
                parent_id: Some(Some("c0-g3".into())),
                ..Default::default()
            },
        )
        .unwrap_err(),
        ERR_TOO_DEEP
    );
    assert_eq!(s.list(), before_reject);

    let subtree_size = 1 + L3 + L3 * L4 + L3 * L4 * L5;
    assert_eq!(s.delete("c9").unwrap(), subtree_size as u32);
    let remaining = s.list();
    assert_eq!(remaining.len(), total - subtree_size);
    assert!(remaining.iter().all(|item| !item.id.starts_with("c9")));
    assert_eq!(
        s.delete("root").unwrap(),
        (total - subtree_size) as u32
    );
    assert!(s.list().is_empty());
    assert!(
        started.elapsed() < std::time::Duration::from_secs(60),
        "约 1 万行的树操作应在宽松超时内完成"
    );
}
