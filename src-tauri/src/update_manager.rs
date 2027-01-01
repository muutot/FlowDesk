//! Desktop update orchestration: status/settings, signed manifest checks,
//! explicit download/staging, and explicit install after re-verification.
//!
//! All network and hashing work runs on the blocking pool from the command
//! layer. No background polling exists: the opt-in automatic check runs at
//! most once per local calendar day on startup when enabled, and the tray
//! action only opens the settings panel and asks the frontend to start one
//! manual check.

use crate::tray::TrayStatus;
use flowdesk::runtime::Runtime;
use flowdesk::update::{
    check_for_update, discard_staged_update, download_update, load_staged_update,
    load_update_settings, save_update_settings, select_update, should_auto_check,
    staged_info_if_present, verify_signed_manifest, verify_staged_update, DownloadOutcome,
    UpdateDecision, UpdateError, UpdateFetcher, UpdatePhase, UpdateRelease, UpdateSettings,
    UpdateStatus, VerifiedStagedUpdate,
};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

const OFFLINE_MESSAGE: &str = "无法连接更新服务（离线或网络不可用），请稍后重试";

#[derive(Clone)]
pub(crate) struct UpdateManager {
    data_dir: PathBuf,
    current_version: String,
    public_key: String,
    tray: Option<Arc<TrayStatus>>,
    status: Arc<Mutex<UpdateStatus>>,
    operation: Arc<Mutex<()>>,
}

impl UpdateManager {
    pub(crate) fn new(
        data_dir: PathBuf,
        current_version: String,
        public_key: String,
        tray: Option<Arc<TrayStatus>>,
    ) -> Self {
        let public_key = public_key.trim().to_string();
        let settings = load_update_settings(&data_dir);
        let mut status = UpdateStatus {
            current_version: current_version.clone(),
            auto_check: settings.auto_check,
            last_checked_at: settings.last_checked_at,
            last_checked_date: settings.last_checked_date,
            ..Default::default()
        };
        if let Some(info) = staged_info_if_present(&data_dir, &current_version) {
            if let Some(release) =
                release_from_staged(&data_dir, &current_version, &public_key)
            {
                status.phase = UpdatePhase::Ready;
                status.message = ready_message(&info.version);
                status.staged = Some(info);
                status.release = Some(release);
            }
        }
        let manager = Self {
            data_dir,
            current_version,
            public_key,
            tray,
            status: Arc::new(Mutex::new(status)),
            operation: Arc::new(Mutex::new(())),
        };
        manager.sync_tray(&manager.snapshot());
        manager
    }

    pub(crate) fn status(&self) -> UpdateStatus {
        self.snapshot()
    }

    pub(crate) fn settings(&self) -> UpdateSettings {
        load_update_settings(&self.data_dir)
    }

    pub(crate) fn auto_check_due(&self, today: &str) -> bool {
        should_auto_check(&self.settings(), today)
    }

    pub(crate) fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub(crate) fn current_version(&self) -> &str {
        &self.current_version
    }

    pub(crate) fn public_key(&self) -> &str {
        &self.public_key
    }

    pub(crate) fn try_lock_operation(&self) -> Result<MutexGuard<'_, ()>, String> {
        self.operation
            .try_lock()
            .map_err(|_| "更新操作正在进行，请稍候".to_string())
    }

    pub(crate) fn set_auto_check(&self, auto_check: bool) -> Result<UpdateStatus, String> {
        let _guard = self.try_lock_operation()?;
        let mut settings = load_update_settings(&self.data_dir);
        settings.auto_check = auto_check;
        let saved = save_update_settings(&self.data_dir, settings).map_err(|e| e.to_string())?;
        let status = self.mutate_status(|status| {
            status.auto_check = saved.auto_check;
            status.last_checked_date = saved.last_checked_date;
            status.last_checked_at = saved.last_checked_at;
        });
        Ok(status)
    }

    /// Check the signed manifest once. Offline and other failures are stored
    /// in status rather than raised as panics or user-facing dialogs.
    pub(crate) fn run_check(
        &self,
        fetcher: &mut dyn UpdateFetcher,
        today: &str,
        now: &str,
    ) -> Result<UpdateStatus, String> {
        let _guard = self.try_lock_operation()?;
        let previous = self.snapshot();
        self.set_transient(UpdatePhase::Checking, "正在检查更新…");
        let result = check_for_update(fetcher, &self.current_version, &self.public_key);
        let settings = self.record_check(today, now);
        let staged = staged_info_if_present(&self.data_dir, &self.current_version);
        let mut next = UpdateStatus {
            current_version: self.current_version.clone(),
            auto_check: settings.auto_check,
            last_checked_at: settings.last_checked_at,
            last_checked_date: settings.last_checked_date,
            ..Default::default()
        };
        match result {
            Ok(UpdateDecision::UpToDate { .. }) => {
                if let Err(error) = discard_staged_update(&self.data_dir) {
                    flowdesk::log::log_warn(
                        "update",
                        &format!("清理过期待安装更新失败：{error}"),
                    );
                }
                next.phase = UpdatePhase::UpToDate;
                next.message = "当前已是最新版本".into();
            }
            Ok(UpdateDecision::Available(release)) => {
                let matching_staged = staged.filter(|info| info.version == release.version);
                if let Some(info) = &matching_staged {
                    next.phase = UpdatePhase::Ready;
                    next.message = ready_message(&info.version);
                } else {
                    next.phase = UpdatePhase::Available;
                    next.message = format!("发现新版本 v{}", release.version);
                }
                next.staged = matching_staged;
                next.release = Some(release);
            }
            Err(UpdateError::Network(_)) => {
                next.phase = UpdatePhase::Offline;
                next.error_code = "offline".into();
                next.message = OFFLINE_MESSAGE.into();
                next.release = previous.release;
                next.staged = staged;
            }
            Err(error) => {
                next.phase = UpdatePhase::Error;
                next.error_code = error.code().into();
                next.message = error.to_string();
                next.staged = staged;
            }
        }
        Ok(self.commit(next))
    }

    /// Download and verify the signed installer into the staging directory.
    pub(crate) fn run_download(
        &self,
        fetcher: &mut dyn UpdateFetcher,
        now: &str,
    ) -> Result<UpdateStatus, String> {
        let _guard = self.try_lock_operation()?;
        let previous = self.snapshot();
        self.set_transient(UpdatePhase::Downloading, "正在下载并校验更新包…");
        let result = download_update(
            &self.data_dir,
            &self.current_version,
            fetcher,
            &self.public_key,
            now,
        );
        let staged = staged_info_if_present(&self.data_dir, &self.current_version);
        let mut next = UpdateStatus {
            current_version: self.current_version.clone(),
            auto_check: previous.auto_check,
            last_checked_at: previous.last_checked_at,
            last_checked_date: previous.last_checked_date,
            ..Default::default()
        };
        match result {
            Ok(DownloadOutcome::UpToDate { .. }) => {
                next.phase = UpdatePhase::UpToDate;
                next.message = "当前已是最新版本".into();
            }
            Ok(DownloadOutcome::Staged(info)) => {
                next.release = release_from_staged(
                    &self.data_dir,
                    &self.current_version,
                    &self.public_key,
                )
                .or_else(|| {
                    previous
                        .release
                        .clone()
                        .filter(|release| release.version == info.version)
                });
                next.message = ready_message(&info.version);
                next.phase = UpdatePhase::Ready;
                next.staged = Some(info);
            }
            Err(UpdateError::Network(_)) => {
                next.phase = UpdatePhase::Offline;
                next.error_code = "offline".into();
                next.message = OFFLINE_MESSAGE.into();
                next.release = previous.release;
                next.staged = staged;
            }
            Err(error) => {
                next.phase = UpdatePhase::Error;
                next.error_code = error.code().into();
                next.message = error.to_string();
                next.release = previous.release;
                next.staged = staged;
            }
        }
        Ok(self.commit(next))
    }

    pub(crate) fn mark_install_started(&self) -> UpdateStatus {
        self.mutate_status(|status| {
            status.phase = UpdatePhase::Ready;
            status.error_code.clear();
            status.message = "正在退出并启动安装程序…".into();
        })
    }

    pub(crate) fn mark_install_failed(&self, message: String) -> UpdateStatus {
        self.mutate_status(|status| {
            status.error_code = "install_failed".into();
            status.message = message;
            if status.staged.is_none() {
                status.phase = UpdatePhase::Error;
            }
        })
    }

    fn snapshot(&self) -> UpdateStatus {
        self.status
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn commit(&self, status: UpdateStatus) -> UpdateStatus {
        self.sync_tray(&status);
        *self
            .status
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = status.clone();
        status
    }

    fn mutate_status(&self, mutate: impl FnOnce(&mut UpdateStatus)) -> UpdateStatus {
        let next = {
            let mut status = self
                .status
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            mutate(&mut status);
            status.clone()
        };
        self.sync_tray(&next);
        next
    }

    fn set_transient(&self, phase: UpdatePhase, message: &str) {
        let next = {
            let mut status = self
                .status
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            status.phase = phase;
            status.message = message.to_string();
            status.error_code.clear();
            status.clone()
        };
        self.sync_tray(&next);
    }

    fn record_check(&self, today: &str, now: &str) -> UpdateSettings {
        let mut settings = load_update_settings(&self.data_dir);
        settings.last_checked_date = today.to_string();
        settings.last_checked_at = now.to_string();
        match save_update_settings(&self.data_dir, settings.clone()) {
            Ok(saved) => saved,
            Err(error) => {
                flowdesk::log::log_warn(
                    "update",
                    &format!("保存更新检查时间失败：{error}"),
                );
                settings.schema_version = flowdesk::update::UPDATE_SETTINGS_SCHEMA_VERSION;
                settings
            }
        }
    }

    fn sync_tray(&self, status: &UpdateStatus) {
        let Some(tray) = &self.tray else {
            return;
        };
        let version = status
            .release
            .as_ref()
            .map(|release| release.version.clone())
            .or_else(|| status.staged.as_ref().map(|staged| staged.version.clone()));
        tray.update_available(version);
    }
}

fn ready_message(version: &str) -> String {
    format!("已下载并校验 v{version}，可安装")
}

fn release_from_staged(
    data_dir: &Path,
    current_version: &str,
    public_key: &str,
) -> Option<UpdateRelease> {
    let staged = load_staged_update(data_dir)?;
    let manifest = verify_signed_manifest(
        staged.manifest_json.as_bytes(),
        &staged.signature,
        public_key,
    )
    .ok()?;
    match select_update(current_version, &manifest).ok()? {
        UpdateDecision::Available(release) if release.version == staged.version => Some(release),
        _ => None,
    }
}

/// Runtime operations the installer preflight needs, abstracted so tests can
/// prove pause/flush/restore ordering without a real database.
pub(crate) trait InstallRuntime {
    fn is_paused(&self) -> bool;
    fn set_manual_paused(&self, paused: bool);
    fn flush_data(&self) -> Result<(), String>;
}

impl InstallRuntime for Runtime {
    fn is_paused(&self) -> bool {
        Runtime::status(self)["paused"].as_bool().unwrap_or(false)
    }

    fn set_manual_paused(&self, paused: bool) {
        let _ = Runtime::set_paused(self, paused);
    }

    fn flush_data(&self) -> Result<(), String> {
        Runtime::flush(self)
    }
}

/// Re-verify the staged installer, pause capture and flush data, then launch
/// the installer. Any failure before the launch restores manual pause; data
/// and staged metadata are left untouched so the old version keeps working.
pub(crate) fn install_staged_update_with<R, F>(
    data_dir: &Path,
    current_version: &str,
    public_key: &str,
    runtime: &R,
    launch: F,
) -> Result<VerifiedStagedUpdate, String>
where
    R: InstallRuntime,
    F: FnOnce(&Path) -> Result<(), String>,
{
    let staged = load_staged_update(data_dir)
        .ok_or_else(|| "没有待安装的更新包，请先下载更新".to_string())?;
    let verified = verify_staged_update(data_dir, &staged, current_version, public_key)
        .map_err(|error| format!("{error}（{}）", error.code()))?;
    let was_paused = runtime.is_paused();
    runtime.set_manual_paused(true);
    if let Err(error) = runtime.flush_data() {
        runtime.set_manual_paused(was_paused);
        return Err(format!("安装前保存数据失败：{error}"));
    }
    if let Err(error) = launch(&verified.installer_path) {
        runtime.set_manual_paused(was_paused);
        return Err(format!("启动安装程序失败：{error}"));
    }
    Ok(verified)
}

/// Start the NSIS installer silently without requesting elevation. The NSIS
/// package is configured for current-user install mode (`tauri.conf.json`), so
/// the installer script itself never triggers a UAC prompt.
pub(crate) fn launch_installer(path: &Path) -> Result<(), String> {
    let mut command = std::process::Command::new(path);
    command
        .arg("/S")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW; no elevation flags.
        command.creation_flags(0x0000_0200 | 0x0800_0000);
    }
    command
        .spawn()
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// Delay before exiting after a successful installer launch so the spawned
/// installer process can initialize before the old executable disappears.
pub(crate) const INSTALL_EXIT_DELAY: Duration = Duration::from_millis(500);

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;
    use flowdesk::update::{
        expected_asset_url, expected_installer_name, local_update_clock, sha256_bytes,
        UPDATE_CHECKSUMS_URL, UPDATE_MANIFEST_URL, UPDATE_SIGNATURE_URL,
    };
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use std::collections::HashMap;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

    fn temp_dir(name: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "flowdesk-update-manager-{name}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, AtomicOrdering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    struct Signer {
        public_b64: String,
        key_pair: Ed25519KeyPair,
    }

    impl Signer {
        fn new() -> Self {
            let rng = ring::rand::SystemRandom::new();
            let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
            let key_pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
            let public_b64 = base64::engine::general_purpose::STANDARD
                .encode(key_pair.public_key().as_ref());
            Self {
                public_b64,
                key_pair,
            }
        }

        fn sign(&self, bytes: &[u8]) -> String {
            base64::engine::general_purpose::STANDARD
                .encode(self.key_pair.sign(bytes).as_ref())
        }
    }

    #[derive(Default)]
    struct FakeFetcher {
        files: HashMap<String, Vec<u8>>,
        offline: bool,
    }

    impl FakeFetcher {
        fn release(signer: &Signer, version: &str, installer: &[u8]) -> Self {
            let name = expected_installer_name(version);
            let sha = sha256_bytes(installer);
            let url = expected_asset_url(&format!("v{version}"), &name);
            let manifest = serde_json::json!({
                "schemaVersion": 1,
                "version": version,
                "tag": format!("v{version}"),
                "publishedAt": "2027-01-02T03:00:00Z",
                "notes": "## 更新内容\n- 修复若干问题",
                "assets": [{
                    "name": name,
                    "url": url,
                    "sha256": sha,
                    "size": installer.len(),
                    "kind": "nsis"
                }]
            });
            let manifest_bytes = serde_json::to_vec_pretty(&manifest).unwrap();
            let signature = signer.sign(&manifest_bytes);
            let mut files = HashMap::new();
            files.insert(UPDATE_MANIFEST_URL.to_string(), manifest_bytes);
            files.insert(
                UPDATE_SIGNATURE_URL.to_string(),
                format!("{signature}\n").into_bytes(),
            );
            files.insert(
                UPDATE_CHECKSUMS_URL.to_string(),
                format!("{sha}  {name}\n").into_bytes(),
            );
            files.insert(url, installer.to_vec());
            Self {
                files,
                offline: false,
            }
        }

        fn offline() -> Self {
            Self {
                files: HashMap::new(),
                offline: true,
            }
        }
    }

    impl UpdateFetcher for FakeFetcher {
        fn fetch(&mut self, url: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
            if self.offline {
                return Err("offline".into());
            }
            let bytes = self
                .files
                .get(url)
                .ok_or_else(|| format!("404 {url}"))?
                .clone();
            if bytes.len() > max_bytes {
                return Err("too large".into());
            }
            Ok(bytes)
        }

        fn download(
            &mut self,
            url: &str,
            destination: &Path,
            max_bytes: u64,
        ) -> Result<u64, String> {
            if self.offline {
                return Err("offline".into());
            }
            let bytes = self
                .files
                .get(url)
                .ok_or_else(|| format!("404 {url}"))?
                .clone();
            if bytes.len() as u64 > max_bytes {
                return Err("too large".into());
            }
            fs::write(destination, &bytes).map_err(|error| error.to_string())?;
            Ok(bytes.len() as u64)
        }
    }

    // InstallRuntime takes &self; tests use interior mutability for the
    // runtime counters.
    struct SharedRuntime {
        paused: std::sync::atomic::AtomicBool,
        flush_fails: bool,
        flushes: std::sync::atomic::AtomicU32,
    }

    impl SharedRuntime {
        fn new() -> Self {
            Self {
                paused: std::sync::atomic::AtomicBool::new(false),
                flush_fails: false,
                flushes: std::sync::atomic::AtomicU32::new(0),
            }
        }

        fn paused(&self) -> bool {
            self.paused.load(AtomicOrdering::SeqCst)
        }

        fn flushes(&self) -> u32 {
            self.flushes.load(AtomicOrdering::SeqCst)
        }
    }

    impl InstallRuntime for SharedRuntime {
        fn is_paused(&self) -> bool {
            self.paused()
        }

        fn set_manual_paused(&self, paused: bool) {
            self.paused.store(paused, AtomicOrdering::SeqCst);
        }

        fn flush_data(&self) -> Result<(), String> {
            self.flushes.fetch_add(1, AtomicOrdering::SeqCst);
            if self.flush_fails {
                Err("disk full".into())
            } else {
                Ok(())
            }
        }
    }

    fn staged_release(data_dir: &Path, signer: &Signer, version: &str) -> Vec<u8> {
        let installer = {
            let mut bytes = b"MZ".to_vec();
            bytes.extend((0..2048u32).map(|i| (i as u8).wrapping_add(11)));
            bytes
        };
        let manager = UpdateManager::new(
            data_dir.to_path_buf(),
            "4.1.0".into(),
            signer.public_b64.clone(),
            None,
        );
        let mut fetcher = FakeFetcher::release(signer, version, &installer);
        let status = manager
            .run_download(&mut fetcher, "2027-01-02T03:00:00Z")
            .unwrap();
        assert_eq!(status.phase, UpdatePhase::Ready);
        installer
    }

    #[test]
    fn check_available_offline_up_to_date_and_tray_gating() {
        let dir = temp_dir("check");
        let signer = Signer::new();
        let manager = UpdateManager::new(
            dir.clone(),
            "4.1.0".into(),
            signer.public_b64.clone(),
            None,
        );
        assert!(!manager.settings().auto_check);
        assert!(!manager.auto_check_due("2027-01-02"));

        let mut fetcher = FakeFetcher::release(&signer, "4.2.0", &[1, 2, 3, 4]);
        let status = manager
            .run_check(&mut fetcher, "2027-01-02", "2027-01-02T03:00:00Z")
            .unwrap();
        assert_eq!(status.phase, UpdatePhase::Available);
        assert_eq!(status.release.as_ref().unwrap().version, "4.2.0");
        assert_eq!(status.last_checked_date, "2027-01-02");
        assert_eq!(manager.settings().last_checked_date, "2027-01-02");

        let mut offline = FakeFetcher::offline();
        let status = manager
            .run_check(&mut offline, "2027-01-03", "2027-01-03T03:00:00Z")
            .unwrap();
        assert_eq!(status.phase, UpdatePhase::Offline);
        assert_eq!(status.error_code, "offline");
        assert_eq!(status.release.as_ref().unwrap().version, "4.2.0");

        let mut up_to_date = FakeFetcher::release(&signer, "4.1.0", &[1, 2, 3, 4]);
        let status = manager
            .run_check(&mut up_to_date, "2027-01-04", "2027-01-04T03:00:00Z")
            .unwrap();
        assert_eq!(status.phase, UpdatePhase::UpToDate);
        assert!(status.release.is_none());
        assert!(status.staged.is_none());

        // Enabling auto-check persists and is gated to once per local day.
        let status = manager.set_auto_check(true).unwrap();
        assert!(status.auto_check);
        assert!(manager.settings().auto_check);
        assert!(!manager.auto_check_due("2027-01-04"));
        assert!(manager.auto_check_due("2027-01-05"));
        let mut offline_auto = FakeFetcher::offline();
        manager
            .run_check(&mut offline_auto, "2027-01-05", "2027-01-05T04:00:00Z")
            .unwrap();
        assert!(!manager.auto_check_due("2027-01-05"));
        assert!(manager.auto_check_due("2027-01-06"));
    }

    #[test]
    fn download_stages_then_install_pauses_flushes_and_restores_on_failure() {
        let dir = temp_dir("install");
        let signer = Signer::new();
        // Simulate user data and existing settings that must survive an upgrade.
        fs::write(dir.join("todos.json"), b"{\"todos\":[1]}").unwrap();
        fs::write(dir.join("update-settings.json"), b"{\"autoCheck\":true}").unwrap();
        let installer = staged_release(&dir, &signer, "4.2.0");
        let manager = UpdateManager::new(
            dir.clone(),
            "4.1.0".into(),
            signer.public_b64.clone(),
            None,
        );
        let status = manager.status();
        assert_eq!(status.phase, UpdatePhase::Ready);
        assert_eq!(status.staged.as_ref().unwrap().version, "4.2.0");
        assert_eq!(status.release.as_ref().unwrap().version, "4.2.0");

        let runtime = SharedRuntime::new();
        let error = install_staged_update_with(
            &dir,
            "4.1.0",
            &signer.public_b64,
            &runtime,
            |_| Err("launch denied".into()),
        )
        .unwrap_err();
        assert!(error.contains("launch denied"));
        assert!(!runtime.paused());
        assert_eq!(runtime.flushes(), 1);
        assert_eq!(fs::read(dir.join("todos.json")).unwrap(), b"{\"todos\":[1]}");
        assert_eq!(manager.settings().auto_check, true);
        // The old app can keep running and retry.
        let failed = manager.mark_install_failed(error);
        assert_eq!(failed.phase, UpdatePhase::Ready);
        assert_eq!(failed.error_code, "install_failed");
        assert_eq!(failed.staged.as_ref().unwrap().version, "4.2.0");

        let launched = std::cell::RefCell::new(None::<PathBuf>);
        let verified = install_staged_update_with(
            &dir,
            "4.1.0",
            &signer.public_b64,
            &runtime,
            |path| {
                *launched.borrow_mut() = Some(path.to_path_buf());
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(runtime.flushes(), 2);
        assert!(runtime.paused());
        assert_eq!(launched.borrow().as_deref(), Some(verified.installer_path.as_path()));
        assert_eq!(
            fs::read(&verified.installer_path).unwrap().len(),
            installer.len()
        );
        // Data and settings remain after the pre-install pause/flush.
        assert_eq!(fs::read(dir.join("todos.json")).unwrap(), b"{\"todos\":[1]}");
        assert_eq!(manager.settings().auto_check, true);

        // Simulated restart on the new version: old staged data is ignored and
        // the user's data/settings are still readable.
        let upgraded = UpdateManager::new(
            dir.clone(),
            "4.2.0".into(),
            signer.public_b64.clone(),
            None,
        );
        assert!(upgraded.status().staged.is_none());
        assert_eq!(upgraded.status().phase, UpdatePhase::Idle);
        assert!(upgraded.settings().auto_check);
        assert_eq!(fs::read(dir.join("todos.json")).unwrap(), b"{\"todos\":[1]}");
    }

    #[test]
    fn flush_failure_and_tampered_installer_leave_runtime_and_old_version_intact() {
        let dir = temp_dir("preflight");
        let signer = Signer::new();
        let installer = staged_release(&dir, &signer, "4.2.0");
        let flush_fail = SharedRuntime {
            flush_fails: true,
            ..SharedRuntime::new()
        };
        let error = install_staged_update_with(&dir, "4.1.0", &signer.public_b64, &flush_fail, |_| {
            panic!("must not launch when flush fails")
        })
        .unwrap_err();
        assert!(error.contains("disk full"));
        assert!(!flush_fail.paused());
        assert_eq!(flush_fail.flushes(), 1);

        // Tampering with the staged installer is rejected before pausing.
        let staged = load_staged_update(&dir).unwrap();
        let installer_path = flowdesk::update::staged_installer_path(&dir, &staged.asset_name);
        let mut tampered = installer.clone();
        tampered[10] ^= 0xFF;
        fs::write(&installer_path, &tampered).unwrap();
        let runtime = SharedRuntime::new();
        let error = install_staged_update_with(&dir, "4.1.0", &signer.public_b64, &runtime, |_| {
            panic!("must not launch a tampered installer")
        })
        .unwrap_err();
        assert!(error.contains("checksum_mismatch"));
        assert!(!runtime.paused());
        assert_eq!(runtime.flushes(), 0);
    }

    #[test]
    fn download_rejects_bad_signature_and_keeps_previous_release() {
        let dir = temp_dir("bad-signature");
        let signer = Signer::new();
        let manager = UpdateManager::new(
            dir.clone(),
            "4.1.0".into(),
            signer.public_b64.clone(),
            None,
        );
        let mut fetcher = FakeFetcher::release(&signer, "4.2.0", &[1, 2, 3]);
        manager
            .run_check(&mut fetcher, "2027-01-02", "2027-01-02T03:00:00Z")
            .unwrap();
        // Corrupt the signature and attempt to download: rejected, no staging.
        let mut bad = FakeFetcher::release(&signer, "4.2.0", &[1, 2, 3]);
        let bad_sig = "A".repeat(88);
        bad.files.insert(
            UPDATE_SIGNATURE_URL.to_string(),
            format!("{bad_sig}\n").into_bytes(),
        );
        let status = manager
            .run_download(&mut bad, "2027-01-02T03:01:00Z")
            .unwrap();
        assert_eq!(status.phase, UpdatePhase::Error);
        assert_eq!(status.error_code, "signature_invalid");
        assert!(status.staged.is_none());
        assert_eq!(status.release.as_ref().unwrap().version, "4.2.0");
    }

    #[test]
    fn local_clock_is_canonical() {
        let (today, at) = local_update_clock();
        assert_eq!(today.len(), 10);
        assert_eq!(&today[4..5], "-");
        assert!(at.starts_with(&today));
        assert!(at.contains('T'));
    }
}
