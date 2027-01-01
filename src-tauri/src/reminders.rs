use crate::reminder_actions;
use crate::state::ToastStatus;
use flowdesk::meeting::MeetingStore;
use flowdesk::todo::TodoStore;
use flowdesk::todo_reminder;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::Manager;

fn now_epoch_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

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

/// Persisted snoozes chosen from notification action buttons. Kept in
/// `reminder-snoozes.json` so a snooze survives a restart; the scheduler
/// subscribes to the live list, so changing it wakes the deadline-driven loop
/// once instead of adding a timer.
pub(crate) struct SnoozeState {
    file: std::path::PathBuf,
    value: std::sync::Mutex<Vec<todo_reminder::SnoozeEntry>>,
    live: tokio::sync::watch::Sender<Vec<todo_reminder::SnoozeEntry>>,
}

#[derive(Default, Serialize, Deserialize)]
struct SnoozeFile {
    #[serde(default)]
    entries: Vec<todo_reminder::SnoozeEntry>,
}

/// Deduplicate by target, drop entries whose key does not match their
/// reminder link, and forget moments already past the scheduler's grace
/// window so a restart cannot replay an old snooze.
fn normalize_snoozes(
    entries: Vec<todo_reminder::SnoozeEntry>,
    now: i64,
) -> Vec<todo_reminder::SnoozeEntry> {
    let mut normalized = Vec::new();
    for entry in entries {
        let Some(key) = todo_reminder::snooze_key(&entry.reminder) else {
            continue;
        };
        if key != entry.key {
            continue;
        }
        todo_reminder::upsert_snooze(
            &mut normalized,
            todo_reminder::SnoozeEntry {
                key,
                until: entry.until,
                reminder: todo_reminder::Reminder {
                    snooze_until: None,
                    ..entry.reminder
                },
            },
        );
    }
    todo_reminder::prune_stale_snoozes(&mut normalized, now);
    normalized
}

fn read_snooze_file(
    file: &std::path::Path,
    now: i64,
) -> Result<Vec<todo_reminder::SnoozeEntry>, String> {
    match std::fs::read_to_string(file) {
        Ok(text) => {
            let parsed: SnoozeFile = serde_json::from_str(&text)
                .map_err(|error| format!("稍后提醒文件格式无效：{error}"))?;
            Ok(normalize_snoozes(parsed.entries, now))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(format!("读取稍后提醒失败：{error}")),
    }
}

fn save_snooze_entries(
    file: &std::path::Path,
    entries: &[todo_reminder::SnoozeEntry],
) -> Result<(), String> {
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(&SnoozeFile {
        entries: entries.to_vec(),
    })
    .map_err(|e| e.to_string())?;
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

impl SnoozeState {
    pub(crate) fn load(file: std::path::PathBuf) -> Self {
        Self::load_at(file, now_epoch_secs())
    }

    pub(crate) fn load_at(file: std::path::PathBuf, now: i64) -> Self {
        let entries = match read_snooze_file(&file, now) {
            Ok(entries) => entries,
            Err(error) => {
                flowdesk::log::log_warn(
                    "reminders",
                    &format!(
                        "读取稍后提醒失败（{}），已忽略旧文件：{error}",
                        file.display()
                    ),
                );
                Vec::new()
            }
        };
        let value = entries.clone();
        let (tx, _rx) = tokio::sync::watch::channel(entries);
        Self {
            file,
            value: std::sync::Mutex::new(value),
            live: tx,
        }
    }

    pub(crate) fn subscribe(&self) -> tokio::sync::watch::Receiver<Vec<todo_reminder::SnoozeEntry>> {
        self.live.subscribe()
    }

    pub(crate) fn snapshot(&self) -> Vec<todo_reminder::SnoozeEntry> {
        self.value.lock().unwrap().clone()
    }

    pub(crate) fn upsert(&self, entry: todo_reminder::SnoozeEntry) -> Result<(), String> {
        let mut current = self.value.lock().unwrap();
        let mut next = current.clone();
        todo_reminder::upsert_snooze(&mut next, entry);
        save_snooze_entries(&self.file, &next)?;
        *current = next.clone();
        self.live.send_replace(next);
        Ok(())
    }

    pub(crate) fn remove_key(&self, key: &str) -> Result<usize, String> {
        let mut current = self.value.lock().unwrap();
        let before = current.len();
        let next: Vec<_> = current
            .iter()
            .filter(|entry| entry.key != key)
            .cloned()
            .collect();
        let removed = before - next.len();
        if removed == 0 {
            return Ok(0);
        }
        save_snooze_entries(&self.file, &next)?;
        *current = next;
        self.live.send_replace(current.clone());
        Ok(removed)
    }

    /// Retire the snooze that just fired. The reminder carries both its target
    /// key and the exact `until`; matching both keeps a re-snoozed target
    /// scheduled at a later moment from being removed by the old notification.
    pub(crate) fn remove_fired(&self, reminder: &todo_reminder::Reminder) -> Result<bool, String> {
        let Some(key) = todo_reminder::snooze_key(reminder) else {
            return Ok(false);
        };
        let Some(until) = reminder.snooze_until else {
            return Ok(false);
        };
        let mut current = self.value.lock().unwrap();
        let before = current.len();
        let next: Vec<_> = current
            .iter()
            .filter(|entry| !(entry.key == key && entry.until == until))
            .cloned()
            .collect();
        if next.len() == before {
            return Ok(false);
        }
        save_snooze_entries(&self.file, &next)?;
        *current = next;
        self.live.send_replace(current.clone());
        Ok(true)
    }

    /// Re-read `reminder-snoozes.json` after an archive restore replaced it.
    pub(crate) fn reload_from_file(&self) -> Result<(), String> {
        let entries = read_snooze_file(&self.file, now_epoch_secs())?;
        *self.value.lock().unwrap() = entries.clone();
        self.live.send_replace(entries);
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
    let snooze_state = SnoozeState::load(data_dir.join("reminder-snoozes.json"));
    let snooze_rx = snooze_state.subscribe();
    handle.manage(snooze_state);

    // Action types and the Rust handler must exist before the first toast is
    // shown: the notification plugin only renders action buttons and reports
    // clicks when a listener is registered. The handler runs on a background
    // thread and returns quickly; it never creates a window for 完成/稍后.
    {
        use tauri_plugin_notification::NotificationExt;
        let notification = handle.notification();
        if let Err(error) =
            notification.register_action_types(reminder_actions::registered_action_types())
        {
            let message = format!("注册通知动作失败：{error}");
            flowdesk::log::log_error("toast", &message);
            handle.state::<ToastStatus>().record_error(message);
        }
        let action_handle = handle.clone();
        if let Err(error) = notification.on_action(move |performed| {
            let event = reminder_actions::ReminderNotificationEvent::from_performed(performed);
            let result = if reminder_actions::is_break_action(&event.action_id) {
                crate::break_reminders::handle_notification_action(
                    &action_handle,
                    &event.action_id,
                )
            } else {
                reminder_actions::handle_reminder_event(&action_handle, &event)
                    .map(|_| ())
            };
            if let Err(error) = result {
                flowdesk::log::log_error(
                    "reminder-action",
                    &format!("处理通知动作 {:?} 失败：{error}", event.action_id),
                );
            }
        }) {
            let message = format!("注册通知动作回调失败：{error}");
            flowdesk::log::log_error("toast", &message);
            handle.state::<ToastStatus>().record_error(message);
        }
    }

    let app_handle = handle.clone();
    // Spawn on the app's own runtime: `setup` runs synchronously, so
    // `tokio::spawn` here would panic with "no reactor running".
    let (reminder_tx, reminder_rx) = tokio::sync::watch::channel(reminder_settings);
    tauri::async_runtime::spawn(todo_reminder::run(
        Arc::clone(todo_store),
        Arc::clone(meeting_store),
        reminder_rx,
        snooze_rx,
        move |reminder| {
            use tauri_plugin_notification::NotificationExt;
            let mut builder = app_handle
                .notification()
                .builder()
                .title(&reminder.title)
                .body(&reminder.body)
                .action_type_id(reminder_actions::action_type_id(&reminder));
            if let Some(id) = &reminder.todo_id {
                builder = builder.extra("todo_id", id.clone());
            }
            if let Some(id) = &reminder.meeting_id {
                builder = builder.extra("meeting_id", id.clone());
                if let Some(date) = &reminder.meeting_date {
                    builder = builder.extra("meeting_date", date.clone());
                }
            }
            match builder.show() {
                Ok(()) => {
                    if reminder.snooze_until.is_some() {
                        if let Err(error) = app_handle
                            .state::<SnoozeState>()
                            .remove_fired(&reminder)
                        {
                            flowdesk::log::log_warn(
                                "reminders",
                                &format!("清理已触发的稍后提醒失败：{error}"),
                            );
                        }
                    }
                }
                Err(error) => {
                    let message = format!("发送桌面提醒失败：{error}");
                    flowdesk::log::log_error("toast", &message);
                    app_handle.state::<ToastStatus>().record_error(message);
                }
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
