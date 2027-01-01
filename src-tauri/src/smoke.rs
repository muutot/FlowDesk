use crate::break_reminders::{self, BreakReminderState};
use crate::desktop_actions::{DesktopAction, DesktopActions};
use crate::quick_capture::QuickCaptureState;
use crate::reminder_actions::{
    self, ReminderActionOutcome, ReminderNotificationEvent, ACTION_BREAK_NOW, ACTION_COMPLETE,
    ACTION_OPEN, ACTION_SNOOZE_10M,
};
use crate::reminders::SnoozeState;
use crate::state::{DesktopState, PendingReminderOpen};
use flowdesk::break_reminder::BreakReminderSettings;
use flowdesk::todo::{TodoInput, TodoStore};
use serde_json::Value;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tauri::Manager;

#[tauri::command]
pub(crate) fn is_smoke_test(state: tauri::State<'_, DesktopState>) -> bool {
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
pub(crate) async fn smoke_desktop_actions(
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
        // An empty historical range still returns a valid report shape.
        rt.network_report("2000-01-01", "2000-12-31")
            .map(|report| {
                report["days"].is_array()
                    && report["selection"]["mode"] == "auto"
                    && report["budget"]["enabled"] == false
                    && report["budget"]["cycle_start_day"] == 1
                    && report["budget"]["forecast"]["available"] == false
            })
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
fn reminder_event(action_id: &str, todo_id: &str) -> ReminderNotificationEvent {
    ReminderNotificationEvent {
        action_id: action_id.into(),
        title: "Smoke 待办提醒".into(),
        body: "用于验证通知动作".into(),
        todo_id: Some(todo_id.into()),
        meeting_id: None,
        meeting_date: None,
    }
}

/// Exercise the notification-action and quick-capture paths in the real
/// isolated desktop process while the main window is gone: 完成/稍后 must not
/// create any WebView, the capture window is created on demand and destroyed
/// on close, and 打开 leaves a pending navigation target before revealing the
/// main window.
async fn smoke_reminder_and_capture(
    app: &tauri::AppHandle,
    actions: &DesktopActions,
) -> Result<Value, String> {
    let todos = app
        .try_state::<Arc<TodoStore>>()
        .ok_or_else(|| "待办存储尚未就绪".to_string())?
        .inner()
        .clone();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0);

    // Complete while no window exists.
    let complete_todo = todos
        .create(TodoInput {
            title: "Smoke 完成动作".into(),
            ..Default::default()
        })
        .map_err(|e| e.to_string())?;
    let outcome = reminder_actions::handle_reminder_event(
        app,
        &reminder_event(ACTION_COMPLETE, &complete_todo.id),
    )?;
    let complete_no_webview = app.webview_windows().is_empty();
    let complete_done = matches!(
        outcome,
        ReminderActionOutcome::Completed { ref todo_id, .. } if todo_id == &complete_todo.id
    ) && todos
        .list_completed()
        .iter()
        .any(|item| item.id == complete_todo.id && item.done);
    let _ = todos.delete(&complete_todo.id);

    // Snooze while no window exists and confirm it is persisted live.
    let snooze_todo = todos
        .create(TodoInput {
            title: "Smoke 稍后动作".into(),
            ..Default::default()
        })
        .map_err(|e| e.to_string())?;
    let outcome = reminder_actions::handle_reminder_event(
        app,
        &reminder_event(ACTION_SNOOZE_10M, &snooze_todo.id),
    )?;
    let snooze_no_webview = app.webview_windows().is_empty();
    let snooze_ok = match outcome {
        ReminderActionOutcome::Snoozed { ref key, until, .. } => {
            let expected = format!("todo:{}", snooze_todo.id);
            let snapshot = app.state::<SnoozeState>().snapshot();
            key == &expected
                && until > now
                && snapshot.iter().any(|entry| {
                    entry.key == expected
                        && entry.until == until
                        && entry.reminder.todo_id.as_deref() == Some(snooze_todo.id.as_str())
                })
        }
        _ => false,
    };
    if let Ok(removed) = app
        .state::<SnoozeState>()
        .remove_key(&format!("todo:{}", snooze_todo.id))
    {
        let _ = removed;
    }
    let _ = todos.delete(&snooze_todo.id);

    // Break reminder notification action while no window exists: choosing
    // "现在休息" starts the local countdown without creating a WebView, and
    // the original (disabled) settings are restored afterwards.
    let break_state = app
        .try_state::<Arc<BreakReminderState>>()
        .ok_or_else(|| "休息提醒状态尚未就绪".to_string())?
        .inner()
        .clone();
    let break_original = break_state.settings();
    let break_no_webview_before = app.webview_windows().is_empty();
    break_state.set_settings(
        BreakReminderSettings {
            enabled: true,
            work_minutes: 45,
            break_minutes: 5,
            idle_reset_seconds: 300,
            suppress_during_task_session: false,
        },
        now,
    )?;
    break_reminders::handle_notification_action(app, ACTION_BREAK_NOW)?;
    let break_rest_status = break_state.status(now);
    let break_no_webview =
        break_no_webview_before && app.webview_windows().is_empty();
    let break_action_ok = break_no_webview
        && break_rest_status.resting
        && break_rest_status.today_breaks >= 1;
    let _ = break_state.end_rest(now);
    break_state.set_settings(break_original, now)?;

    // Quick capture: on-demand WebView creation, then destruction on close.
    actions.request(DesktopAction::OpenQuickCapture).await?;
    let capture_created = app
        .get_webview_window("capture")
        .is_some_and(|window| window.is_visible().unwrap_or(false));
    actions.request(DesktopAction::CloseQuickCapture).await?;
    let capture_released = app.get_webview_window("capture").is_none()
        && app.webview_windows().is_empty();

    // Open action stores the target and shows the main window through the
    // same serialized desktop worker used by tray callbacks.
    let open_todo = todos
        .create(TodoInput {
            title: "Smoke 打开动作".into(),
            ..Default::default()
        })
        .map_err(|e| e.to_string())?;
    let outcome =
        reminder_actions::handle_reminder_event(app, &reminder_event(ACTION_OPEN, &open_todo.id))?;
    let opened_target = match outcome {
        ReminderActionOutcome::Opened { target } => target.todo_id.as_deref() == Some(open_todo.id.as_str()),
        _ => false,
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while app.get_webview_window("main").is_none()
        && std::time::Instant::now() < deadline
    {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let open_restored_main = app.get_webview_window("main").is_some();
    let pending_ok = app
        .try_state::<PendingReminderOpen>()
        .and_then(|pending| pending.take())
        .is_some_and(|target| target.todo_id.as_deref() == Some(open_todo.id.as_str()));
    let _ = todos.delete(&open_todo.id);

    let ok = complete_no_webview
        && complete_done
        && snooze_no_webview
        && snooze_ok
        && break_action_ok
        && break_no_webview
        && capture_created
        && capture_released
        && opened_target
        && pending_ok
        && open_restored_main;
    Ok(serde_json::json!({
        "ok": ok,
        "complete_no_webview": complete_no_webview,
        "complete_done": complete_done,
        "snooze_no_webview": snooze_no_webview,
        "snooze_ok": snooze_ok,
        "break_action_ok": break_action_ok,
        "break_no_webview": break_no_webview,
        "capture_created": capture_created,
        "capture_released": capture_released,
        "opened_target": opened_target,
        "pending_ok": pending_ok,
        "open_restored_main": open_restored_main,
    }))
}

#[tauri::command]
pub(crate) async fn smoke_complete(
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
    let reminder_capture = match smoke_reminder_and_capture(&app, actions.inner()).await {
        Ok(report) => report,
        Err(error) => serde_json::json!({ "ok": false, "error": error }),
    };
    if app.get_webview_window("main").is_none() {
        actions.request(DesktopAction::ShowMain).await?;
    }
    let main_restored = app.get_webview_window("main").is_some();
    let reminder_capture_ok = reminder_capture["ok"].as_bool().unwrap_or(false);
    result["tray_webviews_released"] = Value::Bool(tray_released);
    result["main_recreated"] = Value::Bool(main_restored);
    result["reminderCapture"] = reminder_capture;
    result["quick_capture_registration"] = serde_json::json!({
        "status": app
            .try_state::<QuickCaptureState>()
            .map(|state| state.status()),
    });
    result["ok"] = Value::Bool(
        result["ok"].as_bool().unwrap_or(false)
            && tray_released
            && main_restored
            && reminder_capture_ok,
    );
    let path = state.0.data_dir.join("result.json");
    std::fs::write(path, result.to_string()).map_err(|e| e.to_string())?;
    app.exit(0);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interactions_ok_requires_only_deterministic_checks() {
        assert!(interactions_ok(true, true, true, true));
        assert!(!interactions_ok(true, true, true, false));
        assert!(!interactions_ok(false, true, true, true));
        assert!(!interactions_ok(true, false, true, true));
        assert!(!interactions_ok(true, true, false, true));
    }
}
