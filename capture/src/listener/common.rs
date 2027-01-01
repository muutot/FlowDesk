use std::borrow::Cow;
use std::sync::Arc;

use parking_lot::RwLock;
use rdev::EventType;
use tokio::sync::watch;

use crate::app_monitor::AppMonitor;
use crate::collection::{CollectionGate, SessionEvent};
use crate::data::{EventKind, MonitorData};
use flowdesk_common::maps;

pub struct CallbackData {
    pub feedback: Option<Arc<super::InputFeedback>>,
    pub data: Arc<RwLock<MonitorData>>,
    pub change_tx: watch::Sender<()>,
    /// Shared foreground-app tracker; read on every event to attribute the
    /// key/click to the application it happened in.
    pub app_monitor: Arc<AppMonitor>,
    /// Shared pause/ignore policy checked before feedback and counting.
    pub gate: Arc<CollectionGate>,
    /// Runtime wake callback invoked after a WTS lock/session transition has
    /// already been applied to `gate` by this listener thread.
    pub on_session_event: Option<super::SessionEventCallback>,
}

impl CallbackData {
    pub fn handle_session_event(&self, event: SessionEvent) {
        self.gate.apply_session_event(event);
        if let Some(callback) = &self.on_session_event {
            callback(event);
        }
    }
}

pub fn process_event(event_type: &EventType, cb: &CallbackData) {
    // Key-down is feedback only. Totals remain release-based so key repeat
    // cannot inflate counts. With no subscriber there is no mapping/allocation.
    if let EventType::KeyPress(key) = event_type {
        if cb.gate.is_paused() {
            return;
        }
        if let Some(feedback) = cb.feedback.as_ref() {
            let app = cb.app_monitor.current_app();
            if cb.gate.is_app_ignored(&app) {
                return;
            }
            feedback.note_activity();
            if feedback.is_active() {
                if let Some(name) = maps::key_to_string(key) {
                    feedback.publish(name);
                }
            }
        }
        return;
    }
    let (key_name, kind): (Option<Cow<'static, str>>, EventKind) = match event_type {
        EventType::KeyRelease(key) => (maps::key_to_string(key), EventKind::Keyboard),
        EventType::ButtonPress(button) => (maps::button_to_string(button), EventKind::MouseClick),
        EventType::Wheel { delta_x, delta_y } => {
            // Scroll direction is counted but does NOT feed the click/key
            // rate peaks (per project scope: we track clicks, not scroll
            // distance).
            if *delta_y > 0 {
                (Some(Cow::Borrowed("m_scroll_up")), EventKind::Other)
            } else if *delta_y < 0 {
                (Some(Cow::Borrowed("m_scroll_down")), EventKind::Other)
            } else if *delta_x > 0 {
                (Some(Cow::Borrowed("m_scroll_right")), EventKind::Other)
            } else if *delta_x < 0 {
                (Some(Cow::Borrowed("m_scroll_left")), EventKind::Other)
            } else {
                (None, EventKind::Other)
            }
        }
        _ => (None, EventKind::Other),
    };

    if let Some(ref name) = key_name {
        // Drop ignored/paused input before feedback, counting or any change
        // notification. The gate is the same policy the foreground sampler
        // consults, so an ignored app records neither inputs nor minutes.
        if cb.gate.is_paused() {
            return;
        }
        // Every event is attributed to the foreground window cached by
        // AppMonitor. On Windows it is updated in real time by a
        // SetWinEventHook(EVENT_SYSTEM_FOREGROUND) callback, so there is no
        // attribution lag on focus switches. Off Windows the label stays
        // "unknown"; reading it here is a cheap Arc clone either way.
        let app = cb.app_monitor.current_app();
        if cb.gate.is_app_ignored(&app) {
            return;
        }
        // Visual feedback stays press-based: KeyRelease is excluded above,
        // and ButtonRelease / Wheel must not re-publish either — a mouse
        // button up or every wheel tick flashing the zone is exactly the
        // leak the press-based convention (AGENTS.md) exists to prevent.
        if matches!(event_type, EventType::ButtonPress(_)) {
            if let Some(feedback) = cb.feedback.as_ref().filter(|f| f.is_active()) {
                feedback.publish(name.clone());
            }
        }
        let mut data = cb.data.write();
        if data.paused || cb.gate.is_paused() {
            return;
        }
        // The ignore list can be replaced while this event is in flight;
        // re-check after taking the data lock so a just-ignored app does not
        // record one more event.
        if cb.gate.is_app_ignored(&app) {
            return;
        }
        data.record_event(name, kind, &app);
        if let Some(feedback) = cb.feedback.as_ref() {
            feedback.note_activity();
        }
        // No subscriber in tray -> no payload allocation or IPC work. While a
        // deferred day base is still unloaded, suppress absolute snapshots so
        // a subscriber cannot replace its last known day with a delta-only
        // total; change_tx still wakes consumers to fetch the authoritative
        // value once the base has been loaded.
        let needs_base = data.needs_base();
        let update = cb
            .feedback
            .as_ref()
            .filter(|f| f.counts_active() && !needs_base)
            .map(|_| super::CountUpdate {
                key: name.clone(),
                count: data.key_count(name),
                date: data.today.clone(),
                revision: data.revision(),
            });
        drop(data);
        if let Some(update) = update {
            cb.feedback.as_ref().unwrap().publish_count(update);
        }
        cb.change_tx.send_modify(|_| ());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{database::Database, listener::InputFeedback};

    fn callback_with_gate(gate: Arc<CollectionGate>) -> CallbackData {
        let db = Database::new(":memory:");
        CallbackData {
            data: Arc::new(RwLock::new(MonitorData::new(&db).unwrap())),
            change_tx: watch::channel(()).0,
            app_monitor: Arc::new(AppMonitor::new()),
            feedback: Some(Arc::new(InputFeedback::default())),
            gate,
            on_session_event: None,
        }
    }

    fn callback() -> CallbackData {
        callback_with_gate(Arc::new(CollectionGate::default()))
    }

    #[test]
    fn authoritative_counts_are_immediate_on_release_without_animation_subscription() {
        let cb = callback();
        let bus = cb.feedback.as_ref().unwrap();
        let mut counts = bus.subscribe_counts();
        assert!(!bus.is_active());
        process_event(&EventType::KeyPress(rdev::Key::KeyA), &cb);
        assert!(counts.try_recv().is_err());
        process_event(&EventType::KeyRelease(rdev::Key::KeyA), &cb);
        let first = counts.try_recv().unwrap();
        assert_eq!(first.key, "a");
        assert_eq!(first.count, 1);
        assert_eq!(first.date, cb.data.read().today);
        process_event(&EventType::KeyRelease(rdev::Key::KeyA), &cb);
        let second = counts.try_recv().unwrap();
        assert_eq!(second.count, 2);
        assert!(second.revision > first.revision);
        cb.data.write().paused = true;
        process_event(&EventType::KeyRelease(rdev::Key::KeyA), &cb);
        assert!(counts.try_recv().is_err());
        drop(counts);
        assert!(!bus.counts_active());
        cb.data.write().paused = false;
        process_event(&EventType::KeyRelease(rdev::Key::KeyA), &cb);
        let mut reopened = bus.subscribe_counts();
        assert!(reopened.try_recv().is_err());
        assert_eq!(cb.data.read().key_count("a"), 3);
    }

    #[test]
    fn feedback_is_press_based_and_does_not_change_counting() {
        let cb = callback();
        let mut feedback = cb.feedback.as_ref().unwrap().subscribe();
        process_event(&EventType::KeyPress(rdev::Key::KeyA), &cb);
        assert_eq!(feedback.try_recv().unwrap(), "a");
        assert!(cb.data.read().get_key_counts().is_empty());
        process_event(&EventType::KeyRelease(rdev::Key::KeyA), &cb);
        assert!(feedback.try_recv().is_err());
        assert_eq!(cb.data.read().get_key_counts()["a"], 1);
        process_event(&EventType::ButtonPress(rdev::Button::Left), &cb);
        assert_eq!(feedback.try_recv().unwrap(), "m_left");
        // ButtonRelease and Wheel must NOT publish visual feedback.
        process_event(&EventType::ButtonRelease(rdev::Button::Left), &cb);
        assert!(feedback.try_recv().is_err());
        process_event(&EventType::Wheel { delta_x: 0, delta_y: 1 }, &cb);
        assert!(feedback.try_recv().is_err());
    }

    #[test]
    fn tray_has_no_visual_subscriber_or_replayed_feedback() {
        let cb = callback();
        let bus = cb.feedback.as_ref().unwrap();
        assert!(!bus.is_active());
        process_event(&EventType::KeyPress(rdev::Key::KeyA), &cb);
        let mut rx = bus.subscribe();
        assert!(rx.try_recv().is_err());
        drop(rx);
        assert!(!bus.is_active());
    }

    #[test]
    fn absolute_counts_are_suppressed_while_day_base_is_pending() {
        let cb = callback();
        let bus = cb.feedback.as_ref().unwrap();
        let mut counts = bus.subscribe_counts();
        let changes = cb.change_tx.subscribe();
        {
            let mut data = cb.data.write();
            let date = data.today.clone();
            data.force_current_need_base_for_test(&date);
            data.base_counts.insert("a".into(), 100);
        }
        process_event(&EventType::KeyRelease(rdev::Key::KeyA), &cb);
        assert!(
            counts.try_recv().is_err(),
            "delta-only counts must not be published before the base loads"
        );
        assert!(changes.has_changed().unwrap());
        assert_eq!(cb.data.read().key_count("a"), 101);
    }

    #[test]
    fn paused_input_and_mouse_motion_never_notify_statistics() {
        let cb = callback();
        let changes = cb.change_tx.subscribe();
        cb.data.write().paused = true;
        process_event(&EventType::KeyRelease(rdev::Key::KeyA), &cb);
        process_event(&EventType::MouseMove { x: 1., y: 2. }, &cb);
        assert!(!changes.has_changed().unwrap());
        assert!(!cb.data.read().has_pending_changes());
    }

    #[test]
    fn ignored_foreground_app_drops_feedback_counts_wheel_and_notifications() {
        let gate = Arc::new(CollectionGate::new());
        gate.set_ignored_apps(vec!["code.exe".into()]);
        let cb = callback_with_gate(gate);
        cb.app_monitor.set_current_at(Arc::from("Code.EXE"), 0);
        let mut feedback = cb.feedback.as_ref().unwrap().subscribe();
        let mut counts = cb.feedback.as_ref().unwrap().subscribe_counts();
        let activity = cb.feedback.as_ref().unwrap().subscribe_activity();
        let changes = cb.change_tx.subscribe();

        process_event(&EventType::KeyPress(rdev::Key::KeyA), &cb);
        process_event(&EventType::KeyRelease(rdev::Key::KeyA), &cb);
        process_event(&EventType::ButtonPress(rdev::Button::Left), &cb);
        process_event(&EventType::Wheel { delta_x: 0, delta_y: 1 }, &cb);
        assert!(feedback.try_recv().is_err());
        assert!(counts.try_recv().is_err());
        assert!(!activity.has_changed().unwrap());
        assert!(!changes.has_changed().unwrap());
        assert!(cb.data.read().get_key_counts().is_empty());
        assert!(!cb.data.read().has_pending_changes());

        // Another app is unaffected by the ignore list.
        cb.app_monitor.set_current_at(Arc::from("chrome.exe"), 0);
        process_event(&EventType::KeyPress(rdev::Key::KeyA), &cb);
        assert_eq!(feedback.try_recv().unwrap(), "a");
        assert!(activity.has_changed().unwrap());
        process_event(&EventType::KeyRelease(rdev::Key::KeyA), &cb);
        assert_eq!(counts.try_recv().unwrap().count, 1);
        assert!(changes.has_changed().unwrap());
    }

    #[test]
    fn paused_gate_drops_press_feedback_and_counting() {
        let gate = Arc::new(CollectionGate::new());
        gate.set_manual_paused(true);
        let cb = callback_with_gate(gate.clone());
        let mut feedback = cb.feedback.as_ref().unwrap().subscribe();
        let mut counts = cb.feedback.as_ref().unwrap().subscribe_counts();
        let activity = cb.feedback.as_ref().unwrap().subscribe_activity();
        process_event(&EventType::KeyPress(rdev::Key::KeyA), &cb);
        process_event(&EventType::KeyRelease(rdev::Key::KeyA), &cb);
        process_event(&EventType::ButtonPress(rdev::Button::Left), &cb);
        assert!(feedback.try_recv().is_err());
        assert!(counts.try_recv().is_err());
        assert!(!activity.has_changed().unwrap());
        assert!(cb.data.read().get_key_counts().is_empty());
        gate.set_manual_paused(false);
        process_event(&EventType::KeyPress(rdev::Key::KeyA), &cb);
        assert_eq!(feedback.try_recv().unwrap(), "a");
        assert!(activity.has_changed().unwrap());
    }

    #[test]
    fn session_events_apply_to_gate_and_wake_runtime_callback() {
        let gate = Arc::new(CollectionGate::default());
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut cb = callback_with_gate(gate.clone());
        let calls_for_cb = calls.clone();
        cb.on_session_event = Some(Arc::new(move |_event| {
            calls_for_cb.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }));
        let mut feedback = cb.feedback.as_ref().unwrap().subscribe();

        cb.handle_session_event(SessionEvent::Locked);
        assert!(gate.flags().session_locked);
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        process_event(&EventType::KeyPress(rdev::Key::KeyA), &cb);
        assert!(feedback.try_recv().is_err());

        cb.handle_session_event(SessionEvent::Unlocked);
        assert!(!gate.flags().session_locked);
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 2);
        process_event(&EventType::KeyPress(rdev::Key::KeyA), &cb);
        assert_eq!(feedback.try_recv().unwrap(), "a");
    }
}
