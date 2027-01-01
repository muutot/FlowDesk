use super::*;

#[test]
fn create_trims_normalizes_and_persists() {
    let dir = TempDir::new("create");
    let s = store(&dir);
    let item = s.create(weekly_input("  项目周会  ")).unwrap();
    assert_eq!(item.title, "项目周会");
    assert_eq!(item.repeat_weekdays, vec![1, 3]);
    assert_eq!(item.repeat_interval, 1);
    assert!(item.id.starts_with('m'));
    // Content is stored on the first occurrence of the series only.
    assert_eq!(item.occurrences.len(), 1);
    let data = occurrence_at(&item, "2026-12-21");
    assert_eq!(data.location, "会议室 A");
    assert_eq!(data.notes, "带上进度");
    assert_eq!(data.summary, "本周结论");
    assert!(data.todo_ids.is_empty());
    let text = fs::read_to_string(dir.file()).unwrap();
    assert!(text.contains("\"version\": 4"));
    let written: serde_json::Value = serde_json::from_str(&text).unwrap();
    let row = &written["items"][0];
    assert!(row.get("location").is_none());
    assert!(row.get("notes").is_none());
    assert!(row.get("todo_ids").is_none());
    assert_eq!(row["occurrences"]["2026-12-21"]["location"], "会议室 A");
    assert_eq!(row["occurrences"]["2026-12-21"]["summary"], "本周结论");
    assert_eq!(s.list(), vec![item.clone()]);
    drop(s);
    let reloaded = store(&dir);
    assert_eq!(reloaded.list(), vec![item]);
}

#[test]
fn validation_rejects_bad_fields() {
    let dir = TempDir::new("validation");
    let s = store(&dir);

    let mut bad = input(" ");
    assert_eq!(s.create(bad.clone()).unwrap_err(), ERR_EMPTY_TITLE);
    bad = input(&"会".repeat(MAX_TITLE_CHARS + 1));
    assert_eq!(s.create(bad).unwrap_err(), ERR_TITLE_TOO_LONG);

    let mut bad = input("会议");
    bad.date = "2026-02-30".into();
    assert_eq!(s.create(bad).unwrap_err(), ERR_BAD_DATE);
    bad = input("会议");
    bad.date = "2026-2-3".into();
    assert_eq!(s.create(bad).unwrap_err(), ERR_BAD_DATE);

    bad = input("会议");
    bad.start_time = "24:00".into();
    assert_eq!(s.create(bad).unwrap_err(), ERR_BAD_TIME);
    bad = input("会议");
    bad.start_time = "9:00".into();
    assert_eq!(s.create(bad).unwrap_err(), ERR_BAD_TIME);

    bad = input("会议");
    bad.duration_minutes = 0;
    assert_eq!(s.create(bad).unwrap_err(), ERR_BAD_DURATION);
    bad = input("会议");
    bad.duration_minutes = MAX_DURATION_MINUTES + 1;
    assert_eq!(s.create(bad).unwrap_err(), ERR_BAD_DURATION);

    bad = input("会议");
    bad.occurrence = Some(MeetingOccurrenceInput {
        location: Some("地".repeat(MAX_LOCATION_CHARS + 1)),
        ..Default::default()
    });
    assert_eq!(s.create(bad).unwrap_err(), ERR_LOCATION_TOO_LONG);
    bad = input("会议");
    bad.occurrence = Some(MeetingOccurrenceInput {
        notes: Some("注".repeat(MAX_NOTES_CHARS + 1)),
        ..Default::default()
    });
    assert_eq!(s.create(bad).unwrap_err(), ERR_NOTES_TOO_LONG);
    bad = input("会议");
    bad.occurrence = Some(MeetingOccurrenceInput {
        summary: Some("结".repeat(MAX_SUMMARY_CHARS + 1)),
        ..Default::default()
    });
    assert_eq!(s.create(bad).unwrap_err(), ERR_SUMMARY_TOO_LONG);
    bad = input("会议");
    bad.occurrence_date = Some("2026-13-01".into());
    assert_eq!(s.create(bad).unwrap_err(), ERR_BAD_OCCURRENCE_DATE);
    // A summary at the cap is accepted.
    let mut max_summary = input("会议");
    max_summary.occurrence = Some(MeetingOccurrenceInput {
        summary: Some("结".repeat(MAX_SUMMARY_CHARS)),
        ..Default::default()
    });
    assert_eq!(
        occurrence_at(&s.create(max_summary).unwrap(), "2026-12-21")
            .summary
            .chars()
            .count(),
        MAX_SUMMARY_CHARS
    );
}

#[test]
fn reminder_lead_is_validated_persisted_and_cleared() {
    let dir = TempDir::new("reminder-lead");
    let s = store(&dir);

    let mut with_lead = input("带提前提醒");
    with_lead.reminder_lead_seconds = Some(1800);
    let created = s.create(with_lead).unwrap();
    assert_eq!(created.reminder_lead_seconds, Some(1800));
    let text = fs::read_to_string(dir.file()).unwrap();
    let written: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(written["items"][0]["reminder_lead_seconds"], 1800);
    assert_eq!(store(&dir).list(), vec![created.clone()]);

    // 0 is a valid override meaning "remind at the meeting start".
    let mut at_start = input("开始时提醒");
    at_start.reminder_lead_seconds = Some(0);
    assert_eq!(s.create(at_start).unwrap().reminder_lead_seconds, Some(0));

    // The one-day cap is inclusive; anything larger is rejected on create and update.
    let mut at_max = input("最长提前");
    at_max.reminder_lead_seconds = Some(MAX_REMINDER_LEAD_SECONDS);
    assert_eq!(
        s.create(at_max).unwrap().reminder_lead_seconds,
        Some(MAX_REMINDER_LEAD_SECONDS)
    );
    let mut too_long = input("过长");
    too_long.reminder_lead_seconds = Some(MAX_REMINDER_LEAD_SECONDS + 1);
    assert_eq!(s.create(too_long).unwrap_err(), ERR_REMINDER_LEAD_TOO_LONG);
    let mut bad_update = input("过长更新");
    bad_update.reminder_lead_seconds = Some(MAX_REMINDER_LEAD_SECONDS + 1);
    assert_eq!(
        s.update(&created.id, bad_update).unwrap_err(),
        ERR_REMINDER_LEAD_TOO_LONG
    );

    // The update payload is complete state: omitting the field clears the override.
    let cleared = s.update(&created.id, input("带提前提醒")).unwrap();
    assert_eq!(cleared.reminder_lead_seconds, None);
    let reloaded = store(&dir).list();
    let persisted = reloaded
        .iter()
        .find(|item| item.id == created.id)
        .expect("updated meeting is persisted");
    assert_eq!(persisted.reminder_lead_seconds, None);
}

#[test]
fn repeat_fields_are_validated_and_normalized() {
    let dir = TempDir::new("repeat");
    let s = store(&dir);

    let mut bad = input("会议");
    bad.repeat = Some("yearly".into());
    assert_eq!(s.create(bad).unwrap_err(), ERR_BAD_REPEAT);

    bad = input("会议");
    bad.repeat = Some("daily".into());
    bad.repeat_interval = Some(0);
    assert_eq!(s.create(bad.clone()).unwrap_err(), ERR_BAD_INTERVAL);
    bad.repeat_interval = Some(MAX_INTERVAL + 1);
    assert_eq!(s.create(bad).unwrap_err(), ERR_BAD_INTERVAL);

    bad = input("会议");
    bad.repeat = Some("weekly".into());
    bad.repeat_weekdays = Some(vec![]);
    assert_eq!(s.create(bad.clone()).unwrap_err(), ERR_WEEKLY_EMPTY);
    bad.repeat_weekdays = Some(vec![0]);
    assert_eq!(s.create(bad.clone()).unwrap_err(), ERR_BAD_WEEKDAY);
    bad.repeat_weekdays = Some(vec![8]);
    assert_eq!(s.create(bad).unwrap_err(), ERR_BAD_WEEKDAY);

    bad = input("会议");
    bad.repeat = Some("daily".into());
    bad.repeat_until = Some("2026-12-20".into());
    assert_eq!(s.create(bad.clone()).unwrap_err(), ERR_UNTIL_BEFORE_START);
    bad.repeat_until = Some("2026/12/31".into());
    assert_eq!(s.create(bad).unwrap_err(), ERR_BAD_UNTIL);

    // A weekly end date that stops before any selected weekday is rejected:
    // start is Thursday 2026-12-17, selected weekday is Monday.
    let mut empty_series = input("会议");
    empty_series.date = "2026-12-17".into();
    empty_series.repeat = Some("weekly".into());
    empty_series.repeat_weekdays = Some(vec![1]);
    empty_series.repeat_until = Some("2026-12-17".into());
    assert_eq!(s.create(empty_series).unwrap_err(), ERR_EMPTY_SERIES);

    // The same series with an end date that reaches Monday is valid.
    let mut one_day = input("会议");
    one_day.date = "2026-12-17".into();
    one_day.repeat = Some("weekly".into());
    one_day.repeat_weekdays = Some(vec![1]);
    one_day.repeat_until = Some("2026-12-21".into());
    let created = s.create(one_day).unwrap();
    assert_eq!(created.repeat_weekdays, vec![1]);

    // Non-repeating meetings normalize repeat-only fields away.
    let mut none = input("单次会议");
    none.repeat = Some("none".into());
    none.repeat_interval = Some(9);
    none.repeat_weekdays = Some(vec![1, 2]);
    none.repeat_until = Some("2027-01-01".into());
    let item = s.create(none).unwrap();
    assert_eq!(item.repeat, "none");
    assert_eq!(item.repeat_interval, 1);
    assert!(item.repeat_weekdays.is_empty());
    assert_eq!(item.repeat_until, None);

    // Daily/monthly ignore weekday lists and store normalized values.
    let mut monthly = input("月会");
    monthly.date = "2026-01-31".into();
    monthly.repeat = Some("monthly".into());
    monthly.repeat_weekdays = Some(vec![7]);
    let item = s.create(monthly).unwrap();
    assert_eq!(item.repeat, "monthly");
    assert!(item.repeat_weekdays.is_empty());
}

#[test]
fn linked_todos_are_cleaned_persisted_and_validated() {
    let dir = TempDir::new("todo-links");
    let s = store(&dir);

    let mut with_links = input("带待办");
    with_links.occurrence = Some(MeetingOccurrenceInput {
        todo_ids: Some(vec![" t1 ".into(), "t2".into(), "t1".into(), "  ".into()]),
        ..Default::default()
    });
    assert_eq!(s.create(with_links).unwrap_err(), ERR_BAD_TODO_ID);

    let mut with_links = input("带待办");
    with_links.occurrence = Some(MeetingOccurrenceInput {
        todo_ids: Some(vec![" t1 ".into(), "t2".into(), "t1".into()]),
        ..Default::default()
    });
    let created = s.create(with_links).unwrap();
    assert_eq!(
        occurrence_at(&created, "2026-12-21").todo_ids,
        vec!["t1", "t2"]
    );
    let text = fs::read_to_string(dir.file()).unwrap();
    assert!(text.contains("\"todo_ids\""));
    assert_eq!(store(&dir).list(), vec![created.clone()]);

    // Clearing every field removes the empty occurrence record.
    let mut cleared = input("带待办");
    cleared.occurrence = Some(cleared_occurrence());
    let updated = s.update(&created.id, cleared).unwrap();
    assert!(updated.occurrences.is_empty());

    let mut restored = input("带待办");
    restored.occurrence = Some(MeetingOccurrenceInput {
        todo_ids: Some(vec!["t3".into()]),
        ..Default::default()
    });
    let updated = s.update(&created.id, restored).unwrap();
    assert_eq!(occurrence_at(&updated, "2026-12-21").todo_ids, vec!["t3"]);
    assert_eq!(store(&dir).list(), vec![updated]);

    let mut too_many = input("太多");
    too_many.occurrence = Some(MeetingOccurrenceInput {
        todo_ids: Some((0..=MAX_LINKED_TODOS).map(|i| format!("t{i}")).collect()),
        ..Default::default()
    });
    assert_eq!(s.create(too_many).unwrap_err(), ERR_TOO_MANY_TODO_LINKS);

    let mut too_long = input("太长");
    too_long.occurrence = Some(MeetingOccurrenceInput {
        todo_ids: Some(vec!["t".repeat(MAX_TODO_ID_CHARS + 1)]),
        ..Default::default()
    });
    assert_eq!(s.create(too_long).unwrap_err(), ERR_BAD_TODO_ID);

    // Duplicate ids within the input still count once after deduplication.
    let mut duplicates = input("重复");
    duplicates.occurrence = Some(MeetingOccurrenceInput {
        todo_ids: Some(
            (0..MAX_LINKED_TODOS)
                .map(|i| format!("t{i}"))
                .chain(std::iter::once("t0".into()))
                .collect(),
        ),
        ..Default::default()
    });
    assert!(s.create(duplicates).is_ok());
}

#[test]
fn occurrence_content_is_independent_per_date() {
    let dir = TempDir::new("per-occurrence");
    let s = store(&dir);
    let mut create = weekly_input("组会");
    create.repeat_until = None;
    create.occurrence = Some(occurrence("会议室 A", "第一周备注", "第一周总结"));
    let created = s.create(create).unwrap();
    assert_eq!(created.occurrences.len(), 1);
    assert_eq!(occurrence_at(&created, "2026-12-21").summary, "第一周总结");

    // Editing a later occurrence leaves the first one untouched.
    let mut second = input("组会");
    second.repeat = Some("weekly".into());
    second.repeat_weekdays = Some(vec![1]);
    second.occurrence_date = Some("2026-12-28".into());
    second.occurrence = Some(occurrence("会议室 B", "第二周备注", "第二周总结"));
    let updated = s.update(&created.id, second).unwrap();
    assert_eq!(occurrence_at(&updated, "2026-12-21").summary, "第一周总结");
    assert_eq!(occurrence_at(&updated, "2026-12-21").location, "会议室 A");
    assert_eq!(occurrence_at(&updated, "2026-12-28").summary, "第二周总结");
    assert_eq!(occurrence_at(&updated, "2026-12-28").location, "会议室 B");
    assert_eq!(occurrence_at(&updated, "2026-12-28").notes, "第二周备注");
    assert_eq!(store(&dir).list(), vec![updated.clone()]);

    // Clearing one occurrence's content removes only that record.
    let mut cleared = input("组会");
    cleared.repeat = Some("weekly".into());
    cleared.repeat_weekdays = Some(vec![1]);
    cleared.occurrence_date = Some("2026-12-28".into());
    cleared.occurrence = Some(cleared_occurrence());
    let updated = s.update(&created.id, cleared).unwrap();
    assert_eq!(updated.occurrences.len(), 1);
    assert_eq!(occurrence_at(&updated, "2026-12-21").summary, "第一周总结");

    // A series-only update (no occurrence content) keeps every record.
    let mut series_only = input("改名组会");
    series_only.repeat = Some("weekly".into());
    series_only.repeat_interval = Some(2);
    series_only.repeat_weekdays = Some(vec![1]);
    let updated = s.update(&created.id, series_only).unwrap();
    assert_eq!(updated.title, "改名组会");
    assert_eq!(updated.repeat_interval, 2);
    assert_eq!(occurrence_at(&updated, "2026-12-21").summary, "第一周总结");
    assert_eq!(store(&dir).list(), vec![updated]);
}

#[test]
fn one_off_and_repeat_transitions_keep_content_rules() {
    let dir = TempDir::new("transitions");
    let s = store(&dir);

    // One-off: content follows the date; moving the date carries it along.
    let mut once = input("单次");
    once.occurrence = Some(occurrence("A", "N", "S"));
    let created = s.create(once).unwrap();
    assert_eq!(occurrence_at(&created, "2026-12-21").summary, "S");
    let mut moved = input("单次");
    moved.date = "2026-12-22".into();
    moved.occurrence = Some(occurrence("A2", "N2", "S2"));
    let updated = s.update(&created.id, moved).unwrap();
    assert_eq!(updated.occurrences.len(), 1);
    assert_eq!(occurrence_at(&updated, "2026-12-22").summary, "S2");

    // One-off -> recurring: content lands on the first occurrence of the
    // new series, even when the anchor itself is not a selected weekday.
    let mut expand = input("单次");
    expand.date = "2026-12-17".into(); // Thursday anchor
    expand.repeat = Some("weekly".into());
    expand.repeat_weekdays = Some(vec![1]);
    expand.occurrence = Some(occurrence("A3", "N3", "S3"));
    let expanded = s.update(&created.id, expand).unwrap();
    assert_eq!(expanded.occurrences.len(), 1);
    assert_eq!(occurrence_at(&expanded, "2026-12-21").summary, "S3");

    // Recurring -> recurring: another occurrence is added alongside.
    let mut another = input("单次");
    another.date = "2026-12-17".into();
    another.repeat = Some("weekly".into());
    another.repeat_weekdays = Some(vec![1]);
    another.occurrence_date = Some("2026-12-28".into());
    another.occurrence = Some(occurrence("B", "N4", "S4"));
    let two = s.update(&created.id, another).unwrap();
    assert_eq!(two.occurrences.len(), 2);
    assert_eq!(occurrence_at(&two, "2026-12-21").summary, "S3");
    assert_eq!(occurrence_at(&two, "2026-12-28").summary, "S4");

    // Recurring -> one-off: other dates are dropped; the target date's
    // content is the one supplied with the update.
    let mut collapse = input("单次");
    collapse.date = "2026-12-28".into();
    collapse.occurrence = Some(occurrence("C", "N5", "S5"));
    let collapsed = s.update(&created.id, collapse).unwrap();
    assert_eq!(collapsed.repeat, "none");
    assert_eq!(collapsed.occurrences.len(), 1);
    assert_eq!(occurrence_at(&collapsed, "2026-12-28").summary, "S5");

    // Collapsing without occurrence content keeps the content stored on
    // the resulting date.
    let mut back = input("单次");
    back.date = "2026-12-17".into();
    back.repeat = Some("weekly".into());
    back.repeat_weekdays = Some(vec![1]);
    back.occurrence = Some(occurrence("D", "N6", "S6"));
    let weekly = s.update(&created.id, back).unwrap();
    assert_eq!(occurrence_at(&weekly, "2026-12-21").summary, "S6");
    let mut collapse_keep = input("单次");
    collapse_keep.date = "2026-12-21".into();
    let kept = s.update(&created.id, collapse_keep).unwrap();
    assert_eq!(kept.occurrences.len(), 1);
    assert_eq!(occurrence_at(&kept, "2026-12-21").summary, "S6");
}

#[test]
fn partial_occurrence_payload_keeps_other_fields() {
    let dir = TempDir::new("partial-occurrence");
    let s = store(&dir);
    let mut create = weekly_input("组会");
    create.repeat_until = None;
    let created = s.create(create).unwrap();

    // Only todo_ids supplied: location/notes/summary stay as stored.
    let mut link = input("组会");
    link.repeat = Some("weekly".into());
    link.repeat_weekdays = Some(vec![1, 3]);
    link.occurrence_date = Some("2026-12-21".into());
    link.occurrence = Some(MeetingOccurrenceInput {
        todo_ids: Some(vec!["t9".into()]),
        ..Default::default()
    });
    let updated = s.update(&created.id, link).unwrap();
    let data = occurrence_at(&updated, "2026-12-21");
    assert_eq!(data.todo_ids, vec!["t9"]);
    assert_eq!(data.location, "会议室 A");
    assert_eq!(data.notes, "带上进度");
    assert_eq!(data.summary, "本周结论");

    // An empty payload keeps the record; explicit empty fields clear it.
    let mut noop = input("组会");
    noop.repeat = Some("weekly".into());
    noop.repeat_weekdays = Some(vec![1, 3]);
    noop.occurrence_date = Some("2026-12-21".into());
    noop.occurrence = Some(MeetingOccurrenceInput::default());
    let kept = s.update(&created.id, noop).unwrap();
    assert_eq!(occurrence_at(&kept, "2026-12-21").summary, "本周结论");

    let mut clear = input("组会");
    clear.repeat = Some("weekly".into());
    clear.repeat_weekdays = Some(vec![1, 3]);
    clear.occurrence_date = Some("2026-12-21".into());
    clear.occurrence = Some(cleared_occurrence());
    let cleared = s.update(&created.id, clear).unwrap();
    assert!(cleared.occurrences.is_empty());
}

#[test]
fn recurring_update_without_occurrence_date_uses_first_occurrence() {
    let dir = TempDir::new("update-default-date");
    let s = store(&dir);
    let mut create = input("组会");
    create.date = "2026-12-17".into(); // Thursday anchor
    create.repeat = Some("weekly".into());
    create.repeat_weekdays = Some(vec![1]);
    let created = s.create(create).unwrap();
    assert!(created.occurrences.is_empty());

    let mut update = input("组会");
    update.date = "2026-12-17".into();
    update.repeat = Some("weekly".into());
    update.repeat_weekdays = Some(vec![1]);
    update.occurrence = Some(occurrence("A", "N", "S"));
    let updated = s.update(&created.id, update).unwrap();
    assert_eq!(occurrence_at(&updated, "2026-12-21").summary, "S");
    assert!(!updated.occurrences.contains_key("2026-12-17"));
}

#[test]
fn create_stores_content_on_first_real_occurrence_only() {
    let dir = TempDir::new("create-first");
    let s = store(&dir);
    // One-off: an explicit occurrence_date different from the meeting date
    // is ignored so content never lands on a hidden date.
    let mut once = input("单次");
    once.occurrence_date = Some("2026-12-25".into());
    once.occurrence = Some(occurrence("A", "", "S"));
    let created = s.create(once).unwrap();
    assert_eq!(created.occurrences.len(), 1);
    assert_eq!(occurrence_at(&created, "2026-12-21").summary, "S");
    assert!(!created.occurrences.contains_key("2026-12-25"));

    // Recurring: content always belongs to the first produced occurrence,
    // not the anchor date when the anchor weekday is not selected.
    let mut weekly = input("组会");
    weekly.date = "2026-12-17".into(); // Thursday anchor
    weekly.repeat = Some("weekly".into());
    weekly.repeat_weekdays = Some(vec![1]);
    weekly.occurrence_date = Some("2026-12-17".into());
    weekly.occurrence = Some(occurrence("B", "", "S2"));
    let created = s.create(weekly).unwrap();
    assert_eq!(created.occurrences.len(), 1);
    assert_eq!(occurrence_at(&created, "2026-12-21").summary, "S2");
    assert!(!created.occurrences.contains_key("2026-12-17"));
}

#[test]
fn update_rejects_invented_occurrence_dates_but_keeps_orphans() {
    let dir = TempDir::new("out-of-series");
    let s = store(&dir);
    let mut create = input("组会"); // 2026-12-21 is a Monday
    create.repeat = Some("weekly".into());
    create.repeat_weekdays = Some(vec![1]);
    create.occurrence = Some(occurrence("A", "", "S1"));
    let created = s.create(create).unwrap();
    assert_eq!(occurrence_at(&created, "2026-12-21").summary, "S1");

    let mut invented = input("组会");
    invented.repeat = Some("weekly".into());
    invented.repeat_weekdays = Some(vec![1]);
    invented.occurrence_date = Some("2026-12-23".into()); // Wednesday
    invented.occurrence = Some(occurrence("X", "", "X"));
    assert_eq!(
        s.update(&created.id, invented).unwrap_err(),
        ERR_OCCURRENCE_OUT_OF_SERIES
    );

    // A date that was a real occurrence of the old schedule may become an
    // orphan after the rule change; its content is kept.
    let mut orphan = input("组会");
    orphan.repeat = Some("weekly".into());
    orphan.repeat_weekdays = Some(vec![2]); // Tuesdays
    orphan.occurrence_date = Some("2026-12-28".into()); // Monday, old date
    orphan.occurrence = Some(occurrence("B", "", "S2"));
    let updated = s.update(&created.id, orphan).unwrap();
    assert_eq!(occurrence_at(&updated, "2026-12-21").summary, "S1");
    assert_eq!(occurrence_at(&updated, "2026-12-28").summary, "S2");

    // The stored orphan can still be edited and cleared later.
    let mut edit_orphan = input("组会");
    edit_orphan.repeat = Some("weekly".into());
    edit_orphan.repeat_weekdays = Some(vec![2]);
    edit_orphan.occurrence_date = Some("2026-12-28".into());
    edit_orphan.occurrence = Some(MeetingOccurrenceInput {
        notes: Some("补充".into()),
        ..Default::default()
    });
    let edited = s.update(&created.id, edit_orphan).unwrap();
    assert_eq!(occurrence_at(&edited, "2026-12-28").location, "B");
    assert_eq!(occurrence_at(&edited, "2026-12-28").summary, "S2");
    assert_eq!(occurrence_at(&edited, "2026-12-28").notes, "补充");

    let mut clear_orphan = input("组会");
    clear_orphan.repeat = Some("weekly".into());
    clear_orphan.repeat_weekdays = Some(vec![2]);
    clear_orphan.occurrence_date = Some("2026-12-28".into());
    clear_orphan.occurrence = Some(cleared_occurrence());
    let cleared = s.update(&created.id, clear_orphan).unwrap();
    assert!(!cleared.occurrences.contains_key("2026-12-28"));
    assert_eq!(occurrence_at(&cleared, "2026-12-21").summary, "S1");
}

#[test]
fn update_preserves_identity_and_creation_time() {
    let dir = TempDir::new("update");
    let s = store(&dir);
    let created = s.create(input("旧会议")).unwrap();
    let mut replacement = input("新会议");
    replacement.start_time = "14:30".into();
    replacement.duration_minutes = 90;
    replacement.repeat = Some("monthly".into());
    replacement.repeat_interval = Some(2);
    replacement.repeat_weekdays = Some(vec![1]);
    let updated = s.update(&created.id, replacement).unwrap();
    assert_eq!(updated.id, created.id);
    assert_eq!(updated.created_at, created.created_at);
    assert_eq!(updated.title, "新会议");
    assert_eq!(updated.start_time, "14:30");
    assert_eq!(updated.duration_minutes, 90);
    assert_eq!(updated.repeat, "monthly");
    assert_eq!(updated.repeat_interval, 2);
    assert!(updated.repeat_weekdays.is_empty());
    let reloaded = store(&dir).list();
    assert_eq!(reloaded, vec![updated]);
    assert_eq!(s.update("missing", input("x")).unwrap_err(), ERR_MISSING_ID);
}

#[test]
fn delete_removes_one_and_rejects_missing() {
    let dir = TempDir::new("delete");
    let s = store(&dir);
    let first = s.create(input("会议 A")).unwrap();
    let second = s.create(input("会议 B")).unwrap();
    assert_eq!(s.delete(&first.id).unwrap(), 1);
    assert_eq!(s.list(), vec![second.clone()]);
    assert_eq!(s.delete(&first.id).unwrap_err(), ERR_MISSING_ID);
    assert_eq!(store(&dir).list(), vec![second]);
}

#[test]
fn list_sorts_by_date_time_title() {
    let dir = TempDir::new("sort");
    let s = store(&dir);
    let mut later = input("后");
    later.date = "2026-12-22".into();
    let second = s.create(later).unwrap();
    let mut same_day_late = input("同日早");
    same_day_late.start_time = "11:00".into();
    let third = s.create(same_day_late).unwrap();
    let first = s.create(input("同日早于十点")).unwrap();
    let listed = s.list();
    assert_eq!(
        listed
            .iter()
            .map(|item| item.id.clone())
            .collect::<Vec<_>>(),
        vec![first.id.clone(), third.id.clone(), second.id.clone()]
    );
    let text = fs::read_to_string(dir.file()).unwrap();
    assert!(text.find(&first.id).unwrap() < text.find(&second.id).unwrap());
}

#[test]
fn cap_is_enforced() {
    let dir = TempDir::new("cap");
    let items: Vec<MeetingItem> = (0..MAX_MEETINGS)
        .map(|index| MeetingItem {
            id: format!("m-{index}"),
            title: format!("会议 {index}"),
            date: "2026-12-21".into(),
            start_time: "10:00".into(),
            duration_minutes: 60,
            reminder_lead_seconds: None,
            repeat: "none".into(),
            repeat_interval: 1,
            repeat_weekdays: Vec::new(),
            repeat_until: None,
            occurrences: BTreeMap::new(),
            created_at: "2026-12-17T09:00:00+08:00".into(),
            updated_at: "2026-12-17T09:00:00+08:00".into(),
        })
        .collect();
    fs::write(
        dir.file(),
        MeetingFileOut {
            version: MEETING_SCHEMA_VERSION,
            items: &items,
        }
        .to_json()
        .unwrap(),
    )
    .unwrap();
    let s = store(&dir);
    assert_eq!(s.list().len(), MAX_MEETINGS);
    assert_eq!(s.create(input("溢出")).unwrap_err(), ERR_FULL);
    assert_eq!(
        serde_json::from_str::<MeetingFileIn>(&fs::read_to_string(dir.file()).unwrap())
            .unwrap()
            .items
            .len(),
        MAX_MEETINGS
    );
}

#[test]
fn subscribe_advances_only_on_successful_mutations() {
    let dir = TempDir::new("subscribe");
    let s = store(&dir);
    let mut revisions = s.subscribe();
    assert_eq!(*revisions.borrow_and_update(), 0);

    let created = s.create(input("会议")).unwrap();
    assert!(revisions.has_changed().unwrap());
    assert_eq!(*revisions.borrow_and_update(), 1);

    s.update(&created.id, input("改期")).unwrap();
    assert_eq!(*revisions.borrow_and_update(), 2);

    s.delete(&created.id).unwrap();
    assert_eq!(*revisions.borrow_and_update(), 3);

    assert!(s.delete(&created.id).is_err());
    assert!(!revisions.has_changed().unwrap());
}

#[test]
fn meeting_item_occurs_on_matches_repeat_rules() {
    let dir = TempDir::new("occurs-on");
    let s = store(&dir);
    let weekly = s.create(weekly_input("项目周会")).unwrap();
    assert!(weekly.occurs_on("2026-12-21"));
    assert!(weekly.occurs_on("2026-12-23"));
    assert!(!weekly.occurs_on("2026-12-22"));
    assert!(!weekly.occurs_on("2026-12-14"));
    assert!(!weekly.occurs_on("2026-12-21T09:00"));

    let mut one_off = weekly.clone();
    one_off.repeat = "none".into();
    one_off.repeat_weekdays.clear();
    assert!(one_off.occurs_on(&one_off.date));
    assert!(!one_off.occurs_on("2026-12-23"));

    let mut bad = weekly;
    bad.date = "not-a-date".into();
    assert!(!bad.occurs_on("2026-12-21"));
}
