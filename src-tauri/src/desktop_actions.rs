use std::sync::mpsc;
use tauri::{Emitter, Manager};
use tokio::sync::oneshot;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DesktopAction {
    MainFocused,
    SyncVisibility,
    ShowMain,
    OpenOverview,
    CloseOverview,
    MinimizeMain,
    ToggleMaximizeMain,
    HideMain,
    TogglePaused,
    Quit,
}

impl DesktopAction {
    pub(crate) fn from_menu_id(id: &str) -> Option<Self> {
        match id {
            "show" => Some(Self::ShowMain),
            "overview" => Some(Self::OpenOverview),
            "pause" => Some(Self::TogglePaused),
            "quit" => Some(Self::Quit),
            _ => None,
        }
    }
}

type ActionRequest = (DesktopAction, Option<oneshot::Sender<Result<(), String>>>);

/// Native callbacks must return immediately: window/WebView2 operations can
/// synchronously wait for the UI thread. One worker also prevents two tray
/// clicks from racing to create the same overview window.
pub(crate) struct DesktopActions(mpsc::Sender<ActionRequest>);

impl DesktopActions {
    pub(crate) fn start(app: tauri::AppHandle) -> Self {
        let (tx, rx) = mpsc::channel::<ActionRequest>();
        std::thread::spawn(move || {
            while let Ok((action, reply)) = rx.recv() {
                let result = execute(&app, action);
                if let Err(error) = &result {
                    flowdesk::log::log_error(
                        "desktop",
                        &format!("Desktop action {action:?} failed: {error}"),
                    );
                    let has_windows = !app.webview_windows().is_empty();
                    // Verification runs must never block on a modal dialog;
                    // keep the failure on stderr so the smoke harness can read
                    // it instead.
                    let isolated = app
                        .try_state::<super::DesktopState>()
                        .is_some_and(|state| state.1);
                    report_action_error(
                        has_windows,
                        error,
                        |error| {
                            let _ = app.emit("desktop-error", error);
                        },
                        |error| {
                            if isolated {
                                eprintln!("Desktop action failed in verification mode: {error}");
                            } else {
                                super::startup::report_error(error);
                            }
                        },
                    );
                }
                if let Some(reply) = reply {
                    let _ = reply.send(result);
                }
            }
        });
        Self(tx)
    }

    pub(crate) async fn request(&self, action: DesktopAction) -> Result<(), String> {
        let (tx, rx) = oneshot::channel();
        self.0.send((action, Some(tx))).map_err(|e| e.to_string())?;
        rx.await.map_err(|e| e.to_string())?
    }
}

pub(crate) fn dispatch(app: &tauri::AppHandle, action: DesktopAction) {
    if let Some(queue) = app.try_state::<DesktopActions>() {
        if let Err(error) = queue.0.send((action, None)) {
            flowdesk::log::log_error("desktop", &format!("Cannot queue desktop action: {error}"));
        }
    }
}

/// Tray callbacks can fail while no window exists, so `desktop-error` would
/// reach nobody. Report windowless failures through `report` (a native error
/// dialog) and keep emitting to the UI when a window can show it.
fn report_action_error<E, R>(has_windows: bool, error: &str, emit: E, report: R)
where
    E: FnOnce(&str),
    R: FnOnce(&str),
{
    if has_windows {
        emit(error);
    } else {
        report(error);
    }
}

fn execute(app: &tauri::AppHandle, action: DesktopAction) -> Result<(), String> {
    match action {
        DesktopAction::MainFocused => {
            app.state::<super::ui_events::UiEvents>().sync_all(app);
            if app
                .get_webview_window("main")
                .is_some_and(|w| w.is_focused().unwrap_or(false))
            {
                execute(app, DesktopAction::CloseOverview)?;
            }
            Ok(())
        }
        DesktopAction::SyncVisibility => {
            app.state::<super::ui_events::UiEvents>().sync_all(app);
            Ok(())
        }
        DesktopAction::ShowMain => {
            super::show(app)?;
            execute(app, DesktopAction::CloseOverview)
        }
        DesktopAction::OpenOverview => super::show_overview_panel(app),
        DesktopAction::CloseOverview => super::destroy_ui(app, "overview-panel"),
        DesktopAction::HideMain => super::destroy_ui(app, "main"),
        DesktopAction::MinimizeMain | DesktopAction::ToggleMaximizeMain => {
            let window = app
                .get_webview_window("main")
                .ok_or_else(|| "主窗口不存在".to_string())?;
            match action {
                DesktopAction::MinimizeMain => window.minimize(),
                _ => {
                    if window.is_maximized().map_err(|e| e.to_string())? {
                        window.unmaximize()
                    } else {
                        window.maximize()
                    }
                }
            }
            .map_err(|e| e.to_string())
        }
        DesktopAction::TogglePaused => {
            app.state::<super::DesktopState>().0.toggle_paused();
            Ok(())
        }
        DesktopAction::Quit => {
            app.exit(0);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tray_menu_item_has_an_action() {
        for (id, action) in [
            ("show", DesktopAction::ShowMain),
            ("overview", DesktopAction::OpenOverview),
            ("pause", DesktopAction::TogglePaused),
            ("quit", DesktopAction::Quit),
        ] {
            assert_eq!(DesktopAction::from_menu_id(id), Some(action));
        }
        assert_eq!(DesktopAction::from_menu_id("unknown"), None);
    }

    #[test]
    fn action_errors_report_without_windows_and_emit_with_windows() {
        let mut emitted = Vec::new();
        let mut reported = Vec::new();
        report_action_error(
            false,
            "open failed",
            |error| emitted.push(error.to_string()),
            |error| reported.push(error.to_string()),
        );
        assert!(emitted.is_empty());
        assert_eq!(reported, vec!["open failed".to_string()]);

        let mut emitted = Vec::new();
        let mut reported = Vec::new();
        report_action_error(
            true,
            "open failed",
            |error| emitted.push(error.to_string()),
            |error| reported.push(error.to_string()),
        );
        assert_eq!(emitted, vec!["open failed".to_string()]);
        assert!(reported.is_empty());
    }
}
