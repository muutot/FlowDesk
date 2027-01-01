use std::collections::VecDeque;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, OnceLock, Weak};
use std::thread;

use parking_lot::{Condvar, Mutex, RwLock};

#[cfg(windows)]
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetMessageA, EVENT_SYSTEM_FOREGROUND, MSG, WINEVENT_OUTOFCONTEXT,
};

use crate::terror;

/// Raw foreground event passed from the WinEvent hook thread to the serial
/// resolver worker: the event's own window handle plus the local unix second
/// it was observed at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FocusEvent {
    pub hwnd: usize,
    pub at: i64,
    /// Idle seconds captured at event entry (GetLastInputInfo). Carried with
    /// the event so queued/blocked processing still sees the event-time value
    /// instead of the wall clock when the subscriber eventually runs.
    pub idle_secs: i64,
}

const FOCUS_QUEUE_CAPACITY: usize = 64;

/// Subscriber notified with the new app label, the focus event's timestamp
/// and the idle seconds captured when the event entered the hook.
pub type FocusSubscriber = Arc<dyn Fn(Arc<str>, i64, i64) + Send + Sync>;

/// Bounded hook-to-resolver queue. When full, the oldest pending event is
/// dropped so the newest focus event is always accepted and the cached app
/// still converges to the latest focus.
struct FocusQueue {
    state: Mutex<FocusQueueState>,
    ready: Condvar,
}

struct FocusQueueState {
    events: VecDeque<FocusEvent>,
    closed: bool,
}

impl FocusQueue {
    fn new() -> Self {
        Self {
            state: Mutex::new(FocusQueueState {
                events: VecDeque::with_capacity(FOCUS_QUEUE_CAPACITY),
                closed: false,
            }),
            ready: Condvar::new(),
        }
    }

    fn push_latest(&self, event: FocusEvent) {
        let mut state = self.state.lock();
        if state.events.len() >= FOCUS_QUEUE_CAPACITY {
            state.events.pop_front();
        }
        state.events.push_back(event);
        self.ready.notify_one();
    }

    fn pop(&self) -> Option<FocusEvent> {
        let mut state = self.state.lock();
        loop {
            if let Some(event) = state.events.pop_front() {
                return Some(event);
            }
            if state.closed {
                return None;
            }
            self.ready.wait(&mut state);
        }
    }

    fn close(&self) {
        let mut state = self.state.lock();
        state.closed = true;
        self.ready.notify_all();
    }
}

/// Work item handed to the dedicated subscriber worker. Subscribers run off
/// the resolver thread so a slow database write in one subscriber can never
/// stall foreground cache updates or resolution of later focus events.
struct DispatchJob {
    subscribers: Vec<FocusSubscriber>,
    app: Arc<str>,
    at: i64,
    idle_secs: i64,
}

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
    /// Subscribers notified (with the new app label and event time) on each
    /// focus switch. Used by the foreground usage-time sampler so it can
    /// seal/open sessions immediately instead of polling `GetForegroundWindow`
    /// a second time.
    subscribers: RwLock<Vec<FocusSubscriber>>,
    /// Bounded queue from the WinEvent hook thread to the serial resolver
    /// worker. Installed by `start` (or the test helper). Holds the newest
    /// events when the resolver is busy.
    events: Mutex<Option<Arc<FocusQueue>>>,
    /// Ordered queue to the dedicated subscriber worker.
    dispatch: Mutex<Sender<DispatchJob>>,
}

impl AppMonitor {
    pub fn new() -> Self {
        let (dispatch_tx, dispatch_rx) = channel::<DispatchJob>();
        thread::spawn(move || {
            while let Ok(job) = dispatch_rx.recv() {
                let DispatchJob {
                    subscribers,
                    app,
                    at,
                    idle_secs,
                } = job;
                for callback in subscribers {
                    callback(Arc::clone(&app), at, idle_secs);
                }
            }
        });
        AppMonitor {
            current: RwLock::new(Arc::from(Self::unknown())),
            subscribers: RwLock::new(Vec::new()),
            events: Mutex::new(None),
            dispatch: Mutex::new(dispatch_tx),
        }
    }

    /// Register a callback invoked on every foreground app change. The current
    /// value, event timestamp and event-entry idle seconds are passed so
    /// subscribers can act without reading back the cache or sampling idle
    /// later. Callbacks run on the ordered subscriber worker, off the resolver
    /// thread.
    pub fn subscribe(&self, callback: FocusSubscriber) {
        self.subscribers.write().push(callback);
    }

    /// Update the cached label and notify subscribers with the event time.
    /// Captures the current idle value for callers without an event-entry
    /// sample.
    #[cfg(any(test, feature = "test-support"))]
    #[allow(dead_code)]
    pub(crate) fn set_current_at(&self, app: Arc<str>, at: i64) {
        let idle_secs = crate::foreground_time::idle_seconds();
        self.set_current_at_with_idle(app, at, idle_secs);
    }

    /// Update the cached label synchronously and enqueue subscriber work in
    /// order on the dedicated worker, so a slow subscriber cannot block cache
    /// updates, event resolution or new subscriptions.
    pub(crate) fn set_current_at_with_idle(&self, app: Arc<str>, at: i64, idle_secs: i64) {
        *self.current.write() = Arc::clone(&app);
        let subscribers = self.subscribers.read().clone();
        if subscribers.is_empty() {
            return;
        }
        let _ = self.dispatch.lock().send(DispatchJob {
            subscribers,
            app,
            at,
            idle_secs,
        });
    }

    /// Enqueue a foreground event without waiting for process resolution or
    /// subscriber work, capturing idle at entry. Called on the WinEvent hook
    /// thread, so it must never block.
    pub(crate) fn submit_focus_event(&self, hwnd: usize, at: i64) {
        let idle_secs = crate::foreground_time::idle_seconds();
        self.submit_focus_event_with_idle(hwnd, at, idle_secs);
    }

    /// Enqueue a foreground event with an explicit idle value (testable entry
    /// for the hook's GetLastInputInfo sample).
    pub(crate) fn submit_focus_event_with_idle(&self, hwnd: usize, at: i64, idle_secs: i64) {
        let queue = self.events.lock().clone();
        if let Some(queue) = queue {
            queue.push_latest(FocusEvent {
                hwnd,
                at,
                idle_secs,
            });
        }
    }

    /// Install the bounded event queue and spawn the serial resolver worker.
    /// `resolve` maps an event's own window handle to an app label (Win32 in
    /// production, a deterministic fake in tests).
    fn install_event_queue(self: &Arc<Self>, resolve: Arc<dyn Fn(usize) -> String + Send + Sync>) {
        let queue = Arc::new(FocusQueue::new());
        let previous = self.events.lock().replace(Arc::clone(&queue));
        if let Some(previous) = previous {
            previous.close();
        }
        self.spawn_worker(resolve, queue);
    }

    /// Serial resolver worker: resolves each queued event's own hwnd and
    /// updates the cache in arrival order, entirely off the hook thread. It
    /// only enqueues subscriber work, so a slow subscriber never delays the
    /// next resolution or the cached app update.
    fn spawn_worker(
        self: &Arc<Self>,
        resolve: Arc<dyn Fn(usize) -> String + Send + Sync>,
        queue: Arc<FocusQueue>,
    ) {
        let weak: Weak<AppMonitor> = Arc::downgrade(self);
        thread::spawn(move || {
            while let Some(event) = queue.pop() {
                let Some(monitor) = weak.upgrade() else {
                    break;
                };
                let app = resolve(event.hwnd);
                monitor.set_current_at_with_idle(Arc::from(app), event.at, event.idle_secs);
            }
        });
    }

    #[cfg(test)]
    pub(crate) fn install_event_queue_for_test(
        self: &Arc<Self>,
        resolve: Arc<dyn Fn(usize) -> String + Send + Sync>,
    ) {
        self.install_event_queue(resolve);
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
        // Start the serial resolver worker before installing the hook so every
        // callback has a consumer; the hook thread only enqueues events.
        #[cfg(windows)]
        self.install_event_queue(Arc::new(|hwnd| Self::resolve_hwnd_app(hwnd)));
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
        use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
        let hwnd = unsafe { GetForegroundWindow() };
        Self::resolve_window_app(hwnd)
    }

    /// Resolve an event's own window handle (rather than re-querying the
    /// current foreground window, which may already have moved on while an
    /// earlier event was queued).
    #[cfg(windows)]
    fn resolve_hwnd_app(hwnd: usize) -> String {
        Self::resolve_window_app(hwnd as windows_sys::Win32::Foundation::HWND)
    }

    #[cfg(not(windows))]
    fn resolve_hwnd_app(_hwnd: usize) -> String {
        Self::unknown().to_string()
    }

    #[cfg(windows)]
    fn resolve_window_app(hwnd: windows_sys::Win32::Foundation::HWND) -> String {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

        unsafe {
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

impl Drop for AppMonitor {
    fn drop(&mut self) {
        if let Some(queue) = self.events.lock().take() {
            queue.close();
        }
    }
}

#[cfg(windows)]
static INSTANCE: OnceLock<Arc<AppMonitor>> = OnceLock::new();

/// WinEvent callback for `EVENT_SYSTEM_FOREGROUND`: enqueue the event's own
/// window handle, arrival time and entry-time idle sample for the serial
/// resolver worker. Runs on the hook thread and must return immediately — no
/// process query, no SQLite work.
#[cfg(windows)]
unsafe extern "system" fn foreground_callback(
    _hhook: HWINEVENTHOOK,
    _event: u32,
    hwnd: windows_sys::Win32::Foundation::HWND,
    _id_object: i32,
    _id_child: i32,
    _id_event_thread: u32,
    _dwms_event_time: u32,
) {
    if let Some(inst) = INSTANCE.get() {
        inst.submit_focus_event(hwnd as usize, chrono::Local::now().timestamp());
    }
}

impl Default for AppMonitor {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn blocking_subscriber_does_not_block_subscribe() {
        let monitor = Arc::new(AppMonitor::new());
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let release_rx = std::sync::Mutex::new(release_rx);
        monitor.subscribe(Arc::new(move |_app: Arc<str>, _at: i64, _idle: i64| {
            let _ = entered_tx.send(());
            let _ = release_rx.lock().unwrap().recv();
        }));
        let notifier = Arc::clone(&monitor);
        let sender = thread::spawn(move || notifier.set_current_at(Arc::from("slow.exe"), 10));
        entered_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("slow subscriber was not entered");
        // While the slow subscriber runs, subscribe must not wait on it.
        let registered = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&registered);
        let subscriber_monitor = Arc::clone(&monitor);
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let (late_tx, late_rx) = std::sync::mpsc::channel();
        thread::spawn(move || {
            subscriber_monitor.subscribe(Arc::new(move |_app: Arc<str>, _at: i64, _idle: i64| {
                flag.store(true, Ordering::SeqCst);
                let _ = late_tx.send(());
            }));
            let _ = done_tx.send(());
        });
        done_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("subscribe blocked behind a running subscriber");
        release_tx.send(()).unwrap();
        sender.join().unwrap();
        // Let the slow subscriber's second invocation return immediately.
        drop(release_tx);
        // The late subscriber receives the next event.
        monitor.set_current_at(Arc::from("next.exe"), 20);
        late_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("late subscriber did not receive the next event");
        assert!(registered.load(Ordering::SeqCst));
    }

    #[test]
    fn serial_worker_resolves_each_event_hwnd_in_order() {
        let monitor = Arc::new(AppMonitor::new());
        let (seen_tx, seen_rx) = std::sync::mpsc::channel();
        monitor.subscribe(Arc::new(move |app: Arc<str>, at: i64, _idle: i64| {
            let _ = seen_tx.send((app.to_string(), at));
        }));
        monitor.install_event_queue_for_test(Arc::new(|hwnd| match hwnd {
            0xA => "a.exe".to_string(),
            0xB => "b.exe".to_string(),
            0xC => "c.exe".to_string(),
            _ => "unknown".to_string(),
        }));
        monitor.submit_focus_event(0xA, 100);
        monitor.submit_focus_event(0xB, 130);
        monitor.submit_focus_event(0xC, 190);
        let mut events = Vec::new();
        for _ in 0..3 {
            events.push(
                seen_rx
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .expect("worker dropped an event"),
            );
        }
        assert_eq!(
            events,
            vec![
                ("a.exe".to_string(), 100),
                ("b.exe".to_string(), 130),
                ("c.exe".to_string(), 190),
            ]
        );
        assert_eq!(monitor.current_app().as_ref(), "c.exe");
    }

    #[test]
    fn hook_enqueue_is_non_blocking_while_worker_is_busy() {
        let monitor = Arc::new(AppMonitor::new());
        let (updated_tx, updated_rx) = std::sync::mpsc::channel();
        monitor.subscribe(Arc::new(move |app: Arc<str>, _at: i64, _idle: i64| {
            let _ = updated_tx.send(app.to_string());
        }));
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let release_rx = Mutex::new(release_rx);
        monitor.install_event_queue_for_test(Arc::new(move |hwnd| {
            if hwnd == 1 {
                let _ = entered_tx.send(());
                let _ = release_rx.lock().recv();
            }
            format!("app{hwnd}.exe")
        }));
        monitor.submit_focus_event(1, 10);
        entered_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("worker never entered the resolver");
        let start = std::time::Instant::now();
        for hwnd in 100..300usize {
            monitor.submit_focus_event(hwnd, 20 + hwnd as i64);
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(1),
            "hook enqueue must not wait for a busy worker"
        );
        release_tx.send(()).unwrap();
        let first = updated_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("released worker did not process the first event");
        assert_eq!(first, "app1.exe");
        // The bounded queue drops the oldest pending events when full, so the
        // retained window starts at app236 (100..299 -> last 64).
        let mut last = String::new();
        for _ in 0..64 {
            last = updated_rx
                .recv_timeout(std::time::Duration::from_secs(5))
                .expect("worker did not drain queued events");
        }
        assert_eq!(last, "app299.exe");
        assert_eq!(monitor.current_app().as_ref(), "app299.exe");
    }

    #[test]
    fn slow_subscriber_does_not_delay_current_app_updates() {
        let monitor = Arc::new(AppMonitor::new());
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let release_rx = std::sync::Mutex::new(release_rx);
        monitor.subscribe(Arc::new(move |_app: Arc<str>, _at: i64, _idle: i64| {
            let _ = entered_tx.send(());
            let _ = release_rx.lock().unwrap().recv();
        }));
        monitor.install_event_queue_for_test(Arc::new(|hwnd| format!("app{hwnd}.exe")));
        monitor.submit_focus_event(1, 10);
        entered_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("slow subscriber was not entered");
        assert_eq!(monitor.current_app().as_ref(), "app1.exe");
        monitor.submit_focus_event(2, 20);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while monitor.current_app().as_ref() != "app2.exe" {
            assert!(
                std::time::Instant::now() < deadline,
                "current app stalled behind the blocked subscriber"
            );
            thread::sleep(std::time::Duration::from_millis(1));
        }
        drop(release_tx);
    }

    #[test]
    fn full_hook_queue_keeps_latest_event_and_converges() {
        let monitor = Arc::new(AppMonitor::new());
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let release_rx = Mutex::new(release_rx);
        monitor.install_event_queue_for_test(Arc::new(move |hwnd| {
            if hwnd == 1 {
                let _ = entered_tx.send(());
                let _ = release_rx.lock().recv();
            }
            format!("app{hwnd}.exe")
        }));
        monitor.submit_focus_event(1, 10);
        entered_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("resolver never entered");
        for hwnd in 2..=200usize {
            monitor.submit_focus_event(hwnd, 10 + hwnd as i64);
        }
        release_tx.send(()).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while monitor.current_app().as_ref() != "app200.exe" {
            assert!(
                std::time::Instant::now() < deadline,
                "queue overflow dropped the newest focus event"
            );
            thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    #[test]
    fn subscriber_receives_idle_captured_at_event_entry() {
        let monitor = Arc::new(AppMonitor::new());
        let (seen_tx, seen_rx) = std::sync::mpsc::channel();
        monitor.subscribe(Arc::new(move |app: Arc<str>, at: i64, idle: i64| {
            let _ = seen_tx.send((app.to_string(), at, idle));
        }));
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let release_rx = Mutex::new(release_rx);
        monitor.install_event_queue_for_test(Arc::new(move |hwnd| {
            let _ = entered_tx.send(());
            let _ = release_rx.lock().recv();
            format!("app{hwnd}.exe")
        }));
        monitor.submit_focus_event_with_idle(7, 100, 42);
        entered_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("resolver did not pick up the event");
        // Delay processing: the subscriber must still see the entry-time idle,
        // not a value resampled when the callback finally runs.
        thread::sleep(std::time::Duration::from_millis(20));
        release_tx.send(()).unwrap();
        let event = seen_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("subscriber did not receive the event");
        assert_eq!(event, ("app7.exe".to_string(), 100, 42));
    }
}
