use super::*;

pub(super) fn export_json(store: &TodoStore) -> Result<String, String> {
    let mut items = store.items.lock().clone();
    sort_items(&mut items);
    TodoFileOut { version: TODO_SCHEMA_VERSION, items: &items }.to_json()
}

pub(super) fn import_json(store: &TodoStore, text: &str) -> Result<usize, String> {
    check_import(store, text)?;
    let mut items = validated_items(text)?;
    sort_items(&mut items);
    let count = items.len();
    let mut current = store.items.lock();
    commit(store, &mut current, items)?;
    Ok(count)
}

pub(super) fn preview_import_json(_store: &TodoStore, text: &str) -> Result<TodoImportPreview, String> {
    let (version, items) = validated_items_with_version(text)?;
    let top_level = items.iter().filter(|item| !item.is_child()).count();
    let total = items.len();
    Ok(TodoImportPreview {
        version,
        top_level,
        children: total - top_level,
        total,
    })
}

pub(super) fn import_json_with_snapshot(store: &TodoStore, text: &str) -> Result<usize, String> {
    check_import(store, text)?;
    let mut items = validated_items(text)?;
    sort_items(&mut items);
    let count = items.len();
    let mut current = store.items.lock();
    write_snapshot_locked(store, &current)?;
    commit(store, &mut current, items)?;
    clear_load_failure(store);
    Ok(count)
}

pub(super) fn restore_todos_snapshot(store: &TodoStore) -> Result<usize, String> {
    let snapshot = sibling(&store.file, ".import-snapshot");
    let text = fs::read_to_string(&snapshot)
        .map_err(|_| "没有可恢复的待办导入快照".to_string())?;
    check_import(store, &text)?;
    let mut items = validated_items(&text)?;
    sort_items(&mut items);
    let count = items.len();
    let mut current = store.items.lock();
    if store.read_only.load(std::sync::atomic::Ordering::Relaxed) {
        let backup = backup_unreadable_file(&store.file)?;
        if let Err(error) = commit(store, &mut current, items) {
            if let Some(backup) = backup {
                let _ = fs::remove_file(&store.file);
                let _ = fs::rename(&backup, &store.file);
            }
            return Err(error);
        }
        clear_load_failure(store);
        Ok(count)
    } else {
        commit(store, &mut current, items)?;
        clear_load_failure(store);
        Ok(count)
    }
}
