use super::*;

#[test]
fn reload_round_trips_every_field() {
    let dir = TempDir::new("round-trip");
    let s = store(&dir);
    let parent = s
        .create(TodoInput {
            title: "父".into(),
            notes: Some("备注内容".into()),
            due_date: Some("2026-12-10".into()),
            due_time: Some("18:30".into()),
            priority: 2,
            tags: vec!["工作".into()],
            // Opt out of the default manual completion so the last child
            // still finishes the parent below.
            manual_complete: Some(false),
            ..Default::default()
        })
        .unwrap();
    let kid = child(&s, &parent, "子");
    s.add_progress(&parent.id, "一条进展").unwrap();
    s.set_done(&kid.id, true).unwrap();

    let items = store(&dir).list();
    let parent_after = items.iter().find(|i| i.id == parent.id).unwrap();
    assert_eq!(parent_after.notes, "备注内容");
    assert_eq!(parent_after.due_date.as_deref(), Some("2026-12-10"));
    assert_eq!(parent_after.due_time.as_deref(), Some("18:30:00"));
    assert_eq!(parent_after.priority, 2);
    assert_eq!(parent_after.tags, vec!["工作".to_string()]);
    assert_eq!(parent_after.progress.len(), 1);
    assert!(parent_after.done, "最后一个子项完成后父项也应完成");
    let kid_after = items.iter().find(|i| i.id == kid.id).unwrap();
    assert_eq!(kid_after.parent_id.as_deref(), Some(parent.id.as_str()));
    assert!(kid_after.done);
}

#[test]
fn v1_file_is_migrated_without_loss() {
    let dir = TempDir::new("migrate-v1");
    fs::write(
        dir.file(),
        r#"{"version":1,"items":[{"id":"t1-1","title":"旧待办","done":false,"created_at":"2026-12-01T09:00:00+08:00","done_at":null}]}"#,
    )
    .unwrap();
    let s = store(&dir);
    let items = s.list();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].title, "旧待办");
    assert_eq!(items[0].notes, "");
    assert_eq!(items[0].priority, 0);
    assert!(items[0].due_date.is_none());
    assert!(items[0].tags.is_empty());
    assert!(items[0].parent_id.is_none());
    assert!(!items[0].manual_complete, "旧文件缺少新字段时默认不手动完成");
    assert!(items[0].progress.is_empty());

    s.create(input("新待办")).unwrap();
    assert!(fs::read_to_string(dir.file())
        .unwrap()
        .contains(&format!("\"version\":{TODO_SCHEMA_VERSION}")));
}

#[test]
fn newer_schema_version_is_left_untouched() {
    let dir = TempDir::new("future-version");
    let original = r#"{"version":12,"items":[{"id":"t1-1","title":"未来","done":false,"created_at":"2026-12-01T09:00:00+08:00"}]}"#;
    fs::write(dir.file(), original).unwrap();
    let s = store(&dir);
    assert!(s.list().is_empty());
    assert_eq!(fs::read_to_string(dir.file()).unwrap(), original);
    assert!(!dir.0.join("todos.json.bad").exists(), "不能把未来版本当作损坏文件");
}

#[test]
fn per_task_lead_keeps_its_seconds_across_restarts() {
    let dir = TempDir::new("lead-seconds");
    let item = store(&dir)
        .create(TodoInput {
            title: "半小时前提醒".to_string(),
            reminder_lead_seconds: Some(1800),
            ..Default::default()
        })
        .unwrap();
    // 3.4.0 multiplied by 60 on every load (30 min -> 30 h -> 1800 h), and
    // the next unrelated save made the wrong value permanent.
    for _ in 0..3 {
        let s = store(&dir);
        assert_eq!(s.list()[0].reminder_lead_seconds, Some(1800));
        s.set_done(&item.id, true).unwrap();
        s.set_done(&item.id, false).unwrap();
    }
    let s = store(&dir);
    assert_eq!(s.list()[0].reminder_lead_seconds, Some(1800));
}

#[test]
fn leads_multiplied_by_an_earlier_build_are_repaired() {
    let dir = TempDir::new("lead-repair");
    let lead = |id: &str, seconds: u32| {
        format!(
            r#"{{"id":"{id}","title":"{id}","done":false,"created_at":"2026-12-01T09:00:00+08:00","reminder_lead_seconds":{seconds}}}"#
        )
    };
    fs::write(
        dir.file(),
        format!(
            r#"{{"version":4,"items":[{},{},{},{}]}}"#,
            lead("once", 108_000),
            lead("twice", 6_480_000),
            lead("ambiguous", 36_000),
            lead("plain", 1800)
        ),
    )
    .unwrap();
    let s = store(&dir);
    let lead_of = |id: &str| {
        s.list()
            .into_iter()
            .find(|i| i.id == id)
            .unwrap()
            .reminder_lead_seconds
    };
    // Out of range: undo the multiplication until the value fits again.
    assert_eq!(lead_of("once"), Some(1800));
    assert_eq!(lead_of("twice"), Some(1800));
    // In range: a 60x error cannot be told from a deliberate choice.
    assert_eq!(lead_of("ambiguous"), Some(36_000));
    assert_eq!(lead_of("plain"), Some(1800));
}

#[test]
fn subscribers_are_notified_only_by_committed_mutations() {
    let dir = TempDir::new("subscribe");
    let s = store(&dir);
    let rx = s.subscribe();
    assert!(!rx.has_changed().unwrap(), "空闲列表不应唤醒订阅者");
    let item = s.create(input("新建")).unwrap();
    assert!(rx.has_changed().unwrap());
    let rx = s.subscribe();
    // A rejected mutation changes nothing and must stay silent.
    assert!(s.update("missing", TodoPatch::default()).is_err());
    assert!(!rx.has_changed().unwrap());
    s.set_done(&item.id, true).unwrap();
    assert!(rx.has_changed().unwrap());
}

#[test]
fn broken_json_does_not_panic_and_is_moved_aside() {
    let dir = TempDir::new("broken-json");
    fs::write(dir.file(), "{not json at all").unwrap();
    let s = store(&dir);
    assert!(s.list().is_empty());
    assert!(dir.0.join("todos.json.bad").is_file());
    assert!(s.create(input("还能用")).is_ok());
}

#[test]
fn future_version_file_survives_every_mutation_path() {
    let dir = TempDir::new("future-version-write");
    let original = r#"{"version":12,"items":[{"id":"t1-1","title":"未来","done":false,"created_at":"2026-12-01T09:00:00+08:00"}]}"#;
    fs::write(dir.file(), original).unwrap();
    let s = store(&dir);
    assert!(s.list().is_empty());
    assert_eq!(s.create(input("新待办")).unwrap_err(), ERR_READ_ONLY);
    assert_eq!(
        s.update("t1-1", TodoPatch::default()).unwrap_err(),
        ERR_READ_ONLY
    );
    assert_eq!(s.set_done("t1-1", true).unwrap_err(), ERR_READ_ONLY);
    assert_eq!(s.delete("t1-1").unwrap_err(), ERR_READ_ONLY);
    assert_eq!(
        s.import_json_with_snapshot(original).unwrap_err(),
        "待办文件版本不支持"
    );
    assert_eq!(fs::read_to_string(dir.file()).unwrap(), original);
    // Reading/exporting the (empty) in-memory view stays available so the
    // user can still inspect state and import a replacement through the UI.
    s.export_json().unwrap();
    assert_eq!(fs::read_to_string(dir.file()).unwrap(), original);
}

#[test]
fn future_version_file_recovers_after_explicit_import() {
    let dir = TempDir::new("future-version-import");
    let original = r#"{"version":12,"items":[{"id":"t1-1","title":"未来","done":false,"created_at":"2026-12-01T09:00:00+08:00"}]}"#;
    fs::write(dir.file(), original).unwrap();
    let s = store(&dir);
    // A rejected import must not release the lock.
    assert_eq!(
        s.import_json_with_snapshot(original).unwrap_err(),
        "待办文件版本不支持"
    );
    assert_eq!(
        s.import_json_with_snapshot(r#"{"version":6,"items":[]}"#)
            .unwrap(),
        0
    );
    assert_eq!(s.create(input("新待办")).unwrap().title, "新待办");
    assert!(fs::read_to_string(dir.file()).unwrap().contains("新待办"));
}

#[test]
fn corrupt_file_that_cannot_be_quarantined_stays_read_only() {
    let dir = TempDir::new("corrupt-unmoved");
    // A directory at todos.json makes reads and renames both fail on Windows.
    fs::create_dir(dir.file()).unwrap();
    let s = store(&dir);
    assert_eq!(s.create(input("新待办")).unwrap_err(), ERR_READ_ONLY);
}

#[test]
fn load_health_exposes_read_only_and_quarantine() {
    // A newer schema stays read-only with a diagnostic and is untouched.
    let future = TempDir::new("health-future");
    let original = r#"{"version":12,"items":[{"id":"t1-1","title":"未来","done":false,"created_at":"2026-12-01T09:00:00+08:00"}]}"#;
    fs::write(future.file(), original).unwrap();
    let s = store(&future);
    let health = s.health();
    assert_eq!(health.path, future.file().display().to_string());
    assert!(health.read_only);
    assert!(health
        .load_error
        .as_deref()
        .is_some_and(|error| error.contains("版本 12") && error.contains("不受支持")));
    assert_eq!(health.quarantined_to, None);
    assert_eq!(fs::read_to_string(future.file()).unwrap(), original);
    // An explicit import with its recovery snapshot clears the lock and
    // every diagnostic field.
    assert_eq!(
        s.import_json_with_snapshot(&format!(
            r#"{{"version":{},"items":[]}}"#,
            TODO_SCHEMA_VERSION
        ))
        .unwrap(),
        0
    );
    let healed = s.health();
    assert!(!healed.read_only);
    assert_eq!(healed.load_error, None);
    assert_eq!(healed.quarantined_to, None);

    // A snapshot restore clears the same fields.
    let restore = TempDir::new("health-restore");
    fs::write(
        restore.0.join("todos.json.import-snapshot"),
        r#"{"version":9,"items":[]}"#,
    )
    .unwrap();
    fs::write(restore.file(), original).unwrap();
    let s = store(&restore);
    assert!(s.health().read_only);
    assert_eq!(s.restore_todos_snapshot().unwrap(), 0);
    let healed = s.health();
    assert!(!healed.read_only);
    assert_eq!(healed.load_error, None);
    assert_eq!(healed.quarantined_to, None);

    // Corrupt JSON is moved to `.bad`; health points at the preserved bytes.
    let corrupt = TempDir::new("health-corrupt");
    let bad_bytes = "{not json";
    fs::write(corrupt.file(), bad_bytes).unwrap();
    let s = store(&corrupt);
    let health = s.health();
    assert!(!health.read_only);
    assert!(health
        .load_error
        .as_deref()
        .is_some_and(|error| error.contains("无法解析")));
    let bad = corrupt.0.join("todos.json.bad");
    let expected = bad.display().to_string();
    assert_eq!(health.quarantined_to.as_deref(), Some(expected.as_str()));
    assert_eq!(fs::read_to_string(&bad).unwrap(), bad_bytes);
    assert!(!corrupt.file().exists());
    // Once the corrupt file is gone, a fresh load is healthy.
    let healthy = store(&corrupt).health();
    assert!(!healthy.read_only);
    assert_eq!(healthy.load_error, None);
    assert_eq!(healthy.quarantined_to, None);

    // A rename that fails (existing `.bad` directory) leaves the original
    // bytes in place and the store read-only without claiming quarantine.
    let locked = TempDir::new("health-locked-rename");
    fs::write(locked.file(), bad_bytes).unwrap();
    fs::create_dir(locked.0.join("todos.json.bad")).unwrap();
    let s = store(&locked);
    let health = s.health();
    assert!(health.read_only);
    assert!(health
        .load_error
        .as_deref()
        .is_some_and(|error| error.contains("无法改名保留")));
    assert_eq!(health.quarantined_to, None);
    assert_eq!(fs::read_to_string(locked.file()).unwrap(), bad_bytes);

    // An unreadable path is read-only with no quarantine target.
    let unreadable = TempDir::new("health-unreadable");
    fs::create_dir(unreadable.file()).unwrap();
    let health = store(&unreadable).health();
    assert!(health.read_only);
    assert!(health
        .load_error
        .as_deref()
        .is_some_and(|error| error.contains("无法读取")));
    assert_eq!(health.quarantined_to, None);
}

#[test]
fn quarantine_preserves_existing_bad_copy() {
    let dir = TempDir::new("todo-bad-exists");
    fs::write(dir.file(), "first corrupt").unwrap();
    let first = store(&dir);
    let bad = dir.0.join("todos.json.bad");
    assert_eq!(fs::read_to_string(&bad).unwrap(), "first corrupt");
    let expected = bad.display().to_string();
    assert_eq!(
        first.health().quarantined_to.as_deref(),
        Some(expected.as_str())
    );

    fs::write(dir.file(), "second corrupt").unwrap();
    let second = store(&dir);
    let next = dir.0.join("todos.json.bad.1");
    let expected_next = next.display().to_string();
    assert_eq!(
        second.health().quarantined_to.as_deref(),
        Some(expected_next.as_str())
    );
    assert_eq!(fs::read_to_string(&bad).unwrap(), "first corrupt");
    assert_eq!(fs::read_to_string(&next).unwrap(), "second corrupt");
    assert!(!dir.file().exists());
    assert!(second.create(input("恢复后")).is_ok());
}

#[test]
fn persist_writes_compact_json_that_reloads_identically() {
    let dir = TempDir::new("persist-compact-json");
    let s = store(&dir);
    let created = s
        .create(TodoInput {
            title: "紧凑保存".to_string(),
            due_date: Some("2026-01-31".to_string()),
            repeat_rule: Some("monthly".to_string()),
            ..Default::default()
        })
        .unwrap();
    let on_disk = fs::read_to_string(dir.file()).unwrap();
    assert!(!on_disk.contains('\n'), "todos.json must stay compact");
    assert!(
        !on_disk.contains("  "),
        "todos.json must not be pretty-printed"
    );
    assert!(on_disk.starts_with('{'));

    let exported = s.export_json().unwrap();
    assert!(
        exported.contains("\n  \"items\": ["),
        "export_json must stay pretty"
    );
    assert!(exported.contains("\"recurrence_anchor_day\": 31"));

    let reloaded = TodoStore::load(dir.file()).list();
    assert_eq!(reloaded, s.list());
    assert_eq!(reloaded.len(), 1);
    assert_eq!(reloaded[0].id, created.id);
    assert_eq!(reloaded[0].recurrence_anchor_day, Some(31));
}

#[test]
fn snapshot_restore_recovers_read_only_future_version_file() {
    let dir = TempDir::new("restore-readonly-future");
    let snapshot_file = dir.0.join("todos.json.import-snapshot");
    let snapshot_json = r#"{"version":9,"items":[{"id":"old-1","title":"快照项","done":false,"created_at":"2026-12-01T09:00:00+08:00"}]}"#;
    fs::write(&snapshot_file, snapshot_json).unwrap();
    let original = r#"{"version":12,"items":[{"id":"future-1","title":"未来项","done":false,"created_at":"2026-12-01T09:00:00+08:00"}]}"#;
    fs::write(dir.file(), original).unwrap();
    let existing_backup = dir.0.join("todos.json.restore-backup");
    fs::write(&existing_backup, "既有备份").unwrap();

    let s = store(&dir);
    assert!(s.list().is_empty());
    assert_eq!(s.create(input("新待办")).unwrap_err(), ERR_READ_ONLY);
    assert_eq!(s.restore_todos_snapshot().unwrap(), 1);
    let restored = s.list();
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].id, "old-1");
    assert_eq!(restored[0].title, "快照项");
    assert_eq!(s.create(input("恢复后新建")).unwrap().title, "恢复后新建");
    assert_eq!(fs::read_to_string(&snapshot_file).unwrap(), snapshot_json);
    assert_eq!(fs::read_to_string(&existing_backup).unwrap(), "既有备份");
    let backup = dir.0.join("todos.json.restore-backup.1");
    assert_eq!(fs::read_to_string(&backup).unwrap(), original);
}

#[test]
fn snapshot_restore_rejects_unsupported_snapshot_without_touching_file() {
    let dir = TempDir::new("restore-unsupported-snapshot");
    let snapshot_file = dir.0.join("todos.json.import-snapshot");
    let snapshot_json = r#"{"version":12,"items":[{"id":"future-1","title":"未来快照","done":false,"created_at":"2026-12-01T09:00:00+08:00"}]}"#;
    fs::write(&snapshot_file, snapshot_json).unwrap();
    let original = r#"{"version":12,"items":[{"id":"future-2","title":"当前未来项","done":false,"created_at":"2026-12-01T09:00:00+08:00"}]}"#;
    fs::write(dir.file(), original).unwrap();
    let before = fs::read(dir.file()).unwrap();

    let s = store(&dir);
    assert_eq!(
        s.restore_todos_snapshot().unwrap_err(),
        "待办文件版本不支持"
    );
    assert_eq!(fs::read(dir.file()).unwrap(), before);
    assert!(!dir.0.join("todos.json.restore-backup").exists());
    assert!(!dir.0.join("todos.json.restore-backup.1").exists());
    assert_eq!(s.create(input("仍被锁定")).unwrap_err(), ERR_READ_ONLY);
    assert_eq!(fs::read_to_string(&snapshot_file).unwrap(), snapshot_json);
    assert!(s.list().is_empty());
}

#[test]
fn snapshot_restore_write_failure_rolls_back_backup_and_keeps_lock() {
    let dir = TempDir::new("restore-rollback");
    let snapshot_file = dir.0.join("todos.json.import-snapshot");
    let snapshot_json = r#"{"version":9,"items":[{"id":"old-1","title":"快照项","done":false,"created_at":"2026-12-01T09:00:00+08:00"}]}"#;
    fs::write(&snapshot_file, snapshot_json).unwrap();
    let original = r#"{"version":12,"items":[{"id":"future-1","title":"未来项","done":false,"created_at":"2026-12-01T09:00:00+08:00"}]}"#;
    fs::write(dir.file(), original).unwrap();
    // A directory at the temp write path makes persist fail after the
    // original file has been renamed aside.
    fs::create_dir(dir.0.join("todos.json.tmp")).unwrap();

    let s = store(&dir);
    assert!(s.restore_todos_snapshot().is_err());
    assert_eq!(fs::read_to_string(dir.file()).unwrap(), original);
    assert!(!dir.0.join("todos.json.restore-backup").exists());
    assert_eq!(s.create(input("仍被锁定")).unwrap_err(), ERR_READ_ONLY);
    assert!(s.list().is_empty());
    assert_eq!(fs::read_to_string(&snapshot_file).unwrap(), snapshot_json);
}

#[test]
fn loaded_orphan_rows_are_promoted_and_stay_writable() {
    let dir = TempDir::new("load-orphan-promoted");
    fs::write(
        dir.file(),
        r#"{"version":10,"items":[
            {"id":"orphan","title":"悬空子项","done":false,"created_at":"2026-12-01T09:00:00+08:00","parent_id":"gone","sort_order":3},
            {"id":"root","title":"根","done":false,"created_at":"2026-12-01T09:00:00+08:00"}
        ]}"#,
    )
    .unwrap();
    let s = store(&dir);
    let health = s.health();
    assert!(!health.read_only, "{:?}", health.load_error);
    let items = s.list();
    let orphan = items.iter().find(|i| i.id == "orphan").unwrap();
    assert_eq!(orphan.parent_id, None);
    assert_eq!(orphan.sort_order, None);
    s.create(input("新的顶层")).unwrap();
    let persisted = fs::read_to_string(dir.file()).unwrap();
    assert!(!persisted.contains("\"gone\""), "{persisted}");
    let reloaded = store(&dir);
    assert!(reloaded
        .list()
        .iter()
        .all(|item| item.parent_id.as_deref() != Some("gone")));
}
