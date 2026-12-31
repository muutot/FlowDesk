use super::*;

pub(super) fn reorder_children(store: &TodoStore, parent_id: &str, ordered_ids: &[String]) -> Result<Vec<TodoItem>, String> {
    check_writable(store)?;
    let _commit = store.commit_lock.lock();
    let (next, children) = {
        let items = store.items.lock();
        let mut next = items.clone();
        if !next.iter().any(|item| item.id == parent_id) {
            return Err(ERR_MISSING_PARENT.to_string());
        }
        let ids: HashSet<&str> =
            ordered_ids.iter().map(String::as_str).collect();
        let children: Vec<&TodoItem> = next
            .iter()
            .filter(|item| item.parent_id.as_deref() == Some(parent_id))
            .collect();
        if ids.len() != ordered_ids.len()
            || children.len() != ordered_ids.len()
            || children.iter().any(|item| !ids.contains(item.id.as_str()))
        {
            return Err(ERR_BAD_ORDER.to_string());
        }
        for (position, id) in ordered_ids.iter().enumerate() {
            if let Some(item) = next.iter_mut().find(|item| item.id == *id) {
                item.sort_order = Some(position);
            }
        }
        let mut children: Vec<TodoItem> = next
            .iter()
            .filter(|item| item.parent_id.as_deref() == Some(parent_id))
            .cloned()
            .collect();
        children.sort_by_key(|item| item.sort_order.unwrap_or(usize::MAX));
        (next, children)
    };
    commit(store, next)?;
    Ok(children)
}

pub(super) fn reorder_roots(store: &TodoStore, ordered_ids: &[String]) -> Result<Vec<TodoItem>, String> {
    check_writable(store)?;
    let _commit = store.commit_lock.lock();
    let (next, roots) = {
        let items = store.items.lock();
        let mut next = items.clone();
        {
            let ids: HashSet<&str> = ordered_ids.iter().map(String::as_str).collect();
            let active_roots: Vec<&TodoItem> = next
                .iter()
                .filter(|item| item.parent_id.is_none() && !item.done && !item.archived)
                .collect();
            if ids.len() != ordered_ids.len()
                || active_roots.len() != ordered_ids.len()
                || active_roots.iter().any(|item| !ids.contains(item.id.as_str()))
            {
                return Err(ERR_BAD_ROOT_ORDER.to_string());
            }
        }
        for (position, id) in ordered_ids.iter().enumerate() {
            if let Some(item) = next.iter_mut().find(|item| item.id == *id) {
                item.sort_order = Some(position);
            }
        }
        let mut roots: Vec<TodoItem> = next
            .iter()
            .filter(|item| item.parent_id.is_none() && !item.done && !item.archived)
            .cloned()
            .collect();
        roots.sort_by_key(|item| item.sort_order.unwrap_or(usize::MAX));
        (next, roots)
    };
    commit(store, next)?;
    Ok(roots)
}
