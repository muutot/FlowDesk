fn main() {
    // Custom `#[tauri::command]` handlers registered in main.rs are not
    // covered by window-level capability ACLs (those only gate core/plugin
    // commands), so every WebView — including `overview-panel` — can invoke
    // all of them. Do not rely on capabilities/*.json to make a window
    // read-only.
    tauri_build::build()
}
