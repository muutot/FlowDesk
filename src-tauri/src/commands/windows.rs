use crate::desktop_actions::{DesktopAction, DesktopActions};

#[tauri::command]
pub(crate) async fn open_overview_panel(state: tauri::State<'_, DesktopActions>) -> Result<(), String> {
    state.request(DesktopAction::OpenOverview).await
}
#[tauri::command]
pub(crate) async fn hide_overview_panel(state: tauri::State<'_, DesktopActions>) -> Result<(), String> {
    state.request(DesktopAction::CloseOverview).await
}
#[tauri::command]
pub(crate) async fn show_main_window(state: tauri::State<'_, DesktopActions>) -> Result<(), String> {
    state.request(DesktopAction::ShowMain).await
}
#[tauri::command]
pub(crate) async fn minimize_main_window(state: tauri::State<'_, DesktopActions>) -> Result<(), String> {
    state.request(DesktopAction::MinimizeMain).await
}
#[tauri::command]
pub(crate) async fn toggle_maximize_main_window(
    state: tauri::State<'_, DesktopActions>,
) -> Result<(), String> {
    state.request(DesktopAction::ToggleMaximizeMain).await
}
#[tauri::command]
pub(crate) async fn hide_main_window(state: tauri::State<'_, DesktopActions>) -> Result<(), String> {
    state.request(DesktopAction::HideMain).await
}
