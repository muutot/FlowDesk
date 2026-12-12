use std::sync::{Arc, OnceLock};
use std::thread;

use parking_lot::RwLock;

#[cfg(windows)]
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetMessageA, EVENT_SYSTEM_FOREGROUND, MSG, WINEVENT_OUTOFCONTEXT,
};

use crate::terror;

/// Tracks the currently focused application (its executable name) so that
/// every key/click can be attributed to the app it happened in.  This mirrors
/// keyStats' process-PID based attribution: we only record the exe name
/// (e.g. `code.exe`, `chrome.exe`), never the window title or key content.
/// For windows whose owning process cannot be opened (UWP hosts, shell UI)
/// a coarse, fixed label (`uwp`, `taskbar`, `desktop`) or the window class
/// name is used — still no free-form title text is ever recorded.
///
/// On Windows the foreground window is tracked **in real time** via a
/// `SetWinEventHook(EVENT_SYSTEM_FOREGROUND)` hook: the cache updates the
/// instant the focused window changes, so there is no attribution lag on a
/// focus switch and almost no CPU cost (the callback only runs on actual
/// switches).  Off Windows there is no such hook, so the label stays
/// `"unknown"` — no polling loop is used.
///
/// The hook deliberately does NOT set `WINEVENT_SKIPOWNPROCESS`: when this app's
/// own window takes focus we still resolve it (to `flowdesk-desktop.exe`), so
/// usage of this app is attributed to itself and input sent while its UI is
/// focused is not misattributed to the previously focused app. This mirrors
/// how ordinary screen-time trackers count the app itself.
///
/// Every input event reads the cached foreground window via `current_app()`.
///
/// When the process can't be opened (elevated/UAC/system UI) we fall back to
/// the window class / title for a best-effort label instead of "unknown".
pub struct AppMonitor {
    /// Refcounted, immutable label. The foreground name changes only on a
    /// focus switch, so every input event can take an `Arc` clone (one atomic
    /// increment) instead of copying the string.
    current: RwLock<Arc<str>>,
    /// Subscribers notified (with the new app label) on each focus switch.
    /// Used by the foreground usage-time sampler so it can seal/open sessions
    /// immediately instead of polling `GetForegroundWindow` a second time.
    subscribers: RwLock<Vec<Arc<dyn Fn(Arc<str>) + Send + Sync>>>,
}

impl AppMonitor {
    pub fn new() -> Self {
        AppMonitor {
            current: RwLock::new(Arc::from(Self::unknown())),
            subscribers: RwLock::new(Vec::new()),
        }
    }

    /// Register a callback invoked on every foreground app change. The current
    /// value is passed so subscribers can act without reading back the cache.
    /// Callbacks run on the hook thread — keep them short and non-blocking.
    pub fn subscribe(&self, callback: Arc<dyn Fn(Arc<str>) + Send + Sync>) {
        self.subscribers.write().push(callback);
    }

    /// Update the cached label and notify subscribers. Called by the OS hook
    /// and by the initial seed; keeps cache updates and notifications atomic
    /// with respect to each other.
    pub(crate) fn set_current(&self, app: Arc<str>) {
        *self.current.write() = Arc::clone(&app);
        let subscribers = self.subscribers.read();
        for callback in subscribers.iter() {
            callback(Arc::clone(&app));
        }
    }

    /// Cheap snapshot of the exe name of the foreground window right now.
    /// Returns a refcounted handle: no string copy on the input hot path.
    pub fn current_app(&self) -> Arc<str> {
        self.current.read().clone()
    }

    fn unknown() -> &'static str {
        "unknown"
    }

    /// Spawn the background tracker.  Uses `Arc<Self>` so the real-time hook
    /// can keep the latest foreground app cached.
    pub fn start(self: &Arc<Self>) {
        // Expose this instance to the (static) WinEvent callback so it can
        // update the shared foreground cache.
        let _ = INSTANCE.set(Arc::clone(self));
        let this = Arc::clone(self);
        thread::spawn(move || {
            #[cfg(windows)]
            unsafe {
                // Arm the hook BEFORE seeding: any focus switch between the
                // seed query and hook installation is then corrected by the
                // hook itself instead of leaving a stale label in the cache.
                let hook = SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    std::ptr::null_mut(),
                    Some(foreground_callback),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                );
                if hook.is_null() {
                    terror!(
                        "app_monitor",
                        "Failed to install foreground hook; attribution stays unknown"
                    );
                    // A frozen seed would misattribute every later input event
                    // to whatever happened to be focused at startup; reset to
                    // the explicit "unknown" label instead of a stale name.
                    *this.current.write() = Arc::from(Self::unknown());
                    return;
                }
                // No subscribers yet at this point, so seeding only primes
                // the cache; focus switches update it from here on.
                let seed = Arc::from(Self::query_foreground_app());
                *this.current.write() = seed;
                // WINEVENT_OUTOFCONTEXT delivers foreground-change events to
                // this thread, which must pump messages.  The callback fires
                // synchronously as messages are retrieved, so a bare pump loop
                // is all we need (no Translate/Dispatch required).
                let mut msg: MSG = std::mem::zeroed();
                // GetMessageA returns -1 on error: exiting the loop would
                // unregister the hook and freeze app attribution at its last
                // value without any log line.
                loop {
                    let ret = GetMessageA(&mut msg, std::ptr::null_mut(), 0, 0);
                    if ret <= 0 {
                        if ret == -1 {
                            terror!(
                                "app_monitor",
                                "Message loop failed (os error {}); foreground tracking is frozen.",
                                std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
                            );
                        }
                        break;
                    }
                    // hook subsystem invokes `foreground_callback` here.
                }
                let _ = UnhookWinEvent(hook);
            }
            // No polling fallback: without a native foreground-change event
            // there is nothing to update, and the label stays "unknown".
        });
    }

    #[cfg(windows)]
    fn query_foreground_app() -> String {
        use windows_sys::Win32::Foundation::{CloseHandle, HWND};
        use windows_sys::Win32::System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowThreadProcessId,
        };

        unsafe {
            let hwnd: HWND = GetForegroundWindow();
            if hwnd.is_null() {
                return Self::unknown().to_string();
            }
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == 0 {
                return Self::unknown().to_string();
            }
            // Preferred: resolve the process image name via its PID.
            // LIMITED_INFORMATION is enough for QueryFullProcessImageNameW and
            // succeeds for elevated processes where the previous
            // QUERY_INFORMATION | VM_READ access was denied, which was the
            // main source of window-class labels such as `Tauri Window`.
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if !handle.is_null() {
                let mut buf = [0u16; 1024];
                let mut size: u32 = buf.len() as u32;
                let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size);
                CloseHandle(handle);
                if ok != 0 && size > 0 {
                    let path = String::from_utf16_lossy(&buf[..size as usize]);
                    if let Some(name) = std::path::Path::new(&path)
                        .file_name()
                        .and_then(|s| s.to_str())
                    {
                        return name.to_string();
                    }
                }
            }
            // Fallback: OpenProcess failed (e.g. elevated process, UAC prompt,
            // desktop / taskbar / start-menu).  Rather than collapsing every
            // such window into "unknown", use the window class (a stable,
            // non-sensitive identifier) for a best-effort label.
            Self::fallback_window_label(hwnd)
        }
    }

    /// Best-effort label for a foreground window whose owning process could not
    /// be opened.  Uses the window class — a constrained, non-sensitive set.
    /// UWP hosts get a fixed coarse label: reading the window title would
    /// record free-form user content (mail subjects, document names) in the
    /// stats database, which this tool deliberately never does.
    #[cfg(windows)]
    fn fallback_window_label(hwnd: windows_sys::Win32::Foundation::HWND) -> String {
        use windows_sys::Win32::UI::WindowsAndMessaging::GetClassNameW;

        unsafe {
            let mut class = [0u16; 256];
            let class_len = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
            let class_name = if class_len > 0 {
                String::from_utf16_lossy(&class[..class_len as usize])
            } else {
                String::new()
            };

            fn process_exe_name(hwnd: windows_sys::Win32::Foundation::HWND) -> Option<String> {
                use windows_sys::Win32::Foundation::CloseHandle;
                use windows_sys::Win32::System::Threading::{
                    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
                };
                use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

                let mut pid = 0;
                unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
                if pid == 0 {
                    return None;
                }
                let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
                if handle.is_null() {
                    return None;
                }
                let mut buf = [0u16; 1024];
                let mut size = buf.len() as u32;
                let ok =
                    unsafe { QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size) };
                unsafe { CloseHandle(handle) };
                if ok == 0 || size == 0 {
                    return None;
                }
                let path = String::from_utf16_lossy(&buf[..size as usize]);
                std::path::Path::new(&path)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .map(str::to_string)
            }

            // Friendly labels for well-known shell / system windows.
            match class_name.as_str() {
                "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" => return "taskbar".to_string(),
                "Progman" | "WorkerW" => return "desktop".to_string(),
                _ => {}
            }

            // Common frameless WebView/Electron/Qt windows can own a process
            // while OpenProcess in query_foreground_app() was denied. Retrying
            // with LIMITED_INFORMATION here keeps the label an exe name, which
            // is essential: only exe names can resolve to app icons.
            if !matches!(
                class_name.as_str(),
                "ApplicationFrameWindow" | "Windows.UI.Core.CoreWindow" | "Windows.UI.Xaml.Window"
            ) {
                if let Some(exe) = process_exe_name(hwnd) {
                    return exe;
                }
            }

            // UWP / modern-app hosts and anything else without a useful
            // class collapse to a fixed label instead of the window title
            // (privacy: titles can contain sensitive user content).
            if matches!(
                class_name.as_str(),
                "ApplicationFrameWindow" | "Windows.UI.Core.CoreWindow" | "Windows.UI.Xaml.Window"
            ) {
                return "uwp".to_string();
            }

            // No executable label: keep the constrained window class as a
            // coarse bucket. A title is deliberately never read (it can hold
            // private text), and inventing a specific exe from a generic class
            // would misattribute usage.
            if class_name.is_empty() {
                Self::unknown().to_string()
            } else {
                class_name
            }
        }
    }

    #[cfg(not(windows))]
    fn query_foreground_app() -> String {
        Self::unknown().to_string()
    }
}

#[cfg(windows)]
static INSTANCE: OnceLock<Arc<AppMonitor>> = OnceLock::new();

/// WinEvent callback for `EVENT_SYSTEM_FOREGROUND`: the focused window just
/// changed, so re-resolve and cache its owning app.  Runs on the hook thread
/// (the one pumping messages in `start_polling`).
#[cfg(windows)]
unsafe extern "system" fn foreground_callback(
    _hhook: HWINEVENTHOOK,
    _event: u32,
    _hwnd: windows_sys::Win32::Foundation::HWND,
    _id_object: i32,
    _id_child: i32,
    _id_event_thread: u32,
    _dwms_event_time: u32,
) {
    if let Some(inst) = INSTANCE.get() {
        inst.set_current(Arc::from(AppMonitor::query_foreground_app()));
    }
}

impl Default for AppMonitor {
    fn default() -> Self {
        Self::new()
    }
}
