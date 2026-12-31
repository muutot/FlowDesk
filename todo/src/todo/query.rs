use super::*;

pub(super) fn list(store: &TodoStore) -> Vec<TodoItem> {
    let mut items = store.items.lock().clone();
    sort_items(&mut items);
    items
}

pub(super) fn list_active(store: &TodoStore) -> Vec<TodoItem> {
    let mut items: Vec<TodoItem> = store
        .items
        .lock()
        .iter()
        .filter(|item| !item.done && !item.archived)
        .cloned()
        .collect();
    sort_items(&mut items);
    items
}

pub(super) fn list_completed(store: &TodoStore) -> Vec<TodoItem> {
    let mut items: Vec<TodoItem> = store
        .items
        .lock()
        .iter()
        .filter(|item| item.done && !item.archived)
        .cloned()
        .collect();
    sort_items(&mut items);
    items
}

pub(super) fn list_archived(store: &TodoStore) -> Vec<TodoItem> {
    let mut items: Vec<TodoItem> = store
        .items
        .lock()
        .iter()
        .filter(|item| item.archived)
        .cloned()
        .collect();
    sort_items(&mut items);
    items
}

/// Non-archived rows carrying a planned day, active and completed alike, so
/// the workbench and calendar can show 「我的今天」, 「昨日待整理」 and past-day
/// plans without fetching the completed or archive lists. Sort the full list
/// before filtering: a planned child whose parent is unplanned would otherwise
/// lose its parent link and manual sibling order in `sort_items`.
pub(super) fn list_planned(store: &TodoStore) -> Vec<TodoItem> {
    let items = store.items.lock();
    let index = TodoIndex::new(&items);
    let mut selected: HashSet<usize> = HashSet::new();
    for (row, item) in items.iter().enumerate() {
        if item.archived || item.planned_date.is_none() {
            continue;
        }
        selected.insert(row);
        let mut seen: HashSet<usize> = HashSet::new();
        let mut current = item.parent_id.as_deref();
        while let Some(parent_id) = current {
            let Some(parent_row) = index.find(parent_id) else {
                break;
            };
            if !seen.insert(parent_row) {
                break;
            }
            selected.insert(parent_row);
            current = items[parent_row].parent_id.as_deref();
        }
    }
    let mut out: Vec<TodoItem> = selected
        .into_iter()
        .map(|row| items[row].clone())
        .collect();
    sort_items(&mut out);
    out.retain(|item| !item.archived && item.planned_date.is_some());
    out
}

pub(super) fn summary(store: &TodoStore) -> TodoSummary {
    let items = store.items.lock();
    let today = Local::now().format("%Y-%m-%d").to_string();
    let mut active = 0usize;
    let mut completed = 0usize;
    let mut archived = 0usize;
    let mut done_today = 0usize;
    let mut top_level = 0usize;
    let mut children: BTreeMap<String, TodoChildStat> = BTreeMap::new();
    for item in items.iter() {
        if item.archived {
            archived += 1;
        } else {
            if item.parent_id.is_none() {
                top_level += 1;
            }
            if item.done {
                completed += 1;
            } else {
                active += 1;
            }
        }
        if item.done
            && item
                .done_at
                .as_deref()
                .is_some_and(|at| at.starts_with(&today))
        {
            done_today += 1;
        }
        if let Some(parent_id) = item.parent_id.as_ref() {
            let stat = children
                .entry(parent_id.clone())
                .or_insert(TodoChildStat { total: 0, done: 0 });
            stat.total += 1;
            if item.done {
                stat.done += 1;
            }
        }
    }
    TodoSummary {
        active,
        completed,
        archived,
        done_today,
        top_level,
        children,
    }
}

pub(super) fn subtrees_by_ids(store: &TodoStore, ids: &[String]) -> Vec<TodoItem> {
    let items = store.items.lock();
    let index = TodoIndex::new(&items);
    let mut wanted: HashSet<usize> = HashSet::new();
    let mut frontier: Vec<usize> = Vec::new();
    for id in ids {
        let Some(start) = index.find(id) else {
            continue;
        };
        if wanted.insert(start) {
            frontier.push(start);
        }
        let mut seen: HashSet<usize> = HashSet::new();
        let mut current = start;
        while let Some(parent_id) = items[current].parent_id.as_deref() {
            let Some(parent_row) = index.find(parent_id) else {
                break;
            };
            if !seen.insert(parent_row) {
                break;
            }
            if wanted.insert(parent_row) {
                frontier.push(parent_row);
            }
            current = parent_row;
        }
    }
    // Grow the wanted set through direct children instead of rescanning every
    // row once per depth level.
    let mut cursor = 0;
    while cursor < frontier.len() {
        let row = frontier[cursor];
        cursor += 1;
        for &child in index.children_of(&items[row].id) {
            if wanted.insert(child) {
                frontier.push(child);
            }
        }
    }
    let mut out: Vec<TodoItem> = items
        .iter()
        .enumerate()
        .filter(|(row, _)| wanted.contains(row))
        .map(|(_, item)| item.clone())
        .collect();
    sort_items(&mut out);
    out
}
