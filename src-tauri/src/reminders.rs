use crate::state::ToastStatus;
use flowdesk::meeting::MeetingStore;
use flowdesk::todo::TodoStore;
use flowdesk::todo_reminder;
use std::sync::Arc;
use tauri::Manager;

/// Load reminder settings from `file`. Only a missing file (never configured)
/// uses the enabled defaults; a corrupt or unreadable file is a different
/// state and falls back to disabled so it can never re-enable reminders the
/// user switched off.
pub(crate) fn load_reminder_settings(file: &std::path::Path) -> todo_reminder::ReminderSettings {
    let fallback_disabled = || {
        todo_reminder::ReminderSettings {
            enabled: false,
            ..Default::default()
        }
        .clamped()
    };
    match std::fs::read_to_string(file) {
        Ok(text) => match serde_json::from_str::<todo_reminder::ReminderSettings>(&text) {
            Ok(settings) => settings.clamped(),
            Err(error) => {
                flowdesk::log::log_warn(
                    "reminders",
                    &format!(
                        "读取提醒设置失败（{}），已按关闭提醒处理：{error}",
                        file.display()
                    ),
                );
                fallback_disabled()
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            todo_reminder::ReminderSettings::default().clamped()
        }
        Err(error) => {
            flowdesk::log::log_warn(
                "reminders",
                &format!(
                    "读取提醒设置失败（{}），已按关闭提醒处理：{error}",
                    file.display()
                ),
            );
            fallback_disabled()
        }
    }
}

/// Write reminder settings atomically (temp file + rename) so a crash or
/// failed write leaves the previous `reminders.json` intact.
pub(crate) fn save_reminder_settings(
    file: &std::path::Path,
    value: todo_reminder::ReminderSettings,
) -> Result<(), String> {
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?;
    let mut tmp = file.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp);
    std::fs::write(&tmp, text).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })?;
    std::fs::rename(&tmp, file).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })?;
    Ok(())
}

/// Desktop reminder settings, persisted in `reminders.json` next to the other
/// portable data so the choice survives a restart.
pub(crate) struct ReminderState {
    file: std::path::PathBuf,
    /// Mirrors the file so `get` never has to read it back.
    value: std::sync::Mutex<todo_reminder::ReminderSettings>,
    /// The scheduler reads its settings from here: saving publishes, and the
    /// loop re-reads them on its next wake-up instead of at the next restart.
    live: tokio::sync::watch::Sender<todo_reminder::ReminderSettings>,
}

impl ReminderState {
    pub(crate) fn get(&self) -> todo_reminder::ReminderSettings {
        *self.value.lock().unwrap()
    }
    pub(crate) fn save(&self, value: todo_reminder::ReminderSettings) -> Result<(), String> {
        let mut current = self.value.lock().unwrap();
        save_reminder_settings(&self.file, value)?;
        *current = value;
        self.live.send_replace(value);
        Ok(())
    }

    /// Re-read `reminders.json` after an archive restore replaced the file,
    /// publishing the new settings to the reminder scheduler.
    pub(crate) fn reload_from_file(&self) -> Result<(), String> {
        let value = match std::fs::read_to_string(&self.file) {
            Ok(text) => serde_json::from_str::<todo_reminder::ReminderSettings>(&text)
                .map_err(|error| format!("提醒设置格式无效：{error}"))?
                .clamped(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                todo_reminder::ReminderSettings::default().clamped()
            }
            Err(error) => return Err(format!("读取提醒设置失败：{error}")),
        };
        *self.value.lock().unwrap() = value;
        self.live.send_replace(value);
        Ok(())
    }
}

/// Send one desktop notification now. Used by `--notify-test` to prove the
/// whole toast path (app id, plugin, Windows delivery) works — a dropped toast
/// is otherwise silent, which reads as "reminders are broken".
pub(crate) fn deliver_toast(app: &tauri::AppHandle, title: &str, body: &str) -> Result<(), String> {
    use tauri_plugin_notification::NotificationExt;
    app.notification()
        .builder()
        .title(title)
        .body(body)
        .show()
        .map_err(|e| e.to_string())
}

pub(crate) fn install(
    handle: &tauri::AppHandle,
    data_dir: &std::path::Path,
    todo_store: &Arc<TodoStore>,
    meeting_store: &Arc<MeetingStore>,
) {
    let reminder_file = data_dir.join("reminders.json");
    let reminder_settings = load_reminder_settings(&reminder_file);
    let app_handle = handle.clone();
    // Spawn on the app's own runtime: `setup` runs synchronously, so
    // `tokio::spawn` here would panic with "no reactor running".
    let (reminder_tx, reminder_rx) = tokio::sync::watch::channel(reminder_settings);
    tauri::async_runtime::spawn(todo_reminder::run(
        Arc::clone(todo_store),
        Arc::clone(meeting_store),
        reminder_rx,
        move |reminder| {
            use tauri_plugin_notification::NotificationExt;
            let mut builder = app_handle
                .notification()
                .builder()
                .title(&reminder.title)
                .body(&reminder.body);
            if let Some(id) = &reminder.todo_id {
                builder = builder.extra("todo_id", id.clone());
            }
            if let Some(id) = &reminder.meeting_id {
                builder = builder.extra("meeting_id", id.clone());
                if let Some(date) = &reminder.meeting_date {
                    builder = builder.extra("meeting_date", date.clone());
                }
            }
            if let Err(error) = builder.show() {
                let message = format!("发送桌面提醒失败：{error}");
                flowdesk::log::log_error("toast", &message);
                app_handle.state::<ToastStatus>().record_error(message);
            }
        },
    ));
    handle.manage(ReminderState {
        file: reminder_file,
        value: std::sync::Mutex::new(reminder_settings),
        live: reminder_tx,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(std::path::PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("flowdesk-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn reminder_settings_load_defaults_and_atomic_save() {
        let temp = TempDir::new("reminder-settings-load");
        let missing = temp.path().join("missing.json");
        let defaults = load_reminder_settings(&missing);
        assert!(defaults.enabled);
        assert_eq!(
            defaults.lead_minutes,
            todo_reminder::DEFAULT_LEAD_MINUTES
        );

        let corrupt = temp.path().join("corrupt.json");
        std::fs::write(&corrupt, "{\"enabled\":false").unwrap();
        let failed = load_reminder_settings(&corrupt);
        assert!(!failed.enabled);
        assert_eq!(
            failed.lead_minutes,
            todo_reminder::DEFAULT_LEAD_MINUTES
        );

        let disabled = temp.path().join("disabled.json");
        std::fs::write(&disabled, "{\"enabled\":false}").unwrap();
        let disabled = load_reminder_settings(&disabled);
        assert!(!disabled.enabled);
        assert_eq!(disabled.lead_minutes, 15);

        let partial = temp.path().join("partial.json");
        std::fs::write(&partial, "{\"lead_minutes\":30}").unwrap();
        let partial = load_reminder_settings(&partial);
        assert!(partial.enabled);
        assert_eq!(partial.lead_minutes, 30);

        let low = temp.path().join("low.json");
        std::fs::write(&low, "{\"lead_minutes\":0}").unwrap();
        assert_eq!(
            load_reminder_settings(&low).lead_minutes,
            todo_reminder::MIN_LEAD_MINUTES
        );
        let high = temp.path().join("high.json");
        std::fs::write(&high, "{\"lead_minutes\":999}").unwrap();
        assert_eq!(
            load_reminder_settings(&high).lead_minutes,
            todo_reminder::MAX_LEAD_MINUTES
        );

        let file = temp.path().join("reminders.json");
        let wanted = todo_reminder::ReminderSettings {
            enabled: false,
            lead_minutes: 30,
        };
        save_reminder_settings(&file, wanted).unwrap();
        assert_eq!(load_reminder_settings(&file), wanted);
        assert!(!temp.path().join("reminders.json.tmp").exists());
    }

    #[test]
    fn reminder_save_failure_keeps_old_file_and_memory() {
        let temp = TempDir::new("reminder-settings-failure");
        let file = temp.path().join("reminders.json");
        std::fs::write(&file, "old-settings").unwrap();
        std::fs::create_dir(temp.path().join("reminders.json.tmp")).unwrap();
        let old = todo_reminder::ReminderSettings {
            enabled: true,
            lead_minutes: 15,
        };
        let (tx, rx) = tokio::sync::watch::channel(old);
        let state = ReminderState {
            file: file.clone(),
            value: std::sync::Mutex::new(old),
            live: tx,
        };
        let result = state.save(todo_reminder::ReminderSettings {
            enabled: false,
            lead_minutes: 30,
        });
        assert!(result.is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "old-settings");
        assert_eq!(state.get(), old);
        assert_eq!(*rx.borrow(), old);
        assert!(!temp.path().join("reminders.json.tmp").is_file());
    }
}
