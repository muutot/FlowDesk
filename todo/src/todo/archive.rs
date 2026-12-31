use super::*;

pub(super) fn archive_completed(store: &TodoStore) -> Result<u32, String> {
    check_writable(store)?;
    let _commit = store.commit_lock.lock();
    let (count, next) = {
        let items = store.items.lock();
        let mut next = items.clone();
        let mut count = 0u32;
        for item in next.iter_mut() {
            if item.done && !item.archived {
                item.archived = true;
                count += 1;
            }
        }
        (count, next)
    };
    if count == 0 {
        return Ok(0);
    }
    commit(store, next)?;
    Ok(count)
}

pub(super) fn set_archived(store: &TodoStore, id: &str, archived: bool) -> Result<TodoItem, String> {
    check_writable(store)?;
    let _commit = store.commit_lock.lock();
    let (next, updated) = {
        let items = store.items.lock();
        let mut next = items.clone();
        let index = next
            .iter()
            .position(|item| item.id == id)
            .ok_or_else(|| ERR_MISSING_ID.to_string())?;
        if archived && !next[index].done {
            return Err(ERR_NOT_DONE.to_string());
        }
        if next[index].archived == archived {
            return Ok(next[index].clone());
        }
        next[index].archived = archived;
        let updated = next[index].clone();
        (next, updated)
    };
    commit(store, next)?;
    Ok(updated)
}

pub(super) fn clear_done(store: &TodoStore) -> Result<u32, String> {
    check_writable(store)?;
    let _commit = store.commit_lock.lock();
    let (count, next) = {
        let items = store.items.lock();
        retain_unarchived_done(&items)
    };
    if count == 0 {
        return Ok(0);
    }
    commit(store, next)?;
    Ok(count)
}

pub(super) fn clear_done_with_snapshot(store: &TodoStore) -> Result<u32, String> {
    check_writable(store)?;
    let _commit = store.commit_lock.lock();
    let (count, next) = {
        let items = store.items.lock();
        retain_unarchived_done(&items)
    };
    if count == 0 {
        return Ok(0);
    }
    write_snapshot(store)?;
    commit(store, next)?;
    Ok(count)
}

pub(super) fn clear_archived(store: &TodoStore) -> Result<u32, String> {
    check_writable(store)?;
    let _commit = store.commit_lock.lock();
    let (count, next) = {
        let items = store.items.lock();
        retain_unarchived(&items)
    };
    if count == 0 {
        return Ok(0);
    }
    commit(store, next)?;
    Ok(count)
}

pub(super) fn clear_archived_with_snapshot(store: &TodoStore) -> Result<u32, String> {
    check_writable(store)?;
    let _commit = store.commit_lock.lock();
    let (count, next) = {
        let items = store.items.lock();
        retain_unarchived(&items)
    };
    if count == 0 {
        return Ok(0);
    }
    write_snapshot(store)?;
    commit(store, next)?;
    Ok(count)
}

pub(super) fn retain_unarchived_done(items: &[TodoItem]) -> (u32, Vec<TodoItem>) {
    let mut next: Vec<TodoItem> = items
        .iter()
        .filter(|item| !(item.done && !item.archived))
        .cloned()
        .collect();
    promote_orphans(&mut next);
    ((items.len() - next.len()) as u32, next)
}

pub(super) fn retain_unarchived(items: &[TodoItem]) -> (u32, Vec<TodoItem>) {
    let mut next: Vec<TodoItem> = items.iter().filter(|item| !item.archived).cloned().collect();
    promote_orphans(&mut next);
    ((items.len() - next.len()) as u32, next)
}
