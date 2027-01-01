use std::mem;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::{atomic::AtomicUsize, Arc, OnceLock};
use std::thread;

use parking_lot::RwLock;
use rdev::{Button, EventType};
use tokio::sync::watch;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleA;
use windows_sys::Win32::System::RemoteDesktop::{
    WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION,
};
#[allow(clippy::wildcard_imports)]
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::{
    app_monitor::AppMonitor,
    collection::CollectionGate,
    data::MonitorData,
    listener::{common, keyboard, SessionEventCallback},
    terror, tinfo,
};

extern "system" {
    fn CallNextHookEx(hhk: HHOOK, code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT;
    fn GetMessageA(
        msg: *mut MSG,
        hwnd: *mut std::ffi::c_void,
        msgfiltermin: u32,
        msgfiltermax: u32,
    ) -> i32;
}

// Hook handles are swapped only from the listener thread that installed them
// (the same thread the LL hooks invoke callbacks on); AtomicPtr keeps the
// Rust side free of `static mut` UB.
static KEYBOARD_HOOK: AtomicPtr<std::ffi::c_void> = AtomicPtr::new(null_mut());
static MOUSE_HOOK: AtomicPtr<std::ffi::c_void> = AtomicPtr::new(null_mut());

static CB: OnceLock<common::CallbackData> = OnceLock::new();

unsafe extern "system" fn hook_callback(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        if let Some(et) = msg_to_event(wparam, lparam) {
            if let Some(cb) = CB.get() {
                common::process_event(&et, cb);
            }
        }
    }
    CallNextHookEx(null_mut(), code, wparam, lparam)
}

unsafe fn msg_to_event(wparam: WPARAM, lparam: LPARAM) -> Option<EventType> {
    let msg = wparam as u32;
    match msg {
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
            // Use the same Raw-Input parser as the default backend: generic
            // VK_SHIFT/VK_CONTROL/VK_MENU need the scan code + E0 flag to tell
            // left from right, otherwise they become unmappable "shift"/"ctrl"/
            // "alt" labels that the wide-table storage silently drops.
            let key = keyboard::key_from_raw(kb.vkCode as u16, kb.scanCode as u16, kb.flags & LLKHF_EXTENDED != 0);
            Some(EventType::KeyPress(key))
        }
        WM_KEYUP | WM_SYSKEYUP => {
            let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
            let key = keyboard::key_from_raw(kb.vkCode as u16, kb.scanCode as u16, kb.flags & LLKHF_EXTENDED != 0);
            Some(EventType::KeyRelease(key))
        }
        WM_LBUTTONDOWN => Some(EventType::ButtonPress(Button::Left)),
        WM_LBUTTONUP => Some(EventType::ButtonRelease(Button::Left)),
        WM_RBUTTONDOWN => Some(EventType::ButtonPress(Button::Right)),
        WM_RBUTTONUP => Some(EventType::ButtonRelease(Button::Right)),
        WM_MBUTTONDOWN => Some(EventType::ButtonPress(Button::Middle)),
        WM_MBUTTONUP => Some(EventType::ButtonRelease(Button::Middle)),
        WM_XBUTTONDOWN => {
            let mouse = &*(lparam as *const MSLLHOOKSTRUCT);
            let code = (mouse.mouseData >> 16) as u8;
            Some(EventType::ButtonPress(Button::Unknown(code)))
        }
        WM_XBUTTONUP => {
            let mouse = &*(lparam as *const MSLLHOOKSTRUCT);
            let code = (mouse.mouseData >> 16) as u8;
            Some(EventType::ButtonRelease(Button::Unknown(code)))
        }
        WM_MOUSEMOVE => None,
        // Non-client clicks (title bar, borders, scrollbars) arrive as
        // WM_NC* variants: without these the native backend silently drops
        // every click outside a window's client area, unlike the rawinput
        // and rdev backends which capture all mouse input.
        WM_NCLBUTTONDOWN | WM_NCRBUTTONDOWN | WM_NCMBUTTONDOWN => {
            let button = match msg {
                WM_NCRBUTTONDOWN => Button::Right,
                WM_NCMBUTTONDOWN => Button::Middle,
                _ => Button::Left,
            };
            Some(EventType::ButtonPress(button))
        }
        WM_NCLBUTTONUP | WM_NCRBUTTONUP | WM_NCMBUTTONUP => {
            let button = match msg {
                WM_NCRBUTTONUP => Button::Right,
                WM_NCMBUTTONUP => Button::Middle,
                _ => Button::Left,
            };
            Some(EventType::ButtonRelease(button))
        }
        WM_NCXBUTTONDOWN | WM_NCXBUTTONUP => {
            let mouse = &*(lparam as *const MSLLHOOKSTRUCT);
            let code = (mouse.mouseData >> 16) as u8;
            Some(if msg == WM_NCXBUTTONDOWN {
                EventType::ButtonPress(Button::Unknown(code))
            } else {
                EventType::ButtonRelease(Button::Unknown(code))
            })
        }
        WM_MOUSEWHEEL => {
            let mouse = &*(lparam as *const MSLLHOOKSTRUCT);
            let delta = (mouse.mouseData >> 16) as i16;
            Some(EventType::Wheel {
                delta_x: 0,
                delta_y: delta.signum() as i64,
            })
        }
        WM_MOUSEHWHEEL => {
            let mouse = &*(lparam as *const MSLLHOOKSTRUCT);
            let delta = (mouse.mouseData >> 16) as i16;
            Some(EventType::Wheel {
                delta_x: delta.signum() as i64,
                delta_y: 0,
            })
        }
        _ => None,
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_WTSSESSION_CHANGE {
        if let Some(event) = super::session_event_from_wts(wparam as u32) {
            if let Some(cb) = CB.get() {
                cb.handle_session_event(event);
            }
        }
        return 0;
    }
    if msg == WM_POWERBROADCAST {
        let event = wparam as u32;
        // PBT_APMRESUMESUSPEND is always preceded by PBT_APMRESUMEAUTOMATIC
        // (remote wake sends only the latter), so handling it too would
        // unhook/rehook twice for one resume and drop events in the gap.
        if event == PBT_APMRESUMEAUTOMATIC || event == PBT_APMRESUMECRITICAL {
            // The system just woke up: low-level hooks are dead, re-arm them.
            rearm_hooks();
            return 0;
        }
        return DefWindowProcA(hwnd, msg, wparam, lparam);
    }
    DefWindowProcA(hwnd, msg, wparam, lparam)
}

/// Re-install the keyboard and mouse hooks. Called once at startup and again
/// on every system resume, where low-level input hooks stop firing.
unsafe fn rearm_hooks() {
    let old_kb = KEYBOARD_HOOK.swap(null_mut(), Ordering::AcqRel);
    if !old_kb.is_null() {
        UnhookWindowsHookEx(old_kb);
    }
    let old_mouse = MOUSE_HOOK.swap(null_mut(), Ordering::AcqRel);
    if !old_mouse.is_null() {
        UnhookWindowsHookEx(old_mouse);
    }
    let kb = SetWindowsHookExA(WH_KEYBOARD_LL, Some(hook_callback), null_mut(), 0);
    if kb.is_null() {
        terror!("native", "Failed to install keyboard hook");
    }
    KEYBOARD_HOOK.store(kb, Ordering::Release);
    let mouse = SetWindowsHookExA(WH_MOUSE_LL, Some(hook_callback), null_mut(), 0);
    if mouse.is_null() {
        terror!("native", "Failed to install mouse hook");
    }
    MOUSE_HOOK.store(mouse, Ordering::Release);
    if !kb.is_null() && !mouse.is_null() {
        tinfo!("native", "Input hooks armed.");
    }
}

pub fn start(
    data: Arc<RwLock<MonitorData>>,
    change_tx: watch::Sender<()>,
    _client_count: Arc<AtomicUsize>,
    app_monitor: Arc<AppMonitor>,
    feedback: Option<Arc<super::InputFeedback>>,
    gate: Arc<CollectionGate>,
    on_session_event: Option<SessionEventCallback>,
) {
    thread::spawn(move || {
        unsafe {
            let _ = CB.set(common::CallbackData {
                data,
                change_tx,
                app_monitor,
                feedback,
                gate,
                on_session_event,
            });

            // Build an invisible message window so we can receive
            // WM_POWERBROADCAST and re-arm hooks after system resume.
            // A real module handle is required: with a NULL instance the
            // class/window registration can silently fail, leaving no window
            // to receive the resume broadcast.
            let instance = GetModuleHandleA(null_mut());
            if instance.is_null() {
                terror!("native", "Failed to get module handle");
                return;
            }
            let class_name = b"InputNativeWnd\0";
            let wc = WNDCLASSEXA {
                cbSize: std::mem::size_of::<WNDCLASSEXA>() as u32,
                style: 0,
                lpfnWndProc: Some(wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: instance,
                hIcon: null_mut(),
                hCursor: null_mut(),
                hbrBackground: null_mut(),
                lpszMenuName: null_mut(),
                lpszClassName: class_name.as_ptr(),
                hIconSm: null_mut(),
            };
            if RegisterClassExA(&wc) == 0 {
                terror!("native", "Failed to register window class");
                return;
            }
            let hwnd = CreateWindowExA(
                0,
                class_name.as_ptr(),
                null_mut(),
                0,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                instance,
                null_mut(),
            );
            if hwnd.is_null() {
                terror!("native", "Failed to create message window");
                return;
            }

            if WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION as u32) == 0 {
                terror!(
                    "native",
                    "Failed to register session notifications: {}",
                    std::io::Error::last_os_error()
                );
            } else {
                tinfo!("native", "Session notifications armed.");
            }

            rearm_hooks();

            let mut msg = mem::zeroed();
            // GetMessageA returns -1 on error: falling out of the loop here
            // would silently uninstall the LL hooks (they die with this
            // thread) and stop all capture without a single log line.
            loop {
                let ret = GetMessageA(&mut msg, null_mut(), 0, 0);
                if ret <= 0 {
                    if ret == -1 {
                        terror!(
                            "native",
                            "Message loop failed (os error {}); input hooks are dead.",
                            std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
                        );
                    }
                    break;
                }
                TranslateMessage(&msg);
                DispatchMessageA(&msg);
            }
            WTSUnRegisterSessionNotification(hwnd);
        }
    });

    tinfo!("native", "Native Windows listener started.");
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use flowdesk_common::maps;

    unsafe fn key_event(vk: u32, scan: u32, extended: bool, up: bool) -> EventType {
        let mut kb: KBDLLHOOKSTRUCT = std::mem::zeroed();
        kb.vkCode = vk;
        kb.scanCode = scan;
        kb.flags = if extended { LLKHF_EXTENDED } else { 0 };
        let msg = if up { WM_KEYUP } else { WM_KEYDOWN };
        msg_to_event(msg as WPARAM, &kb as *const _ as LPARAM).unwrap()
    }

    #[test]
    fn generic_modifier_vks_resolve_to_distinct_left_right_keys() {
        // Generic VK_SHIFT with left/right scan codes must map to distinct,
        // storable labels (shift_l / shift_r), not the dropped "shift" label.
        for (scan, expected) in [(0x2a, "shift_l"), (0x36, "shift_r")] {
            let ev = unsafe { key_event(0x10, scan, false, true) };
            match ev {
                EventType::KeyRelease(k) => {
                    assert_eq!(maps::key_to_string(&k).unwrap(), expected);
                }
                _ => panic!("expected a key release"),
            }
        }
        // Generic VK_CONTROL with E0 distinguishes right ctrl.
        let ev = unsafe { key_event(0x11, 0x1d, true, true) };
        match ev {
            EventType::KeyRelease(k) => assert_eq!(maps::key_to_string(&k).unwrap(), "ctrl_r"),
            _ => panic!("expected a key release"),
        }
    }
}
