use crate::desktop_actions::{dispatch, DesktopAction};
use crate::reminders::SnoozeState;
use crate::state::{PendingReminderOpen, ReminderOpenTarget};
use flowdesk::todo::TodoStore;
use flowdesk::todo_reminder::{make_snooze_entry, Reminder, SnoozeChoice};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::Manager;
use tauri_plugin_notification::{Action, ActionPerformed, ActionType};

pub(crate) const ACTION_TYPE_TODO: &str = "flowdesk-todo-reminder";
pub(crate) const ACTION_TYPE_MEETING: &str = "flowdesk-meeting-reminder";
pub(crate) const ACTION_TYPE_BREAK: &str = "flowdesk-break-reminder";

pub(crate) const ACTION_COMPLETE: &str = "complete";
pub(crate) const ACTION_SNOOZE_10M: &str = "snooze_10m";
pub(crate) const ACTION_SNOOZE_1H: &str = "snooze_1h";
pub(crate) const ACTION_SNOOZE_MORNING: &str = "snooze_morning";
pub(crate) const ACTION_OPEN: &str = "open";
/// Windows reports a click on the notification body itself as `tap`.
pub(crate) const ACTION_TAP: &str = "tap";

/// Break reminder notification actions. Only "现在休息" starts the local rest
/// countdown; snoozes and skip return immediately without opening a window.
pub(crate) const ACTION_BREAK_NOW: &str = "break_now";
pub(crate) const ACTION_BREAK_SNOOZE_5M: &str = "break_snooze_5m";
pub(crate) const ACTION_BREAK_SNOOZE_10M: &str = "break_snooze_10m";
pub(crate) const ACTION_BREAK_SNOOZE_15M: &str = "break_snooze_15m";
pub(crate) const ACTION_BREAK_SKIP: &str = "break_skip";

/// Action ids and labels shown on reminder toasts. To-do reminders include
/// 完成; meetings have no done state, so they offer only snooze/open actions.
pub(crate) fn button_actions(include_complete: bool) -> Vec<Action> {
    let mut actions = Vec::new();
    if include_complete {
        actions.push(Action::builder(ACTION_COMPLETE, "完成").build());
    }
    actions.extend([
        Action::builder(ACTION_SNOOZE_10M, "稍后 10 分钟").build(),
        Action::builder(ACTION_SNOOZE_1H, "稍后 1 小时").build(),
        Action::builder(ACTION_SNOOZE_MORNING, "明早").build(),
        Action::builder(ACTION_OPEN, "打开").build(),
    ]);
    actions
}

pub(crate) fn break_button_actions() -> Vec<Action> {
    vec![
        Action::builder(ACTION_BREAK_NOW, "现在休息").build(),
        Action::builder(ACTION_BREAK_SNOOZE_5M, "稍后 5 分钟").build(),
        Action::builder(ACTION_BREAK_SNOOZE_10M, "稍后 10 分钟").build(),
        Action::builder(ACTION_BREAK_SNOOZE_15M, "稍后 15 分钟").build(),
        Action::builder(ACTION_BREAK_SKIP, "本次跳过").build(),
    ]
}

pub(crate) fn is_break_action(action_id: &str) -> bool {
    matches!(
        action_id.trim(),
        ACTION_BREAK_NOW
            | ACTION_BREAK_SNOOZE_5M
            | ACTION_BREAK_SNOOZE_10M
            | ACTION_BREAK_SNOOZE_15M
            | ACTION_BREAK_SKIP
    )
}

pub(crate) fn registered_action_types() -> Vec<ActionType> {
    vec![
        ActionType::builder(ACTION_TYPE_TODO)
            .actions(button_actions(true))
            .build(),
        ActionType::builder(ACTION_TYPE_MEETING)
            .actions(button_actions(false))
            .build(),
        ActionType::builder(ACTION_TYPE_BREAK)
            .actions(break_button_actions())
            .build(),
    ]
}

pub(crate) fn action_type_id(reminder: &Reminder) -> &'static str {
    if reminder.todo_id.is_some() {
        ACTION_TYPE_TODO
    } else {
        ACTION_TYPE_MEETING
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReminderAction {
    Complete,
    Snooze(SnoozeChoice),
    Open,
    Ignore,
}

pub(crate) fn parse_action_id(action_id: &str) -> ReminderAction {
    match action_id.trim() {
        ACTION_COMPLETE => ReminderAction::Complete,
        ACTION_SNOOZE_10M => ReminderAction::Snooze(SnoozeChoice::TenMinutes),
        ACTION_SNOOZE_1H => ReminderAction::Snooze(SnoozeChoice::OneHour),
        ACTION_SNOOZE_MORNING => ReminderAction::Snooze(SnoozeChoice::TomorrowMorning),
        ACTION_OPEN | ACTION_TAP => ReminderAction::Open,
        _ => ReminderAction::Ignore,
    }
}

/// The subset of a notification action callback this app relies on. Built
/// from the plugin's `ActionPerformed` in production; tests can construct it
/// directly or through the same serde boundary.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ReminderNotificationEvent {
    pub(crate) action_id: String,
    pub(crate) title: String,
    pub(crate) body: String,
    pub(crate) todo_id: Option<String>,
    pub(crate) meeting_id: Option<String>,
    pub(crate) meeting_date: Option<String>,
}

fn extra_string(extra: &HashMap<String, serde_json::Value>, key: &str) -> Option<String> {
    extra
        .get(key)
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

impl ReminderNotificationEvent {
    pub(crate) fn from_performed(performed: &ActionPerformed) -> Self {
        let notification = performed.notification();
        let extra = notification.map(|n| n.extra());
        Self {
            action_id: performed.action_id().to_string(),
            title: notification
                .and_then(|n| n.title())
                .unwrap_or_default()
                .to_string(),
            body: notification
                .and_then(|n| n.body())
                .unwrap_or_default()
                .to_string(),
            todo_id: extra.and_then(|extra| extra_string(extra, "todo_id")),
            meeting_id: extra.and_then(|extra| extra_string(extra, "meeting_id")),
            meeting_date: extra.and_then(|extra| extra_string(extra, "meeting_date")),
        }
    }

    fn reminder(&self) -> Reminder {
        Reminder {
            title: self.title.clone(),
            body: self.body.clone(),
            todo_id: self.todo_id.clone(),
            meeting_id: self.meeting_id.clone(),
            meeting_date: self.meeting_date.clone(),
            snooze_until: None,
        }
    }

    fn open_target(&self) -> ReminderOpenTarget {
        ReminderOpenTarget {
            todo_id: self.todo_id.clone(),
            meeting_id: self.meeting_id.clone(),
            meeting_date: self.meeting_date.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ReminderActionOutcome {
    Completed {
        todo_id: String,
        removed_snoozes: usize,
    },
    Snoozed {
        key: String,
        until: i64,
        choice: SnoozeChoice,
    },
    Opened {
        target: ReminderOpenTarget,
    },
    Ignored,
}

/// Apply one notification action. Only `Open` invokes `open_main`; 完成 and
/// 稍后 touch the stores and return, so a tray-only process never creates a
/// WebView for them.
pub(crate) fn apply_reminder_action<F>(
    event: &ReminderNotificationEvent,
    now: i64,
    todos: &TodoStore,
    snoozes: &SnoozeState,
    open_main: F,
) -> Result<ReminderActionOutcome, String>
where
    F: FnOnce(ReminderOpenTarget),
{
    match parse_action_id(&event.action_id) {
        ReminderAction::Complete => {
            let Some(todo_id) = event.todo_id.clone() else {
                return Ok(ReminderActionOutcome::Ignored);
            };
            todos.set_done(&todo_id, true)?;
            let removed_snoozes = snoozes.remove_key(&format!("todo:{todo_id}"))?;
            Ok(ReminderActionOutcome::Completed {
                todo_id,
                removed_snoozes,
            })
        }
        ReminderAction::Snooze(choice) => {
            let until = choice.until(now);
            let entry = make_snooze_entry(&event.reminder(), until)
                .ok_or_else(|| "通知缺少待办或会议关联，无法设置稍后提醒".to_string())?;
            let key = entry.key.clone();
            snoozes.upsert(entry)?;
            Ok(ReminderActionOutcome::Snoozed {
                key,
                until,
                choice,
            })
        }
        ReminderAction::Open => {
            let target = event.open_target();
            open_main(target.clone());
            Ok(ReminderActionOutcome::Opened { target })
        }
        ReminderAction::Ignore => Ok(ReminderActionOutcome::Ignored),
    }
}

/// Production entry point shared by the plugin's `on_action` callback and the
/// smoke test. Complete/snooze stay windowless; open stores the navigation
/// target and asks the serialized desktop worker to show the main window.
pub(crate) fn handle_reminder_event(
    app: &tauri::AppHandle,
    event: &ReminderNotificationEvent,
) -> Result<ReminderActionOutcome, String> {
    let todos = app
        .try_state::<Arc<TodoStore>>()
        .ok_or_else(|| "待办存储尚未就绪".to_string())?;
    let snoozes = app
        .try_state::<SnoozeState>()
        .ok_or_else(|| "稍后提醒状态尚未就绪".to_string())?;
    let pending = app
        .try_state::<PendingReminderOpen>()
        .ok_or_else(|| "提醒导航状态尚未就绪".to_string())?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0);
    apply_reminder_action(
        event,
        now,
        todos.as_ref(),
        snoozes.inner(),
        |target| {
            if target.has_target() {
                pending.store(target);
            }
            dispatch(app, DesktopAction::ShowMain);
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reminders::SnoozeState;
    use flowdesk::todo::{TodoInput, TodoStore};
    use flowdesk::todo_reminder::{upsert_snooze, SnoozeEntry};
    use tauri_plugin_notification::ActionPerformed;

    struct TempDir(std::path::PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "flowdesk-reminder-actions-{name}-{}",
                std::process::id()
            ));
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

    fn event_for(action_id: &str, reminder: &Reminder) -> ReminderNotificationEvent {
        ReminderNotificationEvent {
            action_id: action_id.into(),
            title: reminder.title.clone(),
            body: reminder.body.clone(),
            todo_id: reminder.todo_id.clone(),
            meeting_id: reminder.meeting_id.clone(),
            meeting_date: reminder.meeting_date.clone(),
        }
    }

    fn todo_reminder(todo_id: &str) -> Reminder {
        Reminder {
            title: "交周报".into(),
            body: "已到截止时间（2026-12-10 18:00）".into(),
            todo_id: Some(todo_id.into()),
            meeting_id: None,
            meeting_date: None,
            snooze_until: None,
        }
    }

    fn meeting_reminder() -> Reminder {
        Reminder {
            title: "站会".into(),
            body: "还有 15 分钟开始（2026-12-10 10:00–10:30）".into(),
            todo_id: None,
            meeting_id: Some("m1".into()),
            meeting_date: Some("2026-12-10".into()),
            snooze_until: None,
        }
    }

    #[test]
    fn action_types_offer_complete_snoozes_and_open_for_todos() {
        let types = registered_action_types();
        assert_eq!(types.len(), 3);
        let todo = &types[0];
        assert_eq!(todo.id(), ACTION_TYPE_TODO);
        assert_eq!(
            todo.actions().iter().map(|a| a.id()).collect::<Vec<_>>(),
            vec![
                ACTION_COMPLETE,
                ACTION_SNOOZE_10M,
                ACTION_SNOOZE_1H,
                ACTION_SNOOZE_MORNING,
                ACTION_OPEN
            ]
        );
        assert_eq!(
            todo.actions().iter().map(|a| a.title()).collect::<Vec<_>>(),
            vec!["完成", "稍后 10 分钟", "稍后 1 小时", "明早", "打开"]
        );
        let meeting = &types[1];
        assert_eq!(meeting.id(), ACTION_TYPE_MEETING);
        // Meetings have no done state, so they omit the complete button.
        assert_eq!(
            meeting.actions().iter().map(|a| a.id()).collect::<Vec<_>>(),
            vec![ACTION_SNOOZE_10M, ACTION_SNOOZE_1H, ACTION_SNOOZE_MORNING, ACTION_OPEN]
        );
        assert_eq!(action_type_id(&todo_reminder("t1")), ACTION_TYPE_TODO);
        assert_eq!(action_type_id(&meeting_reminder()), ACTION_TYPE_MEETING);

        let break_reminder = &types[2];
        assert_eq!(break_reminder.id(), ACTION_TYPE_BREAK);
        assert_eq!(
            break_reminder
                .actions()
                .iter()
                .map(|a| (a.id(), a.title()))
                .collect::<Vec<_>>(),
            vec![
                (ACTION_BREAK_NOW, "现在休息"),
                (ACTION_BREAK_SNOOZE_5M, "稍后 5 分钟"),
                (ACTION_BREAK_SNOOZE_10M, "稍后 10 分钟"),
                (ACTION_BREAK_SNOOZE_15M, "稍后 15 分钟"),
                (ACTION_BREAK_SKIP, "本次跳过"),
            ]
        );
        for action in break_reminder.actions() {
            assert!(is_break_action(action.id()));
        }
        assert!(!is_break_action(ACTION_COMPLETE));
        assert!(!is_break_action("unknown"));
    }

    #[test]
    fn action_ids_map_to_paths_and_tap_opens() {
        assert_eq!(parse_action_id("complete"), ReminderAction::Complete);
        assert_eq!(
            parse_action_id("snooze_10m"),
            ReminderAction::Snooze(SnoozeChoice::TenMinutes)
        );
        assert_eq!(
            parse_action_id("snooze_1h"),
            ReminderAction::Snooze(SnoozeChoice::OneHour)
        );
        assert_eq!(
            parse_action_id("snooze_morning"),
            ReminderAction::Snooze(SnoozeChoice::TomorrowMorning)
        );
        assert_eq!(parse_action_id("open"), ReminderAction::Open);
        assert_eq!(parse_action_id("tap"), ReminderAction::Open);
        assert_eq!(parse_action_id("dismiss"), ReminderAction::Ignore);
        assert_eq!(parse_action_id("unknown"), ReminderAction::Ignore);
    }

    #[test]
    fn plugin_action_performed_deserializes_into_event_with_extras() {
        // Shape matches the plugin's `ActionPerformed` wire payload (camelCase,
        // notification extra map), proving the production conversion path.
        let performed: ActionPerformed = serde_json::from_value(serde_json::json!({
            "actionId": "snooze_1h",
            "inputValue": null,
            "notification": {
                "id": 7,
                "title": "交周报",
                "body": "已到截止时间（2026-12-10 18:00）",
                "extra": {
                    "todo_id": "t-1"
                }
            }
        }))
        .unwrap();
        let event = ReminderNotificationEvent::from_performed(&performed);
        assert_eq!(event.action_id, "snooze_1h");
        assert_eq!(event.title, "交周报");
        assert_eq!(event.body, "已到截止时间（2026-12-10 18:00）");
        assert_eq!(event.todo_id.as_deref(), Some("t-1"));
        assert_eq!(event.meeting_id, None);

        let meeting: ActionPerformed = serde_json::from_value(serde_json::json!({
            "actionId": "open",
            "notification": {
                "id": 8,
                "title": "站会",
                "body": "还有 15 分钟开始",
                "extra": {
                    "meeting_id": "m1",
                    "meeting_date": "2026-12-10"
                }
            }
        }))
        .unwrap();
        let event = ReminderNotificationEvent::from_performed(&meeting);
        assert_eq!(event.meeting_id.as_deref(), Some("m1"));
        assert_eq!(event.meeting_date.as_deref(), Some("2026-12-10"));
        assert_eq!(event.todo_id, None);
    }

    #[test]
    fn complete_action_completes_todo_removes_snooze_and_never_opens_a_window() {
        let temp = TempDir::new("complete");
        let todos = TodoStore::load(temp.path().join("todos.json"));
        let created = todos
            .create(TodoInput {
                title: "交周报".into(),
                ..Default::default()
            })
            .unwrap();
        let snoozes = SnoozeState::load_at(temp.path().join("reminder-snoozes.json"), 1_000);
        let reminder = todo_reminder(&created.id);
        let mut entries = Vec::new();
        upsert_snooze(&mut entries, make_snooze_entry(&reminder, 1_600).unwrap());
        snoozes.upsert(entries.remove(0)).unwrap();
        let mut opened = 0;
        let outcome = apply_reminder_action(
            &event_for(ACTION_COMPLETE, &reminder),
            1_200,
            &todos,
            &snoozes,
            |_| opened += 1,
        )
        .unwrap();
        assert_eq!(
            outcome,
            ReminderActionOutcome::Completed {
                todo_id: created.id.clone(),
                removed_snoozes: 1
            }
        );
        assert_eq!(opened, 0, "completing must not create or show a window");
        assert!(todos
            .list_completed()
            .iter()
            .any(|item| item.id == created.id && item.done));
        assert!(snoozes.snapshot().is_empty());
        assert_eq!(SnoozeState::load_at(temp.path().join("reminder-snoozes.json"), 1_200).snapshot(), Vec::<SnoozeEntry>::new());
    }

    #[test]
    fn snooze_actions_persist_future_until_and_never_open_a_window() {
        let temp = TempDir::new("snooze");
        let todos = TodoStore::load(temp.path().join("todos.json"));
        let created = todos
            .create(TodoInput {
                title: "交周报".into(),
                ..Default::default()
            })
            .unwrap();
        let file = temp.path().join("reminder-snoozes.json");
        let snoozes = SnoozeState::load_at(file.clone(), 10_000);
        let mut watch = snoozes.subscribe();
        let reminder = todo_reminder(&created.id);
        let now = 1_000_000;
        let cases = [
            (ACTION_SNOOZE_10M, SnoozeChoice::TenMinutes, now + 600),
            (ACTION_SNOOZE_1H, SnoozeChoice::OneHour, now + 3_600),
            (
                ACTION_SNOOZE_MORNING,
                SnoozeChoice::TomorrowMorning,
                SnoozeChoice::TomorrowMorning.until(now),
            ),
        ];
        let mut opened = 0;
        for (action, choice, expected_until) in cases {
            let outcome = apply_reminder_action(
                &event_for(action, &reminder),
                now,
                &todos,
                &snoozes,
                |_| opened += 1,
            )
            .unwrap();
            let expected_key = format!("todo:{}", created.id);
            assert_eq!(
                outcome,
                ReminderActionOutcome::Snoozed {
                    key: expected_key.clone(),
                    until: expected_until,
                    choice
                }
            );
            // Re-snoozing the same target replaces the prior entry.
            let snapshot = snoozes.snapshot();
            assert_eq!(snapshot.len(), 1);
            assert_eq!(snapshot[0].key, expected_key);
            assert_eq!(snapshot[0].until, expected_until);
            assert_eq!(snapshot[0].reminder.todo_id.as_deref(), Some(created.id.as_str()));
            watch.borrow_and_update();
        }
        assert_eq!(opened, 0, "snoozing must not create or show a window");
        // The persisted file survives a restart: a fresh state loads the same
        // future snooze and arms its live channel for the scheduler.
        let restarted = SnoozeState::load_at(file.clone(), now + 1);
        let snapshot = restarted.snapshot();
        assert_eq!(snapshot.len(), 1);
        assert_eq!(snapshot[0].until, SnoozeChoice::TomorrowMorning.until(now));
        assert_eq!(
            snapshot[0].reminder.title, "交周报",
            "snooze keeps the notification snapshot across restarts"
        );
        assert!(restarted.subscribe().borrow().len() == 1);
    }

    #[test]
    fn meeting_snooze_keeps_occurrence_and_missing_links_fail() {
        let temp = TempDir::new("meeting-snooze");
        let todos = TodoStore::load(temp.path().join("todos.json"));
        let snoozes = SnoozeState::load_at(temp.path().join("reminder-snoozes.json"), 0);
        let reminder = meeting_reminder();
        let mut opened = 0;
        let outcome = apply_reminder_action(
            &event_for(ACTION_SNOOZE_10M, &reminder),
            500,
            &todos,
            &snoozes,
            |_| opened += 1,
        )
        .unwrap();
        assert_eq!(
            outcome,
            ReminderActionOutcome::Snoozed {
                key: "meeting:m1:2026-12-10".into(),
                until: 1_100,
                choice: SnoozeChoice::TenMinutes
            }
        );
        assert_eq!(opened, 0);
        assert_eq!(
            snoozes.snapshot()[0].reminder.meeting_date.as_deref(),
            Some("2026-12-10")
        );
        let unlinked = Reminder {
            todo_id: None,
            meeting_id: None,
            meeting_date: None,
            ..reminder
        };
        let error = apply_reminder_action(
            &event_for(ACTION_SNOOZE_1H, &unlinked),
            500,
            &todos,
            &snoozes,
            |_| opened += 1,
        )
        .unwrap_err();
        assert!(error.contains("无法设置稍后提醒"));
        assert_eq!(opened, 0);
    }

    #[test]
    fn open_action_signals_main_window_once_and_reports_target() {
        let temp = TempDir::new("open");
        let todos = TodoStore::load(temp.path().join("todos.json"));
        let snoozes = SnoozeState::load_at(temp.path().join("reminder-snoozes.json"), 0);
        let reminder = reminder_for_open();
        let mut opened = Vec::new();
        let outcome = apply_reminder_action(
            &event_for(ACTION_OPEN, &reminder),
            0,
            &todos,
            &snoozes,
            |target| opened.push(target),
        )
        .unwrap();
        assert_eq!(opened.len(), 1);
        assert_eq!(
            opened[0],
            ReminderOpenTarget {
                todo_id: Some("t1".into()),
                meeting_id: None,
                meeting_date: None
            }
        );
        assert_eq!(
            outcome,
            ReminderActionOutcome::Opened {
                target: opened[0].clone()
            }
        );
        // A body tap (`tap`) takes the same open path as the 打开 button.
        let performed: ActionPerformed = serde_json::from_value(serde_json::json!({
            "actionId": "tap",
            "notification": {
                "id": 1,
                "title": "站会",
                "body": "开始了",
                "extra": {"meeting_id": "m1", "meeting_date": "2026-12-10"}
            }
        }))
        .unwrap();
        let event = ReminderNotificationEvent::from_performed(&performed);
        let outcome =
            apply_reminder_action(&event, 0, &todos, &snoozes, |target| opened.push(target)).unwrap();
        assert_eq!(
            outcome,
            ReminderActionOutcome::Opened {
                target: ReminderOpenTarget {
                    todo_id: None,
                    meeting_id: Some("m1".into()),
                    meeting_date: Some("2026-12-10".into())
                }
            }
        );
        assert_eq!(opened.len(), 2);
        assert!(snoozes.snapshot().is_empty());
    }

    fn reminder_for_open() -> Reminder {
        Reminder {
            todo_id: Some("t1".into()),
            ..todo_reminder("t1")
        }
    }

    #[test]
    fn ignored_actions_and_complete_on_meeting_touch_nothing() {
        let temp = TempDir::new("ignore");
        let todos = TodoStore::load(temp.path().join("todos.json"));
        let snoozes = SnoozeState::load_at(temp.path().join("reminder-snoozes.json"), 0);
        let reminder = meeting_reminder();
        let mut opened = 0;
        for action in ["dismiss", "unknown", ACTION_COMPLETE] {
            let outcome = apply_reminder_action(
                &event_for(action, &reminder),
                0,
                &todos,
                &snoozes,
                |_| opened += 1,
            )
            .unwrap();
            assert_eq!(outcome, ReminderActionOutcome::Ignored, "{action}");
        }
        assert_eq!(opened, 0);
        assert!(snoozes.snapshot().is_empty());
    }

    #[test]
    fn snooze_state_prunes_stale_entries_and_ignores_mismatched_keys() {
        let temp = TempDir::new("prune");
        let file = temp.path().join("reminder-snoozes.json");
        let mut entries = Vec::new();
        upsert_snooze(
            &mut entries,
            make_snooze_entry(&todo_reminder("old"), 1_000).unwrap(),
        );
        upsert_snooze(
            &mut entries,
            make_snooze_entry(&todo_reminder("fresh"), 1_000 + 600).unwrap(),
        );
        entries.push(SnoozeEntry {
            key: "todo:other".into(),
            until: 1_500,
            reminder: todo_reminder("fresh"),
        });
        std::fs::write(
            &file,
            serde_json::to_string(&serde_json::json!({ "entries": entries })).unwrap(),
        )
        .unwrap();
        let state = SnoozeState::load_at(file.clone(), 1_500);
        let snapshot = state.snapshot();
        assert_eq!(snapshot.len(), 1);
        assert_eq!(snapshot[0].key, "todo:fresh");
        assert_eq!(snapshot[0].until, 1_600);
        // A corrupt file is ignored rather than aborting startup.
        std::fs::write(&file, "{bad").unwrap();
        assert!(SnoozeState::load_at(file, 1_500).snapshot().is_empty());
    }
}
