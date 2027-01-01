use crate::state::{DesktopState, PendingSaveError, ToastStatus};
use crate::ui_events::UiEvents;
use flowdesk::meeting::MeetingStore;
use flowdesk::runtime::ReportResponse;
use flowdesk::todo::{StoreHealth, TodoStore};
use serde_json::Value;
use std::sync::Arc;

#[tauri::command]
pub(crate) async fn set_input_feedback(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, DesktopState>,
    ui: tauri::State<'_, UiEvents>,
    enabled: bool,
) -> Result<(), String> {
    ui.set_feedback(&window, state.0.clone(), enabled);
    Ok(())
}

#[tauri::command]
pub(crate) async fn set_live_key_counts(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, DesktopState>,
    ui: tauri::State<'_, UiEvents>,
    enabled: bool,
) -> Result<(), String> {
    ui.set_counts(&window, state.0.clone(), enabled);
    Ok(())
}

#[tauri::command]
pub(crate) async fn sync_ui_events(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, DesktopState>,
    ui: tauri::State<'_, UiEvents>,
) -> Result<(), String> {
    ui.sync(&window, state.0.clone());
    Ok(())
}
#[tauri::command]
pub(crate) async fn get_report(
    state: tauri::State<'_, DesktopState>,
    start: String,
    end: String,
) -> Result<ReportResponse, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.report(&start, &end))
        .await
        .map_err(|e| e.to_string())?
        .map(|report| (*report).clone())
}
#[tauri::command]
pub(crate) async fn get_foreground_time(
    state: tauri::State<'_, DesktopState>,
    start: String,
    end: String,
) -> Result<Value, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.foreground_report(&start, &end))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn get_status(
    state: tauri::State<'_, DesktopState>,
    toast: tauri::State<'_, ToastStatus>,
) -> Result<Value, String> {
    let rt = state.0.clone();
    let capture_enabled = state.2;
    let toast_status = toast.snapshot();
    tauri::async_runtime::spawn_blocking(move || {
        let mut status = rt.status();
        status["capture_enabled"] = Value::Bool(capture_enabled);
        status["integrity"] = serde_json::to_value(flowdesk::security::current_integrity().ok())
            .unwrap_or(Value::Null);
        status["toast_registration"] = toast_status.to_value();
        status
    })
    .await
    .map_err(|e| e.to_string())
}
/// Load-time health of the todo and meeting JSON stores. Only reads atomics and
/// cached diagnostics under short locks, so it stays off the blocking pool.
#[tauri::command]
pub(crate) fn get_store_health(
    todo: tauri::State<'_, Arc<TodoStore>>,
    meetings: tauri::State<'_, Arc<MeetingStore>>,
) -> Vec<StoreHealth> {
    vec![todo.health(), meetings.health()]
}
/// Drain an exit-save failure stored while the main window did not exist.
#[tauri::command]
pub(crate) fn take_pending_save_error(state: tauri::State<'_, PendingSaveError>) -> Option<String> {
    state.take()
}
#[tauri::command]
pub(crate) async fn set_paused(state: tauri::State<'_, DesktopState>, paused: bool) -> Result<Value, String> {
    let rt = state.0.clone();
    let capture_enabled = state.2;
    tauri::async_runtime::spawn_blocking(move || {
        let mut status = rt.set_paused(paused);
        status["capture_enabled"] = Value::Bool(capture_enabled);
        status
    })
    .await
    .map_err(|e| e.to_string())
}
#[tauri::command]
pub(crate) async fn get_privacy_settings(
    state: tauri::State<'_, DesktopState>,
) -> Result<Value, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        serde_json::to_value(rt.get_privacy_settings()).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn set_ignored_apps(
    state: tauri::State<'_, DesktopState>,
    apps: Vec<String>,
) -> Result<Value, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        rt.set_ignored_apps(apps)
            .and_then(|settings| serde_json::to_value(settings).map_err(|e| e.to_string()))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn list_observed_apps(
    state: tauri::State<'_, DesktopState>,
) -> Result<Vec<String>, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.list_observed_apps())
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn flush_data(state: tauri::State<'_, DesktopState>) -> Result<(), String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.flush())
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn export_data(state: tauri::State<'_, DesktopState>) -> Result<String, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.export())
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn import_data(state: tauri::State<'_, DesktopState>, text: String) -> Result<(), String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        rt.import(&text, flowdesk::database::ImportMode::Overwrite)
    })
    .await
    .map_err(|e| e.to_string())?
}
