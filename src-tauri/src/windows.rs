use crate::desktop_actions::{dispatch, DesktopAction};
use crate::placement::{
    clamp_panel_rect, monitor_rects, plan_capture_rect, plan_main_restore, plan_panel_dock,
    record_main_placement, MainPlacement, PanelPlacementState, PhysicalRect, CAPTURE_HEIGHT,
    CAPTURE_WIDTH, PANEL_HEIGHT, PANEL_MIN_HEIGHT, PANEL_MIN_WIDTH, PANEL_WIDTH,
};
use crate::state::DesktopState;
use crate::ui_events::UiEvents;
use tauri::Manager;

/// Run only on the serialized desktop worker, never in a native callback.
pub(crate) fn destroy_ui(app: &tauri::AppHandle, label: &str) -> Result<(), String> {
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
    app.state::<UiEvents>().remove(label);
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
        crate::app_icons::clear_memory_cache();
    }
    Ok(())
}
/// Create the configured main window hidden without showing it. The window is
/// built after startup so a WebView2/creation failure can be reported through
/// the normal error path instead of panicking inside Tauri's setup.
fn build_main_window(app: &tauri::AppHandle) -> Result<tauri::WebviewWindow, String> {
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
    let scale = window.scale_factor().unwrap_or(1.0);
    let plan = plan_main_restore(saved, &monitor_rects(&window), scale);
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
    Ok(window)
}

/// Create the main window hidden for non-interactive smoke runs, where the
/// frontend still needs a loaded page to drive the smoke commands. The config
/// sets `create: false` so no window/WebView2 exists before startup succeeds.
pub(crate) fn create_main_hidden(app: &tauri::AppHandle) -> Result<(), String> {
    if app.get_webview_window("main").is_some() {
        return Ok(());
    }
    build_main_window(app).map(|_| ())
}

pub(crate) fn show(app: &tauri::AppHandle) -> Result<(), String> {
    let window = if let Some(window) = app.get_webview_window("main") {
        window
    } else {
        build_main_window(app)?
    };
    window.show().map_err(|e| e.to_string())?;
    if window.is_minimized().unwrap_or(false) {
        window.unminimize().map_err(|e| e.to_string())?;
    }
    window.set_focus().map_err(|e| e.to_string())
}
pub(crate) fn show_overview_panel(app: &tauri::AppHandle) -> Result<(), String> {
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
    } else {
        let (live_main, main_minimized, dock_scale) = match app.get_webview_window("main") {
            Some(main) => {
                let live = match (main.outer_position(), main.outer_size()) {
                    (Ok(position), Ok(size)) => {
                        Some(PhysicalRect::from_position_size(position, size))
                    }
                    _ => None,
                };
                (
                    live,
                    main.is_minimized().unwrap_or(false),
                    main.scale_factor().unwrap_or(scale),
                )
            }
            None => (None, false, scale),
        };
        let saved_normal_main = app.state::<MainPlacement>().0.lock().unwrap().normal_rect();
        let cursor = app.cursor_position().ok().map(|point| (point.x, point.y));
        let primary_monitor = app
            .primary_monitor()
            .ok()
            .flatten()
            .map(|monitor| PhysicalRect::from_position_size(*monitor.position(), *monitor.size()));
        plan_panel_dock(
            live_main,
            main_minimized,
            saved_normal_main,
            cursor,
            primary_monitor,
            &monitors,
            dock_scale,
        )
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

/// Open (or focus) the small quick-capture window without creating the main
/// window. Closing it destroys the window and its WebView, so tray mode
/// returns to zero WebViews.
pub(crate) fn show_quick_capture(app: &tauri::AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("capture") {
        window.show().map_err(|e| e.to_string())?;
        window.unminimize().map_err(|e| e.to_string())?;
        window.set_focus().map_err(|e| e.to_string())?;
        return Ok(());
    }
    // Share WebView2's data directory with the other windows (different data
    // directories are rejected with 0x800700AA).
    let data_dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    let builder = tauri::WebviewWindowBuilder::new(
        app,
        "capture",
        tauri::WebviewUrl::App("index.html#capture".into()),
    )
    .data_directory(data_dir)
    .title("FlowDesk · 快速添加待办")
    .inner_size(CAPTURE_WIDTH, CAPTURE_HEIGHT)
    .resizable(false)
    .decorations(false)
    .transparent(true)
    .background_color(tauri::utils::config::Color(0, 0, 0, 0))
    .always_on_top(true)
    .skip_taskbar(true)
    .shadow(false)
    .focused(true)
    .visible(false);
    let window = builder.build().map_err(|e| e.to_string())?;
    let monitors = monitor_rects(&window);
    let scale = window.scale_factor().unwrap_or(1.0);
    let cursor = app.cursor_position().ok().map(|point| (point.x, point.y));
    let primary_monitor = app
        .primary_monitor()
        .ok()
        .flatten()
        .map(|monitor| PhysicalRect::from_position_size(*monitor.position(), *monitor.size()));
    if let Some(rect) = plan_capture_rect(cursor, primary_monitor, &monitors, scale) {
        window
            .set_position(rect.position())
            .map_err(|e| e.to_string())?;
        window.set_size(rect.size()).map_err(|e| e.to_string())?;
    }
    window.show().map_err(|e| e.to_string())?;
    window.set_focus().map_err(|e| e.to_string())?;
    Ok(())
}

pub(crate) fn handle_window_event(w: &tauri::Window, event: &tauri::WindowEvent) {
    if w.label() == "capture" {
        match event {
            tauri::WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                dispatch(w.app_handle(), DesktopAction::CloseQuickCapture);
            }
            // Esc reaches the frontend, which calls hide_quick_capture; losing
            // focus (for example clicking another app) closes the popup too.
            // Hidden creation-time focus events are ignored.
            tauri::WindowEvent::Focused(false)
                if w.is_visible().unwrap_or(false) =>
            {
                dispatch(w.app_handle(), DesktopAction::CloseQuickCapture);
            }
            _ => {}
        }
        return;
    }
    match event {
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
                .state::<UiEvents>()
                .remove(w.label());
        }
        _ => {}
    }
}
