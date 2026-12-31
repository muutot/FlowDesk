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
    let mut items = store.items.lock().clone();
    sort_items(&mut items);
    items.retain(|item| !item.archived && item.planned_date.is_some());
    items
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
    let mut wanted: HashSet<String> = HashSet::new();
    for id in ids {
        let Some(item) = items.iter().find(|item| &item.id == id) else {
            continue;
        };
        wanted.insert(item.id.clone());
        let mut ancestor = item.parent_id.clone();
        let mut seen: HashSet<String> = HashSet::new();
        while let Some(parent_id) = ancestor {
            if !seen.insert(parent_id.clone()) {
                break;
            }
            let Some(parent) = items.iter().find(|item| item.id == parent_id) else {
                break;
            };
            wanted.insert(parent.id.clone());
            ancestor = parent.parent_id.clone();
        }
    }
    loop {
        let before = wanted.len();
        for item in items.iter() {
            if let Some(parent_id) = item.parent_id.as_ref() {
                if wanted.contains(parent_id) {
                    wanted.insert(item.id.clone());
                }
            }
        }
        if wanted.len() == before {
            break;
        }
    }
    let mut out: Vec<TodoItem> = items
        .iter()
        .filter(|item| wanted.contains(&item.id))
        .cloned()
        .collect();
    sort_items(&mut out);
    out
}
