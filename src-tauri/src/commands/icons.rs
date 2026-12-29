use crate::state::DesktopState;
use serde_json::Value;

/// Display icons for foreground apps, resolved from running processes. Keyed
/// by exe name; unresolvable apps are simply absent (frontend keeps avatars).
/// Successful resolutions persist to `<data_dir>/icons/*.png` so apps that
/// are not currently running still get an icon from the disk cache; the
/// directory doubles as the invalidation switch (delete it to re-resolve).
#[tauri::command]
pub(crate) async fn get_app_icons(
    state: tauri::State<'_, DesktopState>,
    apps: Vec<String>,
) -> Result<Value, String> {
    let rt = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let icon_dir = rt.data_dir.join("icons");
        let resolved = crate::app_icons::resolve_many(&apps, Some(&icon_dir));
        let icons: serde_json::Map<String, Value> = apps
            .into_iter()
            .filter_map(|app| {
                resolved
                    .get(&app.to_ascii_lowercase())
                    .map(|url| (app, Value::String(url.clone())))
            })
            .collect();
        Ok(Value::Object(icons))
    })
    .await
    .map_err(|e| e.to_string())?
}
