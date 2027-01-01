use super::*;

use crate::collection::{normalize_ignored_apps, sanitize_ignored_apps};

/// Privacy preferences persisted in `<data_dir>/privacy-settings.json`.
/// Kept out of `config.json` so the existing preferences editor's exact
/// field schema and validation stay unchanged.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrivacySettings {
    pub ignored_apps: Vec<String>,
}

fn privacy_settings_path(data_dir: &Path) -> PathBuf {
    data_dir.join("privacy-settings.json")
}

/// Load privacy preferences, tolerating a missing/corrupt file and dropping
/// invalid legacy entries (the original file is left untouched until the user
/// saves a validated list).
pub(super) fn load_privacy_settings(data_dir: &Path) -> PrivacySettings {
    let file = privacy_settings_path(data_dir);
    let loaded = match std::fs::read_to_string(&file) {
        Ok(text) => match serde_json::from_str::<PrivacySettings>(&text) {
            Ok(settings) => settings,
            Err(error) => {
                twarn!(
                    "runtime",
                    "读取隐私设置失败（{}），已使用默认值：{error}",
                    file.display()
                );
                return PrivacySettings::default();
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return PrivacySettings::default();
        }
        Err(error) => {
            twarn!(
                "runtime",
                "读取隐私设置失败（{}），已使用默认值：{error}",
                file.display()
            );
            return PrivacySettings::default();
        }
    };
    let ignored_apps = sanitize_ignored_apps(&loaded.ignored_apps);
    if ignored_apps.len() != loaded.ignored_apps.len() {
        twarn!(
            "runtime",
            "隐私设置中有无效或重复的忽略项，已清理 {} 项",
            loaded.ignored_apps.len() - ignored_apps.len()
        );
    }
    PrivacySettings { ignored_apps }
}

/// Atomically write privacy preferences: a failed write leaves the previous
/// file and in-memory gate untouched.
pub(super) fn save_privacy_settings(
    data_dir: &Path,
    settings: &PrivacySettings,
) -> Result<(), String> {
    if !data_dir.as_os_str().is_empty() {
        std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
    }
    let file = privacy_settings_path(data_dir);
    let text = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    let mut tmp = file.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, text).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })?;
    std::fs::rename(&tmp, &file).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })?;
    Ok(())
}

impl Runtime {
    pub fn get_privacy_settings(&self) -> PrivacySettings {
        PrivacySettings {
            ignored_apps: self.gate.ignored_apps(),
        }
    }

    /// Validate, persist and apply the foreground app ignore list. A rejected
    /// or unsaved list never changes the live gate. Adding the currently
    /// focused app seals its open foreground session immediately; removing an
    /// entry lets the next focus/tick resume counting without touching history.
    pub fn set_ignored_apps(&self, apps: Vec<String>) -> Result<PrivacySettings, String> {
        let normalized = normalize_ignored_apps(&apps)?;
        let _save = self.privacy_save.lock();
        let settings = PrivacySettings {
            ignored_apps: normalized,
        };
        save_privacy_settings(&self.data_dir, &settings)
            .map_err(|e| format!("保存隐私设置失败：{e}"))?;
        let apps = settings.ignored_apps.clone();
        self.mutate_gate(|gate| gate.set_ignored_apps(apps));
        Ok(settings)
    }

    /// Foreground basenames observed in the usage store, for the settings
    /// picker. Historical entries stay visible even after being ignored.
    pub fn list_observed_apps(&self) -> Result<Vec<String>, String> {
        self.foreground.observed_apps()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::tests::*;

    fn seconds(rt: &Runtime, app: &str) -> u64 {
        rt.foreground
            .snapshot()
            .unwrap()
            .into_iter()
            .filter(|row| row.app == app)
            .map(|row| row.seconds)
            .sum()
    }

    #[test]
    fn privacy_settings_round_trip_normalizes_and_persists() {
        let dir = config_test_dir("privacy-roundtrip");
        let mut rt = runtime();
        rt.data_dir = dir.clone();
        let saved = rt
            .set_ignored_apps(vec![
                "  C:\\Apps\\Code.EXE ".into(),
                "chrome.exe".into(),
                "code.exe".into(),
            ])
            .unwrap();
        assert_eq!(saved.ignored_apps, vec!["chrome.exe", "Code.EXE"]);
        assert_eq!(rt.get_privacy_settings(), saved);
        let loaded = load_privacy_settings(&dir);
        assert_eq!(loaded, saved);
        let raw: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("privacy-settings.json")).unwrap())
                .unwrap();
        assert_eq!(raw["ignored_apps"], json!(["chrome.exe", "Code.EXE"]));
        assert!(!dir.join("privacy-settings.json.tmp").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_or_unsaved_ignore_lists_leave_gate_and_file_untouched() {
        let dir = config_test_dir("privacy-invalid");
        let mut rt = runtime();
        rt.data_dir = dir.clone();
        rt.set_ignored_apps(vec!["code.exe".into()]).unwrap();
        let before = std::fs::read_to_string(dir.join("privacy-settings.json")).unwrap();

        let err = rt.set_ignored_apps(vec!["*.exe".into()]).unwrap_err();
        assert!(err.contains("通配符"), "{err}");
        assert_eq!(rt.get_privacy_settings().ignored_apps, vec!["code.exe"]);
        assert_eq!(
            std::fs::read_to_string(dir.join("privacy-settings.json")).unwrap(),
            before
        );

        // A failing atomic write must not swap the live matcher.
        std::fs::create_dir(dir.join("privacy-settings.json.tmp")).unwrap();
        let err = rt.set_ignored_apps(vec!["chrome.exe".into()]).unwrap_err();
        assert!(err.contains("保存隐私设置失败"), "{err}");
        assert_eq!(rt.get_privacy_settings().ignored_apps, vec!["code.exe"]);
        assert_eq!(
            std::fs::read_to_string(dir.join("privacy-settings.json")).unwrap(),
            before
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_or_legacy_privacy_files_load_without_blocking_startup() {
        let dir = config_test_dir("privacy-load");
        std::fs::write(dir.join("privacy-settings.json"), "{not json").unwrap();
        assert_eq!(load_privacy_settings(&dir), PrivacySettings::default());
        std::fs::write(
            dir.join("privacy-settings.json"),
            r#"{"ignored_apps":[" C:\\Apps\\Code.exe ","*.exe","code.exe","chrome.exe"]}"#,
        )
        .unwrap();
        assert_eq!(
            load_privacy_settings(&dir).ignored_apps,
            vec!["chrome.exe", "Code.exe"]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ignored_app_stops_foreground_accrual_but_keeps_history() {
        let dir = config_test_dir("privacy-foreground");
        let mut rt = runtime();
        rt.data_dir = dir.clone();
        let base = crate::foreground_time::now_secs() - 20;
        rt.foreground
            .on_focus_change(Arc::from("code.exe"), 0, base)
            .unwrap();
        rt.foreground.tick(Some("code.exe"), 0, base + 5).unwrap();
        rt.set_ignored_apps(vec!["Code.EXE".into()]).unwrap();
        let before = seconds(&rt, "code.exe");
        assert!(before >= 20, "ignore change must seal the open session: {before}");
        assert!(rt.foreground.open_session_for_test().is_none());

        let now = crate::foreground_time::now_secs();
        rt.foreground
            .on_focus_change(Arc::from("code.exe"), 0, now)
            .unwrap();
        rt.foreground.tick(Some("code.exe"), 0, now + 1).unwrap();
        assert!(rt.foreground.open_session_for_test().is_none());
        assert_eq!(seconds(&rt, "code.exe"), before, "history stays visible");

        rt.set_ignored_apps(Vec::new()).unwrap();
        let resume = crate::foreground_time::now_secs();
        rt.foreground
            .on_focus_change(Arc::from("code.exe"), 0, resume)
            .unwrap();
        rt.foreground.tick(Some("code.exe"), 0, resume + 5).unwrap();
        rt.foreground.finish_at(resume + 10).unwrap();
        assert_eq!(seconds(&rt, "code.exe"), before + 10);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn session_pause_composes_with_manual_pause_and_notifies_observer() {
        let rt = runtime();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen_for_observer = Arc::clone(&seen);
        rt.set_pause_observer(Arc::new(move |flags| {
            seen_for_observer.lock().push(flags);
        }));
        assert!(!seen.lock().is_empty(), "observer gets the initial snapshot");

        let status = rt.apply_session_event(SessionEvent::Locked);
        assert_eq!(status["paused"], json!(true));
        assert_eq!(status["manual_paused"], json!(false));
        assert_eq!(status["session_locked"], json!(true));
        assert_eq!(status["session_paused"], json!(true));
        assert_eq!(status["pause_reason"], json!("session"));
        assert!(rt.data.read().paused);

        // Unlock resumes only when the user did not manually pause.
        let status = rt.apply_session_event(SessionEvent::Unlocked);
        assert_eq!(status["paused"], json!(false));
        assert!(status["pause_reason"].is_null());
        assert!(!rt.data.read().paused);

        rt.set_paused(true);
        rt.apply_session_event(SessionEvent::Locked);
        let status = rt.apply_session_event(SessionEvent::Unlocked);
        assert_eq!(status["paused"], json!(true));
        assert_eq!(status["manual_paused"], json!(true));
        assert_eq!(status["pause_reason"], json!("manual"));
        assert!(rt.data.read().paused);

        rt.set_paused(false);
        let status = rt.apply_session_event(SessionEvent::Disconnected);
        assert_eq!(status["session_disconnected"], json!(true));
        assert_eq!(status["pause_reason"], json!("session"));
        assert!(rt.data.read().paused);
        let status = rt.apply_session_event(SessionEvent::Reconnected);
        assert_eq!(status["paused"], json!(false));
        assert!(seen.lock().len() >= 7);
    }
}
