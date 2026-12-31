use super::*;

/// Flip one item's completion flag. Re-applying the same value is a no-op so a
/// double click cannot move an already-finished row to the top of its group.
/// Reopening an archived row clears its archived flag so it returns to the
/// active list; completing an unarchived row leaves it in the completed view.
pub(super) fn apply_done(items: &mut [TodoItem], index: usize, done: bool, now: &str) {
    let item = &mut items[index];
    if item.done != done {
        item.done = done;
        item.done_at = if done { Some(now.to_string()) } else { None };
        if !done {
            item.archived = false;
        }
        // A finished root leaves the manual top-level order, so reopening it
        // falls back to the view order instead of an old slot that a later
        // root drag may already have reused.
        if done && item.parent_id.is_none() {
            item.sort_order = None;
        }
    }
}

pub(super) fn set_done(store: &TodoStore, id: &str, done: bool) -> Result<TodoDoneResult, String> {
    check_writable(store)?;
    let _commit = store.commit_lock.lock();
    let (next, item, cascaded) = {
        let items = store.items.lock();
        let mut next = items.clone();
        let now = Local::now().to_rfc3339();
        let mut cascaded: Vec<TodoItem> = Vec::new();

        let tree = TodoIndex::new(&items);
        let target_index = tree.find(id).ok_or_else(|| ERR_MISSING_ID.to_string())?;
        let target = next[target_index].clone();

        apply_done(&mut next, target_index, done, &now);

        // A toggle carries the whole subtree along, however deep it goes.
        for descendant_id in tree.descendant_ids(id) {
            let Some(descendant_index) = tree.find(&descendant_id) else {
                continue;
            };
            let before = next[descendant_index].clone();
            apply_done(&mut next, descendant_index, done, &now);
            if before != next[descendant_index] {
                cascaded.push(next[descendant_index].clone());
            }
        }

        // Walk up the chain: finishing the last open child finishes its parent,
        // and reopening something reopens every finished ancestor. A parent with
        // `manual_complete` is never finished this way — it stays open (and so
        // do its ancestors) until the user toggles it itself. A cycle in a
        // hand-edited file stops as soon as an id repeats.
        let mut ancestor = target.parent_id.clone();
        let mut seen: HashSet<String> = HashSet::new();
        seen.insert(id.to_string());
        while let Some(parent_id) = ancestor {
            if !seen.insert(parent_id.clone()) {
                break;
            }
            let Some(parent_index) = tree.find(&parent_id) else {
                break;
            };
            let parent_manual = next[parent_index].manual_complete;
            let parent_done = next[parent_index].done;
            let parent_parent = next[parent_index].parent_id.clone();
            if done {
                if parent_manual {
                    break;
                }
                let all_children_done = tree
                    .children_of(&parent_id)
                    .iter()
                    .all(|&child| next[child].done);
                if !all_children_done || parent_done {
                    break;
                }
                apply_done(&mut next, parent_index, true, &now);
                cascaded.push(next[parent_index].clone());
            } else {
                if !parent_done {
                    break;
                }
                apply_done(&mut next, parent_index, false, &now);
                cascaded.push(next[parent_index].clone());
            }
            ancestor = parent_parent;
        }

        let item = next
            .get(target_index)
            .cloned()
            .ok_or_else(|| ERR_MISSING_ID.to_string())?;
        drop(tree);
        // Recurrence completes the current cycle and schedules the next one for
        // every top-level root that actually transitioned false -> true in
        // this call, including a parent auto-completed by its last child (a
        // manual-complete parent starts the next cycle only when clicked).
        // Re-applying the same completion does not open a new cycle.
        let completed_roots: Vec<TodoItem> = if done {
            let was_done: HashMap<&str, bool> = items
                .iter()
                .filter(|item| item.parent_id.is_none())
                .map(|item| (item.id.as_str(), item.done))
                .collect();
            next.iter()
                .filter(|item| {
                    item.parent_id.is_none()
                        && item.done
                        && was_done.get(item.id.as_str()).copied() == Some(false)
                })
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        let mut generated_occurrence = false;
        for root in completed_roots {
            let (Some(rule), Some(date)) = (root.repeat_rule.as_deref(), root.due_date.as_deref()) else {
                continue;
            };
            let anchor_day = if rule == "monthly" {
                root.recurrence_anchor_day.or_else(|| {
                    NaiveDate::parse_from_str(date, "%Y-%m-%d")
                        .ok()
                        .map(|d| d.day())
                })
            } else {
                None
            };
            let Some(next_date) = next_occurrence(date, rule, anchor_day) else {
                continue;
            };
            let seq = store.seq.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            let mut occurrence = root.clone();
            occurrence.id = format!("t{}-{}", Local::now().timestamp_millis(), seq);
            occurrence.done = false;
            occurrence.archived = false;
            occurrence.done_at = None;
            occurrence.created_at = Local::now().to_rfc3339();
            occurrence.due_date = Some(next_date);
            occurrence.recurrence_anchor_day = anchor_day;
            // The finished occurrence keeps its planned day so that day's plan
            // still shows it; the next cycle starts unplanned until the user
            // adds it to a day.
            occurrence.planned_date = None;
            occurrence.progress = Vec::new();
            next.push(occurrence);
            generated_occurrence = true;
        }
        if generated_occurrence {
            check_limits(&next)?;
        }
        sort_items(&mut next);
        (next, item, cascaded)
    };
    commit(store, next)?;
    Ok(TodoDoneResult { item, cascaded })
}
