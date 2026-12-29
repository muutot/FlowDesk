use crate::desktop_actions::{DesktopAction, DesktopActions};
use crate::state::DesktopState;
use serde_json::Value;
use std::sync::atomic::Ordering;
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
