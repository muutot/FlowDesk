use crate::state::DesktopState;
use flowdesk::meeting::MeetingStore;
use flowdesk::period_report::{
    local_now_rfc3339, local_report_clock, PeriodReportBundle,
    WeeklyReviewDecisionRecord, WeeklyReviewRecord,
};
use flowdesk::todo::TodoStore;
use std::sync::Arc;

/// Open the latest frozen week/month snapshot, generating it on demand when
/// absent or when the user explicitly regenerates. No background work runs.
#[tauri::command]
pub(crate) async fn open_period_report(
    state: tauri::State<'_, DesktopState>,
    todos: tauri::State<'_, Arc<TodoStore>>,
    meetings: tauri::State<'_, Arc<MeetingStore>>,
    kind: String,
    anchor_date: String,
    regenerate: bool,
) -> Result<PeriodReportBundle, String> {
    let rt = state.0.clone();
    let todo_store = todos.inner().clone();
    let meeting_store = meetings.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (today, captured_at) = local_report_clock();
        let mut items = todo_store.list_active();
        items.extend(todo_store.list_completed());
        let meetings = meeting_store.list();
        rt.open_period_report(
            &kind,
            &anchor_date,
            regenerate,
            today,
            &captured_at,
            &items,
            &meetings,
        )
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub(crate) async fn get_weekly_review(
    state: tauri::State<'_, DesktopState>,
    week_start: String,
) -> Result<WeeklyReviewRecord, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || rt.get_weekly_review(&week_start))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub(crate) async fn save_weekly_review(
    state: tauri::State<'_, DesktopState>,
    week_start: String,
    decisions: Vec<WeeklyReviewDecisionRecord>,
) -> Result<WeeklyReviewRecord, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let now = local_now_rfc3339();
        rt.save_weekly_review(&week_start, decisions, &now)
    })
    .await
    .map_err(|error| error.to_string())?
}
