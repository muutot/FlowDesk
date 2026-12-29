use crate::desktop_actions::{dispatch, DesktopAction};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Manager,
};

pub(crate) fn setup(handle: &tauri::AppHandle) -> Result<(), String> {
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
    Ok(())
}
