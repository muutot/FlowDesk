//! Desktop wiring for the opt-in break reminder.
//!
//! The pure state machine lives in `flowdesk::break_reminder`. This module
//! loads/persists `break-reminders.json`, observes FlowDesk's existing signals
//! (input activity, meetings, task sessions, pause/lock flags, and a lazy
//! fullscreen/DND probe at due time only), and runs one deadline-driven async
//! loop. Nothing here polls, opens a WebView or touches microphone/camera.

use crate::reminder_actions;
use crate::reminders;
use crate::state::ToastStatus;
use flowdesk::break_reminder::{
    active_meeting, BreakEvent, BreakObservation, BreakReminderEngine, BreakReminderPersisted,
    BreakReminderSettings, BreakReminderStatus, SuppressionReason,
};
use flowdesk::meeting::{MeetingItem, MeetingStore};
use flowdesk::runtime::Runtime;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};

pub(crate) const BREAK_REMINDER_FILE: &str = "break-reminders.json";
pub(crate) const BREAK_STATUS_EVENT: &str = "break-reminder-status";

pub(crate) fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

/// Startup load: a missing or corrupt file leaves the opt-in reminder off so a
/// damaged file can never silently switch it on.
pub(crate) fn load_break_persisted(file: &Path) -> BreakReminderPersisted {
    match std::fs::read_to_string(file) {
        Ok(text) => match serde_json::from_str::<BreakReminderPersisted>(&text) {
            Ok(value) => value.clamped(),
            Err(error) => {
                flowdesk::log::log_warn(
                    "break-reminder",
                    &format!(
                        "读取休息提醒设置失败（{}），已按关闭处理：{error}",
                        file.display()
                    ),
                );
                BreakReminderPersisted::default()
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            BreakReminderPersisted::default()
        }
        Err(error) => {
            flowdesk::log::log_warn(
                "break-reminder",
                &format!(
                    "读取休息提醒设置失败（{}），已按关闭处理：{error}",
                    file.display()
                ),
            );
            BreakReminderPersisted::default()
        }
    }
}

/// Strict reload used after an archive restore replaced the file.
fn read_break_persisted_strict(file: &Path) -> Result<BreakReminderPersisted, String> {
    match std::fs::read_to_string(file) {
        Ok(text) => serde_json::from_str::<BreakReminderPersisted>(&text)
            .map(BreakReminderPersisted::clamped)
            .map_err(|error| format!("休息提醒设置格式无效：{error}")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Ok(BreakReminderPersisted::default())
        }
        Err(error) => Err(format!("读取休息提醒设置失败：{error}")),
    }
}

/// Write atomically (temp file + rename) so a crash or failed write leaves the
/// previous file intact.
pub(crate) fn save_break_persisted(
    file: &Path,
    value: &BreakReminderPersisted,
) -> Result<(), String> {
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    let mut tmp = file.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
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

/// Mapping from the Windows shell notification state. Kept pure so tests do
/// not depend on the interactive desktop state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct SystemSuppression {
    fullscreen: bool,
    do_not_disturb: bool,
}

fn notification_state_flags(state: i32) -> SystemSuppression {
    match state {
        // QUNS_NOT_PRESENT / QUNS_BUSY / QUNS_RUNNING_D3D_FULL_SCREEN /
        // QUNS_PRESENTATION_MODE.
        1 | 2 | 3 | 4 => SystemSuppression {
            fullscreen: true,
            do_not_disturb: false,
        },
        // QUNS_QUIET_TIME.
        6 => SystemSuppression {
            fullscreen: false,
            do_not_disturb: true,
        },
        // QUNS_ACCEPTS_NOTIFICATIONS / QUNS_APP or an unknown value.
        _ => SystemSuppression::default(),
    }
}

/// Lazy probe called only when the engine says a reminder is due or already
/// pending suppression. There is no background watcher for fullscreen/DND.
#[cfg(windows)]
fn probe_fullscreen_or_dnd() -> SystemSuppression {
    use windows_sys::Win32::UI::Shell::SHQueryUserNotificationState;
    let mut state = 0i32;
    let result = unsafe { SHQueryUserNotificationState(&mut state) };
    if result >= 0 {
        notification_state_flags(state)
    } else {
        SystemSuppression::default()
    }
}

#[cfg(not(windows))]
fn probe_fullscreen_or_dnd() -> SystemSuppression {
    SystemSuppression::default()
}

fn reason_labels(reasons: &[SuppressionReason]) -> String {
    if reasons.is_empty() {
        "当前状态".to_string()
    } else {
        reasons
            .iter()
            .map(|reason| reason.label())
            .collect::<Vec<_>>()
            .join("、")
    }
}

fn duration_label(seconds: i64) -> String {
    let seconds = seconds.max(0);
    if seconds >= 60 {
        format!("{} 分钟", (seconds + 59) / 60)
    } else {
        format!("{seconds} 秒")
    }
}

/// Notification copy for one break event. Returns `(title, body, with_actions)`
/// so the reminder itself carries the five action buttons while suppression
/// notices and rest-ended notices use a plain toast.
pub(crate) fn break_event_notification(event: &BreakEvent) -> (String, String, bool) {
    match event {
        BreakEvent::Reminder {
            work_seconds,
            break_minutes,
            resumed_after_suppression,
            ..
        } => {
            let work_minutes = ((*work_seconds).max(0) + 59) / 60;
            let lead = if *resumed_after_suppression {
                "之前的忙碌状态已结束。"
            } else {
                ""
            };
            (
                "FlowDesk · 该休息一下了".into(),
                format!(
                    "{lead}已连续活跃约 {work_minutes} 分钟，建议休息 {break_minutes} 分钟。不会锁定键鼠或强制全屏；只有点击“现在休息”才会开始倒计时。"
                ),
                true,
            )
        }
        BreakEvent::SuppressionWarning {
            suppressed_seconds,
            expires_in_seconds,
            reasons,
        } => (
            "FlowDesk · 休息提醒仍在等待".into(),
            format!(
                "已被「{}」抑制约 {}；还剩 {} 将自动结束本轮提醒，不会静默冻结。",
                reason_labels(reasons),
                duration_label(*suppressed_seconds),
                duration_label(*expires_in_seconds)
            ),
            false,
        ),
        BreakEvent::SuppressionExpired {
            suppressed_seconds,
            reasons,
        } => (
            "FlowDesk · 本轮休息提醒已到期".into(),
            format!(
                "因「{}」连续抑制约 {}，本轮提醒已结束，工作计时将重新开始。",
                reason_labels(reasons),
                duration_label(*suppressed_seconds)
            ),
            false,
        ),
        BreakEvent::RestEnded {
            started_at,
            ends_at,
        } => {
            let break_minutes = ((ends_at.saturating_sub(*started_at) + 59) / 60).max(1);
            (
                "FlowDesk · 休息结束".into(),
                format!("休息 {break_minutes} 分钟结束，准备好再继续。"),
                false,
            )
        }
    }
}

fn show_break_toast(
    app: &AppHandle,
    title: &str,
    body: &str,
    with_actions: bool,
) -> Result<(), String> {
    if with_actions {
        use tauri_plugin_notification::NotificationExt;
        app.notification()
            .builder()
            .title(title)
            .body(body)
            .action_type_id(reminder_actions::ACTION_TYPE_BREAK)
            .show()
            .map_err(|error| error.to_string())
    } else {
        reminders::deliver_toast(app, title, body)
    }
}

fn deliver_events(app: &AppHandle, events: &[BreakEvent]) {
    for event in events {
        let (title, body, with_actions) = break_event_notification(event);
        if let Err(error) = show_break_toast(app, &title, &body, with_actions) {
            let message = format!("发送休息提醒失败：{error}");
            flowdesk::log::log_error("toast", &message);
            if let Some(status) = app.try_state::<ToastStatus>() {
                status.record_error(message);
            }
        }
    }
}

struct BreakInner {
    engine: BreakReminderEngine,
}

pub(crate) struct BreakReminderState {
    file: PathBuf,
    app: AppHandle,
    inner: Mutex<BreakInner>,
    wake: tokio::sync::watch::Sender<u64>,
}

impl BreakReminderState {
    fn lock_inner(&self) -> MutexGuard<'_, BreakInner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn signal_change(&self) {
        self.wake.send_modify(|version| *version = version.wrapping_add(1));
    }

    fn emit_status(&self, status: &BreakReminderStatus) {
        let _ = self.app.emit(BREAK_STATUS_EVENT, status);
    }

    pub(crate) fn settings(&self) -> BreakReminderSettings {
        self.lock_inner().engine.settings()
    }

    pub(crate) fn status(&self, now: i64) -> BreakReminderStatus {
        self.lock_inner().engine.status(now)
    }

    pub(crate) fn set_settings(
        &self,
        settings: BreakReminderSettings,
        now: i64,
    ) -> Result<BreakReminderSettings, String> {
        settings.validate()?;
        let next = settings.clamped();
        {
            let mut inner = self.lock_inner();
            let mut persisted = inner.engine.persisted(now);
            persisted.settings = next;
            persisted = persisted.clamped();
            save_break_persisted(&self.file, &persisted)?;
            inner.engine.set_settings(next, now);
        }
        self.signal_change();
        let status = self.status(now);
        self.emit_status(&status);
        Ok(next)
    }

    pub(crate) fn start_rest(&self, now: i64) -> Result<BreakReminderStatus, String> {
        let status = {
            let mut inner = self.lock_inner();
            if !inner.engine.settings().enabled {
                return Err("休息提醒尚未开启".into());
            }
            if inner.engine.is_resting() {
                return Ok(inner.engine.status(now));
            }
            let before = inner.engine.clone();
            if !inner.engine.start_rest(now) {
                return Ok(inner.engine.status(now));
            }
            let persisted = inner.engine.persisted(now);
            if let Err(error) = save_break_persisted(&self.file, &persisted) {
                inner.engine = before;
                return Err(format!("保存休息记录失败：{error}"));
            }
            inner.engine.status(now)
        };
        self.signal_change();
        self.emit_status(&status);
        Ok(status)
    }

    pub(crate) fn end_rest(&self, now: i64) -> BreakReminderStatus {
        let (status, changed) = {
            let mut inner = self.lock_inner();
            let changed = inner.engine.end_rest(now);
            (inner.engine.status(now), changed)
        };
        if changed {
            self.signal_change();
            self.emit_status(&status);
        }
        status
    }

    /// Apply a notification action id (`break_now`, snooze, skip) to the
    /// engine. Only starting a rest changes persisted data; a failed write
    /// rolls the state back.
    pub(crate) fn apply_action(
        &self,
        action_id: &str,
        now: i64,
    ) -> Result<BreakReminderStatus, String> {
        let (status, changed) = {
            let mut inner = self.lock_inner();
            let before = inner.engine.clone();
            let changed = apply_engine_action(&mut inner.engine, action_id, now)?;
            if changed && action_id == reminder_actions::ACTION_BREAK_NOW {
                let persisted = inner.engine.persisted(now);
                if let Err(error) = save_break_persisted(&self.file, &persisted) {
                    inner.engine = before;
                    return Err(format!("保存休息记录失败：{error}"));
                }
            }
            (inner.engine.status(now), changed)
        };
        if changed {
            self.signal_change();
            self.emit_status(&status);
        }
        Ok(status)
    }

    pub(crate) fn snooze(
        &self,
        minutes: u32,
        now: i64,
    ) -> Result<BreakReminderStatus, String> {
        let action = match minutes {
            5 => reminder_actions::ACTION_BREAK_SNOOZE_5M,
            10 => reminder_actions::ACTION_BREAK_SNOOZE_10M,
            15 => reminder_actions::ACTION_BREAK_SNOOZE_15M,
            _ => return Err("稍后休息只支持 5、10 或 15 分钟".into()),
        };
        self.apply_action(action, now)
    }

    pub(crate) fn skip(&self, now: i64) -> Result<BreakReminderStatus, String> {
        self.apply_action(reminder_actions::ACTION_BREAK_SKIP, now)
    }

    /// Evaluate one wake-up. `had_activity` distinguishes new input from a
    /// deadline, meeting edit, pause change or plain tick.
    pub(crate) fn process(
        &self,
        now: i64,
        had_activity: bool,
        observation: BreakObservation,
    ) -> Vec<BreakEvent> {
        let (events, status, persist_error) = {
            let mut inner = self.lock_inner();
            let before_date = inner.engine.today_date().to_string();
            let before_count = inner.engine.today_breaks();
            let events = if had_activity {
                inner.engine.activity(now, observation)
            } else {
                inner.engine.tick(now, observation)
            };
            let persisted = inner.engine.persisted(now);
            let persist_error = if persisted.rest_date != before_date
                || persisted.rest_count != before_count
            {
                save_break_persisted(&self.file, &persisted).err()
            } else {
                None
            };
            let status = inner.engine.status(now);
            (events, status, persist_error)
        };
        if let Some(error) = persist_error {
            flowdesk::log::log_warn(
                "break-reminder",
                &format!("保存今日休息次数失败：{error}"),
            );
        }
        self.emit_status(&status);
        events
    }

    /// Next deadline including the end of an active meeting while a reminder
    /// is pending suppression. Meeting edits, task sessions and pause flags
    /// arrive through watch channels instead of timers.
    pub(crate) fn next_wake_with_meetings(
        &self,
        now: i64,
        meetings: &[MeetingItem],
    ) -> Option<i64> {
        let inner = self.lock_inner();
        let mut next = inner.engine.next_wake(now);
        if inner.engine.has_pending_suppression()
            && inner
                .engine
                .suppression()
                .contains(SuppressionReason::Meeting)
        {
            if let Some((_, end)) = active_meeting(meetings, now) {
                next = Some(next.map_or(end, |current| current.min(end)));
            }
        }
        next.map(|at| at.max(now))
    }

    /// Re-read `break-reminders.json` after an archive restore replaced it.
    pub(crate) fn reload_from_file(&self, now: i64) -> Result<(), String> {
        let persisted = read_break_persisted_strict(&self.file)?;
        let status = {
            let mut inner = self.lock_inner();
            let mut engine = BreakReminderEngine::new(persisted.settings, now);
            engine.restore_today_count(now, &persisted.rest_date, persisted.rest_count);
            inner.engine = engine;
            inner.engine.status(now)
        };
        self.signal_change();
        self.emit_status(&status);
        Ok(())
    }
}

pub(crate) fn apply_engine_action(
    engine: &mut BreakReminderEngine,
    action_id: &str,
    now: i64,
) -> Result<bool, String> {
    match action_id {
        reminder_actions::ACTION_BREAK_NOW => Ok(engine.start_rest(now)),
        reminder_actions::ACTION_BREAK_SNOOZE_5M => Ok(engine.snooze(5, now)),
        reminder_actions::ACTION_BREAK_SNOOZE_10M => Ok(engine.snooze(10, now)),
        reminder_actions::ACTION_BREAK_SNOOZE_15M => Ok(engine.snooze(15, now)),
        reminder_actions::ACTION_BREAK_SKIP => Ok(engine.skip(now)),
        _ => Err(format!("未知休息提醒动作：{action_id}")),
    }
}

/// Notification action callback entry point. It mutates the in-memory engine
/// and returns; it never opens a window, so tray-only mode stays WebView-free.
pub(crate) fn handle_notification_action(
    app: &AppHandle,
    action_id: &str,
) -> Result<(), String> {
    let state = app
        .try_state::<Arc<BreakReminderState>>()
        .ok_or_else(|| "休息提醒状态尚未就绪".to_string())?;
    state.apply_action(action_id, now_secs())?;
    Ok(())
}

fn build_observation(
    state: &BreakReminderState,
    rt: &Runtime,
    meetings: &[MeetingItem],
    now: i64,
) -> BreakObservation {
    let (settings, needs_probe) = {
        let inner = state.lock_inner();
        (
            inner.engine.settings(),
            inner.engine.needs_suppression_probe(now),
        )
    };
    let flags = rt.pause_flags();
    let system = if needs_probe {
        probe_fullscreen_or_dnd()
    } else {
        SystemSuppression::default()
    };
    BreakObservation {
        meeting_active: active_meeting(meetings, now).is_some(),
        task_session_active: settings.suppress_during_task_session
            && rt.has_running_task_session(),
        fullscreen: system.fullscreen,
        do_not_disturb: system.do_not_disturb,
        locked: flags.session_locked || flags.session_disconnected,
        manual_pause: flags.manual,
    }
}

async fn sleep_until(next: Option<i64>, now: i64) {
    match next {
        Some(at) => {
            let millis = ((at - now).max(0) as u64)
                .saturating_mul(1000)
                .max(50);
            tokio::time::sleep(Duration::from_millis(millis)).await;
        }
        None => std::future::pending::<()>().await,
    }
}

async fn run_loop(
    state: Arc<BreakReminderState>,
    rt: Arc<Runtime>,
    meetings: Arc<MeetingStore>,
    mut wake_rx: tokio::sync::watch::Receiver<u64>,
) {
    let mut activity_rx = rt.input_feedback.subscribe_activity();
    let mut change_rx = rt.change_receiver();
    let mut session_rx = rt.subscribe_task_sessions();
    let mut meeting_rx = meetings.subscribe();
    let mut had_activity = false;
    loop {
        let enabled = state.settings().enabled;
        if !enabled {
            // A disabled reminder performs no input/meeting/session work and
            // arms no timer; it only waits for a settings/action wake-up.
            if wake_rx.changed().await.is_err() {
                return;
            }
            let _ = activity_rx.borrow_and_update();
            let _ = change_rx.borrow_and_update();
            let _ = session_rx.borrow_and_update();
            let _ = meeting_rx.borrow_and_update();
            had_activity = false;
            continue;
        }
        let now = now_secs();
        let meeting_items = meetings.list();
        let observation = build_observation(&state, &rt, &meeting_items, now);
        let events = state.process(now, had_activity, observation);
        deliver_events(&state.app, &events);
        let next = state.next_wake_with_meetings(now, &meeting_items);
        had_activity = false;
        let sleep = sleep_until(next, now);
        tokio::pin!(sleep);
        tokio::select! {
            _ = &mut sleep => {}
            changed = wake_rx.changed() => if changed.is_err() { return },
            changed = activity_rx.changed() => {
                if changed.is_err() { return; }
                had_activity = true;
            }
            changed = change_rx.changed() => if changed.is_err() { return },
            changed = session_rx.changed() => if changed.is_err() { return },
            changed = meeting_rx.changed() => if changed.is_err() { return },
        }
    }
}

/// Start the break reminder state and its single deadline-driven loop. This is
/// called before notification action types are registered so the callback can
/// always find the managed state.
pub(crate) fn install(
    handle: &AppHandle,
    data_dir: &Path,
    rt: &Arc<Runtime>,
    meeting_store: &Arc<MeetingStore>,
) -> Arc<BreakReminderState> {
    let file = data_dir.join(BREAK_REMINDER_FILE);
    let persisted = load_break_persisted(&file);
    let now = now_secs();
    let mut engine = BreakReminderEngine::new(persisted.settings, now);
    engine.restore_today_count(now, &persisted.rest_date, persisted.rest_count);
    let (wake, wake_rx) = tokio::sync::watch::channel(0_u64);
    let state = Arc::new(BreakReminderState {
        file,
        app: handle.clone(),
        inner: Mutex::new(BreakInner { engine }),
        wake,
    });
    let loop_state = Arc::clone(&state);
    let loop_rt = Arc::clone(rt);
    let loop_meetings = Arc::clone(meeting_store);
    tauri::async_runtime::spawn(async move {
        run_loop(loop_state, loop_rt, loop_meetings, wake_rx).await;
    });
    handle.manage(Arc::clone(&state));
    state
}

#[cfg(test)]
mod tests {
    use super::*;
    use flowdesk::break_reminder::{
        BreakReminderSettings, SuppressionReason, DEFAULT_BREAK_MINUTES, DEFAULT_WORK_MINUTES,
    };

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "flowdesk-break-reminders-{name}-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn missing_corrupt_and_partial_files_never_enable_by_default() {
        let temp = TempDir::new("load");
        let missing = temp.path().join("missing.json");
        let defaults = load_break_persisted(&missing);
        assert!(!defaults.settings.enabled);
        assert_eq!(defaults.settings.work_minutes, DEFAULT_WORK_MINUTES);
        assert_eq!(defaults.settings.break_minutes, DEFAULT_BREAK_MINUTES);
        assert_eq!(defaults.rest_count, 0);

        let corrupt = temp.path().join("corrupt.json");
        std::fs::write(&corrupt, "{\"settings\":{\"enabled\":true").unwrap();
        let loaded = load_break_persisted(&corrupt);
        assert!(!loaded.settings.enabled);
        assert!(read_break_persisted_strict(&corrupt).is_err());

        let partial = temp.path().join("partial.json");
        std::fs::write(&partial, "{\"settings\":{\"enabled\":true,\"workMinutes\":999}}").unwrap();
        let loaded = load_break_persisted(&partial);
        assert!(loaded.settings.enabled);
        assert_eq!(loaded.settings.work_minutes, 180);
        assert_eq!(loaded.settings.break_minutes, DEFAULT_BREAK_MINUTES);

        let stale_count = temp.path().join("count.json");
        std::fs::write(
            &stale_count,
            "{\"settings\":{\"enabled\":true},\"restDate\":\"2000-01-01\",\"restCount\":4}",
        )
        .unwrap();
        let loaded = load_break_persisted(&stale_count);
        assert_eq!(loaded.rest_count, 4);
    }

    #[test]
    fn atomic_save_round_trip_and_failed_write_keeps_old_file() {
        let temp = TempDir::new("save");
        let file = temp.path().join("break-reminders.json");
        let value = BreakReminderPersisted {
            settings: BreakReminderSettings {
                enabled: true,
                work_minutes: 45,
                break_minutes: 10,
                idle_reset_seconds: 600,
                suppress_during_task_session: true,
            },
            rest_date: "2026-12-31".into(),
            rest_count: 2,
        };
        save_break_persisted(&file, &value).unwrap();
        assert_eq!(load_break_persisted(&file), value);
        assert!(!temp.path().join("break-reminders.json.tmp").exists());

        // Create a directory at the temp path to force the write to fail.
        let blocker = temp.path().join("break-reminders.json.tmp");
        std::fs::create_dir(&blocker).unwrap();
        let next = BreakReminderPersisted {
            rest_count: 9,
            ..value.clone()
        };
        assert!(save_break_persisted(&file, &next).is_err());
        assert_eq!(load_break_persisted(&file), value);
    }

    #[test]
    fn shell_notification_states_map_to_suppression_reasons() {
        assert_eq!(
            notification_state_flags(1),
            SystemSuppression {
                fullscreen: true,
                do_not_disturb: false
            }
        );
        assert_eq!(
            notification_state_flags(2),
            SystemSuppression {
                fullscreen: true,
                do_not_disturb: false
            }
        );
        assert_eq!(
            notification_state_flags(3),
            SystemSuppression {
                fullscreen: true,
                do_not_disturb: false
            }
        );
        assert_eq!(
            notification_state_flags(4),
            SystemSuppression {
                fullscreen: true,
                do_not_disturb: false
            }
        );
        assert_eq!(
            notification_state_flags(6),
            SystemSuppression {
                fullscreen: false,
                do_not_disturb: true
            }
        );
        assert_eq!(notification_state_flags(5), SystemSuppression::default());
        assert_eq!(notification_state_flags(7), SystemSuppression::default());
        assert_eq!(notification_state_flags(99), SystemSuppression::default());
    }

    #[test]
    fn notification_copy_mentions_no_lock_and_suppression_details() {
        let reminder = BreakEvent::Reminder {
            work_seconds: 50 * 60,
            break_minutes: 5,
            today_breaks: 1,
            resumed_after_suppression: false,
        };
        let (title, body, actions) = break_event_notification(&reminder);
        assert_eq!(title, "FlowDesk · 该休息一下了");
        assert!(body.contains("50 分钟"));
        assert!(body.contains("休息 5 分钟"));
        assert!(body.contains("不会锁定键鼠或强制全屏"));
        assert!(body.contains("现在休息"));
        assert!(actions);

        let resumed = BreakEvent::Reminder {
            work_seconds: 50 * 60,
            break_minutes: 5,
            today_breaks: 1,
            resumed_after_suppression: true,
        };
        assert!(break_event_notification(&resumed).1.contains("忙碌状态已结束"));

        let warning = BreakEvent::SuppressionWarning {
            suppressed_seconds: 55 * 60,
            expires_in_seconds: 5 * 60,
            reasons: vec![SuppressionReason::Meeting, SuppressionReason::Locked],
        };
        let (title, body, actions) = break_event_notification(&warning);
        assert_eq!(title, "FlowDesk · 休息提醒仍在等待");
        assert!(body.contains("会议进行中、锁屏 / 休眠 / 会话断开"));
        assert!(body.contains("55 分钟"));
        assert!(body.contains("5 分钟"));
        assert!(!actions);

        let expired = BreakEvent::SuppressionExpired {
            suppressed_seconds: 60 * 60,
            reasons: vec![SuppressionReason::Fullscreen],
        };
        let (title, body, actions) = break_event_notification(&expired);
        assert_eq!(title, "FlowDesk · 本轮休息提醒已到期");
        assert!(body.contains("全屏 / 演示 / 屏保"));
        assert!(body.contains("重新开始"));
        assert!(!actions);

        let rest_ended = BreakEvent::RestEnded {
            started_at: 1_000,
            ends_at: 1_300,
        };
        let (title, body, actions) = break_event_notification(&rest_ended);
        assert_eq!(title, "FlowDesk · 休息结束");
        assert!(body.contains("5 分钟"));
        assert!(!actions);
    }

    #[test]
    fn notification_actions_drive_the_engine_without_a_window() {
        let mut engine = BreakReminderEngine::new(
            BreakReminderSettings {
                enabled: true,
                work_minutes: 5,
                break_minutes: 5,
                idle_reset_seconds: 300,
                suppress_during_task_session: false,
            },
            1_000,
        );
        let mut now = 1_000;
        // The first activity anchors the cycle, then five active minutes reach
        // the target.
        engine.activity(now, BreakObservation::none());
        let mut events = Vec::new();
        for _ in 0..5 {
            now += 60;
            events = engine.activity(now, BreakObservation::none());
        }
        assert!(matches!(events.as_slice(), [BreakEvent::Reminder { .. }]));

        assert!(apply_engine_action(&mut engine, reminder_actions::ACTION_BREAK_SNOOZE_10M, now).unwrap());
        assert_eq!(engine.status(now).snooze_until, Some(now + 600));

        // Snooze expiry with ongoing activity fires once more, then skip resets.
        for _ in 0..10 {
            now += 60;
            events = engine.activity(now, BreakObservation::none());
        }
        assert!(matches!(events.as_slice(), [BreakEvent::Reminder { .. }]));
        assert!(apply_engine_action(&mut engine, reminder_actions::ACTION_BREAK_SKIP, now).unwrap());
        assert!(!engine.status(now).reminder_shown);
        assert_eq!(engine.status(now).work_active_seconds, 0);

        // Fire once more and choose "rest now".
        for _ in 0..5 {
            now += 60;
            events = engine.activity(now, BreakObservation::none());
        }
        assert!(matches!(events.as_slice(), [BreakEvent::Reminder { .. }]));
        assert!(apply_engine_action(&mut engine, reminder_actions::ACTION_BREAK_NOW, now).unwrap());
        assert!(engine.is_resting());
        assert_eq!(engine.today_breaks(), 1);

        // Unknown action ids are rejected rather than silently ignored.
        assert!(apply_engine_action(&mut engine, "unknown", now).is_err());
    }
}
