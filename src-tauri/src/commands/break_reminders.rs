use crate::break_reminders::{self, BreakReminderState};
use flowdesk::break_reminder::{BreakReminderSettings, BreakReminderStatus};
use std::sync::Arc;

#[tauri::command]
pub(crate) fn get_break_reminder_settings(
    state: tauri::State<'_, Arc<BreakReminderState>>,
) -> BreakReminderSettings {
    state.settings()
}

#[tauri::command]
pub(crate) fn set_break_reminder_settings(
    state: tauri::State<'_, Arc<BreakReminderState>>,
    enabled: bool,
    work_minutes: u32,
    break_minutes: u32,
    idle_reset_seconds: u32,
    suppress_during_task_session: bool,
) -> Result<BreakReminderSettings, String> {
    let value = BreakReminderSettings {
        enabled,
        work_minutes,
        break_minutes,
        idle_reset_seconds,
        suppress_during_task_session,
    };
    state.set_settings(value, break_reminders::now_secs())
}

#[tauri::command]
pub(crate) fn get_break_reminder_status(
    state: tauri::State<'_, Arc<BreakReminderState>>,
) -> BreakReminderStatus {
    state.status(break_reminders::now_secs())
}

#[tauri::command]
pub(crate) fn start_break_rest(
    state: tauri::State<'_, Arc<BreakReminderState>>,
) -> Result<BreakReminderStatus, String> {
    state.start_rest(break_reminders::now_secs())
}

#[tauri::command]
pub(crate) fn end_break_rest(
    state: tauri::State<'_, Arc<BreakReminderState>>,
) -> BreakReminderStatus {
    state.end_rest(break_reminders::now_secs())
}

#[tauri::command]
pub(crate) fn snooze_break_reminder(
    state: tauri::State<'_, Arc<BreakReminderState>>,
    minutes: u32,
) -> Result<BreakReminderStatus, String> {
    state.snooze(minutes, break_reminders::now_secs())
}

#[tauri::command]
pub(crate) fn skip_break_reminder(
    state: tauri::State<'_, Arc<BreakReminderState>>,
) -> Result<BreakReminderStatus, String> {
    state.skip(break_reminders::now_secs())
}
