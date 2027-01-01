use std::sync::mpsc::{self, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::desktop_actions::{dispatch, DesktopAction};
use flowdesk::collection::PauseFlags;
use flowdesk::network_monitor::{format_budget_bytes, NetworkBudgetStatus};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Manager,
};

/// Tray pause-reason strings shared by tooltip and tests. Manual pause wins
/// over an additional session pause so the user always sees that unlocking
/// will not silently resume collection.
fn tray_tooltip(flags: PauseFlags) -> &'static str {
    if flags.manual {
        "FlowDesk · 已手动暂停采集"
    } else if flags.session_locked {
        "FlowDesk · 锁屏自动暂停采集"
    } else if flags.session_disconnected {
        "FlowDesk · 会话断开自动暂停采集"
    } else if flags.paused() {
        "FlowDesk · 已暂停采集"
    } else {
        "FlowDesk · 键鼠输入洞察"
    }
}

/// Pause menu label and whether it can be clicked. Session-only auto pause
/// disables the item because resuming before unlock/launch is impossible;
/// with a manual pause the item stays enabled so the user can clear it.
fn pause_menu_state(flags: PauseFlags) -> (&'static str, bool) {
    if flags.manual {
        ("继续采集", true)
    } else if flags.session_locked {
        ("锁屏自动暂停中", false)
    } else if flags.session_disconnected {
        ("会话断开自动暂停中", false)
    } else if flags.paused() {
        ("自动暂停中", false)
    } else {
        ("暂停 / 继续采集", true)
    }
}

/// Tooltip text including a compact budget percentage when a monthly budget
/// is enabled. Without an enabled budget this is exactly `tray_tooltip`.
fn tray_tooltip_with_budget(
    flags: PauseFlags,
    budget: Option<&NetworkBudgetStatus>,
) -> String {
    let base = tray_tooltip(flags);
    match budget {
        Some(status) if status.enabled && status.limit_bytes > 0 => {
            format!("{base} · 流量 {}%", status.used_percent)
        }
        _ => base.to_string(),
    }
}

/// Informational tray menu row showing monthly budget progress.
fn budget_menu_label(budget: Option<&NetworkBudgetStatus>) -> String {
    let Some(status) = budget else {
        return "月度流量预算：未启用".into();
    };
    if !status.enabled || status.limit_bytes == 0 {
        return "月度流量预算：未启用".into();
    }
    if status.used_bytes > status.limit_bytes {
        format!(
            "月度流量预算：{}% · 已超出 {}",
            status.used_percent,
            format_budget_bytes(status.used_bytes - status.limit_bytes)
        )
    } else {
        format!(
            "月度流量预算：{}% · 剩余 {}",
            status.used_percent,
            format_budget_bytes(status.remaining_bytes)
        )
    }
}

struct TrayViewState {
    flags: PauseFlags,
    budget: Option<NetworkBudgetStatus>,
    update_version: Option<String>,
}

pub(crate) struct TrayStatus {
    app: tauri::AppHandle,
    pause_item: MenuItem<tauri::Wry>,
    budget_item: MenuItem<tauri::Wry>,
    update_item: MenuItem<tauri::Wry>,
    state: Mutex<TrayViewState>,
}

impl TrayStatus {
    pub(crate) fn update(&self, flags: PauseFlags) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.flags = flags;
        self.apply(&state);
    }

    /// Refresh the tray budget tooltip/menu row from a network sampler event.
    pub(crate) fn update_budget(&self, budget: NetworkBudgetStatus) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.budget = Some(budget);
        self.apply(&state);
    }

    /// Update the tray menu row when a verified update is available or staged.
    pub(crate) fn update_available(&self, version: Option<String>) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if state.update_version == version {
            return;
        }
        state.update_version = version;
        self.apply(&state);
    }

    fn apply(&self, state: &TrayViewState) {
        let tooltip = tray_tooltip_with_budget(state.flags, state.budget.as_ref());
        if let Some(tray) = self.app.tray_by_id("flowdesk-main-tray") {
            if let Err(error) = tray.set_tooltip(Some(&tooltip)) {
                flowdesk::log::log_warn("tray", &format!("更新托盘提示失败：{error}"));
            }
        }
        let (label, enabled) = pause_menu_state(state.flags);
        if let Err(error) = self.pause_item.set_text(label) {
            flowdesk::log::log_warn("tray", &format!("更新托盘菜单失败：{error}"));
        }
        if let Err(error) = self.pause_item.set_enabled(enabled) {
            flowdesk::log::log_warn("tray", &format!("更新托盘菜单状态失败：{error}"));
        }
        let budget_label = budget_menu_label(state.budget.as_ref());
        if let Err(error) = self.budget_item.set_text(&budget_label) {
            flowdesk::log::log_warn("tray", &format!("更新托盘菜单失败：{error}"));
        }
        let update_label = update_menu_label(state.update_version.as_deref());
        if let Err(error) = self.update_item.set_text(&update_label) {
            flowdesk::log::log_warn("tray", &format!("更新托盘菜单失败：{error}"));
        }
    }
}

/// Label for the tray update action; a verified newer version is appended
/// without any background polling.
fn update_menu_label(available_version: Option<&str>) -> String {
    match available_version {
        Some(version) if !version.is_empty() => format!("检查更新（发现 v{version}）"),
        _ => "检查更新".to_string(),
    }
}

/// Persisted tray left-click preferences. Defaults preserve the historical
/// behavior: a single left click opens the floating overview immediately and
/// a double click has no separate action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct TraySettings {
    pub(crate) single_click_overview: bool,
    pub(crate) double_click_main: bool,
}

impl Default for TraySettings {
    fn default() -> Self {
        Self {
            single_click_overview: true,
            double_click_main: false,
        }
    }
}

/// Tray settings are stored in `tray-settings.json` beside the other portable
/// preference files and written atomically so a failed save leaves the previous
/// file and in-memory value untouched.
pub(crate) struct TraySettingsState {
    file: std::path::PathBuf,
    value: Mutex<TraySettings>,
}

impl TraySettingsState {
    pub(crate) fn load(file: std::path::PathBuf) -> Self {
        let value = match std::fs::read_to_string(&file) {
            Ok(text) => match serde_json::from_str::<TraySettings>(&text) {
                Ok(value) => value,
                Err(error) => {
                    flowdesk::log::log_warn(
                        "tray",
                        &format!(
                            "读取托盘左键设置失败（{}），已使用默认值：{error}",
                            file.display()
                        ),
                    );
                    TraySettings::default()
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                TraySettings::default()
            }
            Err(error) => {
                flowdesk::log::log_warn(
                    "tray",
                    &format!(
                        "读取托盘左键设置失败（{}），已使用默认值：{error}",
                        file.display()
                    ),
                );
                TraySettings::default()
            }
        };
        Self {
            file,
            value: Mutex::new(value),
        }
    }

    pub(crate) fn get(&self) -> TraySettings {
        *self.value.lock().unwrap()
    }

    /// Re-read `tray-settings.json` after an archive restore replaced the
    /// file while this process kept its in-memory copy.
    pub(crate) fn reload_from_file(&self) -> Result<(), String> {
        let value = match std::fs::read_to_string(&self.file) {
            Ok(text) => serde_json::from_str::<TraySettings>(&text)
                .map_err(|error| format!("托盘设置格式无效：{error}"))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                TraySettings::default()
            }
            Err(error) => return Err(format!("读取托盘设置失败：{error}")),
        };
        *self.value.lock().unwrap() = value;
        Ok(())
    }

    pub(crate) fn save(&self, value: TraySettings) -> Result<(), String> {
        let mut current = self.value.lock().unwrap();
        if *current == value {
            return Ok(());
        }
        persist(&self.file, value)?;
        *current = value;
        Ok(())
    }
}

fn persist(file: &std::path::Path, value: TraySettings) -> Result<(), String> {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TrayClickInput {
    LeftDown,
    LeftUp,
    DoubleClick,
    Cancel,
    Timeout,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TrayClickEffect {
    None,
    Run(DesktopAction),
    ScheduleSingle,
}

/// Interprets tray mouse messages without blocking native callbacks. Windows
/// emits both click events and a `DoubleClick` for a double click, so when the
/// two actions differ the single action is held until the system double-click
/// interval elapses; a double click cancels it and consumes the trailing
/// button release that follows `WM_LBUTTONDBLCLK`.
#[derive(Debug, Default)]
struct TrayClickState {
    pending_single: bool,
    suppress_next_up: bool,
}

impl TrayClickState {
    fn handle(&mut self, input: TrayClickInput, settings: TraySettings) -> TrayClickEffect {
        match input {
            TrayClickInput::LeftDown => {
                // A fresh press clears a stale suppression marker if the
                // platform did not send the release after a double click. If a
                // single click is still pending, this press proves the previous
                // click was not part of a double click (Windows replaces the
                // second press of a double click with WM_LBUTTONDBLCLK), so
                // flush it now instead of dropping it.
                self.suppress_next_up = false;
                if self.pending_single {
                    self.pending_single = false;
                    TrayClickEffect::Run(DesktopAction::OpenOverview)
                } else {
                    TrayClickEffect::None
                }
            }
            TrayClickInput::LeftUp => {
                if self.suppress_next_up {
                    self.suppress_next_up = false;
                    self.pending_single = false;
                    return TrayClickEffect::None;
                }
                if !settings.single_click_overview {
                    self.pending_single = false;
                    return TrayClickEffect::None;
                }
                if settings.double_click_main {
                    self.pending_single = true;
                    return TrayClickEffect::ScheduleSingle;
                }
                self.pending_single = false;
                TrayClickEffect::Run(DesktopAction::OpenOverview)
            }
            TrayClickInput::DoubleClick => {
                self.suppress_next_up = true;
                self.pending_single = false;
                if settings.double_click_main {
                    TrayClickEffect::Run(DesktopAction::ShowMain)
                } else {
                    TrayClickEffect::None
                }
            }
            TrayClickInput::Cancel => {
                // Right-clicking the tray or choosing a menu item supersedes a
                // pending single click so the overview cannot open under the
                // menu.
                self.pending_single = false;
                TrayClickEffect::None
            }
            TrayClickInput::Timeout => {
                if self.pending_single {
                    self.pending_single = false;
                    TrayClickEffect::Run(DesktopAction::OpenOverview)
                } else {
                    TrayClickEffect::None
                }
            }
        }
    }
}

fn classify_tray_event(event: &TrayIconEvent) -> Option<TrayClickInput> {
    match event {
        TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Down,
            ..
        } => Some(TrayClickInput::LeftDown),
        TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } => Some(TrayClickInput::LeftUp),
        TrayIconEvent::DoubleClick {
            button: MouseButton::Left,
            ..
        } => Some(TrayClickInput::DoubleClick),
        TrayIconEvent::Click {
            button: MouseButton::Right,
            ..
        } => Some(TrayClickInput::Cancel),
        _ => None,
    }
}

#[cfg(windows)]
fn double_click_interval() -> Duration {
    let ms =
        unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime() };
    if (100..=5000).contains(&ms) {
        Duration::from_millis(u64::from(ms))
    } else {
        Duration::from_millis(500)
    }
}

#[cfg(not(windows))]
fn double_click_interval() -> Duration {
    Duration::from_millis(500)
}

/// Extra wait after the system double-click interval so a `DoubleClick`
/// message queued behind other UI work still wins over the pending single
/// click instead of opening the overview first.
const DOUBLE_CLICK_GRACE: Duration = Duration::from_millis(50);

fn next_input(
    rx: &mpsc::Receiver<TrayClickInput>,
    deadline: Option<Instant>,
) -> Option<TrayClickInput> {
    let Some(at) = deadline else {
        return rx.recv().ok();
    };
    let now = Instant::now();
    if at > now {
        match rx.recv_timeout(at - now) {
            Ok(input) => return Some(input),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return None,
        }
    }
    // Prefer a click queued at the boundary over firing the pending single
    // action; a double click arriving there must still win.
    match rx.try_recv() {
        Ok(input) => Some(input),
        Err(TryRecvError::Empty) => Some(TrayClickInput::Timeout),
        Err(TryRecvError::Disconnected) => None,
    }
}

fn spawn_click_worker(
    app: tauri::AppHandle,
    rx: mpsc::Receiver<TrayClickInput>,
) -> Result<(), String> {
    std::thread::Builder::new()
        .name("flowdesk-tray-clicks".into())
        .spawn(move || {
            let mut state = TrayClickState::default();
            let mut deadline: Option<Instant> = None;
            while let Some(input) = next_input(&rx, deadline) {
                let settings = app.state::<TraySettingsState>().get();
                let effect = state.handle(input, settings);
                match effect {
                    TrayClickEffect::None => deadline = None,
                    TrayClickEffect::ScheduleSingle => {
                        deadline = Some(
                            Instant::now() + double_click_interval() + DOUBLE_CLICK_GRACE,
                        );
                    }
                    TrayClickEffect::Run(action) => {
                        deadline = None;
                        dispatch(&app, action);
                    }
                }
            }
        })
        .map(|_| ())
        .map_err(|error| error.to_string())
}

pub(crate) fn setup(
    handle: &tauri::AppHandle,
    data_dir: &std::path::Path,
) -> Result<Arc<TrayStatus>, String> {
    handle.manage(TraySettingsState::load(
        data_dir.join("tray-settings.json"),
    ));
    let (click_tx, click_rx) = mpsc::channel();
    spawn_click_worker(handle.clone(), click_rx)?;
    let menu_clicks = click_tx.clone();

    let open = MenuItem::with_id(handle, "show", "打开 FlowDesk", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let overview = MenuItem::with_id(handle, "overview", "打开悬浮总览", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let quick = MenuItem::with_id(handle, "quick-capture", "快速添加待办", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let budget = MenuItem::with_id(
        handle,
        "budget",
        "月度流量预算：未启用",
        false,
        None::<&str>,
    )
    .map_err(|e| e.to_string())?;
    let update = MenuItem::with_id(handle, "check-updates", "检查更新", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let pause = MenuItem::with_id(handle, "pause", "暂停 / 继续采集", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let quit = MenuItem::with_id(handle, "quit", "保存并退出", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let menu = Menu::with_items(
        handle,
        &[&open, &overview, &quick, &budget, &update, &pause, &quit],
    )
    .map_err(|e| e.to_string())?;
    let tray = TrayIconBuilder::with_id("flowdesk-main-tray")
        .icon(tauri::include_image!("icons/32x32.png"))
        .tooltip("FlowDesk · 键鼠输入洞察")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| {
            let _ = menu_clicks.send(TrayClickInput::Cancel);
            if let Some(action) = DesktopAction::from_menu_id(event.id.as_ref()) {
                dispatch(app, action);
            }
        })
        .on_tray_icon_event(move |_tray, event| {
            if let Some(input) = classify_tray_event(&event) {
                let _ = click_tx.send(input);
            }
        });
    let tray = tray.build(handle).map_err(|e| e.to_string())?;
    tray.set_visible(true).map_err(|e| e.to_string())?;
    handle.manage(tray);
    Ok(Arc::new(TrayStatus {
        app: handle.clone(),
        pause_item: pause,
        budget_item: budget,
        update_item: update,
        state: Mutex::new(TrayViewState {
            flags: PauseFlags::default(),
            budget: None,
            update_version: None,
        }),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(single_click_overview: bool, double_click_main: bool) -> TraySettings {
        TraySettings {
            single_click_overview,
            double_click_main,
        }
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "flowdesk-tray-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn defaults_preserve_single_click_overview_without_double_click_action() {
        let defaults = TraySettings::default();
        assert!(defaults.single_click_overview);
        assert!(!defaults.double_click_main);

        let mut state = TrayClickState::default();
        assert_eq!(
            state.handle(TrayClickInput::LeftUp, defaults),
            TrayClickEffect::Run(DesktopAction::OpenOverview)
        );
        // The first click already opened the overview; the double-click event
        // and its trailing release must not trigger another action.
        assert_eq!(
            state.handle(TrayClickInput::DoubleClick, defaults),
            TrayClickEffect::None
        );
        assert_eq!(
            state.handle(TrayClickInput::LeftUp, defaults),
            TrayClickEffect::None
        );
    }

    #[test]
    fn double_click_main_waits_for_single_timeout_then_opens_overview() {
        let cfg = settings(true, true);
        let mut state = TrayClickState::default();
        assert_eq!(
            state.handle(TrayClickInput::LeftDown, cfg),
            TrayClickEffect::None
        );
        assert_eq!(
            state.handle(TrayClickInput::LeftUp, cfg),
            TrayClickEffect::ScheduleSingle
        );
        assert_eq!(
            state.handle(TrayClickInput::Timeout, cfg),
            TrayClickEffect::Run(DesktopAction::OpenOverview)
        );
        assert_eq!(
            state.handle(TrayClickInput::Timeout, cfg),
            TrayClickEffect::None
        );
    }

    #[test]
    fn double_click_cancels_pending_single_and_consumes_trailing_up() {
        let cfg = settings(true, true);
        let mut state = TrayClickState::default();
        assert_eq!(
            state.handle(TrayClickInput::LeftUp, cfg),
            TrayClickEffect::ScheduleSingle
        );
        assert_eq!(
            state.handle(TrayClickInput::DoubleClick, cfg),
            TrayClickEffect::Run(DesktopAction::ShowMain)
        );
        assert_eq!(
            state.handle(TrayClickInput::LeftUp, cfg),
            TrayClickEffect::None
        );
        assert_eq!(
            state.handle(TrayClickInput::Timeout, cfg),
            TrayClickEffect::None
        );
        // A later normal click works again.
        assert_eq!(
            state.handle(TrayClickInput::LeftDown, cfg),
            TrayClickEffect::None
        );
        assert_eq!(
            state.handle(TrayClickInput::LeftUp, cfg),
            TrayClickEffect::ScheduleSingle
        );
    }

    #[test]
    fn second_press_flushes_pending_single_before_the_double_click_window() {
        let cfg = settings(true, true);
        let mut state = TrayClickState::default();
        assert_eq!(
            state.handle(TrayClickInput::LeftDown, cfg),
            TrayClickEffect::None
        );
        assert_eq!(
            state.handle(TrayClickInput::LeftUp, cfg),
            TrayClickEffect::ScheduleSingle
        );
        // A real second press (not a WM_LBUTTONDBLCLK) means the first click
        // was a separate single click, so its action must not be lost.
        assert_eq!(
            state.handle(TrayClickInput::LeftDown, cfg),
            TrayClickEffect::Run(DesktopAction::OpenOverview)
        );
        assert_eq!(
            state.handle(TrayClickInput::Timeout, cfg),
            TrayClickEffect::None
        );
        assert_eq!(
            state.handle(TrayClickInput::LeftUp, cfg),
            TrayClickEffect::ScheduleSingle
        );
        assert_eq!(
            state.handle(TrayClickInput::Timeout, cfg),
            TrayClickEffect::Run(DesktopAction::OpenOverview)
        );
    }

    #[test]
    fn repeated_up_without_double_click_keeps_single_pending() {
        let cfg = settings(true, true);
        let mut state = TrayClickState::default();
        assert_eq!(
            state.handle(TrayClickInput::LeftUp, cfg),
            TrayClickEffect::ScheduleSingle
        );
        assert_eq!(
            state.handle(TrayClickInput::LeftUp, cfg),
            TrayClickEffect::ScheduleSingle
        );
        assert_eq!(
            state.handle(TrayClickInput::Timeout, cfg),
            TrayClickEffect::Run(DesktopAction::OpenOverview)
        );
    }

    #[test]
    fn single_click_can_be_disabled_while_double_click_still_opens_main() {
        let cfg = settings(false, true);
        let mut state = TrayClickState::default();
        assert_eq!(
            state.handle(TrayClickInput::LeftDown, cfg),
            TrayClickEffect::None
        );
        assert_eq!(
            state.handle(TrayClickInput::LeftUp, cfg),
            TrayClickEffect::None
        );
        assert_eq!(
            state.handle(TrayClickInput::DoubleClick, cfg),
            TrayClickEffect::Run(DesktopAction::ShowMain)
        );
        assert_eq!(
            state.handle(TrayClickInput::LeftUp, cfg),
            TrayClickEffect::None
        );

        let disabled = settings(false, false);
        let mut state = TrayClickState::default();
        assert_eq!(
            state.handle(TrayClickInput::LeftUp, disabled),
            TrayClickEffect::None
        );
        assert_eq!(
            state.handle(TrayClickInput::DoubleClick, disabled),
            TrayClickEffect::None
        );
    }

    #[test]
    fn right_click_or_menu_cancels_a_pending_single_click() {
        let cfg = settings(true, true);
        let mut state = TrayClickState::default();
        assert_eq!(
            state.handle(TrayClickInput::LeftUp, cfg),
            TrayClickEffect::ScheduleSingle
        );
        assert_eq!(
            state.handle(TrayClickInput::Cancel, cfg),
            TrayClickEffect::None
        );
        assert_eq!(
            state.handle(TrayClickInput::Timeout, cfg),
            TrayClickEffect::None
        );
    }

    #[test]
    fn tray_events_are_classified_for_left_click_handling() {
        use tauri::tray::{MouseButton, MouseButtonState};
        use tauri::{PhysicalPosition, PhysicalSize, Position, Rect, Size};
        let rect = Rect {
            position: Position::Physical(PhysicalPosition::new(0, 0)),
            size: Size::Physical(PhysicalSize::new(1, 1)),
        };
        let click = |button, button_state| TrayIconEvent::Click {
            id: tauri::tray::TrayIconId::new("test"),
            position: PhysicalPosition::new(0.0, 0.0),
            rect,
            button,
            button_state,
        };
        let double = |button| TrayIconEvent::DoubleClick {
            id: tauri::tray::TrayIconId::new("test"),
            position: PhysicalPosition::new(0.0, 0.0),
            rect,
            button,
        };
        assert_eq!(
            classify_tray_event(&click(MouseButton::Left, MouseButtonState::Down)),
            Some(TrayClickInput::LeftDown)
        );
        assert_eq!(
            classify_tray_event(&click(MouseButton::Left, MouseButtonState::Up)),
            Some(TrayClickInput::LeftUp)
        );
        assert_eq!(
            classify_tray_event(&double(MouseButton::Left)),
            Some(TrayClickInput::DoubleClick)
        );
        assert_eq!(
            classify_tray_event(&click(MouseButton::Right, MouseButtonState::Up)),
            Some(TrayClickInput::Cancel)
        );
        assert_eq!(
            classify_tray_event(&click(MouseButton::Middle, MouseButtonState::Up)),
            None
        );
        assert_eq!(classify_tray_event(&double(MouseButton::Right)), None);
    }

    #[test]
    fn tray_settings_load_defaults_partial_and_corrupt_values() {
        let dir = temp_dir("settings-load");
        let missing = dir.join("missing.json");
        assert_eq!(
            TraySettingsState::load(missing).get(),
            TraySettings::default()
        );

        let partial = dir.join("partial.json");
        std::fs::write(&partial, r#"{"double_click_main":true}"#).unwrap();
        assert_eq!(
            TraySettingsState::load(partial).get(),
            settings(true, true)
        );

        let disabled = dir.join("disabled.json");
        std::fs::write(&disabled, r#"{"single_click_overview":false}"#).unwrap();
        assert_eq!(
            TraySettingsState::load(disabled).get(),
            settings(false, false)
        );

        let corrupt = dir.join("corrupt.json");
        std::fs::write(&corrupt, "{not json").unwrap();
        assert_eq!(
            TraySettingsState::load(corrupt).get(),
            TraySettings::default()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tray_settings_save_round_trips_atomically() {
        let dir = temp_dir("settings-save");
        let file = dir.join("tray-settings.json");
        let state = TraySettingsState::load(file.clone());
        let wanted = settings(false, true);
        state.save(wanted).unwrap();
        assert_eq!(state.get(), wanted);
        assert_eq!(TraySettingsState::load(file.clone()).get(), wanted);
        assert!(!dir.join("tray-settings.json.tmp").exists());
        let json: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(json["single_click_overview"], serde_json::json!(false));
        assert_eq!(json["double_click_main"], serde_json::json!(true));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tray_settings_save_failure_keeps_previous_file_and_memory() {
        let dir = temp_dir("settings-failure");
        let file = dir.join("tray-settings.json");
        let state = TraySettingsState::load(file.clone());
        let old = settings(false, true);
        state.save(old).unwrap();
        let before = std::fs::read_to_string(&file).unwrap();
        std::fs::create_dir(dir.join("tray-settings.json.tmp")).unwrap();
        let result = state.save(settings(true, true));
        assert!(result.is_err());
        assert_eq!(state.get(), old);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
        assert!(!dir.join("tray-settings.json.tmp").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tray_tooltip_and_menu_explain_manual_and_session_pause() {
        let running = PauseFlags::default();
        assert_eq!(tray_tooltip(running), "FlowDesk · 键鼠输入洞察");
        assert_eq!(pause_menu_state(running), ("暂停 / 继续采集", true));

        let manual = PauseFlags {
            manual: true,
            ..PauseFlags::default()
        };
        assert_eq!(tray_tooltip(manual), "FlowDesk · 已手动暂停采集");
        assert_eq!(pause_menu_state(manual), ("继续采集", true));

        let locked = PauseFlags {
            session_locked: true,
            ..PauseFlags::default()
        };
        assert_eq!(tray_tooltip(locked), "FlowDesk · 锁屏自动暂停采集");
        assert_eq!(pause_menu_state(locked), ("锁屏自动暂停中", false));

        let disconnected = PauseFlags {
            session_disconnected: true,
            ..PauseFlags::default()
        };
        assert_eq!(tray_tooltip(disconnected), "FlowDesk · 会话断开自动暂停采集");
        assert_eq!(
            pause_menu_state(disconnected),
            ("会话断开自动暂停中", false)
        );

        let both = PauseFlags {
            manual: true,
            session_locked: true,
            ..PauseFlags::default()
        };
        assert_eq!(tray_tooltip(both), "FlowDesk · 已手动暂停采集");
        assert_eq!(pause_menu_state(both), ("继续采集", true));

        let operation = PauseFlags {
            operation: true,
            ..PauseFlags::default()
        };
        assert_eq!(tray_tooltip(operation), "FlowDesk · 已暂停采集");
        assert_eq!(pause_menu_state(operation), ("自动暂停中", false));
    }

    fn sample_budget(
        enabled: bool,
        limit_bytes: u64,
        used_bytes: u64,
        used_percent: u32,
    ) -> NetworkBudgetStatus {
        use flowdesk::network_monitor::{
            BudgetBasis, ForecastMode, NetworkBudgetForecast,
        };
        NetworkBudgetStatus {
            enabled,
            limit_bytes,
            cycle_start_day: 1,
            basis: BudgetBasis::Total,
            forecast_mode: ForecastMode::Off,
            cycle_start: "2026-12-01".into(),
            cycle_end: "2026-12-31".into(),
            days_in_cycle: 31,
            elapsed_days: 10,
            up_bytes: 0,
            down_bytes: used_bytes,
            used_bytes,
            remaining_bytes: limit_bytes.saturating_sub(used_bytes),
            used_percent,
            triggered: Vec::new(),
            forecast: NetworkBudgetForecast {
                mode: ForecastMode::Off,
                available: false,
                projected_bytes: None,
                over_limit: false,
                reason: Some("off".into()),
            },
        }
    }

    #[test]
    fn tray_budget_progress_appears_in_tooltip_and_menu_only_when_enabled() {
        let running = PauseFlags::default();
        let manual = PauseFlags {
            manual: true,
            ..PauseFlags::default()
        };
        let disabled = sample_budget(false, 1_000, 1_000, 100);
        assert_eq!(
            tray_tooltip_with_budget(running, None),
            "FlowDesk · 键鼠输入洞察"
        );
        assert_eq!(
            tray_tooltip_with_budget(running, Some(&disabled)),
            "FlowDesk · 键鼠输入洞察"
        );
        assert_eq!(update_menu_label(None), "检查更新");
        assert_eq!(update_menu_label(Some("4.2.0")), "检查更新（发现 v4.2.0）");
        assert_eq!(budget_menu_label(None), "月度流量预算：未启用");
        assert_eq!(budget_menu_label(Some(&disabled)), "月度流量预算：未启用");

        let enabled = sample_budget(true, 1_000 * 1024u64.pow(3), 420 * 1024u64.pow(3), 42);
        assert_eq!(
            tray_tooltip_with_budget(running, Some(&enabled)),
            "FlowDesk · 键鼠输入洞察 · 流量 42%"
        );
        assert_eq!(
            tray_tooltip_with_budget(manual, Some(&enabled)),
            "FlowDesk · 已手动暂停采集 · 流量 42%"
        );
        assert_eq!(
            budget_menu_label(Some(&enabled)),
            "月度流量预算：42% · 剩余 580 GB"
        );

        let over = sample_budget(true, 100, 150, 150);
        assert_eq!(
            budget_menu_label(Some(&over)),
            "月度流量预算：150% · 已超出 50 B"
        );
    }
}
