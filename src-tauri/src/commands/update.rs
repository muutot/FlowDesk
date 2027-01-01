use crate::state::{DesktopState, PendingUpdateCheck};
use crate::update_http::WinHttpFetcher;
use crate::update_manager::{
    install_staged_update_with, launch_installer, UpdateManager, INSTALL_EXIT_DELAY,
};
use flowdesk::update::{local_update_clock, UpdateStatus};

#[tauri::command]
pub(crate) fn get_update_status(state: tauri::State<'_, UpdateManager>) -> UpdateStatus {
    state.status()
}

#[tauri::command]
pub(crate) fn set_update_auto_check(
    state: tauri::State<'_, UpdateManager>,
    auto_check: bool,
) -> Result<UpdateStatus, String> {
    state.set_auto_check(auto_check)
}

#[tauri::command]
pub(crate) async fn check_for_update(
    state: tauri::State<'_, UpdateManager>,
) -> Result<UpdateStatus, String> {
    let manager = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut fetcher = WinHttpFetcher::new();
        let (today, now) = local_update_clock();
        manager.run_check(&mut fetcher, &today, &now)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub(crate) async fn download_update(
    state: tauri::State<'_, UpdateManager>,
) -> Result<UpdateStatus, String> {
    let manager = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut fetcher = WinHttpFetcher::new();
        let (_, now) = local_update_clock();
        manager.run_download(&mut fetcher, &now)
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Re-verify the staged installer, pause capture and flush data, then start
/// the current-user NSIS installer and exit so the package can replace files.
/// Every failure before launch leaves capture restored, the old version
/// running and all user data in place.
#[tauri::command]
pub(crate) async fn install_update(
    app: tauri::AppHandle,
    state: tauri::State<'_, DesktopState>,
    manager_state: tauri::State<'_, UpdateManager>,
) -> Result<UpdateStatus, String> {
    let manager = manager_state.inner().clone();
    let runtime = state.0.clone();
    let status = tauri::async_runtime::spawn_blocking(move || {
        let _guard = manager.try_lock_operation()?;
        match install_staged_update_with(
            manager.data_dir(),
            manager.current_version(),
            manager.public_key(),
            runtime.as_ref(),
            launch_installer,
        ) {
            Ok(_) => Ok(manager.mark_install_started()),
            Err(error) => {
                manager.mark_install_failed(error.clone());
                Err(error)
            }
        }
    })
    .await
    .map_err(|error| error.to_string())??;
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(INSTALL_EXIT_DELAY).await;
        handle.exit(0);
    });
    Ok(status)
}

#[tauri::command]
pub(crate) fn take_pending_update_check(state: tauri::State<'_, PendingUpdateCheck>) -> bool {
    state.take()
}
