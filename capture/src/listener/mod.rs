use std::sync::{atomic::AtomicUsize, Arc};

use parking_lot::RwLock;
use std::borrow::Cow;
use tokio::sync::{broadcast, watch};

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
}
impl Default for InputFeedback {
    fn default() -> Self {
        Self {
            tx: broadcast::channel(64).0,
            counts: broadcast::channel(128).0,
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
    pub(crate) fn publish_count(&self, update: CountUpdate) {
        let _ = self.counts.send(update);
    }
    pub(crate) fn publish(&self, key: Cow<'static, str>) {
        let _ = self.tx.send(key);
    }
}

use crate::app_monitor::AppMonitor;
use crate::data::MonitorData;

mod common;
mod keyboard;

#[cfg(windows)]
mod native;
#[cfg(windows)]
mod rawinput;
mod rdev;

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
    match kind {
        #[cfg(windows)]
        ListenerKind::Native => native::start(data, change_tx, client_count, app_monitor, feedback),
        #[cfg(windows)]
        ListenerKind::RawInput => {
            rawinput::start(data, change_tx, client_count, app_monitor, feedback)
        }
        ListenerKind::Rdev => rdev::start(data, change_tx, client_count, app_monitor, feedback),
    }
}
