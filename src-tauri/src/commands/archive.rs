use crate::break_reminders::BreakReminderState;
use crate::placement::PanelPlacementState;
use crate::quick_capture::{self, QuickCaptureState};
use crate::reminders::{ReminderState, SnoozeState};
use crate::state::DesktopState;
use crate::tray::TraySettingsState;
use flowdesk::meeting::MeetingStore;
use flowdesk::runtime::{
    ArchivePreview, ArchiveRestoreModuleResult, ArchiveRestoreResult, RestorePointInfo,
    MAX_ARCHIVE_BYTES,
};
use flowdesk::todo::TodoStore;
use std::sync::Arc;
use tauri::Manager;

fn read_archive_file(path: &str) -> Result<Vec<u8>, String> {
    let metadata = std::fs::metadata(path).map_err(|error| format!("读取归档文件失败：{error}"))?;
    if metadata.len() > MAX_ARCHIVE_BYTES as u64 {
        return Err(format!(
            "归档文件过大（最多 {} MB）",
            MAX_ARCHIVE_BYTES / (1024 * 1024)
        ));
    }
    std::fs::read(path).map_err(|error| format!("读取归档文件失败：{error}"))
}

fn reload_desktop_state(app: &tauri::AppHandle) -> Vec<String> {
    let mut warnings = Vec::new();
    if let Some(todo) = app.try_state::<Arc<TodoStore>>() {
        if let Err(error) = todo.reload_from_file() {
            warnings.push(format!("待办列表重新加载失败：{error}"));
        }
    }
    if let Some(meetings) = app.try_state::<Arc<MeetingStore>>() {
        if let Err(error) = meetings.reload_from_file() {
            warnings.push(format!("会议列表重新加载失败：{error}"));
        }
    }
    if let Some(tray) = app.try_state::<TraySettingsState>() {
        if let Err(error) = tray.reload_from_file() {
            warnings.push(format!("托盘设置重新加载失败：{error}"));
        }
    }
    if let Some(reminders) = app.try_state::<ReminderState>() {
        if let Err(error) = reminders.reload_from_file() {
            warnings.push(format!("提醒设置重新加载失败：{error}"));
        }
    }
    if let Some(placement) = app.try_state::<PanelPlacementState>() {
        if let Err(error) = placement.reload_from_file() {
            warnings.push(format!("悬浮窗位置重新加载失败：{error}"));
        }
    }
    if let Some(snoozes) = app.try_state::<SnoozeState>() {
        if let Err(error) = snoozes.reload_from_file() {
            warnings.push(format!("稍后提醒重新加载失败：{error}"));
        }
    }
    if let Some(capture) = app.try_state::<QuickCaptureState>() {
        if let Err(error) = capture.reload_from_file() {
            warnings.push(format!("快速捕获设置重新加载失败：{error}"));
        }
    }
    if let Some(break_reminders) = app.try_state::<Arc<BreakReminderState>>() {
        if let Err(error) =
            break_reminders.reload_from_file(crate::break_reminders::now_secs())
        {
            warnings.push(format!("休息提醒设置重新加载失败：{error}"));
        }
    }
    warnings
}

/// Re-apply the global quick-capture shortcut after an archive restore may
/// have replaced `quick-capture.json`. Registration blocks on a main-thread
/// round trip, so it runs on the blocking pool.
async fn reapply_quick_capture(app: &tauri::AppHandle) {
    let handle = app.clone();
    let _ = tauri::async_runtime::spawn_blocking(move || {
        quick_capture::apply_registration(&handle);
    })
    .await;
}

/// Export one complete `.flowdesk-archive.zip` directly to the path chosen by
/// the user (binary data stays out of the WebView IPC payload).
#[tauri::command]
pub(crate) async fn export_archive_to(
    state: tauri::State<'_, DesktopState>,
    path: String,
) -> Result<(), String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = rt.export_archive()?;
        std::fs::write(&path, bytes).map_err(|error| format!("写入归档文件失败：{error}"))
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Read-only preview of a complete archive chosen by the user.
#[tauri::command]
pub(crate) async fn preview_archive_file(path: String) -> Result<ArchivePreview, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = read_archive_file(&path)?;
        flowdesk::runtime::preview_archive(&bytes)
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Restore a complete archive under maintenance mode, reload the open desktop
/// JSON stores, and report per-module results plus the automatic restore point.
#[tauri::command]
pub(crate) async fn restore_archive_file(
    app: tauri::AppHandle,
    state: tauri::State<'_, DesktopState>,
    path: String,
) -> Result<ArchiveRestoreResult, String> {
    let rt = state.0.clone();
    let mut result = tauri::async_runtime::spawn_blocking(move || {
        let bytes = read_archive_file(&path)?;
        rt.restore_archive_bytes(&bytes)
    })
    .await
    .map_err(|error| error.to_string())??;
    result.warnings.extend(reload_desktop_state(&app));
    reapply_quick_capture(&app).await;
    Ok(result)
}

/// Unified restore-point list: automatic archive points newest first plus the
/// legacy `todos.json.import-snapshot` entry when present.
#[tauri::command]
pub(crate) async fn list_restore_points(
    state: tauri::State<'_, DesktopState>,
) -> Result<Vec<RestorePointInfo>, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.list_restore_points())
        .await
        .map_err(|error| error.to_string())?
}

/// Restore one automatic archive point (or the legacy todo snapshot) and
/// reload the open desktop stores.
#[tauri::command]
pub(crate) async fn restore_restore_point(
    app: tauri::AppHandle,
    state: tauri::State<'_, DesktopState>,
    id: String,
) -> Result<ArchiveRestoreResult, String> {
    if id == "legacy-todo-snapshot" {
        let rt = state.0.clone();
        let todo = app
            .try_state::<Arc<TodoStore>>()
            .ok_or_else(|| "待办存储尚未初始化".to_string())?
            .inner()
            .clone();
        let rt_for_point = rt.clone();
        let pair = tauri::async_runtime::spawn_blocking(move || -> Result<(usize, Option<RestorePointInfo>), String> {
            rt_for_point.create_restore_point("todo-restore-snapshot")?;
            let count = todo.restore_todos_snapshot()?;
            let point = rt_for_point
                .list_restore_points()?
                .into_iter()
                .find(|point| point.reason == "todo-restore-snapshot");
            Ok((count, point))
        })
        .await
        .map_err(|error| error.to_string())??;
        let (count, restore_point) = pair;
        let restored_at = restore_point
            .as_ref()
            .map(|point| point.created_at.clone())
            .unwrap_or_default();
        let warnings = reload_desktop_state(&app);
        return Ok(ArchiveRestoreResult {
            restored_at,
            restore_point,
            modules: vec![ArchiveRestoreModuleResult {
                name: "todos".into(),
                status: "restored".into(),
                detail: Some(format!("恢复 {count} 条待办")),
                error: None,
            }],
            skipped_unknown: Vec::new(),
            skipped_missing: Vec::new(),
            restart_required: false,
            warnings,
            failed_count: 0,
        });
    }
    let rt = state.0.clone();
    let mut result = tauri::async_runtime::spawn_blocking(move || rt.restore_restore_point(&id))
        .await
        .map_err(|error| error.to_string())??;
    result.warnings.extend(reload_desktop_state(&app));
    reapply_quick_capture(&app).await;
    Ok(result)
}
