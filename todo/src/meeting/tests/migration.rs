use super::*;

#[test]
fn v1_file_loads_and_is_upgraded_to_v4_on_next_write() {
    let dir = TempDir::new("v1-migrate");
    let original = r#"{"version":1,"items":[{"id":"m1","title":"旧会议","date":"2026-12-17","start_time":"10:00","duration_minutes":60,"created_at":"x","updated_at":"x"}]}"#;
    fs::write(dir.file(), original).unwrap();

    let s = store(&dir);
    let items = s.list();
    assert_eq!(items.len(), 1);
    assert!(items[0].occurrences.is_empty());
    assert_eq!(fs::read_to_string(dir.file()).unwrap(), original);

    let mut replacement = input("升级后");
    replacement.occurrence = Some(MeetingOccurrenceInput {
        todo_ids: Some(vec!["t1".into()]),
        ..Default::default()
    });
    let updated = s.update("m1", replacement).unwrap();
    assert_eq!(occurrence_at(&updated, "2026-12-21").todo_ids, vec!["t1"]);
    let text = fs::read_to_string(dir.file()).unwrap();
    assert!(text.contains("\"version\": 4"));
    assert_eq!(store(&dir).list(), vec![updated]);
}

#[test]
fn v2_file_migrates_series_content_to_next_or_last_occurrence() {
    let dir = TempDir::new("v2-migrate");
    let today = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap(); // Friday
                                                                // Active Monday series: the next occurrence on/after Friday is 12-21.
    let active_anchor = "2026-10-19"; // Monday
    let ended_anchor = "2026-10-19";
    let ended_until = "2026-12-14"; // Monday
    let ended_last = "2026-12-14";
    let original = serde_json::json!({
        "version": 2,
        "items": [
            {
                "id": "weekly",
                "title": "组会",
                "date": active_anchor,
                "start_time": "09:30",
                "duration_minutes": 60,
                "location": "  会议室 A  ",
                "notes": "  23213  ",
                "repeat": "weekly",
                "repeat_interval": 1,
                "repeat_weekdays": [1],
                "todo_ids": ["t1", "t2"],
                "created_at": "x",
                "updated_at": "x"
            },
            {
                "id": "ended",
                "title": "旧周会",
                "date": ended_anchor,
                "start_time": "11:00",
                "duration_minutes": 30,
                "location": "线上",
                "notes": "已结束",
                "repeat": "weekly",
                "repeat_interval": 1,
                "repeat_weekdays": [1],
                "repeat_until": ended_until,
                "todo_ids": [],
                "created_at": "x",
                "updated_at": "x"
            },
            {
                "id": "once",
                "title": "单次",
                "date": "2026-12-18",
                "start_time": "14:00",
                "duration_minutes": 30,
                "location": "线上",
                "notes": "",
                "repeat": "none",
                "todo_ids": [],
                "created_at": "x",
                "updated_at": "x"
            }
        ]
    })
    .to_string();
    fs::write(dir.file(), &original).unwrap();

    let s = MeetingStore::load_at(dir.file(), today);
    let items = s.list();
    assert_eq!(items.len(), 3);
    let weekly = items.iter().find(|item| item.id == "weekly").unwrap();
    assert_eq!(weekly.occurrences.len(), 1);
    let data = occurrence_at(weekly, "2026-12-21");
    assert_eq!(data.location, "会议室 A");
    assert_eq!(data.notes, "23213");
    assert_eq!(data.summary, "");
    assert_eq!(data.todo_ids, vec!["t1", "t2"]);
    let ended = items.iter().find(|item| item.id == "ended").unwrap();
    assert_eq!(ended.occurrences.len(), 1);
    assert_eq!(occurrence_at(ended, ended_last).notes, "已结束");
    let once = items.iter().find(|item| item.id == "once").unwrap();
    assert_eq!(occurrence_at(once, "2026-12-18").location, "线上");
    // Loading migrates in memory only; the file is untouched.
    assert_eq!(fs::read_to_string(dir.file()).unwrap(), original);

    // The next write promotes the file to v4 with per-occurrence content.
    let mut rename = input("组会");
    rename.date = active_anchor.into();
    rename.start_time = "09:30".into();
    rename.repeat = Some("weekly".into());
    rename.repeat_weekdays = Some(vec![1]);
    let updated = s.update("weekly", rename).unwrap();
    assert_eq!(occurrence_at(&updated, "2026-12-21").summary, "");
    let text = fs::read_to_string(dir.file()).unwrap();
    assert!(text.contains("\"version\": 4"));
    let written: serde_json::Value = serde_json::from_str(&text).unwrap();
    let row = written["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == "weekly")
        .unwrap();
    assert!(row.get("location").is_none());
    assert!(row.get("notes").is_none());
    assert!(row.get("todo_ids").is_none());
    assert_eq!(row["occurrences"]["2026-12-21"]["location"], "会议室 A");
    assert_eq!(row["occurrences"]["2026-12-21"]["notes"], "23213");
    assert_eq!(row["occurrences"]["2026-12-21"]["todo_ids"][0], "t1");
    assert_eq!(store(&dir).list().len(), 3);
}

#[test]
fn first_occurrence_date_rejects_year_out_of_supported_range() {
    // 9999-12-31 is a Friday: a Monday-only weekly series would next occur
    // in year 10000 and must be rejected instead of producing a 5-digit key.
    let weekly = clean_series_for_test("9999-12-31", "weekly", 1, &[1], None);
    assert_eq!(
        first_occurrence_date(&weekly).unwrap_err(),
        ERR_EMPTY_SERIES
    );
    let friday = clean_series_for_test("9999-12-31", "weekly", 1, &[5], None);
    assert_eq!(first_occurrence_date(&friday).unwrap(), "9999-12-31");
    let daily = clean_series_for_test("9999-12-31", "daily", 1, &[], None);
    assert_eq!(first_occurrence_date(&daily).unwrap(), "9999-12-31");
    let monthly = clean_series_for_test("9999-12-31", "monthly", 1, &[], None);
    assert_eq!(first_occurrence_date(&monthly).unwrap(), "9999-12-31");

    let dir = TempDir::new("first-out-of-range");
    let s = store(&dir);
    let mut bad = input("越界周会");
    bad.date = "9999-12-31".into();
    bad.repeat = Some("weekly".into());
    bad.repeat_weekdays = Some(vec![1]);
    assert_eq!(s.create(bad).unwrap_err(), ERR_EMPTY_SERIES);
    assert!(s.list().is_empty());

    assert_eq!(
        clean_date("0000-01-01", ERR_BAD_DATE).unwrap_err(),
        ERR_BAD_DATE
    );
    assert_eq!(
        clean_date("10000-01-01", ERR_BAD_DATE).unwrap_err(),
        ERR_BAD_DATE
    );
    assert_eq!(
        clean_date("9999-12-31", ERR_BAD_DATE).unwrap(),
        "9999-12-31"
    );
}

#[test]
fn legacy_migration_rejects_dates_outside_supported_years() {
    let today = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap();
    let weekly = clean_series_for_test("9999-12-31", "weekly", 1, &[1], None);
    assert_eq!(
        migration_occurrence_date(&weekly, today).unwrap_err(),
        ERR_BAD_OCCURRENCE_DATE
    );

    let v1 = serde_json::json!({
        "version": 1,
        "items": [{
            "id": "v1-out",
            "title": "越界周会",
            "date": "9999-12-31",
            "start_time": "10:00",
            "duration_minutes": 60,
            "location": "旧地点",
            "repeat": "weekly",
            "repeat_interval": 1,
            "repeat_weekdays": [1],
            "created_at": "x",
            "updated_at": "x"
        }]
    })
    .to_string();
    let v1_dir = TempDir::new("v1-out-of-range");
    fs::write(v1_dir.file(), &v1).unwrap();
    let v1_store = MeetingStore::load_at(v1_dir.file(), today);
    assert!(v1_store.list().is_empty());
    assert_eq!(
        fs::read_to_string(v1_dir.0.join("meetings.json.bad")).unwrap(),
        v1
    );

    let v2 = serde_json::json!({
        "version": 2,
        "items": [{
            "id": "v2-out",
            "title": "越界周会",
            "date": "9999-12-31",
            "start_time": "10:00",
            "duration_minutes": 60,
            "location": "旧地点",
            "repeat": "weekly",
            "repeat_interval": 1,
            "repeat_weekdays": [1],
            "created_at": "x",
            "updated_at": "x"
        }]
    })
    .to_string();
    let v2_dir = TempDir::new("v2-out-of-range");
    fs::write(v2_dir.file(), &v2).unwrap();
    let v2_store = MeetingStore::load_at(v2_dir.file(), today);
    assert!(v2_store.list().is_empty());
    assert_eq!(
        fs::read_to_string(v2_dir.0.join("meetings.json.bad")).unwrap(),
        v2
    );
}

#[test]
fn v3_file_with_out_of_range_date_key_is_quarantined() {
    let v3 = serde_json::json!({
        "version": 3,
        "items": [{
            "id": "m1",
            "title": "会议",
            "date": "9999-12-31",
            "start_time": "10:00",
            "duration_minutes": 60,
            "occurrences": { "10000-01-01": { "notes": "越界" } },
            "created_at": "x",
            "updated_at": "x"
        }]
    })
    .to_string();
    let dir = TempDir::new("v3-out-of-range-key");
    fs::write(dir.file(), &v3).unwrap();
    let s = store(&dir);
    assert!(s.list().is_empty());
    assert_eq!(
        fs::read_to_string(dir.0.join("meetings.json.bad")).unwrap(),
        v3
    );

    let zero = serde_json::json!({
        "version": 3,
        "items": [{
            "id": "m1",
            "title": "会议",
            "date": "0000-01-01",
            "start_time": "10:00",
            "duration_minutes": 60,
            "occurrences": {},
            "created_at": "x",
            "updated_at": "x"
        }]
    })
    .to_string();
    let zero_dir = TempDir::new("v3-zero-year");
    fs::write(zero_dir.file(), &zero).unwrap();
    let zero_store = store(&zero_dir);
    assert!(zero_store.list().is_empty());
    assert_eq!(
        fs::read_to_string(zero_dir.0.join("meetings.json.bad")).unwrap(),
        zero
    );
}

#[test]
fn migration_target_prefers_next_occurrence_then_last() {
    let friday = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap();
    let weekly = clean_series_for_test("2026-12-17", "weekly", 1, &[1], None);
    assert_eq!(
        migration_occurrence_date(&weekly, friday).unwrap(),
        "2026-12-21"
    );
    // On a meeting day the next occurrence is that day itself.
    let monday = NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
    assert_eq!(
        migration_occurrence_date(&weekly, monday).unwrap(),
        "2026-12-21"
    );
    // Ended series: last occurrence on or before repeat_until.
    let ended = clean_series_for_test("2026-11-02", "weekly", 1, &[1], Some("2026-12-14"));
    assert_eq!(
        migration_occurrence_date(&ended, friday).unwrap(),
        "2026-12-14"
    );
    // Future series: first occurrence.
    let future = clean_series_for_test("2027-01-07", "weekly", 1, &[1], None);
    assert_eq!(
        migration_occurrence_date(&future, friday).unwrap(),
        "2027-01-11"
    );
    // Weekly interval uses the anchor week; the anchor weekday is not selected.
    let biweekly = clean_series_for_test("2026-12-17", "weekly", 2, &[1], None);
    assert_eq!(
        migration_occurrence_date(&biweekly, friday).unwrap(),
        "2026-12-28"
    );
    // Monthly clamps the anchor day to the end of each month.
    let monthly = clean_series_for_test("2026-01-31", "monthly", 1, &[], None);
    assert_eq!(
        migration_occurrence_date(&monthly, NaiveDate::from_ymd_opt(2026, 3, 15).unwrap())
            .unwrap(),
        "2026-03-31"
    );
    let monthly_ended =
        clean_series_for_test("2026-01-31", "monthly", 1, &[], Some("2026-03-15"));
    assert_eq!(
        migration_occurrence_date(&monthly_ended, NaiveDate::from_ymd_opt(2026, 6, 1).unwrap())
            .unwrap(),
        "2026-02-28"
    );
    let daily = clean_series_for_test("2026-12-01", "daily", 3, &[], None);
    assert_eq!(
        migration_occurrence_date(&daily, friday).unwrap(),
        "2026-12-19"
    );
    // One-off meetings keep their own date regardless of today.
    let once = clean_series_for_test("2026-12-18", "none", 1, &[], None);
    assert_eq!(
        migration_occurrence_date(&once, NaiveDate::from_ymd_opt(2027, 6, 1).unwrap()).unwrap(),
        "2026-12-18"
    );
}

#[test]
fn v3_file_preserves_occurrences_and_defaults_reminder_lead() {
    let dir = TempDir::new("v3-to-v4");
    let raw = serde_json::json!({
        "version": 3,
        "items": [{
            "id": "m1",
            "title": "会议",
            "date": "2026-12-17",
            "start_time": "10:00",
            "duration_minutes": 60,
            "repeat": "weekly",
            "repeat_interval": 1,
            "repeat_weekdays": [4],
            "occurrences": {
                "2026-12-17": {
                    "location": "3F",
                    "notes": "备注",
                    "summary": "总结",
                    "todo_ids": ["t1"]
                }
            },
            "created_at": "x",
            "updated_at": "x"
        }]
    })
    .to_string();
    fs::write(dir.file(), &raw).unwrap();

    let s = store(&dir);
    let items = s.list();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].reminder_lead_seconds, None);
    let data = occurrence_at(&items[0], "2026-12-17");
    assert_eq!(data.location, "3F");
    assert_eq!(data.notes, "备注");
    assert_eq!(data.summary, "总结");
    assert_eq!(data.todo_ids, vec!["t1"]);
    // Loading a v3 file is read-only in memory until the next write.
    assert_eq!(fs::read_to_string(dir.file()).unwrap(), raw);

    let mut update = input("会议");
    update.date = "2026-12-17".into();
    update.repeat = Some("weekly".into());
    update.repeat_weekdays = Some(vec![4]);
    update.reminder_lead_seconds = Some(600);
    let updated = s.update("m1", update).unwrap();
    assert_eq!(updated.reminder_lead_seconds, Some(600));
    assert_eq!(occurrence_at(&updated, "2026-12-17").summary, "总结");
    let text = fs::read_to_string(dir.file()).unwrap();
    assert!(text.contains("\"version\": 4"));
    let written: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(written["items"][0]["reminder_lead_seconds"], 600);
    assert_eq!(store(&dir).list(), vec![updated]);
}

#[test]
fn v3_file_with_legacy_fields_and_no_occurrences_is_migrated() {
    let dir = TempDir::new("v3-legacy");
    let raw = serde_json::json!({
        "version": 3,
        "items": [{
            "id": "m1",
            "title": "会议",
            "date": "2026-12-17",
            "start_time": "10:00",
            "duration_minutes": 60,
            "location": "旧地点",
            "notes": "旧备注",
            "repeat": "none",
            "todo_ids": ["t1"],
            "created_at": "x",
            "updated_at": "x"
        }]
    })
    .to_string();
    fs::write(dir.file(), &raw).unwrap();
    let s = store(&dir);
    let items = s.list();
    let data = occurrence_at(&items[0], "2026-12-17");
    assert_eq!(data.location, "旧地点");
    assert_eq!(data.notes, "旧备注");
    assert_eq!(data.todo_ids, vec!["t1"]);
}

#[test]
fn first_occurrence_uses_anchor_week_and_interval() {
    let anchor = NaiveDate::from_ymd_opt(2026, 12, 17).unwrap(); // Thursday
    assert_eq!(
        first_occurrence(anchor, "weekly", 1, &[1]),
        NaiveDate::from_ymd_opt(2026, 12, 21)
    );
    assert_eq!(
        first_occurrence(anchor, "weekly", 2, &[1]),
        NaiveDate::from_ymd_opt(2026, 12, 28)
    );
    assert_eq!(first_occurrence(anchor, "weekly", 1, &[4, 5]), Some(anchor));
    assert_eq!(first_occurrence(anchor, "daily", 1, &[]), Some(anchor));
}
