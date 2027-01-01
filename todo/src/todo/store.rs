use super::*;

pub(super) fn load(file: PathBuf) -> TodoStore {
    let (items, read_only, load_error, quarantined_to) =
        match fs::read_to_string(&file) {
            Ok(text) => match serde_json::from_str::<TodoFileIn>(&text) {
                Ok(mut parsed) if version_supported(parsed.version) => {
                    repair_loaded_items(&mut parsed.items);
                    // Dangling parents make every later write fail limit
                    // validation; promote them to top-level rows on load so a
                    // hand-edited or legacy file stays writable.
                    promote_orphans(&mut parsed.items);
                    (parsed.items, false, None, None)
                }
                Ok(parsed) => {
                    let message = format!(
                        "todos.json 版本 {} 不受支持（本程序支持 1–{}）",
                        parsed.version,
                        TODO_SCHEMA_VERSION
                    );
                    crate::twarn!(
                        "todo",
                        "{}（原路径 {}），已跳过读取且暂停写入",
                        message,
                        file.display()
                    );
                    (Vec::new(), true, Some(message), None)
                }
                Err(error) => match quarantine(&file) {
                    Some(bad) => {
                        let message = format!(
                            "待办文件内容无法解析（{}），损坏内容已改名保留",
                            error
                        );
                        crate::twarn!(
                            "todo",
                            "todos.json 解析失败（{}），原路径 {} 已隔离到 {}",
                            error,
                            file.display(),
                            bad.display()
                        );
                        (
                            Vec::new(),
                            false,
                            Some(message),
                            Some(bad.display().to_string()),
                        )
                    }
                    None => {
                        let message =
                            "待办文件内容无法解析，且原文件无法改名保留，已暂停写入"
                                .to_string();
                        crate::twarn!(
                            "todo",
                            "todos.json 解析失败（{}），原路径 {} 无法改名保留，已暂停写入",
                            error,
                            file.display()
                        );
                        (Vec::new(), true, Some(message), None)
                    }
                },
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                (Vec::new(), false, None, None)
            }
            Err(error) => {
                let message = format!(
                    "待办文件无法读取（{}），已暂停写入以保护原文件",
                    error
                );
                crate::twarn!(
                    "todo",
                    "todos.json 无法读取（{}），原路径 {}，已跳过读取且暂停写入",
                    error,
                    file.display()
                );
                (Vec::new(), true, Some(message), None)
            }
        };
    let (changed, _) = watch::channel(0u64);
    TodoStore {
        file,
        items: Mutex::new(items),
        commit_lock: Mutex::new(()),
        seq: AtomicU64::new(0),
        changed,
        read_only: AtomicBool::new(read_only),
        load_error: Mutex::new(load_error),
        quarantined_to: Mutex::new(quarantined_to),
    }
}

pub(super) fn health(store: &TodoStore) -> StoreHealth {
    StoreHealth {
        path: store.file.display().to_string(),
        read_only: store.read_only.load(std::sync::atomic::Ordering::Relaxed),
        load_error: store.load_error.lock().clone(),
        quarantined_to: store.quarantined_to.lock().clone(),
    }
}

pub(super) fn clear_load_failure(store: &TodoStore) {
    store.read_only
        .store(false, std::sync::atomic::Ordering::Relaxed);
    *store.load_error.lock() = None;
    *store.quarantined_to.lock() = None;
}

pub(super) fn check_writable(store: &TodoStore) -> Result<(), String> {
    if store.read_only.load(std::sync::atomic::Ordering::Relaxed) {
        Err(ERR_READ_ONLY.to_string())
    } else {
        Ok(())
    }
}

pub(super) fn check_import(_store: &TodoStore, text: &str) -> Result<(), String> {
    if text.trim().is_empty() {
        return Err("待办文件版本不支持".to_string());
    }
    Ok(())
}

pub(super) fn subscribe(store: &TodoStore) -> watch::Receiver<u64> {
    store.changed.subscribe()
}

/// Persist `next` outside the items mutex and then install it in memory.
/// Callers must hold `commit_lock` (and must not hold the items guard), which
/// keeps build/persist/install order identical to commit order without making
/// readers wait for JSON serialization or disk I/O. A failed write leaves the
/// live list and subscribers untouched.
pub(super) fn commit(store: &TodoStore, next: Vec<TodoItem>) -> Result<(), String> {
    persist(store, &next)?;
    *store.items.lock() = next;
    store.changed.send_modify(|revision| *revision += 1);
    Ok(())
}

pub(super) fn persist(store: &TodoStore, items: &[TodoItem]) -> Result<(), String> {
    if let Some(parent) = store.file.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = TodoFileOut { version: TODO_SCHEMA_VERSION, items }.to_compact_json()?;
    let tmp = sibling(&store.file, ".tmp");
    fs::write(&tmp, text).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &store.file).map_err(|e| e.to_string())?;
    Ok(())
}

/// Write the exact current file bytes as the import recovery snapshot, or
/// serialize the in-memory list when the file does not exist yet. Callers
/// must hold `commit_lock`; the items mutex is only taken briefly to clone a
/// missing-file fallback, never across JSON serialization or disk I/O.
pub(super) fn write_snapshot(store: &TodoStore) -> Result<(), String> {
    let text = match fs::read(&store.file) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let items = store.items.lock().clone();
            TodoFileOut { version: TODO_SCHEMA_VERSION, items: &items }.to_json()?.into_bytes()
        }
        Err(e) => return Err(e.to_string()),
    };
    if let Some(parent) = store.file.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = sibling(&store.file, ".import-snapshot.tmp");
    fs::write(&tmp, text).map_err(|e| e.to_string())?;
    fs::rename(&tmp, sibling(&store.file, ".import-snapshot"))
        .map_err(|e| e.to_string())?;
    Ok(())
}


/// Re-read `todos.json` after an external atomic restore (complete archive or
/// restore point). A failed parse leaves the live list untouched.
pub(super) fn reload_from_disk(store: &TodoStore) -> Result<(), String> {
    let text = match fs::read_to_string(&store.file) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.to_string()),
    };
    let mut parsed: TodoFileIn =
        serde_json::from_str(&text).map_err(|_| "待办文件格式不正确".to_string())?;
    if !version_supported(parsed.version) {
        return Err("待办文件版本不支持".to_string());
    }
    repair_loaded_items(&mut parsed.items);
    promote_orphans(&mut parsed.items);
    let _commit = store.commit_lock.lock();
    *store.items.lock() = parsed.items;
    clear_load_failure(store);
    store.changed.send_modify(|revision| *revision += 1);
    Ok(())
}
