use super::*;

pub(super) fn create(store: &TodoStore, input: TodoInput) -> Result<TodoItem, String> {
    check_writable(store)?;
    let title = clean_title(&input.title)?;
    let notes = clean_notes(input.notes.as_deref().unwrap_or(""))?;
    let due_date = clean_due_date(input.due_date.as_deref())?;
    let due_time = clean_due_time(input.due_time.as_deref(), due_date.as_deref())?;
    let planned_date = clean_planned_date(input.planned_date.as_deref())?;
    let repeat_rule = clean_repeat_rule(input.repeat_rule.as_deref())?;
    check_priority(input.priority)?;
    let tags = clean_tags(input.tags)?;
    let _commit = store.commit_lock.lock();
    let (next, item) = {
        let items = store.items.lock();
        // Children are ordered explicitly and a new child goes to the top of
        // its sibling group; top-level rows keep sort_items' view.
        let mut sort_order = None;

        if let Some(parent_id) = input.parent_id.as_deref() {
            // The parent must exist, still be active (neither completed nor
            // archived), sit above the depth cap and not be part of a parent
            // loop. A dangling parent link inside the chain is already rejected
            // by check_limits below.
            let tree = TodoIndex::new(&items);
            let parent_depth = tree.item_depth(parent_id)?;
            let parent_index = tree
                .find(parent_id)
                .ok_or_else(|| ERR_MISSING_PARENT.to_string())?;
            if items[parent_index].done || items[parent_index].archived {
                return Err(ERR_FINISHED_PARENT.to_string());
            }
            if parent_depth >= MAX_DEPTH {
                return Err(ERR_TOO_DEEP.to_string());
            }
            if tree.children_of(parent_id).len() >= MAX_CHILDREN {
                return Err(ERR_TOO_MANY_CHILDREN.to_string());
            }
            // Slot 0 is the top of the group; existing siblings shift down one
            // slot below once the new row is built.
            sort_order = Some(0);
        } else if items
            .iter()
            .filter(|item| !item.is_child() && !item.archived)
            .count()
            >= MAX_ITEMS
        {
            return Err(ERR_FULL.to_string());
        }
        validate_repeat_eligibility(
            repeat_rule.as_deref(),
            due_date.as_deref(),
            input.parent_id.is_some(),
        )?;

        let now = Local::now();
        let seq = store
            .seq
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            + 1;
        let mut item = TodoItem {
            id: format!("t{}-{}", now.timestamp_millis(), seq),
            title,
            notes,
            done: false,
            archived: false,
            created_at: now.to_rfc3339(),
            done_at: None,
            due_date,
            due_time,
            planned_date,
            repeat_rule,
            recurrence_anchor_day: None,
            repeat_interval: input.repeat_interval.unwrap_or(1),
            repeat_weekdays: input.repeat_weekdays.clone().unwrap_or_default(),
            repeat_month_mode: input.repeat_month_mode.clone(),
            repeat_month_nth: input.repeat_month_nth,
            repeat_month_weekday: input.repeat_month_weekday,
            repeat_basis: input.repeat_basis.clone(),
            repeat_catch_up: input.repeat_catch_up.clone(),
            repeat_until: input.repeat_until.clone(),
            repeat_count: input.repeat_count,
            repeat_paused: input.repeat_paused.unwrap_or(false),
            recurrence_series_id: None,
            recurrence_index: None,
            recurrence_cursor_date: None,
            recurrence_template: None,
            duration_minutes: clean_duration(input.duration_minutes)?,
            reminder_lead_seconds: clean_reminder_lead(input.reminder_lead_seconds)?,
            priority: input.priority,
            tags,
            parent_id: input.parent_id,
            sort_order,
            // New items require an explicit click by default; an omitted field
            // means "on" and only an explicit false restores auto-completion.
            manual_complete: input.manual_complete.unwrap_or(true),
            progress: Vec::new(),
        };
        clean_recurrence_fields(&mut item)?;
        let mut next = items.clone();
        // Keep the new child at the top of its sibling group: every existing
        // sibling moves down one slot. Only the clone is touched, so a failed
        // limit check below leaves the live list unchanged.
        if let Some(parent_id) = item.parent_id.as_deref() {
            for sibling in next.iter_mut() {
                if sibling.parent_id.as_deref() == Some(parent_id) {
                    let order = sibling.sort_order.unwrap_or(0).saturating_add(1);
                    sibling.sort_order = Some(order);
                }
            }
        }
        next.push(item.clone());
        check_limits(&next)?;
        sort_items(&mut next);
        (next, item)
    };
    commit(store, next)?;
    Ok(item)
}

pub(super) fn update(store: &TodoStore, id: &str, patch: TodoPatch) -> Result<TodoItem, String> {
    check_writable(store)?;
    let scope = match patch.recurrence_scope.as_deref().map(str::trim).filter(|value| !value.is_empty()) {
        None | Some("future") => "future",
        Some("this") => "this",
        Some(_) => return Err("编辑范围只能是仅本次或本次及以后".to_string()),
    };
    let recurrence_patch_present = patch.repeat_rule.is_some()
        || patch.repeat_interval.is_some()
        || patch.repeat_weekdays.is_some()
        || patch.repeat_month_mode.is_some()
        || patch.repeat_month_nth.is_some()
        || patch.repeat_month_weekday.is_some()
        || patch.repeat_basis.is_some()
        || patch.repeat_catch_up.is_some()
        || patch.repeat_until.is_some()
        || patch.repeat_count.is_some()
        || patch.repeat_paused.is_some();
    if scope == "this" && recurrence_patch_present {
        return Err("仅本次编辑不能修改重复规则，请选择本次及以后".to_string());
    }
    let _commit = store.commit_lock.lock();
    let (next, updated) = {
        let items = store.items.lock();
        let mut next = items.clone();
        let (index, current) = next
            .iter()
            .enumerate()
            .find(|(_, item)| item.id == id)
            .map(|(i, item)| (i, item.clone()))
            .ok_or_else(|| ERR_MISSING_ID.to_string())?;
        let previous_series_id = current.recurrence_series_id.clone();
        let previous_index = current.recurrence_index.unwrap_or(1).max(1);

        let mut updated = current.clone();
        if let Some(title) = patch.title {
            updated.title = clean_title(&title)?;
        }
        if let Some(notes) = patch.notes {
            updated.notes = clean_notes(&notes)?;
        }
        if let Some(priority) = patch.priority {
            check_priority(priority)?;
            updated.priority = priority;
        }
        if let Some(tags) = patch.tags {
            updated.tags = clean_tags(tags)?;
        }
        if let Some(manual_complete) = patch.manual_complete {
            updated.manual_complete = manual_complete;
        }
        if let Some(due_date) = patch.due_date {
            updated.due_date = clean_due_date(due_date.as_deref())?;
        }
        if let Some(due_time) = patch.due_time {
            updated.due_time = clean_due_time(due_time.as_deref(), updated.due_date.as_deref())?;
        }
        if let Some(planned_date) = patch.planned_date {
            updated.planned_date = clean_planned_date(planned_date.as_deref())?;
        }
        if let Some(repeat_rule) = patch.repeat_rule {
            updated.repeat_rule = clean_repeat_rule(repeat_rule.as_deref())?;
        }
        if let Some(interval) = patch.repeat_interval {
            updated.repeat_interval = interval;
        }
        if let Some(weekdays) = patch.repeat_weekdays {
            updated.repeat_weekdays = weekdays;
        }
        if let Some(mode) = patch.repeat_month_mode {
            updated.repeat_month_mode = mode.map(|value| value.trim().to_string());
        }
        if let Some(nth) = patch.repeat_month_nth {
            updated.repeat_month_nth = nth;
        }
        if let Some(weekday) = patch.repeat_month_weekday {
            updated.repeat_month_weekday = weekday;
        }
        if let Some(basis) = patch.repeat_basis {
            updated.repeat_basis = basis.map(|value| value.trim().to_string());
        }
        if let Some(catch_up) = patch.repeat_catch_up {
            updated.repeat_catch_up = catch_up.map(|value| value.trim().to_string());
        }
        if let Some(until) = patch.repeat_until {
            updated.repeat_until = until.map(|value| value.trim().to_string());
        }
        if let Some(count) = patch.repeat_count {
            updated.repeat_count = count;
        }
        if let Some(paused) = patch.repeat_paused {
            updated.repeat_paused = paused;
        }
        if let Some(duration) = patch.duration_minutes {
            updated.duration_minutes = clean_duration(duration)?;
        }
        if let Some(lead) = patch.reminder_lead_seconds {
            updated.reminder_lead_seconds = clean_reminder_lead(lead)?;
        }
        // Clearing the date must clear the time too: the pair is one contract,
        // and a dangling HH:MM would render a due moment with no day.
        if updated.due_date.is_none() {
            updated.due_time = None;
        }
        let mut parent_changed = false;
        if let Some(parent_patch) = patch.parent_id {
            let new_parent = parent_patch
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty());
            if new_parent != updated.parent_id {
                if let Some(parent_id) = new_parent.as_deref() {
                    if parent_id == id {
                        return Err(ERR_PARENT_LOOP.to_string());
                    }
                    let tree = TodoIndex::new(&next);
                    let parent_index = tree
                        .find(parent_id)
                        .ok_or_else(|| ERR_MISSING_PARENT.to_string())?;
                    if next[parent_index].done || next[parent_index].archived {
                        return Err(ERR_FINISHED_NEW_PARENT.to_string());
                    }
                    if tree
                        .descendant_ids(id)
                        .iter()
                        .any(|child| child == parent_id)
                    {
                        return Err(ERR_PARENT_LOOP.to_string());
                    }
                    let parent_depth = tree.item_depth(parent_id)?;
                    if parent_depth + tree.subtree_height(id) > MAX_DEPTH {
                        return Err(ERR_TOO_DEEP.to_string());
                    }
                    if tree.children_of(parent_id).len() >= MAX_CHILDREN {
                        return Err(ERR_TOO_MANY_CHILDREN.to_string());
                    }
                    drop(tree);
                    // Like a newly created child, a moved row takes slot 0 and
                    // pushes the existing siblings down one slot.
                    for sibling in next.iter_mut() {
                        if sibling.parent_id.as_deref() == Some(parent_id) {
                            let order = sibling.sort_order.unwrap_or(0).saturating_add(1);
                            sibling.sort_order = Some(order);
                        }
                    }
                    updated.parent_id = Some(parent_id.to_string());
                    updated.sort_order = Some(0);
                } else {
                    updated.parent_id = None;
                    updated.sort_order = None;
                }
                parent_changed = true;
            }
        }
        validate_repeat_eligibility(
            updated.repeat_rule.as_deref(),
            updated.due_date.as_deref(),
            updated.parent_id.is_some(),
        )?;
        let schedule_changed = updated.due_date != current.due_date
            || updated.repeat_rule != current.repeat_rule
            || updated.repeat_interval != current.repeat_interval
            || updated.repeat_weekdays != current.repeat_weekdays
            || updated.repeat_month_mode != current.repeat_month_mode
            || updated.repeat_month_nth != current.repeat_month_nth
            || updated.repeat_month_weekday != current.repeat_month_weekday
            || updated.repeat_basis != current.repeat_basis
            || updated.repeat_catch_up != current.repeat_catch_up;
        if scope == "this" {
            // Preserve every series-level field and the schedule cursor; only
            // the current occurrence carries the edited values.
            updated.recurrence_series_id = current.recurrence_series_id.clone();
            updated.recurrence_index = current.recurrence_index;
            updated.recurrence_cursor_date = current.recurrence_cursor_date.clone();
            updated.recurrence_template = current.recurrence_template.clone();
            updated.recurrence_anchor_day = current.recurrence_anchor_day;
        } else if updated.repeat_rule.is_some() {
            if schedule_changed || updated.repeat_rule != current.repeat_rule {
                updated.recurrence_cursor_date = updated.due_date.clone();
            }
            let month_mode = updated
                .repeat_month_mode
                .as_deref()
                .map(str::trim)
                .unwrap_or("");
            if updated.repeat_rule.as_deref() == Some("monthly") && matches!(month_mode, "" | "day") {
                if schedule_changed
                    || updated.recurrence_anchor_day.is_none()
                    || updated.repeat_rule != current.repeat_rule
                {
                    updated.recurrence_anchor_day =
                        monthly_anchor(&updated.repeat_rule, updated.due_date.as_deref());
                }
            } else {
                updated.recurrence_anchor_day = None;
            }
            // "This and future" edits rebuild the series template from the
            // edited row so newly generated occurrences use the same content.
            updated.recurrence_template = None;
        }

        clean_recurrence_fields(&mut updated)?;

        next[index] = updated.clone();
        if scope == "future" && current.repeat_rule.is_some() {
            let series_id = previous_series_id;
            if let Some(series_id) = series_id.as_deref() {
                if updated.repeat_rule.is_none() {
                    for sibling in next.iter_mut() {
                        if sibling.id == updated.id
                            || sibling.recurrence_series_id.as_deref() != Some(series_id)
                            || sibling.recurrence_index.unwrap_or(1) <= previous_index
                            || sibling.done
                            || sibling.archived
                        {
                            continue;
                        }
                        sibling.repeat_rule = None;
                        clean_recurrence_fields(sibling)?;
                    }
                } else {
                    let rule = recurrence_rule(&updated);
                    let reschedule_due = schedule_changed
                        && rule.as_ref().is_some_and(|rule| {
                            rule.basis == flowdesk_common::recurrence::RecurrenceBasis::Due
                        });
                    let mut cursor = updated
                        .recurrence_cursor_date
                        .as_deref()
                        .and_then(flowdesk_common::date::parse_canonical_date);
                    let mut prev_index = previous_index;
                    let today = Local::now().date_naive();
                    let mut future_indices: Vec<usize> = next
                        .iter()
                        .enumerate()
                        .filter(|(_, sibling)| {
                            sibling.id != updated.id
                                && sibling.recurrence_series_id.as_deref() == Some(series_id)
                                && sibling.recurrence_index.unwrap_or(1) > previous_index
                                && !sibling.done
                                && !sibling.archived
                        })
                        .map(|(i, _)| i)
                        .collect();
                    future_indices.sort_by_key(|&i| next[i].recurrence_index.unwrap_or(1));
                    let mut remove_ids: HashSet<String> = HashSet::new();
                    for sibling_index in future_indices {
                        let sibling_seq = next[sibling_index].recurrence_index.unwrap_or(1);
                        apply_series_fields(&mut next[sibling_index], &updated);
                        if reschedule_due {
                            if let (Some(rule), Some(mut current_date)) = (rule.as_ref(), cursor) {
                                while prev_index < sibling_seq {
                                    match rule.next_occurrence(
                                        current_date,
                                        current_date,
                                        prev_index,
                                        today,
                                    ) {
                                        Some(next_date) => {
                                            current_date = next_date;
                                            prev_index += 1;
                                        }
                                        None => break,
                                    }
                                }
                                cursor = Some(current_date);
                                if prev_index >= sibling_seq {
                                    let value = current_date.format("%Y-%m-%d").to_string();
                                    next[sibling_index].due_date = Some(value.clone());
                                    next[sibling_index].recurrence_cursor_date = Some(value);
                                }
                            }
                        }
                        let end_by_count = updated
                            .repeat_count
                            .is_some_and(|count| sibling_seq > count);
                        let end_by_until = updated.repeat_until.as_deref().is_some_and(|until| {
                            next[sibling_index]
                                .due_date
                                .as_deref()
                                .is_some_and(|due| due > until)
                        });
                        if end_by_count || end_by_until {
                            remove_ids.insert(next[sibling_index].id.clone());
                        }
                    }
                    if !remove_ids.is_empty() {
                        next.retain(|item| !remove_ids.contains(&item.id));
                    }
                }
            }
        }
        if parent_changed {
            check_limits(&next)?;
        }
        sort_items(&mut next);
        (next, updated)
    };
    commit(store, next)?;
    Ok(updated)
}

pub(super) fn delete(store: &TodoStore, id: &str) -> Result<u32, String> {
    check_writable(store)?;
    let _commit = store.commit_lock.lock();
    let (removed, next) = {
        let items = store.items.lock();
        let mut next = items.clone();
        let tree = TodoIndex::new(&next);
        if tree.find(id).is_none() {
            return Err(ERR_MISSING_ID.to_string());
        }
        let mut removed_ids: HashSet<String> = HashSet::new();
        removed_ids.insert(id.to_string());
        removed_ids.extend(tree.descendant_ids(id));
        drop(tree);
        let before = next.len();
        next.retain(|item| !removed_ids.contains(&item.id));
        let removed = (before - next.len()) as u32;
        (removed, next)
    };
    commit(store, next)?;
    Ok(removed)
}
