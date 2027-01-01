use crate::state::DesktopState;
use crate::ui_events::UiEvents;
use serde_json::Value;

#[tauri::command]
pub(crate) async fn get_network_report(
    state: tauri::State<'_, DesktopState>,
    start: String,
    end: String,
) -> Result<Value, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.network_report(&start, &end))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn set_network_selection(
    state: tauri::State<'_, DesktopState>,
    mode: String,
    adapter: Option<String>,
) -> Result<Value, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.set_network_selection(&mode, adapter))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn set_network_budget(
    state: tauri::State<'_, DesktopState>,
    enabled: bool,
    limit_bytes: u64,
    cycle_start_day: u8,
    basis: String,
    forecast_mode: String,
) -> Result<Value, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        rt.set_network_budget(
            enabled,
            limit_bytes,
            cycle_start_day,
            &basis,
            &forecast_mode,
        )
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn reset_network_budget_alerts(
    state: tauri::State<'_, DesktopState>,
) -> Result<Value, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.reset_network_budget_alerts())
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn set_network_live(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, DesktopState>,
    ui: tauri::State<'_, UiEvents>,
    enabled: bool,
) -> Result<(), String> {
    ui.set_network_live(&window, state.0.clone(), enabled);
    Ok(())
}
#[tauri::command]
pub(crate) async fn preview_traffic_monitor_import(
    state: tauri::State<'_, DesktopState>,
    text: String,
) -> Result<Value, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.preview_traffic_monitor_import(&text))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn import_traffic_monitor_history(
    state: tauri::State<'_, DesktopState>,
    text: String,
) -> Result<Value, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.import_traffic_monitor_history(&text))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn export_network_traffic(
    state: tauri::State<'_, DesktopState>,
    format: String,
) -> Result<String, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.export_network_traffic(&format))
        .await
        .map_err(|e| e.to_string())?
}
