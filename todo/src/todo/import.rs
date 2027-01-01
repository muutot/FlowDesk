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
    let _commit = store.commit_lock.lock();
    commit(store, items)?;
    Ok(count)
}

/// Validate an archive/exports payload and return both its preview and a
/// normalized current-schema JSON document. Older supported schema versions
/// are upgraded on output; newer versions are rejected without writing.
pub fn normalize_export_text(text: &str) -> Result<(TodoImportPreview, String), String> {
    let (version, mut items) = validated_items_with_version(text)?;
    sort_items(&mut items);
    let top_level = items.iter().filter(|item| !item.is_child()).count();
    let total = items.len();
    let json = TodoFileOut { version: TODO_SCHEMA_VERSION, items: &items }.to_json()?;
    Ok((
        TodoImportPreview {
            version,
            top_level,
            children: total - top_level,
            total,
        },
        json,
    ))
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
    let _commit = store.commit_lock.lock();
    write_snapshot(store)?;
    commit(store, items)?;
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
    let _commit = store.commit_lock.lock();
    if store.read_only.load(std::sync::atomic::Ordering::Relaxed) {
        let backup = backup_unreadable_file(&store.file)?;
        if let Err(error) = commit(store, items) {
            if let Some(backup) = backup {
                let _ = fs::remove_file(&store.file);
                let _ = fs::rename(&backup, &store.file);
            }
            return Err(error);
        }
        clear_load_failure(store);
        Ok(count)
    } else {
        commit(store, items)?;
        clear_load_failure(store);
        Ok(count)
    }
}
