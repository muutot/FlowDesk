use flowdesk::meeting::{MeetingInput, MeetingItem, MeetingStore};
use std::sync::Arc;

// ---- Meetings ---------------------------------------------------------------
// Meetings live in their own small store/file so adding them leaves the todo
// schema, import/export and snapshot behavior untouched.
#[tauri::command]
pub(crate) fn list_meetings(state: tauri::State<'_, Arc<MeetingStore>>) -> Vec<MeetingItem> {
    state.list()
}
#[tauri::command]
pub(crate) async fn create_meeting(
    state: tauri::State<'_, Arc<MeetingStore>>,
    input: MeetingInput,
) -> Result<MeetingItem, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.create(input))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn update_meeting(
    state: tauri::State<'_, Arc<MeetingStore>>,
    id: String,
    input: MeetingInput,
) -> Result<MeetingItem, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.update(&id, input))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub(crate) async fn delete_meeting(
    state: tauri::State<'_, Arc<MeetingStore>>,
    id: String,
) -> Result<u32, String> {
    let store = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.delete(&id))
        .await
        .map_err(|e| e.to_string())?
}
