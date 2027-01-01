use super::*;

pub(super) fn clean_title(title: &str) -> Result<String, String> {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        return Err(ERR_EMPTY_TITLE.to_string());
    }
    if trimmed.chars().count() > MAX_TITLE_CHARS {
        return Err(ERR_TITLE_TOO_LONG.to_string());
    }
    Ok(trimmed.to_string())
}

pub(super) fn clean_progress_text(text: &str) -> Result<String, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(ERR_EMPTY_PROGRESS.to_string());
    }
    if trimmed.chars().count() > MAX_PROGRESS_CHARS {
        return Err(ERR_PROGRESS_TOO_LONG.to_string());
    }
    Ok(trimmed.to_string())
}

pub(super) fn clean_notes(notes: &str) -> Result<String, String> {
    let trimmed = notes.trim();
    if trimmed.chars().count() > MAX_NOTES_CHARS {
        return Err(ERR_NOTES_TOO_LONG.to_string());
    }
    Ok(trimmed.to_string())
}

pub(super) fn clean_due_date(date: Option<&str>) -> Result<Option<String>, String> {
    match date.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(value) => flowdesk_common::date::parse_canonical_date(value)
            .map(|_| value.to_string())
            .ok_or_else(|| ERR_BAD_DATE.to_string())
            .map(Some),
    }
}

/// The planned calendar day uses the same `YYYY-MM-DD` shape as a due date
/// but its own message, so a bad 加入今天 value is not reported as a deadline.
/// The shape is checked explicitly because chrono also accepts one-digit
/// months/days and signed years, while the frontend compares exact day keys.
pub(super) fn clean_planned_date(date: Option<&str>) -> Result<Option<String>, String> {
    match date.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(value) => flowdesk_common::date::parse_canonical_date(value)
            .map(|_| value.to_string())
            .ok_or_else(|| ERR_BAD_PLANNED_DATE.to_string())
            .map(Some),
    }
}

fn canonicalize_loaded_day(value: Option<&str>) -> Option<String> {
    let trimmed = value.map(str::trim).filter(|value| !value.is_empty())?;
    if flowdesk_common::date::parse_canonical_date(trimmed).is_some() {
        return Some(trimmed.to_string());
    }
    Some(
        NaiveDate::parse_from_str(trimmed, "%Y-%m-%d")
            .ok()
            .filter(|date| (1..=9999).contains(&date.year()))
            .map(|date| date.format("%Y-%m-%d").to_string())
            .unwrap_or_else(|| trimmed.to_string()),
    )
}

pub(super) fn clean_repeat_rule(value: Option<&str>) -> Result<Option<String>, String> {
    match value.map(str::trim).filter(|v| !v.is_empty()) {
        None => Ok(None),
        Some("daily" | "weekly" | "monthly") => Ok(Some(value.unwrap().trim().to_string())),
        Some(_) => Err("重复规则只能是每天/每周/每月".to_string()),
    }
}

/// Only top-level tasks with a due date can open a recurring series; an
/// occurrence is generated from the due date when the series completes.
pub(super) fn validate_repeat_eligibility(
    repeat_rule: Option<&str>,
    due_date: Option<&str>,
    is_child: bool,
) -> Result<(), String> {
    if repeat_rule.is_none() {
        return Ok(());
    }
    if is_child {
        return Err(ERR_REPEAT_CHILD.to_string());
    }
    if due_date.is_none() {
        return Err(ERR_REPEAT_NEEDS_DATE.to_string());
    }
    Ok(())
}

pub(super) fn clean_duration(value: Option<u32>) -> Result<Option<u32>, String> {
    match value {
        None | Some(0) => Ok(None),
        Some(minutes) if minutes > 1440 => Err("时长不能超过 24 小时".to_string()),
        Some(minutes) => Ok(Some(minutes)),
    }
}

pub(super) fn clean_reminder_lead(value: Option<u32>) -> Result<Option<u32>, String> {
    match value {
        None => Ok(None),
        Some(seconds) if seconds > MAX_REMINDER_LEAD_SECONDS => {
            Err("提前提醒不能超过 1 天".to_string())
        }
        Some(seconds) => Ok(Some(seconds)),
    }
}

/// Shared import/restore validation. Parse, check the version, repair legacy
/// fields, then validate every repaired value and the resulting structure and
/// capacity before a single byte of the live list is touched.
pub(super) fn validate_import_items(items: &mut [TodoItem]) -> Result<(), String> {
    check_limits(items)?;
    let ids: HashSet<&str> = items.iter().map(|item| item.id.as_str()).collect();
    if ids.len() != items.len() {
        return Err("待办文件包含重复 ID".to_string());
    }
    for item in items.iter_mut() {
        // Write every cleaned value back so imported rows match create/update:
        // padded repeat rules would otherwise silently disable recurrence, and
        // duplicate tags would bypass the tag cap because only the discarded
        // cleaned vec was checked.
        item.title = clean_title(&item.title)?;
        item.notes = clean_notes(&item.notes)?;
        check_priority(item.priority)?;
        item.tags = clean_tags(std::mem::take(&mut item.tags))?;
        item.repeat_rule = clean_repeat_rule(item.repeat_rule.as_deref())?;
        item.duration_minutes = clean_duration(item.duration_minutes)?;
        if let Some(seconds) = item.reminder_lead_seconds {
            if seconds > MAX_REMINDER_LEAD_SECONDS {
                return Err("提前提醒不能超过 1 天".to_string());
            }
        }
        item.due_date = clean_due_date(item.due_date.as_deref())?;
        item.planned_date = clean_planned_date(item.planned_date.as_deref())?;
        validate_repeat_eligibility(
            item.repeat_rule.as_deref(),
            item.due_date.as_deref(),
            item.parent_id.is_some(),
        )?;
        item.due_time = clean_due_time(item.due_time.as_deref(), item.due_date.as_deref())?;
        clean_recurrence_fields(item)?;
        if item.progress.len() > MAX_PROGRESS_ENTRIES {
            return Err(ERR_TOO_MANY_PROGRESS.to_string());
        }
        for entry in &mut item.progress {
            entry.text = clean_progress_text(&entry.text)?;
        }
    }
    Ok(())
}

/// Parse and fully validate an export, returning a private, repaired copy.
pub(super) fn validated_items(text: &str) -> Result<Vec<TodoItem>, String> {
    validated_items_with_version(text).map(|(_, items)| items)
}

pub(super) fn validated_items_with_version(text: &str) -> Result<(u32, Vec<TodoItem>), String> {
    let mut parsed: TodoFileIn = serde_json::from_str(text)
        .map_err(|_| "待办文件格式不正确".to_string())?;
    if !version_supported(parsed.version) {
        return Err("待办文件版本不支持".to_string());
    }
    repair_loaded_items(&mut parsed.items);
    validate_import_items(&mut parsed.items)?;
    Ok((parsed.version, parsed.items))
}

/// Shared structural/capacity check for every path that can grow the list.
/// A flat table may hold at most `MAX_ITEMS` non-archived top-level rows,
/// `MAX_CHILDREN` under each parent, `MAX_DEPTH` levels per tree and
/// `MAX_TOTAL_ITEMS` rows in total (archived rows included). Parent loops are
/// rejected instead of walked forever.
pub(super) fn check_limits(items: &[TodoItem]) -> Result<(), String> {
    let top_level = items
        .iter()
        .filter(|item| !item.is_child() && !item.archived)
        .count();
    if top_level > MAX_ITEMS {
        return Err(ERR_FULL.to_string());
    }
    if items.len() > MAX_TOTAL_ITEMS {
        return Err(format!("待办总数已达上限 {MAX_TOTAL_ITEMS} 条"));
    }
    let mut counters: HashMap<&str, usize> = HashMap::new();
    let ids: HashSet<&str> = items.iter().map(|item| item.id.as_str()).collect();
    let parents: HashMap<&str, Option<&str>> = items
        .iter()
        .map(|item| (item.id.as_str(), item.parent_id.as_deref()))
        .collect();
    for item in items {
        if let Some(parent) = item.parent_id.as_deref() {
            if !ids.contains(parent) {
                return Err(ERR_MISSING_PARENT.to_string());
            }
            // Walk to the root counting every level; stop on a repeated id so
            // a hand-edited parent loop is reported instead of spinning.
            let mut node = Some(item.id.as_str());
            let mut seen: HashSet<&str> = HashSet::new();
            let mut depth = 0;
            while let Some(id) = node {
                if !seen.insert(id) {
                    return Err(ERR_CYCLE.to_string());
                }
                depth += 1;
                if depth > MAX_DEPTH {
                    return Err(ERR_TOO_DEEP.to_string());
                }
                node = parents.get(id).copied().flatten();
            }
            let count = counters.entry(parent).or_insert(0);
            *count += 1;
            if *count > MAX_CHILDREN {
                return Err(ERR_TOO_MANY_CHILDREN.to_string());
            }
        }
    }
    Ok(())
}

/// Every version stamp a released build has written. v1–v5 are the on-disk
/// layout (identical apart from fields that gained defaults); v5 was stamped
/// only by the 3.4.0 export and has that same layout. v6 adds `sort_order`,
/// v7 adds `recurrence_anchor_day`, v8 adds `manual_complete`, v9 adds
/// `archived`, v10 adds `planned_date`, v11 adds the recurrence upgrade fields.
/// Anything above is a file from a build
/// that knows more than this one.
pub(super) fn version_supported(version: u32) -> bool {
    (1..=MAX_KNOWN_TODO_VERSION).contains(&version)
}

/// Repair what an earlier build wrote wrongly. 3.4.0 multiplied every per-task
/// lead by 60 on each load and saved the result, so a file can hold leads far
/// beyond the one-day cap input validation enforces. A value above the cap
/// cannot be one the user chose: divide it back down. Leads that are still in
/// range are indistinguishable from deliberate ones and are left alone.
pub(super) fn repair_loaded_items(items: &mut [TodoItem]) {
    // Legacy files have no sort_order: their existing array order is the best
    // available user order, so number siblings by first-seen position.
    let mut counters: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    for item in items {
        if let Some(parent) = &item.parent_id {
            if item.sort_order.is_none() {
                let next = counters.entry(parent.clone()).or_insert(0);
                item.sort_order = Some(*next);
                *next += 1;
            }
        }
        while let Some(seconds) = item.reminder_lead_seconds {
            if seconds <= MAX_REMINDER_LEAD_SECONDS {
                break;
            }
            item.reminder_lead_seconds = Some(seconds / 60);
        }
        if !item.done {
            item.archived = false;
        }
        // Loaded dates must match the exact `YYYY-MM-DD` key the frontend
        // compares. Trim, drop blanks, and canonicalize legacy parseable shapes
        // such as `2026-1-5`; unparseable values stay for import validation to
        // reject instead of being silently dropped.
        item.due_date = canonicalize_loaded_day(item.due_date.as_deref());
        item.planned_date = canonicalize_loaded_day(item.planned_date.as_deref());
        item.repeat_rule = item
            .repeat_rule
            .take()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        // v7 adds the monthly anchor: older files derive it from the current
        // due date, while newly written files keep their existing anchor.
        if item.recurrence_anchor_day.is_none()
            && item.repeat_rule.as_deref() == Some("monthly")
            && item.due_date.is_some()
            && !matches!(
                item.repeat_month_mode.as_deref().map(str::trim),
                Some("nth_weekday" | "last_day")
            )
        {
            item.recurrence_anchor_day =
                monthly_anchor(&item.repeat_rule, item.due_date.as_deref());
        }
        if item.repeat_rule.is_some() {
            if item.recurrence_series_id.is_none() {
                item.recurrence_series_id = Some(item.id.clone());
            }
            if item.recurrence_index.is_none() {
                item.recurrence_index = Some(1);
            }
            if item.recurrence_cursor_date.is_none() {
                item.recurrence_cursor_date = item.due_date.clone();
            }
            if item.recurrence_template.is_none() {
                item.recurrence_template = Some(TodoRecurrenceTemplate::from_item(item));
            }
        }
    }
}

pub(super) fn clean_due_time(time: Option<&str>, date: Option<&str>) -> Result<Option<String>, String> {
    let value = match time.map(str::trim).filter(|s| !s.is_empty()) {
        None => return Ok(None),
        Some(value) => value,
    };
    if date.is_none() {
        return Err(ERR_TIME_NEEDS_DATE.to_string());
    }
    // Accept HH:MM (legacy) and HH:MM:SS; normalize both to HH:MM:SS so the
    // stored wire format is stable and the UI can always split into six boxes.
    let parts: Vec<&str> = value.split(':').collect();
    if parts.len() != 2 && parts.len() != 3 {
        return Err(ERR_BAD_TIME.to_string());
    }
    if !parts.iter().all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_digit())) {
        return Err(ERR_BAD_TIME.to_string());
    }
    let hour: u8 = parts[0].parse().map_err(|_| ERR_BAD_TIME.to_string())?;
    let minute: u8 = parts[1].parse().map_err(|_| ERR_BAD_TIME.to_string())?;
    let second: u8 = if parts.len() == 3 {
        parts[2].parse().map_err(|_| ERR_BAD_TIME.to_string())?
    } else {
        0
    };
    if hour > 23 || minute > 59 || second > 59 {
        return Err(ERR_BAD_TIME.to_string());
    }
    Ok(Some(format!("{hour:02}:{minute:02}:{second:02}")))
}

pub(super) fn check_priority(priority: u8) -> Result<(), String> {
    if priority > 3 {
        return Err(ERR_BAD_PRIORITY.to_string());
    }
    Ok(())
}

/// Trim, drop empties, de-duplicate keeping first-seen order, then enforce caps.
pub(super) fn clean_tags(tags: Vec<String>) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for tag in tags {
        let trimmed = tag.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.chars().count() > MAX_TAG_CHARS {
            return Err(ERR_TAG_TOO_LONG.to_string());
        }
        if !out.iter().any(|seen| seen == trimmed) {
            out.push(trimmed.to_string());
        }
    }
    if out.len() > MAX_TAGS {
        return Err(ERR_TOO_MANY_TAGS.to_string());
    }
    Ok(out)
}
