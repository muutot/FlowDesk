use tauri::Manager;

use crate::placement::PanelPlacementState;
use crate::quick_capture::{self, QuickCaptureState, QuickCaptureStatus};
use crate::reminders::ReminderState;
use crate::startup;
use crate::state::DesktopState;
use crate::tray::{TraySettings, TraySettingsState};
use flowdesk::config::Config;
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
/// Raw `config.json` for the preferences editor. Relative database and log
/// paths are returned as persisted (not the resolved runtime snapshot) so
/// saving them back keeps a portable directory movable.
#[tauri::command]
pub(crate) async fn get_config(state: tauri::State<'_, DesktopState>) -> Result<Value, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let config = rt.persisted_config()?;
        Ok(serde_json::json!({
            "path": rt.config_file().to_string_lossy(),
            "config": config,
        }))
    })
    .await
    .map_err(|e| e.to_string())?
}
/// Validate and atomically save `config.json`. The running runtime keeps its
/// startup snapshot, so the new values take effect after a restart.
#[tauri::command]
pub(crate) async fn save_config(
    state: tauri::State<'_, DesktopState>,
    config: Config,
) -> Result<Config, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.save_persisted_config(&config))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) fn get_quick_capture_status(
    state: tauri::State<'_, QuickCaptureState>,
) -> QuickCaptureStatus {
    state.status()
}

/// Validate, atomically persist and re-register the global quick-capture
/// shortcut. Registration runs on the blocking pool because the plugin
/// dispatches to the main thread and blocks until it replies.
#[tauri::command]
pub(crate) async fn set_quick_capture_settings(
    app: tauri::AppHandle,
    enabled: bool,
    shortcut: String,
) -> Result<QuickCaptureStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<QuickCaptureState>();
        state.save(enabled, &shortcut)?;
        Ok(quick_capture::apply_registration(&app))
    })
    .await
    .map_err(|e| e.to_string())?
}
