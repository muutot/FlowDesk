#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod app_icons;
mod desktop_actions;
mod startup;
mod stats_events;
mod toast_identity;
mod ui_events;
use desktop_actions::{dispatch, DesktopAction, DesktopActions};
use flowdesk::meeting::{MeetingInput, MeetingItem, MeetingStore};
use flowdesk::runtime::{Runtime, RuntimeMode};
use flowdesk::todo::{
    TodoDoneResult, TodoImportPreview, TodoInput, TodoItem, TodoPatch, TodoStore, TodoSummary,
};
use flowdesk::todo_reminder;
use serde_json::Value;
use std::sync::{
    atomic::{AtomicBool, AtomicU8, Ordering},
    Arc,
};
use tauri::utils::config::{AppDirectoriesOverride, AppDirectoryOverrides};

/// WebView2 keeps its browser profile in `app_local_data_dir()` on Windows.
/// When the app is installed on a different drive than `%LOCALAPPDATA%`,
/// WebView2 can fail to create the window (0x800700AA / 0x8000FFFF) and the app
/// appears to flash-exit with no log. Place the profile next to the executable
/// so exe and profile are always on the same drive, and allow the user to
/// relocate it with FLOWDESK_WEBVIEW_DATA_DIR (older INPUT_/KEYMOUSE_ names
/// remain accepted). Empty overrides are ignored and relative overrides are
/// resolved against the executable directory.
fn configured_webview_override(
    raw: Option<std::ffi::OsString>,
) -> Option<std::path::PathBuf> {
    let raw = raw?;
    if raw.to_string_lossy().trim().is_empty() {
        return None;
    }
    Some(std::path::PathBuf::from(raw))
}

fn resolve_webview_data_dir(
    exe_dir: &std::path::Path,
    configured: Option<std::path::PathBuf>,
) -> std::path::PathBuf {
    match configured {
        Some(dir) if dir.is_absolute() => dir,
        Some(dir) => exe_dir.join(dir),
        None => exe_dir.join("webview-data"),
    }
}

fn webview_data_dir() -> std::path::PathBuf {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(std::env::temp_dir);
    let configured = [
        "FLOWDESK_WEBVIEW_DATA_DIR",
        "INPUT_WEBVIEW_DATA_DIR",
        "KEYMOUSE_WEBVIEW_DATA_DIR",
    ]
    .into_iter()
    .find_map(|name| configured_webview_override(std::env::var_os(name)));
    resolve_webview_data_dir(&exe_dir, configured)
}

/// Release builds hide the console, so a panic would otherwise be invisible.
/// Mirror the panic message next to the app's other data for diagnosis.
/// Isolated verification roots keep crash.log inside their temp directory.
fn install_panic_logger(isolated_root: Option<&std::path::Path>) {
    let db_dir = match isolated_root {
        Some(root) => root.join("db"),
        None => std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|p| p.to_path_buf()))
            .unwrap_or_else(std::env::temp_dir)
            .join("db"),
    };
    let path = db_dir.join("crash.log");
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        use std::io::Write;
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            let _ = writeln!(file, "{}", info);
        }
        default_hook(info);
    }));
}
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Emitter, Manager,
};

// Runtime, automatic smoke-test flag, native input capture enabled.
struct DesktopState(Arc<Runtime>, bool, bool, AtomicBool);
#[derive(Default)]
struct MainPlacement(
    std::sync::Mutex<Option<(tauri::PhysicalPosition<i32>, tauri::PhysicalSize<u32>, bool)>>,
);

/// Persisted placement of the floating overview panel. Stored as JSON beside
/// the other portable data (db/ next to the executable) so it survives restart
/// and follows the portable layout. `remember` defaults to true; users can
/// switch it off to make every open dock to the main window's right.
#[derive(Debug, Clone)]
struct PanelPlacement {
    remember: bool,
    x: Option<i32>,
    y: Option<i32>,
    width: Option<u32>,
    height: Option<u32>,
}
impl Default for PanelPlacement {
    fn default() -> Self {
        Self {
            remember: true,
            x: None,
            y: None,
            width: None,
            height: None,
        }
    }
}
impl PanelPlacement {
    fn to_value(&self) -> Value {
        serde_json::json!({
            "remember": self.remember,
            "x": self.x,
            "y": self.y,
            "width": self.width,
            "height": self.height,
        })
    }
    fn from_value(v: &Value) -> Self {
        Self {
            remember: v.get("remember").and_then(Value::as_bool).unwrap_or(true),
            x: v.get("x").and_then(Value::as_i64).map(|n| n as i32),
            y: v.get("y").and_then(Value::as_i64).map(|n| n as i32),
            width: v.get("width").and_then(Value::as_u64).map(|n| n as u32),
            height: v.get("height").and_then(Value::as_u64).map(|n| n as u32),
        }
    }
}
struct PanelPlacementState {
    file: std::path::PathBuf,
    value: std::sync::Mutex<PanelPlacement>,
}
impl PanelPlacementState {
    fn load(file: std::path::PathBuf) -> Self {
        let value = std::fs::read_to_string(&file)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .map(|v| PanelPlacement::from_value(&v))
            .unwrap_or_default();
        Self {
            file,
            value: std::sync::Mutex::new(value),
        }
    }
    fn get(&self) -> PanelPlacement {
        self.value.lock().unwrap().clone()
    }
    fn save(&self, value: PanelPlacement) -> Result<(), String> {
        if let Some(parent) = self.file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let text = serde_json::to_string_pretty(&value.to_value()).map_err(|e| e.to_string())?;
        std::fs::write(&self.file, text).map_err(|e| e.to_string())?;
        *self.value.lock().unwrap() = value;
        Ok(())
    }
}
#[tauri::command]
async fn set_input_feedback(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, DesktopState>,
    ui: tauri::State<'_, ui_events::UiEvents>,
    enabled: bool,
) -> Result<(), String> {
    ui.set_feedback(&window, state.0.clone(), enabled);
    Ok(())
}

#[tauri::command]
async fn set_live_key_counts(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, DesktopState>,
    ui: tauri::State<'_, ui_events::UiEvents>,
    enabled: bool,
) -> Result<(), String> {
    ui.set_counts(&window, state.0.clone(), enabled);
    Ok(())
}

#[tauri::command]
async fn sync_ui_events(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, DesktopState>,
    ui: tauri::State<'_, ui_events::UiEvents>,
) -> Result<(), String> {
    ui.sync(&window, state.0.clone());
    Ok(())
}
#[tauri::command]
async fn get_report(
    state: tauri::State<'_, DesktopState>,
    start: String,
    end: String,
) -> Result<Arc<Value>, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.report(&start, &end))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn get_foreground_time(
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
async fn get_network_report(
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
async fn set_network_selection(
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
async fn set_network_live(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, DesktopState>,
    ui: tauri::State<'_, ui_events::UiEvents>,
    enabled: bool,
) -> Result<(), String> {
    ui.set_network_live(&window, state.0.clone(), enabled);
    Ok(())
}
/// Display icons for foreground apps, resolved from running processes. Keyed
/// by exe name; unresolvable apps are simply absent (frontend keeps avatars).
/// Successful resolutions persist to `<data_dir>/icons/*.png` so apps that
/// are not currently running still get an icon from the disk cache; the
/// directory doubles as the invalidation switch (delete it to re-resolve).
#[tauri::command]
async fn get_app_icons(
    state: tauri::State<'_, DesktopState>,
    apps: Vec<String>,
) -> Result<Value, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let icon_dir = rt.data_dir.join("icons");
        let resolved = app_icons::resolve_many(&apps, Some(&icon_dir));
        let icons: serde_json::Map<String, Value> = apps
            .into_iter()
            .filter_map(|app| {
                resolved
                    .get(&app.to_ascii_lowercase())
                    .map(|url| (app, Value::String(url.clone())))
            })
            .collect();
        Ok(Value::Object(icons))
    })
    .await
    .map_err(|e| e.to_string())?
}
// ---- User-defined foreground app categories --------------------------------
#[tauri::command]
async fn list_categories(state: tauri::State<'_, DesktopState>) -> Result<Value, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.list_categories())
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn create_category(
    state: tauri::State<'_, DesktopState>,
    input: flowdesk::categories::CategoryInput,
) -> Result<Value, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.create_category(input))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn update_category(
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
async fn delete_category(state: tauri::State<'_, DesktopState>, id: String) -> Result<(), String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.delete_category(&id))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn assign_app_category(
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
async fn unassign_app(state: tauri::State<'_, DesktopState>, app: String) -> Result<(), String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.unassign_app(&app))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn merge_app(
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
async fn list_unclassified_apps(state: tauri::State<'_, DesktopState>) -> Result<Value, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.list_unclassified_apps())
        .await
        .map_err(|e| e.to_string())?
}
// ---- To-do list ------------------------------------------------------------
// The store is self-contained (its own mutex, one small JSON file), so these
// commands run inline instead of bouncing through spawn_blocking.
/// Normal views only ever receive open rows; completed and archived rows are
/// loaded on demand through `list_completed_todos` / `list_archived_todos`.
#[tauri::command]
fn list_todos(state: tauri::State<'_, Arc<TodoStore>>) -> Vec<TodoItem> {
    state.list_active()
}
#[tauri::command]
fn list_completed_todos(state: tauri::State<'_, Arc<TodoStore>>) -> Vec<TodoItem> {
    state.list_completed()
}
#[tauri::command]
fn list_archived_todos(state: tauri::State<'_, Arc<TodoStore>>) -> Vec<TodoItem> {
    state.list_archived()
}
#[tauri::command]
fn archive_completed_todos(state: tauri::State<'_, Arc<TodoStore>>) -> Result<u32, String> {
    state.archive_completed()
}
#[tauri::command]
fn set_todo_archived(
    state: tauri::State<'_, Arc<TodoStore>>,
    id: String,
    archived: bool,
) -> Result<TodoItem, String> {
    state.set_archived(&id, archived)
}
#[tauri::command]
fn get_todo_summary(state: tauri::State<'_, Arc<TodoStore>>) -> TodoSummary {
    state.summary()
}
#[tauri::command]
fn get_todo_subtrees(
    state: tauri::State<'_, Arc<TodoStore>>,
    ids: Vec<String>,
) -> Vec<TodoItem> {
    state.subtrees_by_ids(&ids)
}
#[tauri::command]
fn create_todo(
    state: tauri::State<'_, Arc<TodoStore>>,
    input: TodoInput,
) -> Result<TodoItem, String> {
    state.create(input)
}
#[tauri::command]
fn update_todo(
    state: tauri::State<'_, Arc<TodoStore>>,
    id: String,
    patch: TodoPatch,
) -> Result<TodoItem, String> {
    state.update(&id, patch)
}
#[tauri::command]
fn set_todo_done(
    state: tauri::State<'_, Arc<TodoStore>>,
    id: String,
    done: bool,
) -> Result<TodoDoneResult, String> {
    state.set_done(&id, done)
}
#[tauri::command]
fn delete_todo(state: tauri::State<'_, Arc<TodoStore>>, id: String) -> Result<u32, String> {
    state.delete(&id)
}
#[tauri::command]
fn clear_done_todos(state: tauri::State<'_, Arc<TodoStore>>) -> Result<u32, String> {
    state.clear_done()
}
/// Clear completed (not archived) todos after writing the same recovery
/// snapshot used before imports. A snapshot failure aborts the clear in core.
#[tauri::command]
fn clear_done_todos_with_snapshot(
    state: tauri::State<'_, Arc<TodoStore>>,
) -> Result<u32, String> {
    state.clear_done_with_snapshot()
}
#[tauri::command]
fn clear_archived_todos(state: tauri::State<'_, Arc<TodoStore>>) -> Result<u32, String> {
    state.clear_archived()
}
#[tauri::command]
fn clear_archived_todos_with_snapshot(
    state: tauri::State<'_, Arc<TodoStore>>,
) -> Result<u32, String> {
    state.clear_archived_with_snapshot()
}
#[tauri::command]
fn reorder_todo_children(
    state: tauri::State<'_, Arc<TodoStore>>,
    parent_id: String,
    ordered_ids: Vec<String>,
) -> Result<Vec<TodoItem>, String> {
    state.reorder_children(&parent_id, &ordered_ids)
}
#[tauri::command]
async fn reorder_todo_roots(
    state: tauri::State<'_, Arc<TodoStore>>,
    ordered_ids: Vec<String>,
) -> Result<Vec<TodoItem>, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.reorder_roots(&ordered_ids))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
fn export_todos(state: tauri::State<'_, Arc<TodoStore>>) -> Result<String, String> {
    state.export_json()
}
/// Count what a todo import would replace. Read-only: the live list and its
/// snapshot are untouched until the user confirms the import.
#[tauri::command]
fn preview_todo_import(
    state: tauri::State<'_, Arc<TodoStore>>,
    text: String,
) -> Result<TodoImportPreview, String> {
    state.preview_import_json(&text)
}
#[tauri::command]
fn import_todos(state: tauri::State<'_, Arc<TodoStore>>, text: String) -> Result<usize, String> {
    state.import_json_with_snapshot(&text)
}
#[tauri::command]
fn restore_todos_snapshot(state: tauri::State<'_, Arc<TodoStore>>) -> Result<usize, String> {
    state.restore_todos_snapshot()
}
// ---- Meetings ---------------------------------------------------------------
// Meetings live in their own small store/file so adding them leaves the todo
// schema, import/export and snapshot behavior untouched.
#[tauri::command]
fn list_meetings(state: tauri::State<'_, Arc<MeetingStore>>) -> Vec<MeetingItem> {
    state.list()
}
#[tauri::command]
fn create_meeting(
    state: tauri::State<'_, Arc<MeetingStore>>,
    input: MeetingInput,
) -> Result<MeetingItem, String> {
    state.create(input)
}
#[tauri::command]
fn update_meeting(
    state: tauri::State<'_, Arc<MeetingStore>>,
    id: String,
    input: MeetingInput,
) -> Result<MeetingItem, String> {
    state.update(&id, input)
}
#[tauri::command]
fn delete_meeting(state: tauri::State<'_, Arc<MeetingStore>>, id: String) -> Result<u32, String> {
    state.delete(&id)
}

/// Desktop reminder settings, persisted in `reminders.json` next to the other
/// portable data so the choice survives a restart.
struct ReminderState {
    file: std::path::PathBuf,
    /// Mirrors the file so `get` never has to read it back.
    value: std::sync::Mutex<todo_reminder::ReminderSettings>,
    /// The scheduler reads its settings from here: saving publishes, and the
    /// loop re-reads them on its next wake-up instead of at the next restart.
    live: tokio::sync::watch::Sender<todo_reminder::ReminderSettings>,
}

impl ReminderState {
    fn get(&self) -> todo_reminder::ReminderSettings {
        *self.value.lock().unwrap()
    }
    fn save(&self, value: todo_reminder::ReminderSettings) -> Result<(), String> {
        if let Some(parent) = self.file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let text = serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?;
        std::fs::write(&self.file, text).map_err(|e| e.to_string())?;
        *self.value.lock().unwrap() = value;
        self.live.send_replace(value);
        Ok(())
    }
}

/// Send one desktop notification now. Used by `--notify-test` and by the smoke
/// run to prove the whole toast path (app id, plugin, Windows delivery) works — a dropped toast is otherwise silent, which reads as "reminders are broken".
fn deliver_toast(app: &tauri::AppHandle, title: &str, body: &str) -> Result<(), String> {
    use tauri_plugin_notification::NotificationExt;
    app.notification()
        .builder()
        .title(title)
        .body(body)
        .show()
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_reminder_settings(
    state: tauri::State<'_, ReminderState>,
) -> todo_reminder::ReminderSettings {
    state.get()
}

#[tauri::command]
fn set_reminder_settings(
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
fn add_todo_progress(
    state: tauri::State<'_, Arc<TodoStore>>,
    id: String,
    text: String,
) -> Result<TodoItem, String> {
    state.add_progress(&id, &text)
}
#[tauri::command]
fn update_todo_progress(
    state: tauri::State<'_, Arc<TodoStore>>,
    id: String,
    index: usize,
    text: String,
) -> Result<TodoItem, String> {
    state.update_progress(&id, index, &text)
}
#[tauri::command]
fn delete_todo_progress(
    state: tauri::State<'_, Arc<TodoStore>>,
    id: String,
    index: usize,
) -> Result<TodoItem, String> {
    state.delete_progress(&id, index)
}

#[tauri::command]
async fn get_status(state: tauri::State<'_, DesktopState>) -> Result<Value, String> {
    let rt = state.0.clone();
    let capture_enabled = state.2;
    tauri::async_runtime::spawn_blocking(move || {
        let mut status = rt.status();
        status["capture_enabled"] = Value::Bool(capture_enabled);
        status["integrity"] = serde_json::to_value(flowdesk::security::current_integrity().ok())
            .unwrap_or(Value::Null);
        status
    })
    .await
    .map_err(|e| e.to_string())
}
#[tauri::command]
async fn set_paused(state: tauri::State<'_, DesktopState>, paused: bool) -> Result<Value, String> {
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
async fn flush_data(state: tauri::State<'_, DesktopState>) -> Result<(), String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.flush())
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn export_data(state: tauri::State<'_, DesktopState>) -> Result<String, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.export())
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn import_data(state: tauri::State<'_, DesktopState>, text: String) -> Result<(), String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        rt.import(&text, flowdesk::database::ImportMode::Overwrite)
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
fn quit_app(app: tauri::AppHandle) {
    app.exit(0);
}
#[tauri::command]
fn get_autostart() -> Result<bool, String> {
    startup::autostart_enabled()
}
#[tauri::command]
fn set_autostart(enabled: bool) -> Result<bool, String> {
    startup::set_autostart(enabled)?;
    // Read back so the switch reflects the registry, not just the request.
    startup::autostart_enabled()
}
/// Floating panel placement preferences. The frontend only needs `remember`
/// plus whether a saved geometry exists (for the reset button's disabled state).
#[tauri::command]
fn get_panel_placement(state: tauri::State<'_, PanelPlacementState>) -> Result<Value, String> {
    let p = state.get();
    Ok(serde_json::json!({
        "remember": p.remember,
        "hasSaved": p.x.is_some() && p.y.is_some() && p.width.is_some() && p.height.is_some(),
    }))
}
#[tauri::command]
fn set_panel_remember(
    enabled: bool,
    state: tauri::State<'_, PanelPlacementState>,
) -> Result<(), String> {
    let mut value = state.get();
    value.remember = enabled;
    // Turning "remember" off discards the stored geometry so the next open
    // docks to the main window again, not to a stale remembered spot.
    if !enabled {
        value.x = None;
        value.y = None;
        value.width = None;
        value.height = None;
    }
    state.save(value)
}
#[tauri::command]
fn reset_panel_placement(state: tauri::State<'_, PanelPlacementState>) -> Result<(), String> {
    let mut value = state.get();
    value.x = None;
    value.y = None;
    value.width = None;
    value.height = None;
    state.save(value)
}
#[tauri::command]
async fn open_overview_panel(state: tauri::State<'_, DesktopActions>) -> Result<(), String> {
    state.request(DesktopAction::OpenOverview).await
}
#[tauri::command]
async fn hide_overview_panel(state: tauri::State<'_, DesktopActions>) -> Result<(), String> {
    state.request(DesktopAction::CloseOverview).await
}
#[tauri::command]
async fn show_main_window(state: tauri::State<'_, DesktopActions>) -> Result<(), String> {
    state.request(DesktopAction::ShowMain).await
}
#[tauri::command]
async fn minimize_main_window(state: tauri::State<'_, DesktopActions>) -> Result<(), String> {
    state.request(DesktopAction::MinimizeMain).await
}
#[tauri::command]
async fn toggle_maximize_main_window(
    state: tauri::State<'_, DesktopActions>,
) -> Result<(), String> {
    state.request(DesktopAction::ToggleMaximizeMain).await
}
#[tauri::command]
async fn hide_main_window(state: tauri::State<'_, DesktopActions>) -> Result<(), String> {
    state.request(DesktopAction::HideMain).await
}
#[tauri::command]
fn is_smoke_test(state: tauri::State<'_, DesktopState>) -> bool {
    state.1 && !state.3.swap(true, Ordering::SeqCst)
}
#[tauri::command]
async fn smoke_desktop_actions(
    app: tauri::AppHandle,
    state: tauri::State<'_, DesktopState>,
    actions: tauri::State<'_, DesktopActions>,
) -> Result<Value, String> {
    if !state.1 {
        return Err("Not in verification mode".into());
    }
    let paused = state.0.clone();
    let tray_registered = app.tray_by_id("flowdesk-main-tray").is_some();
    let tray_visible = app
        .state::<tauri::tray::TrayIcon>()
        .rect()
        .map_err(|e| e.to_string())?
        .is_some();
    let initially_paused = tauri::async_runtime::spawn_blocking(move || paused.status())
        .await
        .map_err(|e| e.to_string())?["paused"]
        .clone();
    actions
        .request(DesktopAction::from_menu_id("pause").unwrap())
        .await?;
    let rt = state.0.clone();
    let toggled = tauri::async_runtime::spawn_blocking(move || rt.status())
        .await
        .map_err(|e| e.to_string())?["paused"]
        != initially_paused;
    actions
        .request(DesktopAction::from_menu_id("pause").unwrap())
        .await?;
    // Queue rapid opens through the exact same worker used by tray callbacks.
    let (first, second) = tokio::join!(
        actions.request(DesktopAction::OpenOverview),
        actions.request(DesktopAction::OpenOverview),
    );
    first?;
    second?;
    let handle = app.clone();
    let panel_visible = tauri::async_runtime::spawn_blocking(move || {
        handle
            .get_webview_window("overview-panel")
            .ok_or_else(|| "Overview not created".to_string())?
            .is_visible()
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    actions.request(DesktopAction::ShowMain).await?;
    let handle = app.clone();
    let restored = tauri::async_runtime::spawn_blocking(move || {
        let main = handle.get_webview_window("main").unwrap();
        let panel = handle.get_webview_window("overview-panel");
        Ok::<_, String>(main.is_visible().map_err(|e| e.to_string())? && panel.is_none())
    })
    .await
    .map_err(|e| e.to_string())??;
    actions.request(DesktopAction::OpenOverview).await?;
    actions.request(DesktopAction::CloseOverview).await?;
    let rt = state.0.clone();
    let network_report = tauri::async_runtime::spawn_blocking(move || {
        rt.network_report("2000-01-01", "2100-01-01")
            .map(|report| report["days"].is_array() && report["selection"]["mode"] == "auto")
    })
    .await
    .map_err(|e| e.to_string())?
    .unwrap_or(false);
    let ok = toggled && panel_visible && restored && tray_registered && tray_visible;
    Ok(
        serde_json::json!({"ok": ok && network_report,
        "tray_registered": tray_registered, "tray_visible": tray_visible,
        "pause_toggled": toggled, "panel_visible": panel_visible,
        "main_restored": restored, "network_report": network_report}),
    )
}
#[tauri::command]
async fn smoke_complete(
    app: tauri::AppHandle,
    state: tauri::State<'_, DesktopState>,
    actions: tauri::State<'_, DesktopActions>,
    mut result: Value,
) -> Result<(), String> {
    if !state.1 {
        return Err("Not in verification mode".into());
    }
    // Once the frontend has reported, verify the real zero-WebView state.
    // This command keeps running natively after its calling window is gone.
    actions.request(DesktopAction::HideMain).await?;
    let tray_released = app.webview_windows().is_empty();
    eprintln!("Smoke tray mode entered");
    // Resource verification can sample native CPU/memory after WebView2 exits.
    if std::env::var_os("FLOWDESK_RESOURCE_TEST").is_some()
        || std::env::var_os("KEYMOUSE_RESOURCE_TEST").is_some()
    {
        tokio::time::sleep(std::time::Duration::from_secs(12)).await;
    }
    actions.request(DesktopAction::ShowMain).await?;
    let main_restored = app.get_webview_window("main").is_some();
    result["tray_webviews_released"] = Value::Bool(tray_released);
    result["main_recreated"] = Value::Bool(main_restored);
    result["ok"] =
        Value::Bool(result["ok"].as_bool().unwrap_or(false) && tray_released && main_restored);
    let path = state.0.data_dir.join("result.json");
    std::fs::write(path, result.to_string()).map_err(|e| e.to_string())?;
    app.exit(0);
    Ok(())
}

/// Run only on the serialized desktop worker, never in a native callback.
fn destroy_ui(app: &tauri::AppHandle, label: &str) -> Result<(), String> {
    let Some(window) = app.get_webview_window(label) else {
        return Ok(());
    };
    if label == "main" {
        // A minimized window reports an off-screen restore position
        // (-32000,-32000 on Windows); persisting it would make the next
        // show() open the window outside every monitor. Keep the previous
        // placement instead of memorizing the minimized one.
        let minimized = window.is_minimized().unwrap_or(false);
        if !minimized {
            if let (Ok(position), Ok(size), Ok(maximized)) = (
                window.outer_position(),
                window.inner_size(),
                window.is_maximized(),
            ) {
                *app.state::<MainPlacement>().0.lock().unwrap() = Some((position, size, maximized));
            }
        }
    } else if label == "overview-panel" {
        let placement = app.state::<PanelPlacementState>().get();
        if placement.remember {
            if let (Ok(position), Ok(size)) = (window.outer_position(), window.inner_size()) {
                let mut value = placement;
                value.x = Some(position.x);
                value.y = Some(position.y);
                value.width = Some(size.width);
                value.height = Some(size.height);
                if let Err(error) = app.state::<PanelPlacementState>().save(value) {
                    eprintln!("Failed to persist overview panel placement: {error}");
                }
            }
        }
    }
    app.state::<ui_events::UiEvents>().remove(label);
    let (tx, rx) = std::sync::mpsc::channel();
    window.on_window_event(move |event| {
        if matches!(event, tauri::WindowEvent::Destroyed) {
            let _ = tx.send(());
        }
    });
    window.hide().map_err(|e| e.to_string())?;
    window.destroy().map_err(|e| e.to_string())?;
    rx.recv_timeout(std::time::Duration::from_secs(5))
        .map_err(|e| e.to_string())?;
    // Barrier: manager removal must finish before reusing the same label.
    let (tx, rx) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(());
    })
    .map_err(|e| e.to_string())?;
    rx.recv_timeout(std::time::Duration::from_secs(5))
        .map_err(|e| e.to_string())?;
    if app.webview_windows().is_empty() {
        app.state::<DesktopState>().0.release_ui_memory();
        app_icons::clear_memory_cache();
    }
    Ok(())
}
fn show(app: &tauri::AppHandle) -> Result<(), String> {
    let window = if let Some(window) = app.get_webview_window("main") {
        window
    } else {
        let config = app
            .config()
            .app
            .windows
            .iter()
            .find(|w| w.label == "main")
            .ok_or_else(|| "主窗口配置不存在".to_string())?;
        let window = tauri::WebviewWindowBuilder::from_config(app, config)
            .map_err(|e| e.to_string())?
            .data_directory(app.path().app_local_data_dir().map_err(|e| e.to_string())?)
            .visible(false)
            .focused(false)
            .build()
            .map_err(|e| e.to_string())?;
        if let Some((position, size, maximized)) = *app.state::<MainPlacement>().0.lock().unwrap() {
            // Pull the remembered position back inside a connected monitor:
            // the display it was saved on may have been disconnected or the
            // geometry may predate the minimized-capture guard above.
            let position = clamp_to_some_monitor(position, &window);
            let _ = window.set_position(position);
            let _ = window.set_size(size);
            if maximized {
                let _ = window.maximize();
            }
        }
        window
    };
    window.show().map_err(|e| e.to_string())?;
    window.unminimize().map_err(|e| e.to_string())?;
    window.set_focus().map_err(|e| e.to_string())
}
fn show_overview_panel(app: &tauri::AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("overview-panel") {
        window.show().map_err(|e| e.to_string())?;
        window.unminimize().map_err(|e| e.to_string())?;
        window.set_focus().map_err(|e| e.to_string())?;
        return Ok(());
    }

    const PANEL_WIDTH: f64 = 440.0;
    const PANEL_HEIGHT: f64 = 620.0;
    // Use the same WebView2 data directory as the main window so both share
    // one WebView2 environment (different data dirs are rejected with 0x800700AA).
    let data_dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    let mut builder = tauri::WebviewWindowBuilder::new(
        app,
        "overview-panel",
        tauri::WebviewUrl::App("index.html#panel".into()),
    )
    .data_directory(data_dir)
    .title("FlowDesk · 悬浮总览")
    .inner_size(PANEL_WIDTH, PANEL_HEIGHT)
    .min_inner_size(400.0, 560.0)
    .resizable(true)
    .decorations(false)
    .transparent(true)
    .background_color(tauri::utils::config::Color(0, 0, 0, 0))
    .always_on_top(true)
    .skip_taskbar(true)
    .shadow(false)
    .focused(true);

    let placement = app.state::<PanelPlacementState>().get();
    let remembered = placement.remember
        && placement.x.is_some()
        && placement.y.is_some()
        && placement.width.is_some()
        && placement.height.is_some();
    if remembered {
        // Stored geometry is in physical pixels (outer_position/inner_size);
        // WebviewWindowBuilder::position/inner_size take logical pixels, so
        // convert back with the app's scale factor.
        let scale = app
            .get_webview_window("main")
            .and_then(|w| w.scale_factor().ok())
            .unwrap_or(1.0);
        let rx = placement.x.unwrap() as f64 / scale;
        let ry = placement.y.unwrap() as f64 / scale;
        builder = builder.position(rx, ry).inner_size(
            placement.width.unwrap() as f64 / scale,
            placement.height.unwrap() as f64 / scale,
        );
    } else if let Some(main) = app.get_webview_window("main") {
        if let (Ok(position), Ok(size), Ok(scale)) = (
            main.outer_position(),
            main.outer_size(),
            main.scale_factor(),
        ) {
            let mut x = position.x as f64 / scale + size.width as f64 / scale - PANEL_WIDTH - 20.0;
            let mut y = position.y as f64 / scale + 72.0;
            if let Ok(Some(monitor)) = main.current_monitor() {
                let monitor_position = monitor.position();
                let monitor_size = monitor.size();
                let max_x = monitor_position.x as f64 / scale + monitor_size.width as f64 / scale
                    - PANEL_WIDTH
                    - 16.0;
                let max_y = monitor_position.y as f64 / scale + monitor_size.height as f64 / scale
                    - PANEL_HEIGHT
                    - 16.0;
                x = x.min(max_x);
                y = y.min(max_y);
            }
            builder = builder.position(x.max(16.0), y.max(16.0));
        }
    }

    let window = builder.build().map_err(|e| e.to_string())?;
    window.show().map_err(|e| e.to_string())?;
    window.set_focus().map_err(|e| e.to_string())?;
    Ok(())
}
/// Clamp a physical-pixel window position into the bounds of a connected
/// monitor (nearest by center distance). Falls back to the input unchanged
/// when no monitor reports usable bounds.
fn clamp_to_some_monitor(
    position: tauri::PhysicalPosition<i32>,
    window: &tauri::WebviewWindow,
) -> tauri::PhysicalPosition<i32> {
    let monitors = match window.available_monitors() {
        Ok(list) if !list.is_empty() => list,
        _ => return position,
    };
    let chosen = monitors
        .iter()
        .min_by_key(|m| {
            let mp = m.position();
            let ms = m.size();
            let cx = mp.x + ms.width as i32 / 2;
            let cy = mp.y + ms.height as i32 / 2;
            let dx = cx - position.x;
            let dy = cy - position.y;
            dx * dx + dy * dy
        })
        .expect("non-empty monitor list");
    let mp = chosen.position();
    let ms = chosen.size();
    // Keep at least the title-bar area visible: allow up to (width - 80, height - 40).
    let max_x = mp.x + ms.width as i32 - 80;
    let max_y = mp.y + ms.height as i32 - 40;
    tauri::PhysicalPosition::new(position.x.clamp(mp.x, max_x), position.y.clamp(mp.y, max_y))
}

fn main() {
    // Diagnostics reads only process permissions; no windows, input listeners,
    // single-instance IPC, or database writes are started.
    if std::env::args().any(|a| a == "--diagnose") {
        let result = startup::diagnostics();
        println!("{}", serde_json::to_string_pretty(&result).unwrap());
        if result["desktop_access"] != true {
            std::process::exit(2);
        }
        return;
    }
    // `--notify-test` proves the toast path end to end (app id registered,
    // plugin wired, Windows actually showing it) and exits. A dropped toast is
    // otherwise completely silent, which is indistinguishable from a bug in the
    // reminder scheduler.
    if std::env::args().any(|a| a == "--notify-test") {
        let notify_test = std::sync::Arc::new(AtomicBool::new(false));
        let flag = notify_test.clone();
        let app = tauri::Builder::default()
            .plugin(tauri_plugin_notification::init())
            .setup(move |app| {
                if let Ok(exe) = std::env::current_exe() {
                    let _ = toast_identity::register(&app.config().identifier, "FlowDesk", &exe);
                }
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    // Give Windows a moment to settle the app id before the toast.
                    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
                    let result = deliver_toast(
                        &handle,
                        "FlowDesk 提醒测试",
                        "如果你看到这条通知，桌面提醒可以正常工作。",
                    );
                    match &result {
                        Ok(()) => println!("notify_ok=true"),
                        Err(error) => println!("notify_ok=false error={error}"),
                    }
                    flag.store(result.is_ok(), Ordering::SeqCst);
                    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
                    handle.exit(0);
                });
                Ok(())
            })
            .build(tauri::generate_context!());
        match app {
            Ok(app) => {
                app.run(|_, _| {});
                if !notify_test.load(Ordering::SeqCst) {
                    std::process::exit(3);
                }
            }
            Err(error) => {
                eprintln!("无法启动通知测试：{error}");
                std::process::exit(4);
            }
        }
        return;
    }
    if let Err(error) = startup::verify_permissions() {
        startup::report_error(&error);
        return;
    }
    let async_runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(4)
        .thread_keep_alive(std::time::Duration::from_secs(10))
        .enable_all()
        .build()
        .expect("Cannot start async runtime");
    tauri::async_runtime::set(async_runtime.handle().clone());
    // Manual interaction verification gets an isolated DB and no global input hooks.
    let interactive = std::env::args().any(|a| a == "--interaction-test");
    let resource_test = std::env::args().any(|a| a == "--resource-test");
    let tray_only = resource_test || std::env::args().any(|a| a == "--tray");
    let smoke = interactive || std::env::args().any(|a| a == "--smoke-test");
    // Smoke/resource verification always runs under an isolated temp root and
    // ignores user config, cwd databases and WebView profile env overrides.
    let isolated_root = (smoke || resource_test)
        .then(|| std::env::temp_dir().join(format!("flowdesk-smoke-{}", std::process::id())));
    install_panic_logger(isolated_root.as_deref());
    let runtime_mode = if isolated_root.is_some() {
        RuntimeMode::TestIsolated
    } else {
        RuntimeMode::DesktopPortable
    };
    let exiting = Arc::new(AtomicU8::new(0));
    let mut context = tauri::generate_context!();

    // Keep WebView2's profile out of the default local-data location, which can
    // become locked/corrupted and make the window fail to create (0x800700AA).
    let webview_dir = match &isolated_root {
        Some(root) => root.join("webview"),
        None => webview_data_dir(),
    };
    let _ = std::fs::create_dir_all(&webview_dir);
    context.config_mut().app.app_directories_override =
        Some(AppDirectoriesOverride::Directories(AppDirectoryOverrides {
            local_data: Some(webview_dir),
            ..Default::default()
        }));

    if tray_only {
        context.config_mut().app.windows[0].create = false;
    }
    if smoke && !interactive {
        context.config_mut().app.windows[0].visible = false;
    }
    // Disable Tao's own raw device stream before setup. Windows permits only
    // one Raw Input target per device class/process; our collector registers
    // keyboard/mouse afterwards, and UI events use ordinary window messages.
    let mut builder =
        tauri::Builder::default().device_event_filter(tauri::DeviceEventFilter::Always);
    if !smoke && !resource_test {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| {
            dispatch(app, DesktopAction::ShowMain)
        }));
    }
    let app = builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_notification::init())
        .invoke_handler(tauri::generate_handler![
            set_input_feedback,
            set_live_key_counts,
            sync_ui_events,
            get_report,
            get_foreground_time,
            get_network_report,
            set_network_selection,
            set_network_live,
            get_app_icons,
            list_categories,
            create_category,
            update_category,
            delete_category,
            assign_app_category,
            unassign_app,
            merge_app,
            list_unclassified_apps,
            list_todos,
            list_completed_todos,
            list_archived_todos,
            archive_completed_todos,
            set_todo_archived,
            get_todo_summary,
            get_todo_subtrees,
            create_todo,
            update_todo,
            set_todo_done,
            delete_todo,
            clear_done_todos,
            clear_done_todos_with_snapshot,
            clear_archived_todos,
            clear_archived_todos_with_snapshot,
            reorder_todo_children,
            reorder_todo_roots,
        export_todos,
        import_todos,
        preview_todo_import,
        restore_todos_snapshot,
            list_meetings,
            create_meeting,
            update_meeting,
            delete_meeting,
            add_todo_progress,
            update_todo_progress,
            delete_todo_progress,
            get_reminder_settings,
            set_reminder_settings,
            get_status,
            set_paused,
            flush_data,
            export_data,
            import_data,
            quit_app,
            get_autostart,
            set_autostart,
            get_panel_placement,
            set_panel_remember,
            reset_panel_placement,
            open_overview_panel,
            hide_overview_panel,
            show_main_window,
            minimize_main_window,
            toggle_maximize_main_window,
            hide_main_window,
            smoke_complete,
            smoke_desktop_actions,
            is_smoke_test
        ])
        .setup(move |app| {
            // Portable layout: config.json and logs live beside the
            // executable, databases live in the sibling `db` directory.
            // Verification modes use an isolated temp root and default config.
            let dir = match &isolated_root {
                Some(root) => root.clone(),
                None => std::env::current_exe()
                    .ok()
                    .and_then(|p| p.parent().map(|p| p.to_path_buf()))
                    .ok_or("无法定位可执行文件目录")?,
            };
            let rt = tauri::async_runtime::block_on(Runtime::start_with_mode(
                dir,
                runtime_mode,
                !smoke,
            ))
            .map_err(std::io::Error::other)?;
            if smoke {
                let mut d = rt.data.write();
                for _ in 0..7 {
                    d.record_event(
                        "a",
                        flowdesk::data::EventKind::Keyboard,
                        &std::sync::Arc::from("smoke.exe"),
                    );
                }
                for _ in 0..3 {
                    d.record_event(
                        "m_left",
                        flowdesk::data::EventKind::MouseClick,
                        &std::sync::Arc::from("smoke.exe"),
                    );
                }
                d.paused = true;
            }
            let panel_placement_file = rt.data_dir.join("panel-placement.json");
            let todo_file = rt.data_dir.join("todos.json");
            let meeting_file = rt.data_dir.join("meetings.json");
            let data_dir_for_reminders = rt.data_dir.clone();
            app.manage(DesktopState(
                rt,
                smoke && !interactive,
                !smoke,
                AtomicBool::new(false),
            ));
            app.manage(MainPlacement::default());
            app.manage(PanelPlacementState::load(panel_placement_file));
            let todo_store = Arc::new(TodoStore::load(todo_file.clone()));
            app.manage(todo_store.clone());
            let meeting_store = Arc::new(MeetingStore::load(meeting_file));
            app.manage(meeting_store);
            app.manage(ui_events::UiEvents::default());
            app.manage(DesktopActions::start(app.handle().clone()));

            // Desktop reminders. The loop is deadline-driven (it sleeps until the
            // next due moment or a list change), so an idle list costs no wake-ups
            // and tray-only mode still gets its reminders.
            // A toast is dropped silently when the app id is unregistered, so
            // this has to happen before any reminder can fire.
            if let Ok(exe) = std::env::current_exe() {
                if let Err(error) = toast_identity::register(
                    &app.config().identifier,
                    "FlowDesk",
                    &exe,
                ) {
                    eprintln!("注册通知标识失败：{error}");
                }
            }
            let reminder_file = data_dir_for_reminders.join("reminders.json");
            let reminder_settings = std::fs::read_to_string(&reminder_file)
                .ok()
                .and_then(|text| {
                    serde_json::from_str::<todo_reminder::ReminderSettings>(&text).ok()
                })
                .unwrap_or_default()
                .clamped();
            let app_handle = app.handle().clone();
            // Spawn on the app's own runtime: `setup` runs synchronously, so
            // `tokio::spawn` here would panic with "no reactor running".
            let (reminder_tx, reminder_rx) =
                tokio::sync::watch::channel(reminder_settings);
            tauri::async_runtime::spawn(todo_reminder::run(
                todo_store.clone(),
                reminder_rx,
                move |reminder| {
                    use tauri_plugin_notification::NotificationExt;
                    let mut builder = app_handle
                        .notification()
                        .builder()
                        .title(&reminder.title)
                        .body(&reminder.body);
                    if let Some(id) = &reminder.todo_id {
                        builder = builder.extra("todo_id", id.clone());
                    }
                    if let Err(error) = builder.show() {
                        eprintln!("发送桌面提醒失败：{error}");
                    }
                },
            ));
            app.manage(ReminderState {
                file: reminder_file,
                value: std::sync::Mutex::new(reminder_settings),
                live: reminder_tx,
            });

            let open = MenuItem::with_id(app, "show", "打开 FlowDesk", true, None::<&str>)?;
            let overview = MenuItem::with_id(app, "overview", "打开悬浮总览", true, None::<&str>)?;
            let pause = MenuItem::with_id(app, "pause", "暂停 / 继续采集", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "保存并退出", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &overview, &pause, &quit])?;
            let tray = TrayIconBuilder::with_id("flowdesk-main-tray")
                .icon(tauri::include_image!("icons/32x32.png"))
                .tooltip("FlowDesk · 键鼠输入洞察")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| {
                    if let Some(action) = DesktopAction::from_menu_id(event.id.as_ref()) {
                        dispatch(app, action);
                    }
                })
                .on_tray_icon_event(|tray, e| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = e
                    {
                        dispatch(tray.app_handle(), DesktopAction::OpenOverview);
                    }
                });
            let tray = tray.build(app)?;
            tray.set_visible(true)?;
            app.manage(tray);
            if resource_test {
                eprintln!("Resource test ready");
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(15)).await;
                    handle.exit(0);
                });
            }
            Ok(())
        })
        .on_page_load(move |_, payload| {
            if smoke {
                eprintln!("Smoke WebView loaded: {}", payload.url());
            }
        })
        .on_window_event(|w, event| match event {
            tauri::WindowEvent::Focused(true) if w.label() == "main" => {
                dispatch(w.app_handle(), DesktopAction::MainFocused);
            }
            tauri::WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                dispatch(
                    w.app_handle(),
                    if w.label() == "main" {
                        DesktopAction::HideMain
                    } else {
                        DesktopAction::CloseOverview
                    },
                );
            }
            tauri::WindowEvent::Focused(_) | tauri::WindowEvent::Resized(_) => {
                dispatch(w.app_handle(), DesktopAction::SyncVisibility);
            }
            tauri::WindowEvent::Destroyed => {
                w.app_handle()
                    .state::<ui_events::UiEvents>()
                    .remove(w.label());
            }
            _ => {}
        })
        .build(context)
        .unwrap_or_else(|error| {
            startup::report_error(&format!("启动 FlowDesk 失败：{error}\n请检查上面列出的数据库路径和进程权限。未删除或替换已有数据库。"));
            std::process::exit(1);
        });
    app.run(move |app, event| {
        if matches!(&event, tauri::RunEvent::Exit) {
            // Windows shutdown/logoff reaches Exit without ExitRequested, so
            // the async stop() never ran. Finalize synchronously when no stop
            // is already in progress (exiting 0); 1/2 mean stop owns the flush.
            if exiting.load(Ordering::SeqCst) == 0 {
                if let Some(state) = app.try_state::<DesktopState>() {
                    if let Err(error) = state.0.finalize_on_exit() {
                        eprintln!("退出时保存失败: {error}");
                    }
                }
            }
            if let Err(error) = flowdesk::log::flush_logs() {
                eprintln!("日志刷新失败: {error}");
            }
        }
        if let tauri::RunEvent::ExitRequested { api, code, .. } = event {
            // Last window destroyed means tray mode, not an explicit Quit.
            if code.is_none() {
                api.prevent_exit();
                return;
            }
            if exiting.load(Ordering::SeqCst) == 2 {
                return;
            }
            api.prevent_exit();
            if exiting
                .compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
            {
                return;
            }
            let rt = app.state::<DesktopState>().0.clone();
            let handle = app.clone();
            let exiting = exiting.clone();
            tauri::async_runtime::spawn(async move {
                match rt.stop().await {
                    Ok(()) => {
                        exiting.store(2, Ordering::SeqCst);
                        handle.exit(0);
                    }
                    Err(error) => {
                        exiting.store(0, Ordering::SeqCst);
                        dispatch(&handle, DesktopAction::ShowMain);
                        let _ = handle.emit("save-error", error);
                    }
                }
            });
        }
    });
}

#[cfg(test)]
mod panel_placement_tests {
    use super::*;

    #[test]
    fn placement_value_round_trips_all_fields() {
        let original = PanelPlacement {
            remember: true,
            x: Some(123),
            y: Some(-40),
            width: Some(480),
            height: Some(640),
        };
        let value = original.to_value();
        let restored = PanelPlacement::from_value(&value);
        assert!(restored.remember);
        assert_eq!(restored.x, Some(123));
        assert_eq!(restored.y, Some(-40));
        assert_eq!(restored.width, Some(480));
        assert_eq!(restored.height, Some(640));
    }

    #[test]
    fn missing_and_bad_fields_fall_back_to_defaults() {
        let value = serde_json::json!({ "remember": true, "x": "bad" });
        let restored = PanelPlacement::from_value(&value);
        assert!(restored.remember);
        assert_eq!(restored.x, None);
        assert_eq!(restored.y, None);
        assert_eq!(restored.width, None);
        assert_eq!(restored.height, None);
    }

    #[test]
    fn missing_preference_file_enables_remember_by_default() {
        let restored = PanelPlacement::from_value(&serde_json::json!({}));
        assert!(restored.remember);
        assert!(PanelPlacement::default().remember);
    }

    #[test]
    fn explicit_remember_false_is_kept() {
        let restored = PanelPlacement::from_value(&serde_json::json!({ "remember": false }));
        assert!(!restored.remember);
    }

    #[test]
    fn webview_override_ignores_empty_values_and_resolves_relative_to_exe() {
        use std::ffi::OsString;
        assert_eq!(configured_webview_override(None), None);
        assert_eq!(configured_webview_override(Some(OsString::from(""))), None);
        assert_eq!(
            configured_webview_override(Some(OsString::from("   "))),
            None
        );
        let exe = std::path::Path::new("C:/portable/flowdesk");
        assert_eq!(
            resolve_webview_data_dir(exe, None),
            exe.join("webview-data")
        );
        assert_eq!(
            resolve_webview_data_dir(
                exe,
                configured_webview_override(Some(OsString::from("profile")))
            ),
            exe.join("profile")
        );
        let absolute = std::env::temp_dir().join("flowdesk-webview-test");
        assert_eq!(
            resolve_webview_data_dir(
                exe,
                configured_webview_override(Some(absolute.clone().into_os_string()))
            ),
            absolute
        );
    }
}
