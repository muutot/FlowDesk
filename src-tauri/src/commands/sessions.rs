use crate::state::DesktopState;
use flowdesk::sessions::{
    ManualTaskSessionInput, StartTaskSessionInput, TaskSession, TaskSessionSettings,
    UpdateTaskSessionInput,
};

// Task session commands reuse the existing minute activity data inside
// Runtime; they stay thin and never create windows or timers in Rust.

#[tauri::command]
pub(crate) async fn list_task_sessions(
    state: tauri::State<'_, DesktopState>,
    todo_id: Option<String>,
) -> Result<Vec<TaskSession>, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.list_task_sessions(todo_id.as_deref()))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub(crate) async fn start_task_session(
    state: tauri::State<'_, DesktopState>,
    input: StartTaskSessionInput,
) -> Result<TaskSession, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.start_task_session(&input))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub(crate) async fn pause_task_session(
    state: tauri::State<'_, DesktopState>,
    id: String,
) -> Result<TaskSession, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.pause_task_session(&id))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub(crate) async fn resume_task_session(
    state: tauri::State<'_, DesktopState>,
    id: String,
) -> Result<TaskSession, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.resume_task_session(&id))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub(crate) async fn stop_task_session(
    state: tauri::State<'_, DesktopState>,
    id: String,
) -> Result<TaskSession, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.stop_task_session(&id))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub(crate) async fn resolve_recovered_task_session(
    state: tauri::State<'_, DesktopState>,
    id: String,
    action: String,
    end_at_ms: Option<i64>,
) -> Result<TaskSession, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        rt.resolve_recovered_task_session(&id, &action, end_at_ms)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub(crate) async fn add_manual_task_session(
    state: tauri::State<'_, DesktopState>,
    input: ManualTaskSessionInput,
) -> Result<TaskSession, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.add_manual_task_session(&input))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub(crate) async fn update_task_session(
    state: tauri::State<'_, DesktopState>,
    id: String,
    patch: UpdateTaskSessionInput,
) -> Result<TaskSession, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.update_task_session(&id, &patch))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub(crate) async fn resolve_task_session_idle(
    state: tauri::State<'_, DesktopState>,
    session_id: String,
    segment_id: String,
    resolution: String,
) -> Result<TaskSession, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        rt.resolve_task_session_idle(&session_id, &segment_id, &resolution)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub(crate) async fn delete_task_session(
    state: tauri::State<'_, DesktopState>,
    id: String,
) -> Result<(), String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.delete_task_session(&id))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub(crate) async fn get_task_session_settings(
    state: tauri::State<'_, DesktopState>,
) -> Result<TaskSessionSettings, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.task_session_settings())
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub(crate) async fn set_task_session_settings(
    state: tauri::State<'_, DesktopState>,
    idle_threshold_seconds: u32,
) -> Result<TaskSessionSettings, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        rt.set_task_session_settings(idle_threshold_seconds)
    })
    .await
    .map_err(|error| error.to_string())?
}
