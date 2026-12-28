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
    StoreHealth, TodoDoneResult, TodoImportPreview, TodoInput, TodoItem, TodoPatch, TodoStore,
    TodoSummary,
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

/// Crash records live beside the portable databases. Isolated verification
/// roots keep crash.log inside their temp directory.
fn crash_log_path(isolated_root: Option<&std::path::Path>) -> std::path::PathBuf {
    let root = match isolated_root {
        Some(root) => root.to_path_buf(),
        None => std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|p| p.to_path_buf()))
            .unwrap_or_else(std::env::temp_dir),
    };
    root.join("db").join("crash.log")
}
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Emitter, Manager,
};

// Runtime, automatic smoke-test flag, native input capture enabled.
struct DesktopState(Arc<Runtime>, bool, bool, AtomicBool);

/// Result of registering the toast AppUserModelID plus the most recent toast
/// delivery/registration error, surfaced through `get_status`.
#[derive(Default)]
struct ToastStatus(std::sync::Mutex<ToastStatusData>);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ToastStatusData {
    registered: bool,
    last_error: Option<String>,
}

impl ToastStatus {
    fn set_registration(&self, result: &Result<(), String>) {
        let mut status = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match result {
            Ok(()) => {
                status.registered = true;
                status.last_error = None;
            }
            Err(error) => {
                status.registered = false;
                status.last_error = Some(error.clone());
            }
        }
    }

    fn record_error(&self, error: String) {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .last_error = Some(error);
    }

    fn snapshot(&self) -> ToastStatusData {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

impl ToastStatusData {
    fn to_value(&self) -> Value {
        serde_json::json!({
            "registered": self.registered,
            "last_error": self.last_error.clone(),
        })
    }
}

/// Exit-save failure that may have been emitted before the main window (and
/// its frontend listener) existed. Drained by `take_pending_save_error`.
#[derive(Default)]
struct PendingSaveError(std::sync::Mutex<Option<String>>);

impl PendingSaveError {
    fn store(&self, error: String) {
        *self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(error);
    }

    fn take(&self) -> Option<String> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
    }
}

/// Physical-pixel rectangle shared by monitor bounds and window placement.
/// Tauri reports monitor, position and size values in physical pixels, so
/// keeping geometry in this type avoids converting through logical pixels with
/// a guessed scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PhysicalRect {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

impl PhysicalRect {
    fn from_position_size(
        position: tauri::PhysicalPosition<i32>,
        size: tauri::PhysicalSize<u32>,
    ) -> Self {
        Self {
            x: position.x,
            y: position.y,
            width: size.width,
            height: size.height,
        }
    }

    fn from_monitor(monitor: &tauri::Monitor) -> Self {
        Self::from_position_size(*monitor.position(), *monitor.size())
    }

    fn position(self) -> tauri::PhysicalPosition<i32> {
        tauri::PhysicalPosition::new(self.x, self.y)
    }

    fn size(self) -> tauri::PhysicalSize<u32> {
        tauri::PhysicalSize::new(self.width, self.height)
    }
}

/// Last known ordinary (non-minimized, non-maximized) main-window rectangle
/// plus whether the window was maximized when hidden. Keeping them separate
/// stops a maximized window from overwriting the normal rectangle with its
/// full-screen size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct MainPlacementData {
    normal: Option<PhysicalRect>,
    maximized: bool,
}

#[derive(Default)]
struct MainPlacement(std::sync::Mutex<MainPlacementData>);

/// Persisted placement of the floating overview panel. Stored as JSON beside
/// the other portable data (db/ next to the executable) so it survives restart
/// and follows the portable layout. `remember` defaults to true; users can
/// switch it off to make every open dock to the main window's right.
#[derive(Debug, Clone, PartialEq, Eq)]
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
    fn saved_rect(&self) -> Option<PhysicalRect> {
        Some(PhysicalRect {
            x: self.x?,
            y: self.y?,
            width: self.width?,
            height: self.height?,
        })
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
    /// Read-modify-write under one lock. The new value is persisted with a
    /// temp file + rename before it replaces the in-memory value, so a
    /// concurrent reset/disable can never be overwritten by a stale snapshot
    /// and a failed write leaves both memory and the old file untouched.
    fn update<F, R>(&self, update: F) -> Result<R, String>
    where
        F: FnOnce(&mut PanelPlacement) -> R,
    {
        let mut guard = self.value.lock().unwrap();
        let mut next = guard.clone();
        let output = update(&mut next);
        if next != *guard {
            self.persist(&next)?;
            *guard = next;
        }
        Ok(output)
    }
    fn persist(&self, value: &PanelPlacement) -> Result<(), String> {
        if let Some(parent) = self.file.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let text = serde_json::to_string_pretty(&value.to_value()).map_err(|e| e.to_string())?;
        let mut tmp = self.file.as_os_str().to_os_string();
        tmp.push(".tmp");
        let tmp = std::path::PathBuf::from(tmp);
        std::fs::write(&tmp, text).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            e.to_string()
        })?;
        std::fs::rename(&tmp, &self.file).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            e.to_string()
        })?;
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
async fn list_todos(
    state: tauri::State<'_, Arc<TodoStore>>,
) -> Result<Vec<TodoItem>, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.list_active())
        .await
        .map_err(|e| e.to_string())
}
#[tauri::command]
async fn list_completed_todos(
    state: tauri::State<'_, Arc<TodoStore>>,
) -> Result<Vec<TodoItem>, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.list_completed())
        .await
        .map_err(|e| e.to_string())
}
#[tauri::command]
async fn list_archived_todos(
    state: tauri::State<'_, Arc<TodoStore>>,
) -> Result<Vec<TodoItem>, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.list_archived())
        .await
        .map_err(|e| e.to_string())
}
#[tauri::command]
async fn archive_completed_todos(state: tauri::State<'_, Arc<TodoStore>>) -> Result<u32, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.archive_completed())
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn set_todo_archived(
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
async fn get_todo_summary(
    state: tauri::State<'_, Arc<TodoStore>>,
) -> Result<TodoSummary, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.summary())
        .await
        .map_err(|e| e.to_string())
}
#[tauri::command]
async fn get_todo_subtrees(
    state: tauri::State<'_, Arc<TodoStore>>,
    ids: Vec<String>,
) -> Result<Vec<TodoItem>, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.subtrees_by_ids(&ids))
        .await
        .map_err(|e| e.to_string())
}
#[tauri::command]
async fn create_todo(
    state: tauri::State<'_, Arc<TodoStore>>,
    input: TodoInput,
) -> Result<TodoItem, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.create(input))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn update_todo(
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
async fn set_todo_done(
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
async fn delete_todo(state: tauri::State<'_, Arc<TodoStore>>, id: String) -> Result<u32, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.delete(&id))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn clear_done_todos(state: tauri::State<'_, Arc<TodoStore>>) -> Result<u32, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.clear_done())
        .await
        .map_err(|e| e.to_string())?
}
/// Clear completed (not archived) todos after writing the same recovery
/// snapshot used before imports. A snapshot failure aborts the clear in core.
#[tauri::command]
async fn clear_done_todos_with_snapshot(
    state: tauri::State<'_, Arc<TodoStore>>,
) -> Result<u32, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.clear_done_with_snapshot())
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn clear_archived_todos(state: tauri::State<'_, Arc<TodoStore>>) -> Result<u32, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.clear_archived())
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn clear_archived_todos_with_snapshot(
    state: tauri::State<'_, Arc<TodoStore>>,
) -> Result<u32, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.clear_archived_with_snapshot())
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn reorder_todo_children(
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
async fn export_todos(state: tauri::State<'_, Arc<TodoStore>>) -> Result<String, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.export_json())
        .await
        .map_err(|e| e.to_string())?
}
/// Count what a todo import would replace. Read-only: the live list and its
/// snapshot are untouched until the user confirms the import.
#[tauri::command]
async fn preview_todo_import(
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
async fn import_todos(
    state: tauri::State<'_, Arc<TodoStore>>,
    text: String,
) -> Result<usize, String> {
    check_todo_import_size(&text)?;
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.import_json_with_snapshot(&text))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn restore_todos_snapshot(state: tauri::State<'_, Arc<TodoStore>>) -> Result<usize, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.restore_todos_snapshot())
        .await
        .map_err(|e| e.to_string())?
}
// ---- Meetings ---------------------------------------------------------------
// Meetings live in their own small store/file so adding them leaves the todo
// schema, import/export and snapshot behavior untouched.
#[tauri::command]
fn list_meetings(state: tauri::State<'_, Arc<MeetingStore>>) -> Vec<MeetingItem> {
    state.list()
}
#[tauri::command]
async fn create_meeting(
    state: tauri::State<'_, Arc<MeetingStore>>,
    input: MeetingInput,
) -> Result<MeetingItem, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.create(input))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn update_meeting(
    state: tauri::State<'_, Arc<MeetingStore>>,
    id: String,
    input: MeetingInput,
) -> Result<MeetingItem, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.update(&id, input))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn delete_meeting(
    state: tauri::State<'_, Arc<MeetingStore>>,
    id: String,
) -> Result<u32, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.delete(&id))
        .await
        .map_err(|e| e.to_string())?
}

/// Load reminder settings from `file`. Only a missing file (never configured)
/// uses the enabled defaults; a corrupt or unreadable file is a different
/// state and falls back to disabled so it can never re-enable reminders the
/// user switched off.
fn load_reminder_settings(file: &std::path::Path) -> todo_reminder::ReminderSettings {
    let fallback_disabled = || {
        todo_reminder::ReminderSettings {
            enabled: false,
            ..Default::default()
        }
        .clamped()
    };
    match std::fs::read_to_string(file) {
        Ok(text) => match serde_json::from_str::<todo_reminder::ReminderSettings>(&text) {
            Ok(settings) => settings.clamped(),
            Err(error) => {
                flowdesk::log::log_warn(
                    "reminders",
                    &format!(
                        "读取提醒设置失败（{}），已按关闭提醒处理：{error}",
                        file.display()
                    ),
                );
                fallback_disabled()
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            todo_reminder::ReminderSettings::default().clamped()
        }
        Err(error) => {
            flowdesk::log::log_warn(
                "reminders",
                &format!(
                    "读取提醒设置失败（{}），已按关闭提醒处理：{error}",
                    file.display()
                ),
            );
            fallback_disabled()
        }
    }
}

/// Write reminder settings atomically (temp file + rename) so a crash or
/// failed write leaves the previous `reminders.json` intact.
fn save_reminder_settings(
    file: &std::path::Path,
    value: todo_reminder::ReminderSettings,
) -> Result<(), String> {
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?;
    let mut tmp = file.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp);
    std::fs::write(&tmp, text).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })?;
    std::fs::rename(&tmp, file).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })?;
    Ok(())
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
        let mut current = self.value.lock().unwrap();
        save_reminder_settings(&self.file, value)?;
        *current = value;
        self.live.send_replace(value);
        Ok(())
    }
}

/// Send one desktop notification now. Used by `--notify-test` to prove the
/// whole toast path (app id, plugin, Windows delivery) works — a dropped toast
/// is otherwise silent, which reads as "reminders are broken".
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
async fn add_todo_progress(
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
async fn update_todo_progress(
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
async fn delete_todo_progress(
    state: tauri::State<'_, Arc<TodoStore>>,
    id: String,
    index: usize,
) -> Result<TodoItem, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.delete_progress(&id, index))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn get_status(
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
fn get_store_health(
    todo: tauri::State<'_, Arc<TodoStore>>,
    meetings: tauri::State<'_, Arc<MeetingStore>>,
) -> Vec<StoreHealth> {
    vec![todo.health(), meetings.health()]
}
/// Drain an exit-save failure stored while the main window did not exist.
#[tauri::command]
fn take_pending_save_error(state: tauri::State<'_, PendingSaveError>) -> Option<String> {
    state.take()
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
        "hasSaved": p.saved_rect().is_some(),
    }))
}
#[tauri::command]
fn set_panel_remember(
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
fn reset_panel_placement(state: tauri::State<'_, PanelPlacementState>) -> Result<(), String> {
    state.update(|value| {
        value.x = None;
        value.y = None;
        value.width = None;
        value.height = None;
    })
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

/// Deterministic desktop interactions reported as `ok`. `tray_visible` is
/// deliberately not part of it: Windows 11 hides new tray icons in the
/// overflow area, so the OS controls that field independently of app health.
fn interactions_ok(
    pause_toggled: bool,
    panel_visible: bool,
    main_restored: bool,
    tray_registered: bool,
) -> bool {
    pause_toggled && panel_visible && main_restored && tray_registered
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
        // Stay inside the 366-day report range accepted by validate_range.
        rt.network_report("2000-01-01", "2000-12-31")
            .map(|report| report["days"].is_array() && report["selection"]["mode"] == "auto")
    })
    .await
    .map_err(|e| e.to_string())?
    .unwrap_or(false);
    let ok = interactions_ok(toggled, panel_visible, restored, tray_registered);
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
        // (-32000,-32000 on Windows) and a maximized window reports its
        // full-screen rectangle; neither may replace the normal restore
        // rectangle. Keep the maximized flag separate, and always update the
        // pair under one lock.
        let minimized = window.is_minimized().unwrap_or(false);
        let maximized = window.is_maximized().unwrap_or(false);
        let normal_rect = if !minimized && !maximized {
            match (window.outer_position(), window.inner_size()) {
                (Ok(position), Ok(size)) => {
                    Some(PhysicalRect::from_position_size(position, size))
                }
                _ => None,
            }
        } else {
            None
        };
        let state = app.state::<MainPlacement>();
        let mut placement = state.0.lock().unwrap();
        *placement = record_main_placement(*placement, normal_rect, minimized, maximized);
    } else if label == "overview-panel" {
        if let (Ok(position), Ok(size)) = (window.outer_position(), window.inner_size()) {
            let result = app.state::<PanelPlacementState>().update(|placement| {
                if placement.remember {
                    placement.x = Some(position.x);
                    placement.y = Some(position.y);
                    placement.width = Some(size.width);
                    placement.height = Some(size.height);
                }
            });
            if let Err(error) = result {
                flowdesk::log::log_error(
                    "desktop",
                    &format!("Failed to persist overview panel placement: {error}"),
                );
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
        let saved = *app.state::<MainPlacement>().0.lock().unwrap();
        let plan = plan_main_restore(saved, &monitor_rects(&window));
        // Pull the remembered rectangle back inside a connected monitor: the
        // display it was saved on may have been disconnected. A maximized
        // window is only maximized after restoring its ordinary rectangle so
        // un-maximizing returns to the real size instead of the maximized one.
        if let Some(rect) = plan.rect {
            let _ = window.set_position(rect.position());
            let _ = window.set_size(rect.size());
        }
        if plan.maximize {
            let _ = window.maximize();
        }
        window
    };
    window.show().map_err(|e| e.to_string())?;
    if window.is_minimized().unwrap_or(false) {
        window.unminimize().map_err(|e| e.to_string())?;
    }
    window.set_focus().map_err(|e| e.to_string())
}
fn show_overview_panel(app: &tauri::AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("overview-panel") {
        window.show().map_err(|e| e.to_string())?;
        window.unminimize().map_err(|e| e.to_string())?;
        window.set_focus().map_err(|e| e.to_string())?;
        return Ok(());
    }

    // Use the same WebView2 data directory as the main window so both share
    // one WebView2 environment (different data dirs are rejected with 0x800700AA).
    let data_dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    let builder = tauri::WebviewWindowBuilder::new(
        app,
        "overview-panel",
        tauri::WebviewUrl::App("index.html#panel".into()),
    )
    .data_directory(data_dir)
    .title("FlowDesk · 悬浮总览")
    .inner_size(PANEL_WIDTH, PANEL_HEIGHT)
    .min_inner_size(PANEL_MIN_WIDTH, PANEL_MIN_HEIGHT)
    .resizable(true)
    .decorations(false)
    .transparent(true)
    .background_color(tauri::utils::config::Color(0, 0, 0, 0))
    .always_on_top(true)
    .skip_taskbar(true)
    .shadow(false)
    .focused(true)
    .visible(false);

    // Build first, then apply the target rectangle in physical pixels.
    // WebviewWindowBuilder's position/inner_size are logical, which required
    // guessing the scale factor (wrong when the main window is hidden or on
    // another DPI display); set_position/set_size take physical pixels.
    let window = builder.build().map_err(|e| e.to_string())?;
    let placement = app.state::<PanelPlacementState>().get();
    let saved = placement
        .remember
        .then(|| placement.saved_rect())
        .flatten();
    let monitors = monitor_rects(&window);
    let scale = window.scale_factor().unwrap_or(1.0);
    let target = if let Some(saved) = saved {
        clamp_panel_rect(saved, &monitors, scale)
    } else if let Some(main) = app.get_webview_window("main") {
        let main_rect = match (main.outer_position(), main.outer_size()) {
            (Ok(position), Ok(size)) => Some(PhysicalRect::from_position_size(position, size)),
            _ => None,
        };
        let main_scale = main.scale_factor().unwrap_or(scale);
        main_rect.and_then(|main_rect| dock_panel_rect(main_rect, &monitors, main_scale))
    } else {
        None
    };
    if let Some(rect) = target {
        window
            .set_position(rect.position())
            .map_err(|e| e.to_string())?;
        window.set_size(rect.size()).map_err(|e| e.to_string())?;
    }
    window.show().map_err(|e| e.to_string())?;
    window.set_focus().map_err(|e| e.to_string())?;
    Ok(())
}

const PANEL_WIDTH: f64 = 440.0;
const PANEL_HEIGHT: f64 = 620.0;
const PANEL_MIN_WIDTH: f64 = 400.0;
const PANEL_MIN_HEIGHT: f64 = 560.0;
/// Margin kept between a docked panel and the monitor edges, in logical px.
const PANEL_DOCK_MARGIN: f64 = 16.0;
/// Gap between the main window's right edge and a docked panel, in logical px.
const PANEL_DOCK_GAP: f64 = 20.0;
/// Top offset of a docked panel from the main window's top edge, in logical px.
const PANEL_DOCK_TOP: f64 = 72.0;

fn monitor_rects(window: &tauri::WebviewWindow) -> Vec<PhysicalRect> {
    window
        .available_monitors()
        .map(|monitors| monitors.iter().map(PhysicalRect::from_monitor).collect())
        .unwrap_or_default()
}

fn nearest_monitor(rect: PhysicalRect, monitors: &[PhysicalRect]) -> Option<PhysicalRect> {
    let center_x = rect.x as i64 * 2 + rect.width as i64;
    let center_y = rect.y as i64 * 2 + rect.height as i64;
    monitors
        .iter()
        .copied()
        .min_by_key(|monitor| {
            let monitor_x = monitor.x as i64 * 2 + monitor.width as i64;
            let monitor_y = monitor.y as i64 * 2 + monitor.height as i64;
            let dx = monitor_x - center_x;
            let dy = monitor_y - center_y;
            dx * dx + dy * dy
        })
}

fn valid_scale(scale: f64) -> f64 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

/// Clamp a remembered panel rectangle (physical pixels) onto its nearest
/// connected monitor. The saved width/height are kept in physical pixels but
/// bounded to the panel's logical minimum size and the monitor size.
fn clamp_panel_rect(
    rect: PhysicalRect,
    monitors: &[PhysicalRect],
    scale: f64,
) -> Option<PhysicalRect> {
    let monitor = nearest_monitor(rect, monitors)?;
    let scale = valid_scale(scale);
    let min_width = (PANEL_MIN_WIDTH * scale).round().max(1.0) as u32;
    let min_height = (PANEL_MIN_HEIGHT * scale).round().max(1.0) as u32;
    let width = rect.width.max(min_width).min(monitor.width.max(1));
    let height = rect.height.max(min_height).min(monitor.height.max(1));
    let max_x = monitor
        .x
        .saturating_add(monitor.width.saturating_sub(width) as i32);
    let max_y = monitor
        .y
        .saturating_add(monitor.height.saturating_sub(height) as i32);
    Some(PhysicalRect {
        x: rect.x.clamp(monitor.x, max_x),
        y: rect.y.clamp(monitor.y, max_y),
        width,
        height,
    })
}

/// Place a not-yet-positioned panel beside the main window's right edge on
/// the monitor holding the main window. All coordinates are physical pixels;
/// `scale` converts the logical design constants to physical pixels.
fn dock_panel_rect(
    main: PhysicalRect,
    monitors: &[PhysicalRect],
    scale: f64,
) -> Option<PhysicalRect> {
    let monitor = nearest_monitor(main, monitors)?;
    let scale = valid_scale(scale);
    let width = ((PANEL_WIDTH * scale).round().max(1.0) as u32).min(monitor.width.max(1));
    let height = ((PANEL_HEIGHT * scale).round().max(1.0) as u32).min(monitor.height.max(1));
    let margin = (PANEL_DOCK_MARGIN * scale).round() as i32;
    let gap = (PANEL_DOCK_GAP * scale).round() as i32;
    let top = (PANEL_DOCK_TOP * scale).round() as i32;
    let raw_x = main
        .x
        .saturating_add(main.width as i32)
        .saturating_sub(width as i32)
        .saturating_sub(gap);
    let raw_y = main.y.saturating_add(top);
    let min_x = monitor.x.saturating_add(margin);
    let max_x = monitor
        .x
        .saturating_add(monitor.width.saturating_sub(width) as i32)
        .saturating_sub(margin);
    let min_y = monitor.y.saturating_add(margin);
    let max_y = monitor
        .y
        .saturating_add(monitor.height.saturating_sub(height) as i32)
        .saturating_sub(margin);
    let x = if min_x <= max_x {
        raw_x.clamp(min_x, max_x)
    } else {
        monitor.x
    };
    let y = if min_y <= max_y {
        raw_y.clamp(min_y, max_y)
    } else {
        monitor.y
    };
    Some(PhysicalRect {
        x,
        y,
        width,
        height,
    })
}

/// Fold one hide/destroy observation into the persisted main-window placement.
/// A minimized window's off-screen restore position and a maximized window's
/// full-screen rectangle must never overwrite the normal restore rectangle.
fn record_main_placement(
    current: MainPlacementData,
    normal_rect: Option<PhysicalRect>,
    minimized: bool,
    maximized: bool,
) -> MainPlacementData {
    if minimized {
        return current;
    }
    MainPlacementData {
        normal: if maximized {
            current.normal
        } else {
            normal_rect.or(current.normal)
        },
        maximized,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MainRestorePlan {
    rect: Option<PhysicalRect>,
    maximize: bool,
}

/// Decide what to apply when recreating the main window. The saved normal
/// rectangle (if any) is clamped into a connected monitor; a maximized window
/// is only maximized afterwards so un-maximizing returns to the normal
/// rectangle instead of the maximized size.
fn plan_main_restore(saved: MainPlacementData, monitors: &[PhysicalRect]) -> MainRestorePlan {
    let rect = saved.normal.map(|rect| {
        let position = clamp_main_position(rect.position(), monitors);
        PhysicalRect {
            x: position.x,
            y: position.y,
            ..rect
        }
    });
    MainRestorePlan {
        rect,
        maximize: saved.maximized,
    }
}

/// Clamp a physical-pixel main-window position into the bounds of a connected
/// monitor (nearest by center distance), keeping at least the title-bar area
/// visible: allow up to (width - 80, height - 40). Falls back to the input
/// unchanged when no monitor reports usable bounds.
fn clamp_main_position(
    position: tauri::PhysicalPosition<i32>,
    monitors: &[PhysicalRect],
) -> tauri::PhysicalPosition<i32> {
    let Some(chosen) = nearest_monitor(
        PhysicalRect {
            x: position.x,
            y: position.y,
            width: 1,
            height: 1,
        },
        monitors,
    ) else {
        return position;
    };
    let max_x = chosen
        .x
        .saturating_add(chosen.width as i32)
        .saturating_sub(80)
        .max(chosen.x);
    let max_y = chosen
        .y
        .saturating_add(chosen.height as i32)
        .saturating_sub(40)
        .max(chosen.y);
    tauri::PhysicalPosition::new(
        position.x.clamp(chosen.x, max_x),
        position.y.clamp(chosen.y, max_y),
    )
}

/// Exit code for `--notify-test`: 0 when registration/toast succeeded, 3 when
/// it failed. App startup failures still exit with code 4.
fn notify_exit_code(ok: bool) -> i32 {
    if ok {
        0
    } else {
        3
    }
}

/// Route a startup result to the normal user-facing error path and non-zero
/// exit without ever returning `Err` to Tauri's setup hook (which would panic
/// with "Failed to setup app").
fn finish_setup(result: Result<(), String>, report: impl FnOnce(&str), exit: impl FnOnce(i32)) {
    if let Err(error) = result {
        report(&format!(
            "启动 FlowDesk 失败：{error}\n请检查上面列出的数据库路径和进程权限。未删除或替换已有数据库。"
        ));
        exit(1);
    }
}

fn init_desktop(
    handle: &tauri::AppHandle,
    isolated_root: Option<std::path::PathBuf>,
    runtime_mode: RuntimeMode,
    smoke: bool,
    interactive: bool,
    resource_test: bool,
    tray_only: bool,
) -> Result<(), String> {
    // Portable layout: config.json and logs live beside the executable, and
    // databases live in the sibling `db` directory. Verification modes use an
    // isolated temp root and default config.
    let dir = match &isolated_root {
        Some(root) => root.clone(),
        None => std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|p| p.to_path_buf()))
            .ok_or_else(|| "无法定位可执行文件目录".to_string())?,
    };
    let rt = tauri::async_runtime::block_on(Runtime::start_with_mode(
        dir,
        runtime_mode,
        !smoke,
    ))
    .map_err(|error| error.to_string())?;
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
    handle.manage(DesktopState(
        rt,
        smoke && !interactive,
        !smoke,
        AtomicBool::new(false),
    ));
    handle.manage(MainPlacement::default());
    handle.manage(PanelPlacementState::load(panel_placement_file));
    let todo_store = Arc::new(TodoStore::load(todo_file.clone()));
    handle.manage(todo_store.clone());
    let meeting_store = Arc::new(MeetingStore::load(meeting_file));
    handle.manage(meeting_store);
    handle.manage(ui_events::UiEvents::default());
    handle.manage(DesktopActions::start(handle.clone()));
    handle.manage(ToastStatus::default());
    handle.manage(PendingSaveError::default());

    // Desktop reminders. The loop is deadline-driven (it sleeps until the next
    // due moment or a list change), so an idle list costs no wake-ups and
    // tray-only mode still gets its reminders. A toast is dropped silently
    // when the app id is unregistered, so this has to happen before any
    // reminder can fire.
    let registration = std::env::current_exe()
        .map_err(|error| error.to_string())
        .and_then(|exe| toast_identity::register(&handle.config().identifier, "FlowDesk", &exe));
    handle.state::<ToastStatus>().set_registration(&registration);
    if let Err(error) = registration {
        flowdesk::log::log_error("toast", &format!("注册通知标识失败：{error}"));
    }
    let reminder_file = data_dir_for_reminders.join("reminders.json");
    let reminder_settings = load_reminder_settings(&reminder_file);
    let app_handle = handle.clone();
    // Spawn on the app's own runtime: `setup` runs synchronously, so
    // `tokio::spawn` here would panic with "no reactor running".
    let (reminder_tx, reminder_rx) = tokio::sync::watch::channel(reminder_settings);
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
                let message = format!("发送桌面提醒失败：{error}");
                flowdesk::log::log_error("toast", &message);
                app_handle.state::<ToastStatus>().record_error(message);
            }
        },
    ));
    handle.manage(ReminderState {
        file: reminder_file,
        value: std::sync::Mutex::new(reminder_settings),
        live: reminder_tx,
    });

    let open = MenuItem::with_id(handle, "show", "打开 FlowDesk", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let overview = MenuItem::with_id(handle, "overview", "打开悬浮总览", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let pause = MenuItem::with_id(handle, "pause", "暂停 / 继续采集", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let quit = MenuItem::with_id(handle, "quit", "保存并退出", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let menu = Menu::with_items(handle, &[&open, &overview, &pause, &quit])
        .map_err(|e| e.to_string())?;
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
    let tray = tray.build(handle).map_err(|e| e.to_string())?;
    tray.set_visible(true).map_err(|e| e.to_string())?;
    handle.manage(tray);
    if resource_test {
        eprintln!("Resource test ready");
        let handle = handle.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(15)).await;
            handle.exit(0);
        });
    }
    // The main window starts hidden in tauri.conf.json so a failed startup
    // never flashes a blank window before report_error. Show it only when this
    // launch is supposed to display it: not tray-only/resource test mode, and
    // not the non-interactive smoke run.
    if !tray_only && !(smoke && !interactive) {
        show(handle)?;
    }
    Ok(())
}

fn main() {
    // Resolve verification roots and install the crash logger before any early
    // exit or runtime construction, so panics in every path are recorded.
    // Manual interaction verification gets an isolated DB and no global input hooks.
    let interactive = std::env::args().any(|a| a == "--interaction-test");
    let resource_test = std::env::args().any(|a| a == "--resource-test");
    let tray_only = resource_test || std::env::args().any(|a| a == "--tray");
    let smoke = interactive || std::env::args().any(|a| a == "--smoke-test");
    // Smoke/resource verification always runs under an isolated temp root and
    // ignores user config, cwd databases and WebView profile env overrides.
    let isolated_root = (smoke || resource_test)
        .then(|| std::env::temp_dir().join(format!("flowdesk-smoke-{}", std::process::id())));
    flowdesk::log::install_panic_logger(
        &crash_log_path(isolated_root.as_deref()),
        flowdesk::log::CRASH_LOG_MAX_BYTES,
    );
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
    // reminder scheduler. `--dry-run` only verifies registration and prints the
    // same notify_ok line without creating a window or showing a notification.
    if std::env::args().any(|a| a == "--notify-test") {
        let context = tauri::generate_context!();
        if std::env::args().any(|a| a == "--dry-run") {
            let result = std::env::current_exe()
                .map_err(|error| error.to_string())
                .and_then(|exe| {
                    toast_identity::register(&context.config().identifier, "FlowDesk", &exe)
                });
            match &result {
                Ok(()) => println!("notify_ok=true dry_run=true"),
                Err(error) => {
                    flowdesk::log::log_error("toast", &format!("注册通知标识失败：{error}"));
                    eprintln!("注册通知标识失败：{error}");
                    println!("notify_ok=false dry_run=true error={error}");
                }
            }
            std::process::exit(notify_exit_code(result.is_ok()));
        }
        let registration_error = Arc::new(std::sync::Mutex::new(None::<String>));
        let setup_registration_error = registration_error.clone();
        let app = tauri::Builder::default()
            .plugin(tauri_plugin_notification::init())
            .setup(move |app| {
                if let Err(error) = std::env::current_exe()
                    .map_err(|error| error.to_string())
                    .and_then(|exe| {
                        toast_identity::register(&app.config().identifier, "FlowDesk", &exe)
                    })
                {
                    flowdesk::log::log_error("toast", &format!("注册通知标识失败：{error}"));
                    eprintln!("注册通知标识失败：{error}");
                    *setup_registration_error
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(error);
                }
                let handle = app.handle().clone();
                let delivery_registration_error = registration_error.clone();
                tauri::async_runtime::spawn(async move {
                    // Give Windows a moment to settle the app id before the toast.
                    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
                    let result = deliver_toast(
                        &handle,
                        "FlowDesk 提醒测试",
                        "如果你看到这条通知，桌面提醒可以正常工作。",
                    );
                    let registration_error = delivery_registration_error
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .clone();
                    if let Err(error) = &result {
                        println!("notify_ok=false error={error}");
                    }
                    if let Some(error) = &registration_error {
                        println!("notify_ok=false registration_error={error}");
                    }
                    if result.is_ok() && registration_error.is_none() {
                        println!("notify_ok=true");
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
                    handle.exit(notify_exit_code(
                        result.is_ok() && registration_error.is_none(),
                    ));
                });
                Ok(())
            })
            .build(context);
        match app {
            Ok(app) => app.run(|_, _| {}),
            Err(error) => {
                eprintln!("无法启动通知测试：{error}");
                std::process::exit(4);
            }
        }
        return;
    }
    if let Err(error) = startup::verify_permissions() {
        startup::report_error(&error);
        std::process::exit(1);
    }
    let async_runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(4)
        .thread_keep_alive(std::time::Duration::from_secs(10))
        .enable_all()
        .build()
        .expect("Cannot start async runtime");
    tauri::async_runtime::set(async_runtime.handle().clone());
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
            get_store_health,
            take_pending_save_error,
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
            let result = init_desktop(
                app.handle(),
                isolated_root,
                runtime_mode,
                smoke,
                interactive,
                resource_test,
                tray_only,
            );
            finish_setup(result, startup::report_error, |code| {
                std::process::exit(code);
            });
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
                        flowdesk::log::log_error(
                            "desktop",
                            &format!("退出时保存失败: {error}"),
                        );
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
                        flowdesk::log::log_error(
                            "desktop",
                            &format!("退出时保存失败: {error}"),
                        );
                        // The recreated main window loads asynchronously, so
                        // persist the error for the frontend to drain after it
                        // registers its listener.
                        if let Some(pending) = handle.try_state::<PendingSaveError>() {
                            pending.store(error.clone());
                        }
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

    fn rect(x: i32, y: i32, width: u32, height: u32) -> PhysicalRect {
        PhysicalRect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn remembered_panel_on_hidpi_stays_physical_when_main_is_absent() {
        let monitors = [rect(0, 0, 2880, 1800)];
        let saved = PanelPlacement {
            remember: true,
            x: Some(660),
            y: Some(120),
            width: Some(660),
            height: Some(930),
        };
        let clamped = clamp_panel_rect(saved.saved_rect().unwrap(), &monitors, 1.5).unwrap();
        assert_eq!(clamped, rect(660, 120, 660, 930));
    }

    #[test]
    fn remembered_panel_is_clamped_onto_negative_origin_secondary_monitor() {
        let monitors = [rect(0, 0, 1920, 1080), rect(-1920, 0, 1920, 1080)];
        let saved = rect(-2100, 1000, 800, 800);
        let clamped = clamp_panel_rect(saved, &monitors, 1.0).unwrap();
        assert_eq!(clamped, rect(-1920, 280, 800, 800));
        assert!(clamped.x >= -1920 && clamped.x < 0);
        assert!(clamped.y >= 0 && clamped.y + clamped.height as i32 <= 1080);
    }

    #[test]
    fn remembered_panel_from_disconnected_monitor_moves_to_remaining_monitor() {
        let monitors = [rect(0, 0, 1920, 1080)];
        let saved = rect(3000, 200, 600, 700);
        let clamped = clamp_panel_rect(saved, &monitors, 1.0).unwrap();
        assert_eq!(clamped, rect(1320, 200, 600, 700));
    }

    #[test]
    fn remembered_panel_enforces_logical_minimum_and_monitor_bounds() {
        let monitors = [rect(0, 0, 1920, 1080)];
        let tiny = clamp_panel_rect(rect(10, 10, 100, 100), &monitors, 1.0).unwrap();
        assert_eq!(tiny, rect(10, 10, 400, 560));
        let huge = clamp_panel_rect(rect(-500, -500, 5000, 5000), &monitors, 1.0).unwrap();
        assert_eq!(huge, rect(0, 0, 1920, 1080));
    }

    #[test]
    fn dock_targets_negative_origin_monitor_in_physical_pixels() {
        let monitors = [rect(0, 0, 1920, 1080), rect(-1920, 0, 1920, 1080)];
        let main = rect(-1600, 100, 1200, 800);
        let docked = dock_panel_rect(main, &monitors, 1.5).unwrap();
        assert_eq!(docked, rect(-1090, 126, 660, 930));
        assert!(docked.x < 0);
        assert!(docked.x >= -1920);
        assert!(docked.x + docked.width as i32 <= 0);
        assert!(docked.y >= 0 && docked.y + docked.height as i32 <= 1080);
    }

    #[test]
    fn maximized_hide_keeps_previous_normal_rect_and_maximize_flag() {
        let normal = rect(100, 100, 1440, 960);
        let current = MainPlacementData {
            normal: Some(normal),
            maximized: false,
        };
        let maximized =
            record_main_placement(current, Some(rect(0, 0, 1920, 1040)), false, true);
        assert_eq!(
            maximized,
            MainPlacementData {
                normal: Some(normal),
                maximized: true,
            }
        );
        let plan = plan_main_restore(maximized, &[rect(0, 0, 1920, 1080)]);
        assert_eq!(
            plan,
            MainRestorePlan {
                rect: Some(normal),
                maximize: true,
            }
        );
    }

    #[test]
    fn maximized_without_normal_rect_only_restores_maximized() {
        let saved = record_main_placement(MainPlacementData::default(), None, false, true);
        assert_eq!(
            saved,
            MainPlacementData {
                normal: None,
                maximized: true,
            }
        );
        let plan = plan_main_restore(saved, &[rect(0, 0, 1920, 1080)]);
        assert_eq!(
            plan,
            MainRestorePlan {
                rect: None,
                maximize: true,
            }
        );
    }

    #[test]
    fn minimized_hide_keeps_placement_and_normal_hide_updates_it() {
        let normal = rect(100, 100, 1440, 960);
        let current = MainPlacementData {
            normal: Some(normal),
            maximized: true,
        };
        let minimized = record_main_placement(current, None, true, false);
        assert_eq!(minimized, current);

        let next = rect(200, 150, 1200, 800);
        let updated = record_main_placement(current, Some(next), false, false);
        assert_eq!(
            updated,
            MainPlacementData {
                normal: Some(next),
                maximized: false,
            }
        );
    }

    #[test]
    fn restore_plan_clamps_normal_rect_to_connected_monitor() {
        let saved = MainPlacementData {
            normal: Some(rect(3000, 200, 1440, 960)),
            maximized: false,
        };
        let plan = plan_main_restore(saved, &[rect(0, 0, 1920, 1080)]);
        assert_eq!(plan.rect, Some(rect(1840, 200, 1440, 960)));
        assert!(!plan.maximize);
        assert_eq!(
            clamp_main_position(
                tauri::PhysicalPosition::new(-3000, 900),
                &[rect(-1920, 0, 1920, 1080)]
            ),
            tauri::PhysicalPosition::new(-1920, 900)
        );
    }

    #[test]
    fn concurrent_disable_and_worker_coordinate_update_keep_remember_false() {
        let root = std::env::temp_dir().join(format!(
            "flowdesk-panel-concurrent-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("panel-placement.json");
        let state = std::sync::Arc::new(PanelPlacementState::load(file.clone()));
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));

        let disable_state = state.clone();
        let disable_barrier = barrier.clone();
        let disable = std::thread::spawn(move || {
            disable_barrier.wait();
            disable_state
                .update(|placement| {
                    placement.remember = false;
                    placement.x = None;
                    placement.y = None;
                    placement.width = None;
                    placement.height = None;
                })
                .unwrap();
        });
        let worker_state = state.clone();
        let worker_barrier = barrier;
        let worker = std::thread::spawn(move || {
            worker_barrier.wait();
            worker_state
                .update(|placement| {
                    if placement.remember {
                        placement.x = Some(42);
                        placement.y = Some(24);
                        placement.width = Some(440);
                        placement.height = Some(620);
                    }
                })
                .unwrap();
        });
        disable.join().unwrap();
        worker.join().unwrap();

        let final_value = state.get();
        assert!(!final_value.remember);
        assert_eq!(final_value.saved_rect(), None);
        let text = std::fs::read_to_string(&file).unwrap();
        let json: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(json["remember"], Value::Bool(false));
        assert!(json["x"].is_null() && json["width"].is_null());
        assert!(!root.join("panel-placement.json.tmp").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn failed_panel_updates_leave_memory_and_file_untouched_without_temp_files() {
        let root = std::env::temp_dir().join(format!(
            "flowdesk-panel-failure-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("panel-placement.json");
        let tmp = root.join("panel-placement.json.tmp");
        let state = PanelPlacementState::load(file.clone());
        state
            .update(|placement| {
                placement.x = Some(10);
                placement.y = Some(20);
                placement.width = Some(440);
                placement.height = Some(620);
            })
            .unwrap();
        let previous = state.get();
        let before = std::fs::read_to_string(&file).unwrap();

        // Rename failure: the target path is a non-empty directory that
        // replacement cannot overwrite.
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        std::fs::write(file.join("keep"), b"x").unwrap();
        let result = state.update(|placement| {
            placement.remember = false;
            placement.x = None;
        });
        assert!(result.is_err());
        assert_eq!(state.get(), previous);
        assert!(!tmp.exists(), "failed rename must clean up its temp file");
        assert!(file.join("keep").exists());

        // Write failure: the temp path is a directory, so the old file stays.
        std::fs::remove_dir_all(&file).unwrap();
        std::fs::write(&file, &before).unwrap();
        std::fs::create_dir(&tmp).unwrap();
        let result = state.update(|placement| {
            placement.x = Some(99);
            placement.width = Some(500);
        });
        assert!(result.is_err());
        assert_eq!(state.get(), previous);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
        assert!(!tmp.is_file(), "no temp file may remain after a failed write");
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod reminder_settings_tests {
    use super::*;

    struct TempDir(std::path::PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("flowdesk-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn reminder_settings_load_defaults_and_atomic_save() {
        let temp = TempDir::new("reminder-settings-load");
        let missing = temp.path().join("missing.json");
        let defaults = load_reminder_settings(&missing);
        assert!(defaults.enabled);
        assert_eq!(
            defaults.lead_minutes,
            todo_reminder::DEFAULT_LEAD_MINUTES
        );

        let corrupt = temp.path().join("corrupt.json");
        std::fs::write(&corrupt, "{\"enabled\":false").unwrap();
        let failed = load_reminder_settings(&corrupt);
        assert!(!failed.enabled);
        assert_eq!(
            failed.lead_minutes,
            todo_reminder::DEFAULT_LEAD_MINUTES
        );

        let disabled = temp.path().join("disabled.json");
        std::fs::write(&disabled, "{\"enabled\":false}").unwrap();
        let disabled = load_reminder_settings(&disabled);
        assert!(!disabled.enabled);
        assert_eq!(disabled.lead_minutes, 15);

        let partial = temp.path().join("partial.json");
        std::fs::write(&partial, "{\"lead_minutes\":30}").unwrap();
        let partial = load_reminder_settings(&partial);
        assert!(partial.enabled);
        assert_eq!(partial.lead_minutes, 30);

        let low = temp.path().join("low.json");
        std::fs::write(&low, "{\"lead_minutes\":0}").unwrap();
        assert_eq!(
            load_reminder_settings(&low).lead_minutes,
            todo_reminder::MIN_LEAD_MINUTES
        );
        let high = temp.path().join("high.json");
        std::fs::write(&high, "{\"lead_minutes\":999}").unwrap();
        assert_eq!(
            load_reminder_settings(&high).lead_minutes,
            todo_reminder::MAX_LEAD_MINUTES
        );

        let file = temp.path().join("reminders.json");
        let wanted = todo_reminder::ReminderSettings {
            enabled: false,
            lead_minutes: 30,
        };
        save_reminder_settings(&file, wanted).unwrap();
        assert_eq!(load_reminder_settings(&file), wanted);
        assert!(!temp.path().join("reminders.json.tmp").exists());
    }

    #[test]
    fn reminder_save_failure_keeps_old_file_and_memory() {
        let temp = TempDir::new("reminder-settings-failure");
        let file = temp.path().join("reminders.json");
        std::fs::write(&file, "old-settings").unwrap();
        std::fs::create_dir(temp.path().join("reminders.json.tmp")).unwrap();
        let old = todo_reminder::ReminderSettings {
            enabled: true,
            lead_minutes: 15,
        };
        let (tx, rx) = tokio::sync::watch::channel(old);
        let state = ReminderState {
            file: file.clone(),
            value: std::sync::Mutex::new(old),
            live: tx,
        };
        let result = state.save(todo_reminder::ReminderSettings {
            enabled: false,
            lead_minutes: 30,
        });
        assert!(result.is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "old-settings");
        assert_eq!(state.get(), old);
        assert_eq!(*rx.borrow(), old);
        assert!(!temp.path().join("reminders.json.tmp").is_file());
    }
}

#[cfg(test)]
mod startup_helpers_tests {
    use super::*;

    #[test]
    fn notify_exit_code_is_zero_only_on_success() {
        assert_eq!(notify_exit_code(true), 0);
        assert_eq!(notify_exit_code(false), 3);
    }

    #[test]
    fn finish_setup_reports_once_and_exits_nonzero_on_error() {
        let reported = std::cell::RefCell::new(Vec::new());
        let exited = std::cell::RefCell::new(Vec::new());
        finish_setup(
            Err("boom".to_string()),
            |message| reported.borrow_mut().push(message.to_string()),
            |code| exited.borrow_mut().push(code),
        );
        let reported = reported.into_inner();
        assert_eq!(reported.len(), 1);
        assert!(reported[0].contains("启动 FlowDesk 失败：boom"));
        assert!(reported[0].contains("未删除或替换已有数据库"));
        assert_eq!(exited.into_inner(), vec![1]);
    }

    #[test]
    fn finish_setup_leaves_success_untouched() {
        let mut reported = false;
        let mut exited: Option<i32> = None;
        finish_setup(
            Ok(()),
            |_| reported = true,
            |code| exited = Some(code),
        );
        assert!(!reported);
        assert_eq!(exited, None);
    }

    #[test]
    fn interactions_ok_requires_only_deterministic_checks() {
        assert!(interactions_ok(true, true, true, true));
        assert!(!interactions_ok(true, true, true, false));
        assert!(!interactions_ok(false, true, true, true));
        assert!(!interactions_ok(true, false, true, true));
        assert!(!interactions_ok(true, true, false, true));
    }

    #[test]
    fn pending_save_error_take_returns_once_and_latest_write_wins() {
        let pending = PendingSaveError::default();
        assert_eq!(pending.take(), None);
        pending.store("first failure".to_string());
        pending.store("second failure".to_string());
        assert_eq!(pending.take().as_deref(), Some("second failure"));
        assert_eq!(pending.take(), None);
    }

    #[test]
    fn toast_status_records_registration_and_delivery_errors() {
        let status = ToastStatus::default();
        status.set_registration(&Err("register failed".to_string()));
        let snapshot = status.snapshot();
        assert!(!snapshot.registered);
        assert_eq!(snapshot.last_error.as_deref(), Some("register failed"));
        assert_eq!(
            snapshot.to_value(),
            serde_json::json!({"registered": false, "last_error": "register failed"})
        );

        status.set_registration(&Ok(()));
        assert_eq!(
            status.snapshot(),
            ToastStatusData {
                registered: true,
                last_error: None,
            }
        );
        status.record_error("toast failed".to_string());
        let snapshot = status.snapshot();
        assert!(snapshot.registered);
        assert_eq!(snapshot.last_error.as_deref(), Some("toast failed"));
    }

    #[test]
    fn crash_log_path_uses_isolated_root_or_executable_db_dir() {
        let isolated = std::path::Path::new("C:\\temp\\flowdesk-smoke-1");
        assert_eq!(
            crash_log_path(Some(isolated)),
            isolated.join("db").join("crash.log")
        );
        let default = crash_log_path(None);
        assert_eq!(
            default.file_name().and_then(|name| name.to_str()),
            Some("crash.log")
        );
        assert_eq!(
            default
                .parent()
                .and_then(|path| path.file_name())
                .and_then(|name| name.to_str()),
            Some("db")
        );
    }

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
        let source = include_str!("main.rs");
        for name in [
            "list_todos",
            "list_completed_todos",
            "list_archived_todos",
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
