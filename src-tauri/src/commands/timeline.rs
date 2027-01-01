use crate::state::DesktopState;
use flowdesk::meeting::MeetingStore;
use flowdesk::timeline::DayOverview;
use flowdesk::todo::TodoStore;
use std::sync::Arc;

/// One-day timeline and deterministic local daily report data. All
/// aggregation lives in `flowdesk::timeline`; this command only joins the
/// runtime-owned collectors with the non-archived todo list and meeting rules.
#[tauri::command]
pub(crate) async fn get_day_overview(
    state: tauri::State<'_, DesktopState>,
    todos: tauri::State<'_, Arc<TodoStore>>,
    meetings: tauri::State<'_, Arc<MeetingStore>>,
    date: String,
) -> Result<DayOverview, String> {
    let rt = state.0.clone();
    let todo_store = todos.inner().clone();
    let meeting_store = meetings.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut items = todo_store.list_active();
        items.extend(todo_store.list_completed());
        let meetings = meeting_store.list();
        rt.day_overview(&date, &items, &meetings)
    })
    .await
    .map_err(|error| error.to_string())?
}
