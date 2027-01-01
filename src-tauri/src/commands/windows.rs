use crate::desktop_actions::{DesktopAction, DesktopActions};
use crate::state::{PendingReminderOpen, ReminderOpenTarget};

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

#[tauri::command]
pub(crate) async fn hide_quick_capture(state: tauri::State<'_, DesktopActions>) -> Result<(), String> {
    state.request(DesktopAction::CloseQuickCapture).await
}

/// One-shot navigation target from a reminder's 打开 / body tap action.
/// Returns `None` when no reminder navigation is pending.
#[tauri::command]
pub(crate) fn take_pending_reminder_open(
    state: tauri::State<'_, PendingReminderOpen>,
) -> Option<ReminderOpenTarget> {
    state.take()
}
