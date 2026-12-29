/// WebView2 keeps its browser profile in `app_local_data_dir()` on Windows.
/// When the app is installed on a different drive than `%LOCALAPPDATA%`,
/// WebView2 can fail to create the window (0x800700AA / 0x8000FFFF) and the app
/// appears to flash-exit with no log. Place the profile next to the executable
/// so exe and profile are always on the same drive, and allow the user to
/// relocate it with FLOWDESK_WEBVIEW_DATA_DIR (older INPUT_/KEYMOUSE_ names
/// remain accepted). Empty overrides are ignored and relative overrides are
/// resolved against the executable directory.
pub(crate) fn configured_webview_override(
    raw: Option<std::ffi::OsString>,
) -> Option<std::path::PathBuf> {
    let raw = raw?;
    if raw.to_string_lossy().trim().is_empty() {
        return None;
    }
    Some(std::path::PathBuf::from(raw))
}

pub(crate) fn resolve_webview_data_dir(
    exe_dir: &std::path::Path,
    configured: Option<std::path::PathBuf>,
) -> std::path::PathBuf {
    match configured {
        Some(dir) if dir.is_absolute() => dir,
        Some(dir) => exe_dir.join(dir),
        None => exe_dir.join("webview-data"),
    }
}

pub(crate) fn webview_data_dir() -> std::path::PathBuf {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(std::env::temp_dir);
    let configured = [
        "FLOWDESK_WEBVIEW_DATA_DIR",
        "INPUT_WEBVIEW_DATA_DIR",
        "KEYMOUSE_WEBVIEW_DATA_DIR",
    ]
    .into_iter()
    .find_map(|name| configured_webview_override(std::env::var_os(name)));
    resolve_webview_data_dir(&exe_dir, configured)
}

/// Crash records live beside the portable databases. Isolated verification
/// roots keep crash.log inside their temp directory.
pub(crate) fn crash_log_path(isolated_root: Option<&std::path::Path>) -> std::path::PathBuf {
    let root = match isolated_root {
        Some(root) => root.to_path_buf(),
        None => std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|p| p.to_path_buf()))
            .unwrap_or_else(std::env::temp_dir),
    };
    root.join("db").join("crash.log")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webview_override_ignores_empty_values_and_resolves_relative_to_exe() {
        use std::ffi::OsString;
        assert_eq!(configured_webview_override(None), None);
        assert_eq!(configured_webview_override(Some(OsString::from(""))), None);
        assert_eq!(
            configured_webview_override(Some(OsString::from("   "))),
            None
        );
        let exe = std::path::Path::new("C:/portable/flowdesk");
        assert_eq!(
            resolve_webview_data_dir(exe, None),
            exe.join("webview-data")
        );
        assert_eq!(
            resolve_webview_data_dir(
                exe,
                configured_webview_override(Some(OsString::from("profile")))
            ),
            exe.join("profile")
        );
        let absolute = std::env::temp_dir().join("flowdesk-webview-test");
        assert_eq!(
            resolve_webview_data_dir(
                exe,
                configured_webview_override(Some(absolute.clone().into_os_string()))
            ),
            absolute
        );
    }

    #[test]
    fn crash_log_path_uses_isolated_root_or_executable_db_dir() {
        let isolated = std::path::Path::new("C:\\temp\\flowdesk-smoke-1");
        assert_eq!(
            crash_log_path(Some(isolated)),
            isolated.join("db").join("crash.log")
        );
        let default = crash_log_path(None);
        assert_eq!(
            default.file_name().and_then(|name| name.to_str()),
            Some("crash.log")
        );
        assert_eq!(
            default
                .parent()
                .and_then(|path| path.file_name())
                .and_then(|name| name.to_str()),
            Some("db")
        );
    }
}
