use super::*;

#[test]
fn full_top_level_plus_children_roundtrips() {
    let dir = TempDir::new("full-with-children");
    let s = store(&dir);
    let mut payload = export_of(MAX_CHILDREN);
    let parsed: serde_json::Value = serde_json::from_str(&payload).unwrap();
    let parent: TodoItem = serde_json::from_value(parsed["items"][0].clone()).unwrap();
    let mut rows: Vec<TodoItem> = parsed["items"]
        .as_array()
        .unwrap()
        .iter()
        .cloned()
        .map(|row| serde_json::from_value(row).unwrap())
        .collect();
    for i in 0..MAX_ITEMS - 1 {
        rows.push(row(&format!("top-{i}"), &format!("顶层 {i}"), None));
    }
    payload = serde_json::to_string(&serde_json::json!({
        "version": TODO_SCHEMA_VERSION,
        "items": rows,
    })).unwrap();

    let preview = s.preview_import_json(&payload).unwrap();
    assert_eq!(preview.top_level, MAX_ITEMS);
    assert_eq!(preview.total, MAX_ITEMS + MAX_CHILDREN);
    assert_eq!(s.import_json(&payload).unwrap(), MAX_ITEMS + MAX_CHILDREN);
    assert_eq!(s.list().len(), MAX_ITEMS + MAX_CHILDREN);
    assert_eq!(store(&dir).list().len(), MAX_ITEMS + MAX_CHILDREN);
    assert!(parent.id.starts_with('t'));
}

#[test]
fn import_rejects_invalid_rows_without_touching_live_list() {
    let dir = TempDir::new("invalid-import");
    let s = store(&dir);
    let original = s.create(input("原样保留")).unwrap();
    let original_file = fs::read(dir.file()).unwrap();
    let base: serde_json::Value = serde_json::from_str(&s.export_json().unwrap()).unwrap();
    let row: TodoItem = serde_json::from_value(base["items"][0].clone()).unwrap();
    let bad_row = |change: serde_json::Value| -> String {
        let mut bad = serde_json::to_value(&row).unwrap();
        for (key, value) in change.as_object().unwrap() {
            bad[key] = value.clone();
        }
        serde_json::json!({ "version": TODO_SCHEMA_VERSION, "items": [bad] }).to_string()
    };
    let bad_payloads = [
        bad_row(serde_json::json!({ "title": "  " })),
        bad_row(serde_json::json!({ "priority": 4 })),
        bad_row(serde_json::json!({ "due_date": "2026-02-30" })),
        bad_row(serde_json::json!({ "due_time": "44:00" })),
        bad_row(serde_json::json!({ "tags": ["标".repeat(MAX_TAG_CHARS + 1)] })),
        bad_row(serde_json::json!({ "repeat_rule": "yearly" })),
        bad_row(serde_json::json!({ "duration_minutes": 1441 })),
        format!(
            r#"{{"version":{TODO_SCHEMA_VERSION},"items":[{},{}]}}"#,
            base["items"][0], base["items"][0]
        ),
        bad_row(serde_json::json!({ "parent_id": "missing" })),
        format!(
            r#"{{"version":{TODO_SCHEMA_VERSION},"items":[{},{}]}}"#,
            serde_json::json!({
                "id": "a", "title": "A", "done": false,
                "created_at": "2026-12-15T09:00:00+08:00", "parent_id": "b"
            }),
            serde_json::json!({
                "id": "b", "title": "B", "done": false,
                "created_at": "2026-12-15T09:00:00+08:00", "parent_id": "a"
            })
        ),
    ];
    for payload in bad_payloads {
        assert!(s.import_json(&payload).is_err(), "应整份拒绝: {payload}");
        assert!(s.import_json_with_snapshot(&payload).is_err());
        assert!(s.preview_import_json(&payload).is_err());
        assert_eq!(s.list().len(), 1);
        assert_eq!(fs::read(dir.file()).unwrap(), original_file);
    }
    assert_eq!(s.list()[0].id, original.id);

    // Repairable legacy values are repaired, not rejected.
    let legacy = serde_json::json!({
        "version": 4,
        "items": [{
            "id": "l1", "title": "旧", "done": false,
            "created_at": "2026-12-15T09:00:00+08:00",
            "reminder_lead_seconds": 108000,
            "parent_id": null,
        }, {
            "id": "l2", "title": "旧子", "done": false,
            "created_at": "2026-12-15T09:00:00+08:00",
            "reminder_lead_seconds": 6480000,
            "parent_id": "l1",
        }]
    });
    assert_eq!(s.import_json(&legacy.to_string()).unwrap(), 2);
    let leads: Vec<_> = s.list().into_iter().map(|i| i.reminder_lead_seconds).collect();
    assert!(leads.contains(&Some(1800)));
    assert!(s.list().iter().filter(|i| i.is_child()).all(|i| i.sort_order.is_some()));
}

#[test]
fn import_snapshot_and_restore_are_exact_and_idempotent() {
    let dir = TempDir::new("snapshot-restore");
    let s = store(&dir);
    let a = s.create(input("A")).unwrap();
    let snapshot_file = dir.0.join("todos.json.import-snapshot");
    let incoming = export_of(2);
    assert_eq!(s.import_json_with_snapshot(&incoming).unwrap(), 3);
    let before_import = fs::read(&snapshot_file).unwrap();
    let after_import = fs::read(dir.file()).unwrap();
    assert_eq!(fs::read(&snapshot_file).unwrap(), before_import);
    assert_eq!(s.restore_todos_snapshot().unwrap(), 1);
    let restored = s.list();
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].id, a.id);
    assert_eq!(fs::read(&snapshot_file).unwrap(), fs::read(dir.file()).unwrap());
    let after_restore = fs::read(dir.file()).unwrap();
    assert_eq!(s.restore_todos_snapshot().unwrap(), 1);
    assert_eq!(s.list(), restored);
    assert_eq!(fs::read(dir.file()).unwrap(), after_restore);
    assert_ne!(after_import, after_restore);
}

#[test]
fn preview_import_reports_counts_and_writes_nothing() {
    let dir = TempDir::new("preview-readonly");
    let s = store(&dir);
    let existing = s.create(input("现有")).unwrap();
    let before = fs::read(dir.file()).unwrap();
    let rx = s.subscribe();
    let incoming = export_of(2);
    let preview = s.preview_import_json(&incoming).unwrap();
    assert_eq!(preview.version, TODO_SCHEMA_VERSION);
    assert_eq!(preview.top_level, 1);
    assert_eq!(preview.children, 2);
    assert_eq!(preview.total, 3);
    assert_eq!(s.list().len(), 1);
    assert_eq!(fs::read(dir.file()).unwrap(), before);
    assert!(!dir.0.join("todos.json.import-snapshot").exists());
    assert!(!rx.has_changed().unwrap());

    let too_many_children = format!(
        r#"{{"version":{TODO_SCHEMA_VERSION},"items":[{},{}]}}"#,
        serde_json::json!({
            "id": "p", "title": "P", "done": false,
            "created_at": "2026-12-15T09:00:00+08:00"
        }),
        serde_json::json!({
            "id": "c", "title": "C", "done": false,
            "created_at": "2026-12-15T09:00:00+08:00", "parent_id": "p"
        })
    );
    assert!(s.preview_import_json(&too_many_children).is_ok());
    assert_eq!(existing.title, "现有");
}

#[test]
fn total_cap_derived_from_top_level_and_child_limits() {
    assert_eq!(MAX_TOTAL_ITEMS, MAX_ITEMS * (MAX_CHILDREN + 1));
}

#[test]
fn check_limits_boundary() {
    let dir = TempDir::new("limits-boundary");
    let s = store(&dir);
    let mut rows: Vec<TodoItem> = (0..MAX_ITEMS - 1)
        .map(|i| row(&format!("top-{i}"), &format!("T{i}"), None))
        .collect();
    let mut repeating = row("repeat", "重复", None);
    repeating.due_date = Some("2026-12-09".into());
    repeating.repeat_rule = Some("daily".into());
    rows.push(repeating);
    let mut children = Vec::new();
    for i in 0..MAX_CHILDREN {
        children.push(row(&format!("child-{i}"), &format!("C{i}"), Some("top-0")));
    }
    rows.extend(children.iter().cloned());
    let payload = |rows: &[TodoItem]| -> String {
        serde_json::json!({ "version": TODO_SCHEMA_VERSION, "items": rows }).to_string()
    };
    assert_eq!(s.import_json(&payload(&rows)).unwrap(), MAX_ITEMS + MAX_CHILDREN);
    let before = s.list();
    let mut full = rows.clone();
    full.push(row("extra-top", "多余", None));
    assert_eq!(s.import_json(&payload(&full)).unwrap_err(), ERR_FULL);
    assert_eq!(s.list(), before);
    *full.last_mut().unwrap() = row("extra-child", "多余", Some("top-0"));
    assert_eq!(s.import_json(&payload(&full)).unwrap_err(), ERR_TOO_MANY_CHILDREN);
    assert_eq!(s.list(), before);
    assert_eq!(
        s.set_done("repeat", true).unwrap_err(),
        ERR_FULL
    );
    assert_eq!(s.list(), before);

    let mut too_many = rows.clone();
    too_many.push(row("extra", "多余", None));
    assert_eq!(s.import_json(&payload(&too_many)).unwrap_err(), ERR_FULL);
    *too_many.last_mut().unwrap() = row("extra", "多余", Some("top-0"));
    assert_eq!(s.import_json(&payload(&too_many)).unwrap_err(), ERR_TOO_MANY_CHILDREN);
}

#[test]
fn import_rejects_trees_deeper_than_the_limit() {
    let dir = TempDir::new("too-deep-import");
    let s = store(&dir);
    let mut rows: Vec<TodoItem> = vec![row("n1", "第 1 层", None)];
    for level in 2..=MAX_DEPTH + 1 {
        rows.push(row(
            &format!("n{level}"),
            &format!("第 {level} 层"),
            Some(&format!("n{}", level - 1)),
        ));
    }
    let too_deep =
        serde_json::json!({ "version": TODO_SCHEMA_VERSION, "items": &rows }).to_string();
    assert_eq!(s.preview_import_json(&too_deep).unwrap_err(), ERR_TOO_DEEP);
    assert_eq!(s.import_json(&too_deep).unwrap_err(), ERR_TOO_DEEP);
    assert!(s.list().is_empty());

    let allowed = serde_json::json!({
        "version": TODO_SCHEMA_VERSION,
        "items": &rows[..MAX_DEPTH],
    })
    .to_string();
    assert_eq!(s.import_json(&allowed).unwrap(), MAX_DEPTH);
}

#[test]
fn cyclic_parents_are_rejected_on_import_and_safe_on_loaded_files() {
    let dir = TempDir::new("cycle");
    let s = store(&dir);
    let cyclic = r#"{"version":6,"items":[
        {"id":"a","title":"A","done":false,"created_at":"2026-12-15T09:00:00+08:00","parent_id":"b"},
        {"id":"b","title":"B","done":false,"created_at":"2026-12-15T09:00:00+08:00","parent_id":"a"}
    ]}"#;
    assert_eq!(s.import_json(cyclic).unwrap_err(), ERR_CYCLE);
    assert_eq!(s.preview_import_json(cyclic).unwrap_err(), ERR_CYCLE);
    assert!(s.list().is_empty());

    // A hand-edited file with a loop still loads for inspection, and every
    // walk over it terminates instead of hanging.
    fs::write(dir.file(), cyclic).unwrap();
    let loaded = store(&dir);
    assert_eq!(loaded.list().len(), 2);
    assert_eq!(
        loaded
            .create(TodoInput {
                title: "挂在环下".into(),
                parent_id: Some("a".into()),
                ..Default::default()
            })
            .unwrap_err(),
        ERR_CYCLE
    );
    assert_eq!(
        loaded.create(input("新顶层")).unwrap_err(),
        ERR_CYCLE,
        "写回前必须拒绝循环结构"
    );
    let toggled = loaded.set_done("a", true).unwrap();
    assert!(toggled.item.done);
    assert_eq!(loaded.delete("a").unwrap(), 2);
    assert!(loaded.list().is_empty());
}

#[test]
fn nested_children_roundtrip_through_export_and_import() {
    let dir = TempDir::new("nested-roundtrip");
    let s = store(&dir);
    let root = s.create(input("根")).unwrap();
    let mid = child(&s, &root, "中");
    let leaf_a = child(&s, &mid, "叶 A");
    let leaf_b = child(&s, &mid, "叶 B");
    // Creation prepends to [leaf_b, leaf_a]; reorder to the reverse so the
    // export/import check below proves an explicit order round-trips.
    let wanted = vec![leaf_a.id.clone(), leaf_b.id.clone()];
    s.reorder_children(&mid.id, &wanted).unwrap();

    let text = s.export_json().unwrap();
    let preview = s.preview_import_json(&text).unwrap();
    assert_eq!(preview.top_level, 1);
    assert_eq!(preview.children, 3, "所有层级的非顶层行都计入子项");
    assert_eq!(preview.total, 4);

    let other = TempDir::new("nested-roundtrip-other");
    let t = store(&other);
    assert_eq!(t.import_json(&text).unwrap(), 4);
    let listed = t.list();
    assert_eq!(listed.len(), 4);
    let mid_after = listed.iter().find(|item| item.id == mid.id).unwrap();
    assert_eq!(mid_after.parent_id.as_deref(), Some(root.id.as_str()));
    let nested: Vec<String> = listed
        .iter()
        .filter(|item| item.parent_id.as_deref() == Some(mid.id.as_str()))
        .map(|item| item.id.clone())
        .collect();
    assert_eq!(nested, wanted);
    assert!(listed
        .iter()
        .find(|item| item.id == leaf_a.id)
        .unwrap()
        .sort_order
        .is_some());
}

#[test]
fn exported_list_can_be_imported_back() {
    let dir = TempDir::new("export-import");
    let s = store(&dir);
    s.create(TodoInput {
        title: "导出再导入".to_string(),
        reminder_lead_seconds: Some(900),
        ..Default::default()
    })
    .unwrap();
    let exported = s.export_json().unwrap();
    assert!(exported.contains(&format!("\"version\": {TODO_SCHEMA_VERSION}")));
    s.clear_done().unwrap();
    s.create(input("会被替换")).unwrap();
    // 3.4.0 exported "version": 5 while import rejected anything above 4.
    assert_eq!(s.import_json(&exported).unwrap(), 1);
    let items = s.list();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].title, "导出再导入");
    assert_eq!(items[0].reminder_lead_seconds, Some(900));
}

#[test]
fn import_accepts_the_version_stamp_3_4_0_exported() {
    let dir = TempDir::new("import-v5");
    let s = store(&dir);
    let text = r#"{"version":5,"items":[{"id":"t1-1","title":"旧导出","done":false,"created_at":"2026-12-01T09:00:00+08:00"}]}"#;
    assert_eq!(s.import_json(text).unwrap(), 1);
    assert_eq!(s.list()[0].title, "旧导出");
    assert!(s
        .import_json(&format!(
            r#"{{"version":{},"items":[]}}"#,
            TODO_SCHEMA_VERSION + 1
        ))
        .is_err());
    assert!(s.import_json(r#"{"version":0,"items":[]}"#).is_err());
}

#[test]
fn import_normalizes_cleaned_fields_and_keeps_recurrence_working() {
    let dir = TempDir::new("import-normalized");
    let s = store(&dir);
    let repeated_tags: Vec<&str> = vec![" tag "; 9];
    let payload = serde_json::json!({
        "version": TODO_SCHEMA_VERSION,
        "items": [
            {
                "id": "daily",
                "title": "  每天任务  ",
                "notes": "  备注  ",
                "done": false,
                "created_at": "2026-12-15T09:00:00+08:00",
                "due_date": " 2026-12-09 ",
                "due_time": "09:30",
                "repeat_rule": " daily ",
                "duration_minutes": 0,
                "tags": repeated_tags,
                "progress": [{ "at": "2026-12-15T09:00:00+08:00", "text": "  进展  " }]
            },
            {
                "id": "monthly",
                "title": "每月任务",
                "done": false,
                "created_at": "2026-12-15T09:00:00+08:00",
                "due_date": "2026-01-31",
                "repeat_rule": " monthly "
            }
        ]
    })
    .to_string();
    assert_eq!(s.import_json(&payload).unwrap(), 2);
    let items = s.list();
    let daily = items.iter().find(|i| i.id == "daily").unwrap();
    assert_eq!(daily.title, "每天任务");
    assert_eq!(daily.notes, "备注");
    assert_eq!(daily.due_date.as_deref(), Some("2026-12-09"));
    assert_eq!(daily.due_time.as_deref(), Some("09:30:00"));
    assert_eq!(daily.repeat_rule.as_deref(), Some("daily"));
    assert_eq!(daily.duration_minutes, None);
    assert_eq!(daily.tags, vec!["tag".to_string()], "duplicates drop before the cap check");
    assert_eq!(daily.progress[0].text, "进展");
    let monthly = items.iter().find(|i| i.id == "monthly").unwrap();
    assert_eq!(monthly.repeat_rule.as_deref(), Some("monthly"));
    assert_eq!(monthly.recurrence_anchor_day, Some(31));

    // Normalized rules must drive the real recurrence path.
    s.set_done("daily", true).unwrap();
    let after_daily = s.list();
    assert!(after_daily
        .iter()
        .any(|i| i.id != "daily" && i.due_date.as_deref() == Some("2026-12-10")));
    s.set_done("monthly", true).unwrap();
    let after_monthly = s.list();
    assert!(after_monthly
        .iter()
        .any(|i| i.id != "monthly" && i.due_date.as_deref() == Some("2026-02-28")));
}

#[test]
fn loaded_padded_repeat_rule_is_normalized_before_recurrence() {
    let dir = TempDir::new("loaded-repeat-normalized");
    fs::write(
        dir.file(),
        r#"{"version":10,"items":[
            {"id":"pad","title":"旧重复","done":false,"created_at":"2026-12-01T09:00:00+08:00","due_date":"2026-12-09","repeat_rule":" daily "}
        ]}"#,
    )
    .unwrap();
    let s = store(&dir);
    let items = s.list();
    assert_eq!(items[0].repeat_rule.as_deref(), Some("daily"));
    s.set_done("pad", true).unwrap();
    assert!(s
        .list()
        .iter()
        .any(|i| i.due_date.as_deref() == Some("2026-12-10")));
}
