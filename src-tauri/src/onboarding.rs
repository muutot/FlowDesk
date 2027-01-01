use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// Local-only record of whether the manual first-run guide has already been
/// shown. It lives in the portable data directory beside the user's other
/// settings and is intentionally not part of backups/archives.
pub(crate) const ONBOARDING_FILE: &str = "onboarding.json";
const SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OnboardingStatus {
    pub(crate) completed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OnboardingRecord {
    schema_version: u32,
    #[serde(default)]
    completed: bool,
    #[serde(default)]
    completed_at: String,
}

/// Only an ordinary manual launch may open the first-run guide. Tray-only
/// startups (`--tray`, which autostart always uses) and verification modes
/// never create a visible first-run surface.
pub(crate) fn manual_launch_eligible(
    tray_only: bool,
    smoke: bool,
    resource_test: bool,
    interactive: bool,
) -> bool {
    !tray_only && !smoke && !resource_test && !interactive
}

fn load_completed(file: &Path) -> bool {
    match std::fs::read_to_string(file) {
        Ok(text) => match serde_json::from_str::<OnboardingRecord>(&text) {
            Ok(record) => record.schema_version == SCHEMA_VERSION && record.completed,
            Err(error) => {
                flowdesk::log::log_warn(
                    "onboarding",
                    &format!("读取新手引导记录失败（{}），将按未完成处理：{error}", file.display()),
                );
                false
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(error) => {
            flowdesk::log::log_warn(
                "onboarding",
                &format!("读取新手引导记录失败（{}），将按未完成处理：{error}", file.display()),
            );
            false
        }
    }
}

fn write_atomic(file: &Path, record: &OnboardingRecord) -> Result<(), String> {
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(record).map_err(|e| e.to_string())?;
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

pub(crate) struct OnboardingStore {
    file: PathBuf,
    status: Mutex<OnboardingStatus>,
    pending: AtomicBool,
}

impl OnboardingStore {
    pub(crate) fn load(data_dir: &Path, manual_launch: bool) -> Self {
        let file = data_dir.join(ONBOARDING_FILE);
        let completed = load_completed(&file);
        let pending = manual_launch && !completed;
        Self {
            file,
            status: Mutex::new(OnboardingStatus { completed }),
            pending: AtomicBool::new(pending),
        }
    }

    pub(crate) fn status(&self) -> OnboardingStatus {
        self.status
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// Consume the launch's one-shot "show the guide" flag. Taking is
    /// idempotent so a recreated WebView or StrictMode effect cannot show the
    /// first-run guide twice in one process.
    pub(crate) fn take_pending(&self) -> bool {
        self.pending.swap(false, Ordering::SeqCst)
    }

    pub(crate) fn complete(&self, now: &str) -> Result<OnboardingStatus, String> {
        let record = OnboardingRecord {
            schema_version: SCHEMA_VERSION,
            completed: true,
            completed_at: now.to_string(),
        };
        write_atomic(&self.file, &record)?;
        let mut status = self
            .status
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *status = OnboardingStatus { completed: true };
        Ok(status.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "flowdesk-onboarding-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn only_manual_launches_are_eligible_for_first_run() {
        assert!(manual_launch_eligible(false, false, false, false));
        assert!(!manual_launch_eligible(true, false, false, false));
        assert!(!manual_launch_eligible(false, true, false, false));
        assert!(!manual_launch_eligible(false, false, true, false));
        assert!(!manual_launch_eligible(false, false, false, true));
    }

    #[test]
    fn first_manual_launch_takes_once_and_tray_startup_never_opens_it() {
        let manual_dir = temp_dir("manual");
        let tray_dir = temp_dir("tray");
        let manual = OnboardingStore::load(&manual_dir, true);
        assert!(!manual.status().completed);
        assert!(manual.take_pending());
        assert!(!manual.take_pending());

        let tray = OnboardingStore::load(&tray_dir, false);
        assert!(!tray.status().completed);
        assert!(!tray.take_pending());

        let _ = std::fs::remove_dir_all(&manual_dir);
        let _ = std::fs::remove_dir_all(&tray_dir);
    }

    #[test]
    fn completing_writes_an_atomic_local_record_and_prevents_replay_on_restart() {
        let dir = temp_dir("complete");
        let store = OnboardingStore::load(&dir, true);
        assert!(store.take_pending());
        let status = store.complete("2027-01-02T10:00:00+08:00").unwrap();
        assert!(status.completed);
        assert!(!store.take_pending());

        let file = dir.join(ONBOARDING_FILE);
        let raw = std::fs::read_to_string(&file).unwrap();
        let value: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(value["schemaVersion"], 1);
        assert_eq!(value["completed"], true);
        assert_eq!(value["completedAt"], "2027-01-02T10:00:00+08:00");
        assert!(!dir.join("onboarding.json.tmp").exists());

        let restarted = OnboardingStore::load(&dir, true);
        assert!(restarted.status().completed);
        assert!(!restarted.take_pending());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_or_corrupt_record_reopens_first_run_and_completion_repairs_it() {
        let dir = temp_dir("corrupt");
        let missing = OnboardingStore::load(&dir, true);
        assert!(!missing.status().completed);
        assert!(missing.take_pending());

        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(ONBOARDING_FILE), "{not json").unwrap();
        let corrupt = OnboardingStore::load(&dir, true);
        assert!(!corrupt.status().completed);
        assert!(corrupt.take_pending());
        corrupt.complete("2027-01-02T10:01:00+08:00").unwrap();

        let repaired = OnboardingStore::load(&dir, true);
        assert!(repaired.status().completed);
        assert!(!repaired.take_pending());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn status_serializes_completed_for_the_frontend() {
        let value = serde_json::to_value(OnboardingStatus { completed: false }).unwrap();
        assert_eq!(value, serde_json::json!({ "completed": false }));
    }
}
