use super::*;

pub(super) fn add_progress(store: &TodoStore, id: &str, text: &str) -> Result<TodoItem, String> {
    check_writable(store)?;
    let trimmed = clean_progress_text(text)?;
    let _commit = store.commit_lock.lock();
    let (next, updated) = {
        let items = store.items.lock();
        let mut next = items.clone();
        let item = next
            .iter_mut()
            .find(|item| item.id == id)
            .ok_or_else(|| ERR_MISSING_ID.to_string())?;
        if item.progress.len() >= MAX_PROGRESS_ENTRIES {
            return Err(ERR_TOO_MANY_PROGRESS.to_string());
        }
        item.progress.push(ProgressEntry {
            at: Local::now().to_rfc3339(),
            text: trimmed.to_string(),
        });
        let updated = item.clone();
        (next, updated)
    };
    commit(store, next)?;
    Ok(updated)
}

pub(super) fn update_progress(
    store: &TodoStore,
    id: &str,
    index: usize,
    text: &str,
) -> Result<TodoItem, String> {
    check_writable(store)?;
    let trimmed = clean_progress_text(text)?;
    let _commit = store.commit_lock.lock();
    let (next, updated) = {
        let items = store.items.lock();
        let mut next = items.clone();
        let item = next
            .iter_mut()
            .find(|item| item.id == id)
            .ok_or_else(|| ERR_MISSING_ID.to_string())?;
        let entry = item
            .progress
            .get_mut(index)
            .ok_or_else(|| ERR_MISSING_PROGRESS.to_string())?;
        entry.text = trimmed.to_string();
        let updated = item.clone();
        (next, updated)
    };
    commit(store, next)?;
    Ok(updated)
}

pub(super) fn delete_progress(store: &TodoStore, id: &str, index: usize) -> Result<TodoItem, String> {
    check_writable(store)?;
    let _commit = store.commit_lock.lock();
    let (next, updated) = {
        let items = store.items.lock();
        let mut next = items.clone();
        let item = next
            .iter_mut()
            .find(|item| item.id == id)
            .ok_or_else(|| ERR_MISSING_ID.to_string())?;
        if index >= item.progress.len() {
            return Err(ERR_MISSING_PROGRESS.to_string());
        }
        item.progress.remove(index);
        let updated = item.clone();
        (next, updated)
    };
    commit(store, next)?;
    Ok(updated)
}
