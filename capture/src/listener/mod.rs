use std::sync::{
    atomic::{AtomicI64, AtomicUsize, Ordering},
    Arc,
};

use parking_lot::RwLock;
use std::borrow::Cow;
use tokio::sync::{broadcast, watch};

use crate::collection::{CollectionGate, SessionEvent};

/// Authoritative count after a recorded input (keyboard release, mouse click,
/// or wheel). Not an optimistic key-down increment.
#[derive(Clone, Debug, serde::Serialize)]
pub struct CountUpdate {
    pub key: Cow<'static, str>,
    pub count: u64,
    pub date: String,
    pub revision: u64,
}

/// Transient visual feedback/counts; nothing is retained for hidden UIs.
pub struct InputFeedback {
    tx: broadcast::Sender<Cow<'static, str>>,
    counts: broadcast::Sender<CountUpdate>,
    /// Coalesced input-activity signal for event-driven consumers such as the
    /// opt-in break reminder. At most one notification per wall-clock second.
    activity: watch::Sender<u64>,
    last_activity_second: AtomicI64,
}
impl Default for InputFeedback {
    fn default() -> Self {
        Self {
            tx: broadcast::channel(64).0,
            counts: broadcast::channel(128).0,
            activity: watch::channel(0).0,
            last_activity_second: AtomicI64::new(i64::MIN),
        }
    }
}
impl InputFeedback {
    pub fn subscribe(&self) -> broadcast::Receiver<Cow<'static, str>> {
        self.tx.subscribe()
    }
    pub fn is_active(&self) -> bool {
        self.tx.receiver_count() != 0
    }
    pub fn subscribe_counts(&self) -> broadcast::Receiver<CountUpdate> {
        self.counts.subscribe()
    }
    pub fn counts_active(&self) -> bool {
        self.counts.receiver_count() != 0
    }
    pub fn subscribe_activity(&self) -> watch::Receiver<u64> {
        self.activity.subscribe()
    }
    pub(crate) fn note_activity(&self) {
        self.note_activity_at(crate::foreground_time::now_secs());
    }
    pub(crate) fn note_activity_at(&self, now: i64) {
        let previous = self.last_activity_second.swap(now, Ordering::Relaxed);
        if previous != now {
            self.activity
                .send_modify(|version| *version = version.wrapping_add(1));
        }
    }
    pub(crate) fn publish_count(&self, update: CountUpdate) {
        let _ = self.counts.send(update);
    }
    pub(crate) fn publish(&self, key: Cow<'static, str>) {
        let _ = self.tx.send(key);
    }
}

use crate::app_monitor::AppMonitor;
use crate::data::MonitorData;

pub type SessionEventCallback = Arc<dyn Fn(SessionEvent) + Send + Sync>;

mod common;
mod keyboard;

#[cfg(windows)]
mod native;
#[cfg(windows)]
mod rawinput;
mod rdev;

/// Map a `WM_WTSSESSION_CHANGE` wParam to the gate transition we care about.
/// Logon/logoff and other WTS events are intentionally ignored: the process
/// exits on logoff and has nothing to resume before a session is interactive.
#[cfg(windows)]
pub(crate) fn session_event_from_wts(event: u32) -> Option<SessionEvent> {
    #[allow(clippy::wildcard_imports)]
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    match event {
        WTS_SESSION_LOCK => Some(SessionEvent::Locked),
        WTS_SESSION_UNLOCK => Some(SessionEvent::Unlocked),
        WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT => Some(SessionEvent::Disconnected),
        WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT => Some(SessionEvent::Reconnected),
        _ => None,
    }
}

pub enum ListenerKind {
    #[cfg(windows)]
    Native,
    #[cfg(windows)]
    RawInput,
    Rdev,
}

impl ListenerKind {
    pub fn from_str(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            #[cfg(windows)]
            "native" => Self::Native,
            #[cfg(windows)]
            "rawinput" => Self::RawInput,
            _ => Self::Rdev,
        }
    }
}

pub fn start(
    kind: ListenerKind,
    data: Arc<RwLock<MonitorData>>,
    change_tx: watch::Sender<()>,
    client_count: Arc<AtomicUsize>,
    app_monitor: Arc<AppMonitor>,
) {
    start_with_feedback(kind, data, change_tx, client_count, app_monitor, None);
}

pub fn start_with_feedback(
    kind: ListenerKind,
    data: Arc<RwLock<MonitorData>>,
    change_tx: watch::Sender<()>,
    client_count: Arc<AtomicUsize>,
    app_monitor: Arc<AppMonitor>,
    feedback: Option<Arc<InputFeedback>>,
) {
    start_with_control(
        kind,
        data,
        change_tx,
        client_count,
        app_monitor,
        feedback,
        Arc::new(CollectionGate::default()),
        None,
    );
}

/// Start the input listener together with the shared privacy/pause gate.
/// `on_session_event` is invoked after the gate has already applied the WTS
/// transition, so a slow runtime sync never delays dropping input.
pub fn start_with_control(
    kind: ListenerKind,
    data: Arc<RwLock<MonitorData>>,
    change_tx: watch::Sender<()>,
    client_count: Arc<AtomicUsize>,
    app_monitor: Arc<AppMonitor>,
    feedback: Option<Arc<InputFeedback>>,
    gate: Arc<CollectionGate>,
    on_session_event: Option<SessionEventCallback>,
) {
    match kind {
        #[cfg(windows)]
        ListenerKind::Native => native::start(
            data,
            change_tx,
            client_count,
            app_monitor,
            feedback,
            gate,
            on_session_event,
        ),
        #[cfg(windows)]
        ListenerKind::RawInput => rawinput::start(
            data,
            change_tx,
            client_count,
            app_monitor,
            feedback,
            gate,
            on_session_event,
        ),
        ListenerKind::Rdev => rdev::start(
            data,
            change_tx,
            client_count,
            app_monitor,
            feedback,
            gate,
            on_session_event,
        ),
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn activity_watch_coalesces_same_second_and_bumps_on_new_activity() {
        let feedback = InputFeedback::default();
        let mut activity = feedback.subscribe_activity();
        assert!(!activity.has_changed().unwrap());
        feedback.note_activity_at(100);
        assert!(activity.has_changed().unwrap());
        let _ = activity.borrow_and_update();
        // Repeated input inside the same wall-clock second stays coalesced.
        feedback.note_activity_at(100);
        feedback.note_activity_at(100);
        assert!(!activity.has_changed().unwrap());
        feedback.note_activity_at(101);
        assert!(activity.has_changed().unwrap());
        let _ = activity.borrow_and_update();
        feedback.note_activity_at(103);
        assert!(activity.has_changed().unwrap());
    }

    #[test]
    fn wts_session_events_map_only_to_lock_and_session_transitions() {
        assert_eq!(session_event_from_wts(7), Some(SessionEvent::Locked));
        assert_eq!(session_event_from_wts(8), Some(SessionEvent::Unlocked));
        assert_eq!(session_event_from_wts(2), Some(SessionEvent::Disconnected));
        assert_eq!(session_event_from_wts(4), Some(SessionEvent::Disconnected));
        assert_eq!(session_event_from_wts(1), Some(SessionEvent::Reconnected));
        assert_eq!(session_event_from_wts(3), Some(SessionEvent::Reconnected));
        assert_eq!(session_event_from_wts(6), None);
        assert_eq!(session_event_from_wts(999), None);
    }
}
