use crate::state::DesktopState;
use serde_json::Value;

// ---- User-defined foreground app categories --------------------------------
#[tauri::command]
pub(crate) async fn list_categories(state: tauri::State<'_, DesktopState>) -> Result<Value, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.list_categories())
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn create_category(
    state: tauri::State<'_, DesktopState>,
    input: flowdesk::categories::CategoryInput,
) -> Result<Value, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.create_category(input))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn update_category(
    state: tauri::State<'_, DesktopState>,
    id: String,
    patch: flowdesk::categories::CategoryPatch,
) -> Result<(), String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.update_category(&id, patch))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn delete_category(state: tauri::State<'_, DesktopState>, id: String) -> Result<(), String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.delete_category(&id))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn assign_app_category(
    state: tauri::State<'_, DesktopState>,
    app: String,
    category: String,
) -> Result<(), String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.assign_app_category(&app, &category))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn unassign_app(state: tauri::State<'_, DesktopState>, app: String) -> Result<(), String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.unassign_app(&app))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn merge_app(
    state: tauri::State<'_, DesktopState>,
    from: String,
    to: String,
) -> Result<(), String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.merge_app(&from, &to))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn list_unclassified_apps(state: tauri::State<'_, DesktopState>) -> Result<Value, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.list_unclassified_apps())
        .await
        .map_err(|e| e.to_string())?
}
