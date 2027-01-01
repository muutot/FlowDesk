use crate::desktop_actions::{dispatch, DesktopAction};
use serde::{Deserialize, Serialize};
use std::str::FromStr;
use std::sync::Mutex;
use tauri::{Emitter, Manager};
use tauri_plugin_global_shortcut::{
    GlobalShortcutExt, Modifiers, Shortcut, ShortcutState,
};

pub(crate) const DEFAULT_SHORTCUT: &str = "Ctrl+Shift+A";
pub(crate) const QUICK_CAPTURE_FILE: &str = "quick-capture.json";
pub(crate) const QUICK_CAPTURE_STATUS_EVENT: &str = "quick-capture-status";

/// Persisted global quick-capture preferences. Missing files default to the
/// enabled `Ctrl+Shift+A` shortcut; a corrupt file falls back to the same
/// defaults with a log warning.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct QuickCaptureSettings {
    pub(crate) enabled: bool,
    pub(crate) shortcut: String,
}

impl Default for QuickCaptureSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            shortcut: DEFAULT_SHORTCUT.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct QuickCaptureStatus {
    pub(crate) enabled: bool,
    pub(crate) shortcut: String,
    pub(crate) registered: bool,
    pub(crate) error: Option<String>,
}

/// Translate user-friendly `Win` tokens to the parser's `Super` modifier while
/// leaving every other token untouched. Modifier order is still enforced by
/// the shared parser, so invalid inputs keep their explicit error.
fn normalize_shortcut_tokens(input: &str) -> String {
    input
        .split('+')
        .map(|raw| {
            let token = raw.trim();
            if token.eq_ignore_ascii_case("win") || token.eq_ignore_ascii_case("windows") {
                "Super"
            } else {
                token
            }
        })
        .collect::<Vec<_>>()
        .join("+")
}

fn canonical_key(key: tauri_plugin_global_shortcut::Code) -> String {
    let raw = key.to_string();
    if let Some(rest) = raw.strip_prefix("Key") {
        if rest.len() == 1 && rest.as_bytes()[0].is_ascii_alphabetic() {
            return rest.to_string();
        }
    }
    if let Some(rest) = raw.strip_prefix("Digit") {
        if rest.len() == 1 && rest.as_bytes()[0].is_ascii_digit() {
            return rest.to_string();
        }
    }
    raw
}

fn canonical_shortcut(shortcut: &Shortcut) -> String {
    let mut parts = Vec::new();
    if shortcut.mods.contains(Modifiers::CONTROL) {
        parts.push("Ctrl".to_string());
    }
    if shortcut.mods.contains(Modifiers::ALT) {
        parts.push("Alt".to_string());
    }
    if shortcut.mods.contains(Modifiers::SHIFT) {
        parts.push("Shift".to_string());
    }
    if shortcut.mods.contains(Modifiers::SUPER) {
        parts.push("Win".to_string());
    }
    parts.push(canonical_key(shortcut.key));
    parts.join("+")
}

/// Parse and validate a user-entered shortcut. Returns the plugin shortcut and
/// the canonical display string; every global shortcut must carry at least one
/// modifier (Ctrl/Alt/Shift/Win) so plain typing cannot be captured globally.
pub(crate) fn validate_shortcut(input: &str) -> Result<(Shortcut, String), String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("请设置全局快捷键（例如 Ctrl+Shift+A）".into());
    }
    let normalized = normalize_shortcut_tokens(trimmed);
    let parsed = Shortcut::from_str(&normalized).map_err(|_| {
        "热键格式无效，请使用“修饰键+按键”（例如 Ctrl+Shift+A）".to_string()
    })?;
    let base = Modifiers::CONTROL | Modifiers::ALT | Modifiers::SHIFT | Modifiers::SUPER;
    if (parsed.mods & base).is_empty() {
        return Err("全局快捷键必须包含至少一个修饰键（Ctrl、Alt、Shift 或 Win）".into());
    }
    Ok((parsed, canonical_shortcut(&parsed)))
}

pub(crate) fn registration_error_message(
    shortcut: &str,
    error: &impl std::fmt::Display,
) -> String {
    format!("全局热键注册失败（可能已被其他应用占用）：{shortcut}（{error}）")
}

fn load_settings(file: &std::path::Path) -> QuickCaptureSettings {
    match std::fs::read_to_string(file) {
        Ok(text) => match serde_json::from_str::<QuickCaptureSettings>(&text) {
            Ok(settings) => {
                let shortcut = settings.shortcut.trim().to_string();
                QuickCaptureSettings {
                    enabled: settings.enabled,
                    shortcut: if shortcut.is_empty() {
                        DEFAULT_SHORTCUT.into()
                    } else {
                        shortcut
                    },
                }
            }
            Err(error) => {
                flowdesk::log::log_warn(
                    "quick-capture",
                    &format!(
                        "读取快速捕获设置失败（{}），已使用默认值：{error}",
                        file.display()
                    ),
                );
                QuickCaptureSettings::default()
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            QuickCaptureSettings::default()
        }
        Err(error) => {
            flowdesk::log::log_warn(
                "quick-capture",
                &format!(
                    "读取快速捕获设置失败（{}），已使用默认值：{error}",
                    file.display()
                ),
            );
            QuickCaptureSettings::default()
        }
    }
}

fn persist_settings(
    file: &std::path::Path,
    value: &QuickCaptureSettings,
) -> Result<(), String> {
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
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

/// Saved quick-capture preferences plus the runtime registration status and
/// the currently registered shortcut (so changing settings unregisters the old
/// combination before registering the new one).
pub(crate) struct QuickCaptureState {
    file: std::path::PathBuf,
    settings: Mutex<QuickCaptureSettings>,
    status: Mutex<QuickCaptureStatus>,
    active: Mutex<Option<Shortcut>>,
    apply_lock: Mutex<()>,
}

impl QuickCaptureState {
    pub(crate) fn load(file: std::path::PathBuf) -> Self {
        let settings = load_settings(&file);
        let status = QuickCaptureStatus {
            enabled: settings.enabled,
            shortcut: settings.shortcut.clone(),
            registered: false,
            error: None,
        };
        Self {
            file,
            settings: Mutex::new(settings),
            status: Mutex::new(status),
            active: Mutex::new(None),
            apply_lock: Mutex::new(()),
        }
    }

    pub(crate) fn settings(&self) -> QuickCaptureSettings {
        self.settings.lock().unwrap().clone()
    }

    pub(crate) fn status(&self) -> QuickCaptureStatus {
        self.status.lock().unwrap().clone()
    }

    pub(crate) fn save(&self, enabled: bool, shortcut: &str) -> Result<QuickCaptureSettings, String> {
        let (_parsed, canonical) = validate_shortcut(shortcut)?;
        let next = QuickCaptureSettings {
            enabled,
            shortcut: canonical,
        };
        let mut current = self.settings.lock().unwrap();
        if *current != next {
            persist_settings(&self.file, &next)?;
            *current = next.clone();
        }
        let mut status = self.status.lock().unwrap();
        status.enabled = next.enabled;
        status.shortcut = next.shortcut.clone();
        if !next.enabled {
            status.registered = false;
            status.error = None;
        } else if status.error.is_some() {
            // The previous shortcut failed to register; keep its error until
            // the new registration attempt replaces it.
        }
        Ok(next)
    }

    /// Re-read `quick-capture.json` after an archive restore replaced the file.
    pub(crate) fn reload_from_file(&self) -> Result<(), String> {
        match std::fs::read_to_string(&self.file) {
            Ok(text) => {
                let parsed: QuickCaptureSettings = serde_json::from_str(&text)
                    .map_err(|error| format!("快速捕获设置格式无效：{error}"))?;
                let shortcut = parsed.shortcut.trim().to_string();
                let settings = QuickCaptureSettings {
                    enabled: parsed.enabled,
                    shortcut: if shortcut.is_empty() {
                        DEFAULT_SHORTCUT.into()
                    } else {
                        shortcut
                    },
                };
                *self.settings.lock().unwrap() = settings;
                Ok(())
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                *self.settings.lock().unwrap() = QuickCaptureSettings::default();
                Ok(())
            }
            Err(error) => Err(format!("读取快速捕获设置失败：{error}")),
        }
    }

    fn apply_with<E, U, R>(
        &self,
        mut unregister: U,
        mut register: R,
    ) -> QuickCaptureStatus
    where
        E: std::fmt::Display,
        U: FnMut(Shortcut) -> Result<(), E>,
        R: FnMut(Shortcut) -> Result<(), E>,
    {
        let _guard = self.apply_lock.lock().unwrap_or_else(|p| p.into_inner());
        let settings = self.settings();
        let previous = self.active.lock().unwrap_or_else(|p| p.into_inner()).take();
        if let Some(previous) = previous {
            if let Err(error) = unregister(previous) {
                flowdesk::log::log_warn(
                    "quick-capture",
                    &format!("注销旧全局热键失败：{error}"),
                );
            }
        }
        let status = if !settings.enabled {
            QuickCaptureStatus {
                enabled: false,
                shortcut: settings.shortcut.clone(),
                registered: false,
                error: None,
            }
        } else {
            match validate_shortcut(&settings.shortcut) {
                Err(error) => QuickCaptureStatus {
                    enabled: true,
                    shortcut: settings.shortcut.clone(),
                    registered: false,
                    error: Some(error),
                },
                Ok((parsed, _)) => match register(parsed) {
                    Ok(()) => {
                        *self.active.lock().unwrap_or_else(|p| p.into_inner()) =
                            Some(parsed);
                        QuickCaptureStatus {
                            enabled: true,
                            shortcut: settings.shortcut.clone(),
                            registered: true,
                            error: None,
                        }
                    }
                    Err(error) => {
                        let message =
                            registration_error_message(&settings.shortcut, &error);
                        flowdesk::log::log_error("quick-capture", &message);
                        QuickCaptureStatus {
                            enabled: true,
                            shortcut: settings.shortcut.clone(),
                            registered: false,
                            error: Some(message),
                        }
                    }
                },
            }
        };
        *self.status.lock().unwrap_or_else(|p| p.into_inner()) = status.clone();
        status
    }
}

/// Register or unregister the configured shortcut through the plugin. Must
/// run off the main thread: the plugin dispatches registration to the app's
/// main thread and blocks until it completes, which would deadlock inside
/// Tauri's synchronous setup or a command running on the UI thread.
pub(crate) fn apply_registration(app: &tauri::AppHandle) -> QuickCaptureStatus {
    let state = app.state::<QuickCaptureState>();
    let status = state.apply_with(
        |shortcut| app.global_shortcut().unregister(shortcut),
        |shortcut| {
            app.global_shortcut().on_shortcut(shortcut, |app, _shortcut, event| {
                if event.state == ShortcutState::Pressed {
                    dispatch(app, DesktopAction::OpenQuickCapture);
                }
            })
        },
    );
    let _ = app.emit(QUICK_CAPTURE_STATUS_EVENT, &status);
    status
}

/// Kick off the initial registration once the event loop can service the
/// plugin's main-thread dispatch. Called from setup through the blocking pool.
pub(crate) fn start_registration(app: tauri::AppHandle) {
    tauri::async_runtime::spawn_blocking(move || {
        apply_registration(&app);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use tauri_plugin_global_shortcut::Code;

    struct TempDir(std::path::PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "flowdesk-quick-capture-{name}-{}",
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

    #[test]
    fn default_and_common_shortcuts_normalize_to_canonical_form() {
        let (parsed, canonical) = validate_shortcut("Ctrl+Shift+A").unwrap();
        assert_eq!(canonical, "Ctrl+Shift+A");
        assert!(parsed.mods.contains(Modifiers::CONTROL));
        assert!(parsed.mods.contains(Modifiers::SHIFT));
        assert_eq!(parsed.key, Code::KeyA);

        assert_eq!(
            validate_shortcut("  ctrl + shift + a  ").unwrap().1,
            "Ctrl+Shift+A"
        );
        let (win, canonical) = validate_shortcut("win+alt+t").unwrap();
        assert!(win.mods.contains(Modifiers::SUPER));
        assert!(win.mods.contains(Modifiers::ALT));
        assert_eq!(canonical, "Alt+Win+T");
        // The canonical form round-trips through the validator unchanged.
        assert_eq!(validate_shortcut(&canonical).unwrap().1, canonical);
        assert_eq!(validate_shortcut("Ctrl+Alt+Shift+F5").unwrap().1, "Ctrl+Alt+Shift+F5");
        assert_eq!(validate_shortcut("Ctrl+1").unwrap().1, "Ctrl+1");
    }

    #[test]
    fn shortcut_validation_requires_a_modifier_and_explains_errors() {
        let no_modifier = validate_shortcut("A").unwrap_err();
        assert!(no_modifier.contains("必须包含至少一个修饰键"), "{no_modifier}");
        let empty = validate_shortcut("   ").unwrap_err();
        assert!(empty.contains("请设置全局快捷键"), "{empty}");
        let only_modifiers = validate_shortcut("Ctrl+Shift").unwrap_err();
        assert!(only_modifiers.contains("热键格式无效"), "{only_modifiers}");
        let two_keys = validate_shortcut("Ctrl+A+B").unwrap_err();
        assert!(two_keys.contains("热键格式无效"), "{two_keys}");
        let trailing = validate_shortcut("Ctrl+").unwrap_err();
        assert!(trailing.contains("热键格式无效"), "{trailing}");
    }

    #[test]
    fn registration_conflict_message_names_shortcut_and_possible_occupation() {
        let message =
            registration_error_message("Ctrl+Shift+A", &"failed to register hotkey");
        assert!(message.contains("全局热键注册失败"), "{message}");
        assert!(message.contains("可能已被其他应用占用"), "{message}");
        assert!(message.contains("Ctrl+Shift+A"), "{message}");
        assert!(message.contains("failed to register hotkey"), "{message}");
    }

    #[test]
    fn apply_registration_handles_success_conflict_and_disable() {
        let temp = TempDir::new("apply");
        let state = QuickCaptureState::load(temp.path().join("quick-capture.json"));

        // Success: active shortcut is remembered and status becomes registered.
        let mut unregistered = Vec::new();
        let mut registered = Vec::new();
        let status = state.apply_with(
            |shortcut: Shortcut| {
                unregistered.push(shortcut.key);
                Ok::<(), String>(())
            },
            |shortcut: Shortcut| {
                registered.push(shortcut.key);
                Ok(())
            },
        );
        assert!(status.registered);
        assert_eq!(status.error, None);
        assert_eq!(registered, vec![Code::KeyA]);
        assert_eq!(state.status(), status);

        // Conflict: the new shortcut fails to register; the old one is
        // unregistered first and the status carries an explicit message
        // instead of silently claiming success.
        state.save(true, "Ctrl+Alt+K").unwrap();
        let status = state.apply_with(
            |shortcut: Shortcut| {
                unregistered.push(shortcut.key);
                Ok::<(), String>(())
            },
            |shortcut: Shortcut| {
                registered.push(shortcut.key);
                Err("OS refused the hotkey".to_string())
            },
        );
        assert!(!status.registered);
        assert_eq!(status.shortcut, "Ctrl+Alt+K");
        assert!(status
            .error
            .as_deref()
            .unwrap()
            .contains("可能已被其他应用占用"));
        assert!(status.error.as_deref().unwrap().contains("Ctrl+Alt+K"));
        assert_eq!(unregistered, vec![Code::KeyA]);
        assert_eq!(registered, vec![Code::KeyA, Code::KeyK]);

        // Disable: no registration, no error, and status says disabled.
        state.save(false, "Ctrl+Alt+K").unwrap();
        let mut unregister_calls = 0;
        let mut register_calls = 0;
        let status = state.apply_with(
            |_: Shortcut| {
                unregister_calls += 1;
                Ok::<(), String>(())
            },
            |_: Shortcut| {
                register_calls += 1;
                Ok(())
            },
        );
        assert!(!status.enabled);
        assert!(!status.registered);
        assert_eq!(status.error, None);
        assert_eq!(unregister_calls, 0);
        assert_eq!(register_calls, 0);
    }

    #[test]
    fn settings_load_defaults_partial_and_corrupt_values() {
        let temp = TempDir::new("load");
        assert_eq!(
            QuickCaptureState::load(temp.path().join("missing.json")).settings(),
            QuickCaptureSettings::default()
        );
        let partial = temp.path().join("partial.json");
        std::fs::write(&partial, r#"{"shortcut":"Ctrl+Alt+Space"}"#).unwrap();
        let partial = QuickCaptureState::load(partial).settings();
        assert!(partial.enabled);
        assert_eq!(partial.shortcut, "Ctrl+Alt+Space");
        let disabled = temp.path().join("disabled.json");
        std::fs::write(&disabled, r#"{"enabled":false}"#).unwrap();
        let disabled = QuickCaptureState::load(disabled).settings();
        assert!(!disabled.enabled);
        assert_eq!(disabled.shortcut, DEFAULT_SHORTCUT);
        let corrupt = temp.path().join("corrupt.json");
        std::fs::write(&corrupt, "{not json").unwrap();
        assert_eq!(
            QuickCaptureState::load(corrupt).settings(),
            QuickCaptureSettings::default()
        );
    }

    #[test]
    fn settings_save_round_trips_and_failure_keeps_previous_file_and_memory() {
        let temp = TempDir::new("save");
        let file = temp.path().join("quick-capture.json");
        let state = QuickCaptureState::load(file.clone());
        let saved = state.save(true, " Ctrl+Shift+Space ").unwrap();
        assert_eq!(saved.shortcut, "Ctrl+Shift+Space");
        assert_eq!(state.settings(), saved);
        assert_eq!(
            QuickCaptureState::load(file.clone()).settings(),
            saved
        );
        assert!(!temp.path().join("quick-capture.json.tmp").exists());
        let invalid = state.save(true, "A").unwrap_err();
        assert!(invalid.contains("修饰键"));
        assert_eq!(state.settings(), saved);

        // Make the temp path a directory so the write fails; memory and the
        // existing file must stay at the previous value.
        std::fs::create_dir(temp.path().join("quick-capture.json.tmp")).unwrap();
        let result = state.save(false, "Ctrl+Alt+Q");
        assert!(result.is_err());
        assert_eq!(state.settings(), saved);
        assert_eq!(QuickCaptureState::load(file).settings(), saved);
        assert!(!temp.path().join("quick-capture.json.tmp").is_file());
    }
}
