use std::mem;
use std::ptr::null_mut;
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, OnceLock};
use std::thread;

use parking_lot::RwLock;
use rdev::{Button, EventType};
use tokio::sync::watch;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::RemoteDesktop::{
    WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION,
};
// FFI wildcard imports are conventional: the windows_sys surface area is
// dozens of constants per module, and listing each by hand just adds noise
// to the call sites.
#[allow(clippy::wildcard_imports)]
use windows_sys::Win32::UI::Input::*;
#[allow(clippy::wildcard_imports)]
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::{
    app_monitor::AppMonitor,
    collection::CollectionGate,
    data::MonitorData,
    listener::{common, keyboard, SessionEventCallback},
    terror, tinfo,
};

static CB: OnceLock<common::CallbackData> = OnceLock::new();

// Keyboard uses Raw Input too: it does not depend on a low-level hook that
// Windows can silently remove when a database/report lock delays a callback.
fn raw_keyboard_event(vkey: u16, make_code: u16, flags: u16) -> Option<EventType> {
    if vkey == 0xff {
        return None;
    } // keyboard overrun, not a key
    let extended = u32::from(flags) & RI_KEY_E0 != 0;
    let key = keyboard::key_from_raw(vkey, make_code, extended);
    Some(if u32::from(flags) & RI_KEY_BREAK != 0 {
        EventType::KeyRelease(key)
    } else {
        EventType::KeyPress(key)
    })
}

unsafe fn process_raw_input(lparam: LPARAM) {
    let raw = match flowdesk_rawinput::read_raw_input(lparam) {
        Some(raw) => raw,
        _ => return,
    };

    if raw.header.dwType == RIM_TYPEKEYBOARD {
        if let Some(cb) = CB.get() {
            let kb = &raw.data.keyboard;
            if let Some(event) = raw_keyboard_event(kb.VKey, kb.MakeCode, kb.Flags) {
                common::process_event(&event, cb);
            }
        }
        return;
    }
    if raw.header.dwType != RIM_TYPEMOUSE {
        return;
    }
    let mouse = &raw.data.mouse;
    let flags = mouse.Anonymous.Anonymous.usButtonFlags as u32;
    if flags == 0 {
        // Movement-only packets are intentionally discarded before app
        // attribution or activity accounting.
        return;
    }

    if let Some(cb) = CB.get() {
        let data = mouse.Anonymous.Anonymous.usButtonData;

        if flags & RI_MOUSE_LEFT_BUTTON_DOWN != 0 {
            common::process_event(&EventType::ButtonPress(Button::Left), cb);
        }
        if flags & RI_MOUSE_LEFT_BUTTON_UP != 0 {
            common::process_event(&EventType::ButtonRelease(Button::Left), cb);
        }
        if flags & RI_MOUSE_RIGHT_BUTTON_DOWN != 0 {
            common::process_event(&EventType::ButtonPress(Button::Right), cb);
        }
        if flags & RI_MOUSE_RIGHT_BUTTON_UP != 0 {
            common::process_event(&EventType::ButtonRelease(Button::Right), cb);
        }
        if flags & RI_MOUSE_MIDDLE_BUTTON_DOWN != 0 {
            common::process_event(&EventType::ButtonPress(Button::Middle), cb);
        }
        if flags & RI_MOUSE_MIDDLE_BUTTON_UP != 0 {
            common::process_event(&EventType::ButtonRelease(Button::Middle), cb);
        }
        if flags & RI_MOUSE_BUTTON_4_DOWN != 0 {
            common::process_event(&EventType::ButtonPress(Button::Unknown(1)), cb);
        }
        if flags & RI_MOUSE_BUTTON_4_UP != 0 {
            common::process_event(&EventType::ButtonRelease(Button::Unknown(1)), cb);
        }
        if flags & RI_MOUSE_BUTTON_5_DOWN != 0 {
            common::process_event(&EventType::ButtonPress(Button::Unknown(2)), cb);
        }
        if flags & RI_MOUSE_BUTTON_5_UP != 0 {
            common::process_event(&EventType::ButtonRelease(Button::Unknown(2)), cb);
        }
        if flags & RI_MOUSE_WHEEL != 0 {
            let delta = data as i16;
            common::process_event(
                &EventType::Wheel {
                    delta_x: 0,
                    // High-resolution wheels report sub-120 deltas; dividing
                    // by 120 would turn those into 0 and drop the event.
                    delta_y: delta.signum() as i64,
                },
                cb,
            );
        }
        if flags & RI_MOUSE_HWHEEL != 0 {
            let delta = data as i16;
            common::process_event(
                &EventType::Wheel {
                    delta_x: delta.signum() as i64,
                    delta_y: 0,
                },
                cb,
            );
        }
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
        // PBT_APMRESUMESUSPEND always follows PBT_APMRESUMEAUTOMATIC (remote
        // wake sends only the latter), so handling both would unhook/rehook
        // twice for one resume and drop events in the gap.
        if event == PBT_APMRESUMEAUTOMATIC || event == PBT_APMRESUMECRITICAL {
            // Re-register input sinks after the system wakes.
            register_devices(hwnd);
            return 0;
        }
        return DefWindowProcA(hwnd, msg, wparam, lparam);
    }
    DefWindowProcA(hwnd, msg, wparam, lparam)
}

/// Re-register on startup/resume. No NOLEGACY: the collector must not suppress
/// keyboard/mouse messages intended for the foreground application.
unsafe fn register_devices(hwnd: HWND) {
    for (usage, name) in [(0x06, "keyboard"), (0x02, "mouse")] {
        if !flowdesk_rawinput::register_raw_input_device(hwnd, 0x01, usage, RIDEV_INPUTSINK) {
            terror!(
                "rawinput",
                "Failed to register {} Raw Input: {}",
                name,
                std::io::Error::last_os_error()
            );
        } else {
            tinfo!("rawinput", "{} Raw Input armed.", name);
        }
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
        CB.set(common::CallbackData {
            data,
            change_tx,
            app_monitor,
            feedback,
            gate,
            on_session_event,
        })
        .ok();

        unsafe {
            let hwnd = match flowdesk_rawinput::create_message_window(
                c"InputMonWndClass",
                Some(wnd_proc),
            ) {
                Ok(h) => h,
                Err(e) => {
                    terror!("rawinput", "{}", e);
                    return;
                }
            };

            if WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION as u32) == 0 {
                terror!(
                    "rawinput",
                    "Failed to register session notifications: {}",
                    std::io::Error::last_os_error()
                );
            } else {
                tinfo!("rawinput", "Session notifications armed.");
            }

            register_devices(hwnd);

            let mut msg = mem::zeroed();
            // GetMessageA returns -1 on error; treating that as a message
            // would dispatch a zeroed MSG in a tight loop, and falling out
            // of the loop would stop Raw Input delivery with no log line.
            loop {
                let ret = GetMessageA(&mut msg, null_mut(), 0, 0);
                if ret <= 0 {
                    if ret == -1 {
                        terror!(
                            "rawinput",
                            "Message loop failed (os error {}); input delivery is dead.",
                            std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
                        );
                    }
                    break;
                }
                if msg.message == WM_INPUT {
                    process_raw_input(msg.lParam);
                    // Raw Input messages must be passed to DefWindowProc so
                    // Windows can release the input buffer and perform its
                    // internal cleanup. Skipping this accumulates resources
                    // under sustained mouse movement.
                    DefWindowProcA(msg.hwnd, msg.message, msg.wParam, msg.lParam);
                } else {
                    TranslateMessage(&msg);
                    DispatchMessageA(&msg);
                }
            }
            WTSUnRegisterSessionNotification(hwnd);
        }
    });

    tinfo!("rawinput", "Raw Input listener started.");
}

#[cfg(test)]
mod tests {
    use super::*;
    use flowdesk_common::maps;
    #[test]
    fn raw_keyboard_events_reach_counts_and_optional_feedback() {
        let db = crate::database::Database::new(":memory:");
        let cb = common::CallbackData {
            data: Arc::new(RwLock::new(MonitorData::new(&db).unwrap())),
            change_tx: watch::channel(()).0,
            app_monitor: Arc::new(AppMonitor::new()),
            feedback: Some(Arc::new(super::super::InputFeedback::default())),
            gate: Arc::new(CollectionGate::default()),
            on_session_event: None,
        };
        let mut feedback = cb.feedback.as_ref().unwrap().subscribe();
        for _ in 0..4 {
            common::process_event(&raw_keyboard_event(0x41, 0x1e, 0).unwrap(), &cb);
            assert_eq!(feedback.try_recv().unwrap(), "a");
        }
        assert!(cb.data.read().get_key_counts().is_empty());
        common::process_event(
            &raw_keyboard_event(0x41, 0x1e, RI_KEY_BREAK as u16).unwrap(),
            &cb,
        );
        common::process_event(
            &raw_keyboard_event(93, 0x5d, RI_KEY_E0 as u16).unwrap(),
            &cb,
        );
        assert_eq!(feedback.try_recv().unwrap(), "menu");
        common::process_event(
            &raw_keyboard_event(93, 0x5d, (RI_KEY_E0 | RI_KEY_BREAK) as u16).unwrap(),
            &cb,
        );
        let counts = cb.data.read().get_key_counts();
        assert_eq!(counts.get("a"), Some(&1));
        assert_eq!(counts.get("menu"), Some(&1));
        assert!(feedback.try_recv().is_err());
        drop(feedback);
        assert!(!cb.feedback.as_ref().unwrap().is_active());
        common::process_event(
            &raw_keyboard_event(0x41, 0x1e, RI_KEY_BREAK as u16).unwrap(),
            &cb,
        );
        assert_eq!(cb.data.read().get_key_counts().get("a"), Some(&2));
    }
    #[test]
    fn raw_input_counts_on_release_and_maps_menu() {
        assert!(matches!(
            raw_keyboard_event(0x41, 0x1e, 0),
            Some(EventType::KeyPress(rdev::Key::KeyA))
        ));
        assert!(matches!(
            raw_keyboard_event(0x41, 0x1e, RI_KEY_BREAK as u16),
            Some(EventType::KeyRelease(rdev::Key::KeyA))
        ));
        if let Some(EventType::KeyRelease(key)) =
            raw_keyboard_event(93, 0x5d, (RI_KEY_BREAK | RI_KEY_E0) as u16)
        {
            assert_eq!(maps::key_to_string(&key).unwrap(), "menu");
        } else {
            panic!("menu release missing");
        }
        assert!(raw_keyboard_event(0xff, 0, 0).is_none());
    }
}
