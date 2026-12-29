use std::sync::{atomic::AtomicUsize, Arc};
use std::thread;

use parking_lot::RwLock;
use rdev::EventType;
use tokio::sync::watch;

use crate::listener::common;
use crate::{app_monitor::AppMonitor, data::MonitorData, terror, tinfo};

pub fn start(
    data: Arc<RwLock<MonitorData>>,
    change_tx: watch::Sender<()>,
    _client_count: Arc<AtomicUsize>,
    app_monitor: Arc<AppMonitor>,
    feedback: Option<Arc<super::InputFeedback>>,
) {
    thread::spawn(move || {
        let cb = common::CallbackData {
            data,
            change_tx,
            app_monitor,
            feedback,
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
