use crate::placement::PanelPlacementState;
use crate::reminders::ReminderState;
use crate::startup;
use crate::tray::{TraySettings, TraySettingsState};
use flowdesk::todo_reminder;
use serde_json::Value;

#[tauri::command]
pub(crate) fn get_tray_settings(state: tauri::State<'_, TraySettingsState>) -> TraySettings {
    state.get()
}

#[tauri::command]
pub(crate) fn set_tray_settings(
    state: tauri::State<'_, TraySettingsState>,
    single_click_overview: bool,
    double_click_main: bool,
) -> Result<TraySettings, String> {
    let value = TraySettings {
        single_click_overview,
        double_click_main,
    };
    state.save(value)?;
    Ok(value)
}

#[tauri::command]
pub(crate) fn get_reminder_settings(
    state: tauri::State<'_, ReminderState>,
) -> todo_reminder::ReminderSettings {
    state.get()
}

#[tauri::command]
pub(crate) fn set_reminder_settings(
    state: tauri::State<'_, ReminderState>,
    enabled: bool,
    lead_minutes: u64,
) -> Result<todo_reminder::ReminderSettings, String> {
    // Out-of-range values (a hand-edited file, a stale slider) are clamped
    // instead of rejected: the supported range is the slider's 5–120 minutes.
    let value = todo_reminder::ReminderSettings {
        enabled,
        lead_minutes,
    }
    .clamped();
    state.save(value)?;
    Ok(value)
}
#[tauri::command]
pub(crate) fn quit_app(app: tauri::AppHandle) {
    app.exit(0);
}
#[tauri::command]
pub(crate) fn get_autostart() -> Result<bool, String> {
    startup::autostart_enabled()
}
#[tauri::command]
pub(crate) fn set_autostart(enabled: bool) -> Result<bool, String> {
    startup::set_autostart(enabled)?;
    // Read back so the switch reflects the registry, not just the request.
    startup::autostart_enabled()
}
/// Floating panel placement preferences. The frontend only needs `remember`
/// plus whether a saved geometry exists (for the reset button's disabled state).
#[tauri::command]
pub(crate) fn get_panel_placement(state: tauri::State<'_, PanelPlacementState>) -> Result<Value, String> {
    let p = state.get();
    Ok(serde_json::json!({
        "remember": p.remember,
        "hasSaved": p.saved_rect().is_some(),
    }))
}
#[tauri::command]
pub(crate) fn set_panel_remember(
    enabled: bool,
    state: tauri::State<'_, PanelPlacementState>,
) -> Result<(), String> {
    state.update(|value| {
        value.remember = enabled;
        // Turning "remember" off discards the stored geometry so the next open
        // docks to the main window again, not to a stale remembered spot.
        if !enabled {
            value.x = None;
            value.y = None;
            value.width = None;
            value.height = None;
        }
    })
}
#[tauri::command]
pub(crate) fn reset_panel_placement(state: tauri::State<'_, PanelPlacementState>) -> Result<(), String> {
    state.update(|value| {
        value.x = None;
        value.y = None;
        value.width = None;
        value.height = None;
    })
}
