use super::*;

#[test]
fn stored_todo_links_are_normalized_on_load() {
    let dir = TempDir::new("normalize-links");
    let raw = serde_json::json!({
        "version": 3,
        "items": [{
            "id": "m1",
            "title": "会议",
            "date": "2026-12-17",
            "start_time": "10:00",
            "duration_minutes": 60,
            "occurrences": {
                "2026-12-17": {
                    "location": "  地点  ",
                    "notes": "  备注  ",
                    "summary": "  总结  ",
                    "todo_ids": [" t1 ", "t2", "t1"]
                },
                "2026-12-18": { "location": "", "notes": "", "summary": "", "todo_ids": [] }
            },
            "created_at": "x",
            "updated_at": "x"
        }]
    })
    .to_string();
    fs::write(dir.file(), &raw).unwrap();
    let s = store(&dir);
    let items = s.list();
    assert_eq!(items[0].occurrences.len(), 1);
    let data = occurrence_at(&items[0], "2026-12-17");
    assert_eq!(data.location, "地点");
    assert_eq!(data.notes, "备注");
    assert_eq!(data.summary, "总结");
    assert_eq!(data.todo_ids, vec!["t1", "t2"]);
    assert_eq!(fs::read_to_string(dir.file()).unwrap(), raw);

    // An invalid stored link quarantines the file rather than silently
    // dropping the link on load.
    let bad_dir = TempDir::new("normalize-links-bad");
    let bad = serde_json::json!({
        "version": 3,
        "items": [{
            "id": "m1",
            "title": "会议",
            "date": "2026-12-17",
            "start_time": "10:00",
            "duration_minutes": 60,
            "occurrences": { "2026-12-17": { "todo_ids": [""] } },
            "created_at": "x",
            "updated_at": "x"
        }]
    })
    .to_string();
    fs::write(bad_dir.file(), &bad).unwrap();
    let bad_store = store(&bad_dir);
    assert!(bad_store.list().is_empty());
    assert_eq!(
        fs::read_to_string(bad_dir.0.join("meetings.json.bad")).unwrap(),
        bad
    );

    // An invalid occurrence date key also quarantines the file.
    let bad_date_dir = TempDir::new("normalize-links-bad-date");
    let bad_date = serde_json::json!({
        "version": 3,
        "items": [{
            "id": "m1",
            "title": "会议",
            "date": "2026-12-17",
            "start_time": "10:00",
            "duration_minutes": 60,
            "occurrences": { "2026-13-40": { "notes": "x" } },
            "created_at": "x",
            "updated_at": "x"
        }]
    })
    .to_string();
    fs::write(bad_date_dir.file(), &bad_date).unwrap();
    let bad_date_store = store(&bad_date_dir);
    assert!(bad_date_store.list().is_empty());
    assert_eq!(
        fs::read_to_string(bad_date_dir.0.join("meetings.json.bad")).unwrap(),
        bad_date
    );
}

#[test]
fn invalid_stored_reminder_lead_is_quarantined() {
    let dir = TempDir::new("invalid-lead");
    let raw = serde_json::json!({
        "version": 4,
        "items": [{
            "id": "m1",
            "title": "会议",
            "date": "2026-12-17",
            "start_time": "10:00",
            "duration_minutes": 60,
            "reminder_lead_seconds": MAX_REMINDER_LEAD_SECONDS + 1,
            "created_at": "x",
            "updated_at": "x"
        }]
    })
    .to_string();
    fs::write(dir.file(), &raw).unwrap();
    let s = store(&dir);
    assert!(s.list().is_empty());
    assert_eq!(
        fs::read_to_string(dir.0.join("meetings.json.bad")).unwrap(),
        raw
    );
}

#[test]
fn stored_occurrence_records_are_capped() {
    let dir = TempDir::new("occurrence-cap");
    let mut occurrences = serde_json::Map::new();
    let start = NaiveDate::from_ymd_opt(2020, 1, 1).unwrap();
    for index in 0..=MAX_OCCURRENCE_RECORDS {
        let date = start + Duration::days(index as i64);
        occurrences.insert(
            format_date(date),
            serde_json::json!({ "notes": format!("n{index}") }),
        );
    }
    let raw = serde_json::json!({
        "version": 3,
        "items": [{
            "id": "m1",
            "title": "会议",
            "date": "2026-12-17",
            "start_time": "10:00",
            "duration_minutes": 60,
            "occurrences": occurrences,
            "created_at": "x",
            "updated_at": "x"
        }]
    })
    .to_string();
    fs::write(dir.file(), &raw).unwrap();
    let s = store(&dir);
    assert!(s.list().is_empty());
    assert_eq!(
        fs::read_to_string(dir.0.join("meetings.json.bad")).unwrap(),
        raw
    );
}

#[test]
fn newer_schema_is_read_only_and_untouched() {
    let dir = TempDir::new("newer");
    let original = format!(r#"{{"version":{},"items":[]}}"#, MEETING_SCHEMA_VERSION + 1);
    fs::write(dir.file(), &original).unwrap();
    let s = store(&dir);
    assert!(s.list().is_empty());
    assert_eq!(s.create(input("会议")).unwrap_err(), ERR_READ_ONLY);
    assert_eq!(s.update("m1", input("会议")).unwrap_err(), ERR_READ_ONLY);
    assert_eq!(s.delete("m1").unwrap_err(), ERR_READ_ONLY);
    assert_eq!(fs::read_to_string(dir.file()).unwrap(), original);
}

#[test]
fn newer_schema_is_not_quarantined() {
    let dir = TempDir::new("newer-no-quarantine");
    let original = r#"{"version":5,"items":[{"id":"m1","format":"changed"}]}"#;
    fs::write(dir.file(), original).unwrap();
    let s = store(&dir);
    assert!(s.list().is_empty());
    assert!(!dir.0.join("meetings.json.bad").exists());
    assert_eq!(fs::read_to_string(dir.file()).unwrap(), original);
}

#[test]
fn corrupt_file_is_quarantined_and_recovers() {
    let dir = TempDir::new("corrupt");
    let original = "{not json";
    fs::write(dir.file(), original).unwrap();
    let s = store(&dir);
    assert!(s.list().is_empty());
    assert_eq!(
        fs::read_to_string(dir.0.join("meetings.json.bad")).unwrap(),
        original
    );
    let created = s.create(input("恢复后")).unwrap();
    assert_eq!(store(&dir).list(), vec![created]);
}

#[test]
fn invalid_v1_content_is_quarantined() {
    let dir = TempDir::new("invalid-v1");
    let original = r#"{"version":1,"items":[{"id":"m1","title":"坏","date":"2026-13-99","start_time":"10:00","duration_minutes":60,"created_at":"x","updated_at":"x"}]}"#;
    fs::write(dir.file(), original).unwrap();
    let s = store(&dir);
    assert!(s.list().is_empty());
    assert_eq!(
        fs::read_to_string(dir.0.join("meetings.json.bad")).unwrap(),
        original
    );
    assert!(s.create(input("恢复后")).is_ok());
}

#[test]
fn unreadable_file_path_stays_read_only() {
    let dir = TempDir::new("unreadable");
    fs::create_dir(dir.file()).unwrap();
    let s = store(&dir);
    assert!(s.list().is_empty());
    assert_eq!(s.create(input("会议")).unwrap_err(), ERR_READ_ONLY);
    assert_eq!(s.update("m1", input("会议")).unwrap_err(), ERR_READ_ONLY);
    assert_eq!(s.delete("m1").unwrap_err(), ERR_READ_ONLY);
    assert!(dir.file().is_dir());
}

#[test]
fn stored_items_are_normalized_on_load() {
    let dir = TempDir::new("normalize-load");
    let raw = serde_json::json!({
        "version": 1,
        "items": [
            {
                "id": "m1",
                "title": "  会议  ",
                "date": "2026-12-17",
                "start_time": "10:00",
                "duration_minutes": 60,
                "location": "  地点  ",
                "notes": "  备注  ",
                "repeat": "none",
                "repeat_interval": 5,
                "repeat_weekdays": [1, 3],
                "repeat_until": "2020-01-01",
                "created_at": "x",
                "updated_at": "x"
            },
            {
                "id": "m2",
                "title": "周会",
                "date": "2026-12-17",
                "start_time": "11:00",
                "duration_minutes": 30,
                "repeat": "weekly",
                "repeat_interval": 2,
                "repeat_weekdays": [5, 1, 5],
                "repeat_until": "",
                "created_at": "x",
                "updated_at": "x"
            }
        ]
    })
    .to_string();
    fs::write(dir.file(), &raw).unwrap();
    let s = store(&dir);
    let items = s.list();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].title, "会议");
    assert_eq!(occurrence_at(&items[0], "2026-12-17").location, "地点");
    assert_eq!(occurrence_at(&items[0], "2026-12-17").notes, "备注");
    assert_eq!(items[0].repeat, "none");
    assert_eq!(items[0].repeat_interval, 1);
    assert!(items[0].repeat_weekdays.is_empty());
    assert_eq!(items[0].repeat_until, None);
    assert_eq!(items[0].reminder_lead_seconds, None);
    assert_eq!(items[1].repeat_weekdays, vec![1, 5]);
    assert_eq!(items[1].repeat_until, None);
    assert_eq!(items[1].reminder_lead_seconds, None);
    assert!(items[1].occurrences.is_empty());
    // Loading normalizes the in-memory copy only; the file is untouched.
    assert_eq!(fs::read_to_string(dir.file()).unwrap(), raw);
    assert_eq!(s.update("m2", input("改名")).unwrap().id, "m2");
}

#[test]
fn quarantine_preserves_existing_bad_copy() {
    let dir = TempDir::new("bad-exists");
    fs::write(dir.0.join("meetings.json.bad"), "older").unwrap();
    fs::write(dir.file(), "{not json").unwrap();
    let s = store(&dir);
    assert!(s.list().is_empty());
    assert_eq!(
        fs::read_to_string(dir.0.join("meetings.json.bad")).unwrap(),
        "older"
    );
    assert_eq!(
        fs::read_to_string(dir.0.join("meetings.json.bad.1")).unwrap(),
        "{not json"
    );
    assert!(s.create(input("恢复后")).is_ok());
}

#[test]
fn write_failure_leaves_memory_and_file_unchanged() {
    let dir = TempDir::new("write-fail");
    let s = store(&dir);
    let tmp = dir.0.join("meetings.json.tmp");
    fs::create_dir(&tmp).unwrap();
    assert!(s.create(input("失败")).is_err());
    assert!(s.list().is_empty());
    assert!(!dir.file().exists());
    fs::remove_dir(&tmp).unwrap();
    let created = s.create(input("重试成功")).unwrap();
    assert_eq!(s.list(), vec![created]);
}

#[test]
fn load_health_exposes_read_only_and_quarantine() {
    // A newer schema stays untouched and read-only with its version reason.
    let future = TempDir::new("health-future");
    let original = r#"{"version":5,"items":[{"id":"m1","format":"changed"}]}"#;
    fs::write(future.file(), original).unwrap();
    let s = store(&future);
    let health = s.health();
    assert_eq!(health.path, future.file().display().to_string());
    assert!(health.read_only);
    assert!(health
        .load_error
        .as_deref()
        .is_some_and(|error| error.contains("版本 5") && error.contains("不受支持")));
    assert_eq!(health.quarantined_to, None);
    assert_eq!(fs::read_to_string(future.file()).unwrap(), original);
    assert!(!future.0.join("meetings.json.bad").exists());

    // Corrupt JSON is moved to the first free `.bad` / `.bad.N` name and
    // reported with the actual quarantine path.
    let corrupt = TempDir::new("health-corrupt");
    let bad_bytes = "{not json";
    fs::write(corrupt.file(), bad_bytes).unwrap();
    let health = store(&corrupt).health();
    assert!(!health.read_only);
    assert!(health
        .load_error
        .as_deref()
        .is_some_and(|error| error.contains("内容无效")));
    let bad = corrupt.0.join("meetings.json.bad");
    let expected = bad.display().to_string();
    assert_eq!(health.quarantined_to.as_deref(), Some(expected.as_str()));
    assert_eq!(fs::read_to_string(&bad).unwrap(), bad_bytes);
    assert!(!corrupt.file().exists());
    // A fresh load of the now-missing file is healthy.
    let healthy = store(&corrupt).health();
    assert!(!healthy.read_only);
    assert_eq!(healthy.load_error, None);
    assert_eq!(healthy.quarantined_to, None);

    // An existing `.bad` copy is preserved and the next suffix is reported.
    let second = TempDir::new("health-corrupt-next");
    fs::write(second.0.join("meetings.json.bad"), "older").unwrap();
    fs::write(second.file(), bad_bytes).unwrap();
    let health = store(&second).health();
    let next = second.0.join("meetings.json.bad.1");
    let expected = next.display().to_string();
    assert_eq!(health.quarantined_to.as_deref(), Some(expected.as_str()));
    assert_eq!(fs::read_to_string(&next).unwrap(), bad_bytes);
    assert_eq!(
        fs::read_to_string(second.0.join("meetings.json.bad")).unwrap(),
        "older"
    );

    // An unreadable path (directory at meetings.json) cannot be renamed
    // aside: the store stays read-only without a quarantine target.
    let unreadable = TempDir::new("health-unreadable");
    fs::create_dir(unreadable.file()).unwrap();
    let health = store(&unreadable).health();
    assert!(health.read_only);
    assert!(health
        .load_error
        .as_deref()
        .is_some_and(|error| error.contains("无法读取")));
    assert_eq!(health.quarantined_to, None);
    assert!(unreadable.file().is_dir());

    // Normalize failure also exposes quarantine health.
    let invalid = TempDir::new("health-invalid-v1");
    let invalid_bytes = r#"{"version":1,"items":[{"id":"m1","title":"坏","date":"2026-13-99","start_time":"10:00","duration_minutes":60,"created_at":"x","updated_at":"x"}]}"#;
    fs::write(invalid.file(), invalid_bytes).unwrap();
    let health = store(&invalid).health();
    assert!(!health.read_only);
    assert!(health.load_error.is_some());
    let bad = invalid.0.join("meetings.json.bad");
    let expected = bad.display().to_string();
    assert_eq!(health.quarantined_to.as_deref(), Some(expected.as_str()));
    assert_eq!(fs::read_to_string(&bad).unwrap(), invalid_bytes);
}
