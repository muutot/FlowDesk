use flowdesk::todo::{
    TodoDoneResult, TodoImportPreview, TodoInput, TodoItem, TodoPatch, TodoStore, TodoSummary,
};
use std::sync::Arc;

// ---- To-do list ------------------------------------------------------------
// Commands that clone, sort, parse, serialize or rewrite the list run on the
// blocking pool instead of stalling the UI/event-loop thread. The read-only
// commands await the same snapshots as the old inline `state.list_active()`,
// `state.list_completed()`, `state.list_archived()`, `state.summary()` and
// `state.subtrees_by_ids(&ids)` calls, through spawn_blocking instead of
// cloning on the command thread.
/// Upper bound on a todo import payload before it reaches the JSON parser.
/// Imports are parsed, validated and cloned entirely in memory, so absurd
/// payloads are rejected up front.
const MAX_TODO_IMPORT_BYTES: usize = 32 * 1024 * 1024;

fn check_todo_import_size(text: &str) -> Result<(), String> {
    if text.len() > MAX_TODO_IMPORT_BYTES {
        return Err(format!(
            "待办导入文件过大（最多 {} MB）",
            MAX_TODO_IMPORT_BYTES / (1024 * 1024)
        ));
    }
    Ok(())
}

/// Normal views only ever receive open rows; completed and archived rows are
/// loaded on demand through `list_completed_todos` / `list_archived_todos`.
#[tauri::command]
pub(crate) async fn list_todos(
    state: tauri::State<'_, Arc<TodoStore>>,
) -> Result<Vec<TodoItem>, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.list_active())
        .await
        .map_err(|e| e.to_string())
}
#[tauri::command]
pub(crate) async fn list_completed_todos(
    state: tauri::State<'_, Arc<TodoStore>>,
) -> Result<Vec<TodoItem>, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.list_completed())
        .await
        .map_err(|e| e.to_string())
}
#[tauri::command]
pub(crate) async fn list_archived_todos(
    state: tauri::State<'_, Arc<TodoStore>>,
) -> Result<Vec<TodoItem>, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.list_archived())
        .await
        .map_err(|e| e.to_string())
}
/// Non-archived rows with a planned calendar day (active and completed), used
/// by 「我的今天」, 「昨日待整理」 and the calendar's planned-day overlays.
#[tauri::command]
pub(crate) async fn list_planned_todos(
    state: tauri::State<'_, Arc<TodoStore>>,
) -> Result<Vec<TodoItem>, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.list_planned())
        .await
        .map_err(|e| e.to_string())
}
#[tauri::command]
pub(crate) async fn archive_completed_todos(state: tauri::State<'_, Arc<TodoStore>>) -> Result<u32, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.archive_completed())
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn set_todo_archived(
    state: tauri::State<'_, Arc<TodoStore>>,
    id: String,
    archived: bool,
) -> Result<TodoItem, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.set_archived(&id, archived))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn get_todo_summary(
    state: tauri::State<'_, Arc<TodoStore>>,
) -> Result<TodoSummary, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.summary())
        .await
        .map_err(|e| e.to_string())
}
#[tauri::command]
pub(crate) async fn get_todo_subtrees(
    state: tauri::State<'_, Arc<TodoStore>>,
    ids: Vec<String>,
) -> Result<Vec<TodoItem>, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.subtrees_by_ids(&ids))
        .await
        .map_err(|e| e.to_string())
}
#[tauri::command]
pub(crate) async fn create_todo(
    state: tauri::State<'_, Arc<TodoStore>>,
    input: TodoInput,
) -> Result<TodoItem, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.create(input))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn update_todo(
    state: tauri::State<'_, Arc<TodoStore>>,
    id: String,
    patch: TodoPatch,
) -> Result<TodoItem, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.update(&id, patch))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn set_todo_done(
    state: tauri::State<'_, Arc<TodoStore>>,
    id: String,
    done: bool,
) -> Result<TodoDoneResult, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.set_done(&id, done))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn delete_todo(state: tauri::State<'_, Arc<TodoStore>>, id: String) -> Result<u32, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.delete(&id))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn clear_done_todos(
    state: tauri::State<'_, Arc<TodoStore>>,
    desktop: tauri::State<'_, crate::state::DesktopState>,
) -> Result<u32, String> {
    let store = state.inner().clone();
    let rt = desktop.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        rt.create_restore_point("todo-clear-done")?;
        store.clear_done()
    })
    .await
    .map_err(|e| e.to_string())?
}
/// Clear completed (not archived) todos after writing the same recovery
/// snapshot used before imports. A snapshot failure aborts the clear in core.
#[tauri::command]
pub(crate) async fn clear_done_todos_with_snapshot(
    state: tauri::State<'_, Arc<TodoStore>>,
    desktop: tauri::State<'_, crate::state::DesktopState>,
) -> Result<u32, String> {
    let store = state.inner().clone();
    let rt = desktop.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        rt.create_restore_point("todo-clear-done")?;
        store.clear_done_with_snapshot()
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn clear_archived_todos(
    state: tauri::State<'_, Arc<TodoStore>>,
    desktop: tauri::State<'_, crate::state::DesktopState>,
) -> Result<u32, String> {
    let store = state.inner().clone();
    let rt = desktop.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        rt.create_restore_point("todo-clear-archived")?;
        store.clear_archived()
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn clear_archived_todos_with_snapshot(
    state: tauri::State<'_, Arc<TodoStore>>,
    desktop: tauri::State<'_, crate::state::DesktopState>,
) -> Result<u32, String> {
    let store = state.inner().clone();
    let rt = desktop.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        rt.create_restore_point("todo-clear-archived")?;
        store.clear_archived_with_snapshot()
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn reorder_todo_children(
    state: tauri::State<'_, Arc<TodoStore>>,
    parent_id: String,
    ordered_ids: Vec<String>,
) -> Result<Vec<TodoItem>, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.reorder_children(&parent_id, &ordered_ids))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn reorder_todo_roots(
    state: tauri::State<'_, Arc<TodoStore>>,
    ordered_ids: Vec<String>,
) -> Result<Vec<TodoItem>, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.reorder_roots(&ordered_ids))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn export_todos(state: tauri::State<'_, Arc<TodoStore>>) -> Result<String, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.export_json())
        .await
        .map_err(|e| e.to_string())?
}
/// Count what a todo import would replace. Read-only: the live list and its
/// snapshot are untouched until the user confirms the import.
#[tauri::command]
pub(crate) async fn preview_todo_import(
    state: tauri::State<'_, Arc<TodoStore>>,
    text: String,
) -> Result<TodoImportPreview, String> {
    check_todo_import_size(&text)?;
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.preview_import_json(&text))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn import_todos(
    state: tauri::State<'_, Arc<TodoStore>>,
    desktop: tauri::State<'_, crate::state::DesktopState>,
    text: String,
) -> Result<usize, String> {
    check_todo_import_size(&text)?;
    let store = state.inner().clone();
    let rt = desktop.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        rt.create_restore_point("todo-import")?;
        store.import_json_with_snapshot(&text)
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn restore_todos_snapshot(
    state: tauri::State<'_, Arc<TodoStore>>,
    desktop: tauri::State<'_, crate::state::DesktopState>,
) -> Result<usize, String> {
    let store = state.inner().clone();
    let rt = desktop.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        rt.create_restore_point("todo-restore-snapshot")?;
        store.restore_todos_snapshot()
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn add_todo_progress(
    state: tauri::State<'_, Arc<TodoStore>>,
    id: String,
    text: String,
) -> Result<TodoItem, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.add_progress(&id, &text))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn update_todo_progress(
    state: tauri::State<'_, Arc<TodoStore>>,
    id: String,
    index: usize,
    text: String,
) -> Result<TodoItem, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.update_progress(&id, index, &text))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn delete_todo_progress(
    state: tauri::State<'_, Arc<TodoStore>>,
    id: String,
    index: usize,
) -> Result<TodoItem, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.delete_progress(&id, index))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn todo_import_size_guard_accepts_limit_and_rejects_oversize() {
        assert!(check_todo_import_size("[]").is_ok());
        let at_limit = "a".repeat(MAX_TODO_IMPORT_BYTES);
        assert!(check_todo_import_size(&at_limit).is_ok());
        drop(at_limit);
        let too_big = "a".repeat(MAX_TODO_IMPORT_BYTES + 1);
        let error = check_todo_import_size(&too_big).unwrap_err();
        assert!(error.contains("过大"));
    }

    #[test]
    fn heavy_todo_and_meeting_commands_use_blocking_pool() {
        let source = [
            include_str!("todos.rs"),
            include_str!("meetings.rs"),
        ]
        .join("\n");
        for name in [
            "list_todos",
            "list_completed_todos",
            "list_archived_todos",
            "list_planned_todos",
            "get_todo_summary",
            "get_todo_subtrees",
            "archive_completed_todos",
            "set_todo_archived",
            "create_todo",
            "update_todo",
            "set_todo_done",
            "delete_todo",
            "clear_done_todos",
            "clear_done_todos_with_snapshot",
            "clear_archived_todos",
            "clear_archived_todos_with_snapshot",
            "reorder_todo_children",
            "reorder_todo_roots",
            "export_todos",
            "preview_todo_import",
            "import_todos",
            "restore_todos_snapshot",
            "create_meeting",
            "update_meeting",
            "delete_meeting",
            "add_todo_progress",
            "update_todo_progress",
            "delete_todo_progress",
        ] {
            let signature = format!("async fn {name}(");
            let start = source
                .find(&signature)
                .unwrap_or_else(|| panic!("{name} must be an async command"));
            let body = &source[start..];
            let end = body.find("\n}\n").unwrap_or(body.len());
            let body = &body[..end];
            assert!(
                body.contains("spawn_blocking"),
                "{name} must run through spawn_blocking"
            );
            assert!(body.contains(".await"), "{name} must await its blocking task");
        }
        for name in ["preview_todo_import", "import_todos"] {
            let signature = format!("async fn {name}(");
            let start = source.find(&signature).unwrap();
            let end = source[start..].find("\n}\n").unwrap();
            assert!(
                source[start..start + end].contains("check_todo_import_size"),
                "{name} must reject oversize imports before parsing"
            );
        }
    }
}
