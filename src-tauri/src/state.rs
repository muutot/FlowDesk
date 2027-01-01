use flowdesk::runtime::Runtime;
use serde_json::Value;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

// Runtime, automatic smoke-test flag, native input capture enabled.
pub(crate) struct DesktopState(
    pub(crate) Arc<Runtime>,
    pub(crate) bool,
    pub(crate) bool,
    pub(crate) AtomicBool,
);

/// Result of registering the toast AppUserModelID plus the most recent toast
/// delivery/registration error, surfaced through `get_status`.
#[derive(Default)]
pub(crate) struct ToastStatus(std::sync::Mutex<ToastStatusData>);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ToastStatusData {
    registered: bool,
    last_error: Option<String>,
}

impl ToastStatus {
    pub(crate) fn set_registration(&self, result: &Result<(), String>) {
        let mut status = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match result {
            Ok(()) => {
                status.registered = true;
                status.last_error = None;
            }
            Err(error) => {
                status.registered = false;
                status.last_error = Some(error.clone());
            }
        }
    }

    pub(crate) fn record_error(&self, error: String) {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .last_error = Some(error);
    }

    pub(crate) fn snapshot(&self) -> ToastStatusData {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

impl ToastStatusData {
    pub(crate) fn to_value(&self) -> Value {
        serde_json::json!({
            "registered": self.registered,
            "last_error": self.last_error.clone(),
        })
    }
}

/// Where a notification's 打开 / tap action should navigate once the main
/// window exists. Stored before the window is requested so a freshly created
/// WebView can drain it on mount even if the live event is missed; the
/// frontend consumes it through `take_pending_reminder_open`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReminderOpenTarget {
    pub(crate) todo_id: Option<String>,
    pub(crate) meeting_id: Option<String>,
    pub(crate) meeting_date: Option<String>,
}

impl ReminderOpenTarget {
    pub(crate) fn has_target(&self) -> bool {
        self.todo_id.is_some() || self.meeting_id.is_some()
    }
}

#[derive(Default)]
pub(crate) struct PendingReminderOpen(std::sync::Mutex<Option<ReminderOpenTarget>>);

impl PendingReminderOpen {
    pub(crate) fn store(&self, target: ReminderOpenTarget) {
        *self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(target);
    }

    pub(crate) fn peek(&self) -> Option<ReminderOpenTarget> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub(crate) fn take(&self) -> Option<ReminderOpenTarget> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
    }
}

/// Set by the tray "检查更新" action before the main window is requested. An
/// already-loaded page drains the emitted event; a freshly created page reads
/// it through `take_pending_update_check` on mount, mirroring reminders.
#[derive(Default)]
pub(crate) struct PendingUpdateCheck(AtomicBool);

impl PendingUpdateCheck {
    pub(crate) fn store(&self) {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    pub(crate) fn peek(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub(crate) fn take(&self) -> bool {
        self.0.swap(false, std::sync::atomic::Ordering::SeqCst)
    }
}

/// Exit-save failure that may have been emitted before the main window (and
/// its frontend listener) existed. Drained by `take_pending_save_error`.
#[derive(Default)]
pub(crate) struct PendingSaveError(std::sync::Mutex<Option<String>>);

impl PendingSaveError {
    pub(crate) fn store(&self, error: String) {
        *self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(error);
    }

    pub(crate) fn take(&self) -> Option<String> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_update_check_takes_once() {
        let pending = PendingUpdateCheck::default();
        assert!(!pending.peek());
        assert!(!pending.take());
        pending.store();
        assert!(pending.peek());
        assert!(pending.take());
        assert!(!pending.peek());
        assert!(!pending.take());
    }

    #[test]
    fn pending_save_error_take_returns_once_and_latest_write_wins() {
        let pending = PendingSaveError::default();
        assert_eq!(pending.take(), None);
        pending.store("first failure".to_string());
        pending.store("second failure".to_string());
        assert_eq!(pending.take().as_deref(), Some("second failure"));
        assert_eq!(pending.take(), None);
    }

    #[test]
    fn toast_status_records_registration_and_delivery_errors() {
        let status = ToastStatus::default();
        status.set_registration(&Err("register failed".to_string()));
        let snapshot = status.snapshot();
        assert!(!snapshot.registered);
        assert_eq!(snapshot.last_error.as_deref(), Some("register failed"));
        assert_eq!(
            snapshot.to_value(),
            serde_json::json!({"registered": false, "last_error": "register failed"})
        );

        status.set_registration(&Ok(()));
        assert_eq!(
            status.snapshot(),
            ToastStatusData {
                registered: true,
                last_error: None,
            }
        );
        status.record_error("toast failed".to_string());
        let snapshot = status.snapshot();
        assert!(snapshot.registered);
        assert_eq!(snapshot.last_error.as_deref(), Some("toast failed"));
    }

    #[test]
    fn pending_reminder_open_stores_peeks_and_takes_once() {
        let pending = PendingReminderOpen::default();
        assert_eq!(pending.take(), None);
        let target = ReminderOpenTarget {
            todo_id: Some("todo-1".into()),
            meeting_id: None,
            meeting_date: None,
        };
        pending.store(target.clone());
        assert_eq!(pending.peek(), Some(target.clone()));
        assert_eq!(pending.take(), Some(target));
        assert_eq!(pending.peek(), None);
        assert_eq!(pending.take(), None);
        assert_eq!(
            serde_json::to_value(ReminderOpenTarget {
                todo_id: None,
                meeting_id: Some("m1".into()),
                meeting_date: Some("2026-12-10".into()),
            })
            .unwrap(),
            serde_json::json!({"todoId": null, "meetingId": "m1", "meetingDate": "2026-12-10"})
        );
    }
}
