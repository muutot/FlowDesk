use std::sync::{atomic::AtomicUsize, Arc};
use std::thread;

use parking_lot::RwLock;
use rdev::EventType;
use tokio::sync::watch;

use crate::collection::CollectionGate;
use crate::listener::{common, SessionEventCallback};
use crate::{app_monitor::AppMonitor, data::MonitorData, terror, tinfo};

pub fn start(
    data: Arc<RwLock<MonitorData>>,
    change_tx: watch::Sender<()>,
    _client_count: Arc<AtomicUsize>,
    app_monitor: Arc<AppMonitor>,
    feedback: Option<Arc<super::InputFeedback>>,
    gate: Arc<CollectionGate>,
    on_session_event: Option<SessionEventCallback>,
) {
    #[cfg(windows)]
    session_watch::spawn(Arc::clone(&gate), on_session_event.clone());
    thread::spawn(move || {
        let cb = common::CallbackData {
            data,
            change_tx,
            app_monitor,
            feedback,
            gate,
            on_session_event,
        };
        if let Err(e) = rdev::listen(move |event| {
            // Delegate to the shared event router so attribution (per-app)
            // and counter accounting stay in one place. MouseMove is ignored
            // at the source; `common::process_event` also skips non-key
            // non-click events.
            if matches!(event.event_type, EventType::MouseMove { .. }) {
                return;
            }
            common::process_event(&event.event_type, &cb);
        }) {
            terror!("rdev", "rdev listener error: {:?}", e);
        }
    });

    tinfo!("rdev", "rdev listener started.");
}

/// `rdev` has no message window of its own. On Windows, spawn a hidden
/// top-level window solely for `WM_WTSSESSION_CHANGE` so lock/session
/// auto-pause works with this listener too; the other Windows listeners
/// register WTS on their existing input message window instead.
#[cfg(windows)]
mod session_watch {
    use super::*;
    use std::mem;
    use std::ptr::null_mut;
    use std::sync::OnceLock;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::RemoteDesktop::{
        WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION,
    };
    #[allow(clippy::wildcard_imports)]
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    static CB: OnceLock<(Arc<CollectionGate>, Option<SessionEventCallback>)> = OnceLock::new();

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_WTSSESSION_CHANGE {
            if let Some((gate, callback)) = CB.get() {
                if let Some(event) = crate::listener::session_event_from_wts(wparam as u32) {
                    gate.apply_session_event(event);
                    if let Some(callback) = callback {
                        callback(event);
                    }
                }
            }
            return 0;
        }
        DefWindowProcA(hwnd, msg, wparam, lparam)
    }

    pub fn spawn(gate: Arc<CollectionGate>, on_session_event: Option<SessionEventCallback>) {
        if CB.set((gate, on_session_event)).is_err() {
            return;
        }
        thread::spawn(move || unsafe {
            let hwnd = match flowdesk_rawinput::create_message_window(
                c"InputRdevWtsWndClass",
                Some(wnd_proc),
            ) {
                Ok(hwnd) => hwnd,
                Err(error) => {
                    terror!("rdev", "会话通知窗口创建失败：{error}");
                    return;
                }
            };
            if WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION as u32) == 0 {
                terror!(
                    "rdev",
                    "Failed to register session notifications: {}",
                    std::io::Error::last_os_error()
                );
            } else {
                tinfo!("rdev", "Session notifications armed.");
            }
            let mut msg = mem::zeroed();
            loop {
                let ret = GetMessageA(&mut msg, null_mut(), 0, 0);
                if ret <= 0 {
                    if ret == -1 {
                        terror!(
                            "rdev",
                            "GetMessageA failed: {}",
                            std::io::Error::last_os_error()
                        );
                    }
                    break;
                }
                TranslateMessage(&msg);
                DispatchMessageA(&msg);
            }
            WTSUnRegisterSessionNotification(hwnd);
        });
    }
}
