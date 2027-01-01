use crate::desktop_actions::DesktopActions;
use crate::placement::{MainPlacement, PanelPlacementState};
use crate::quick_capture::{self, QuickCaptureState};
use crate::reminders;
use crate::state::{
    DesktopState, PendingReminderOpen, PendingSaveError, PendingUpdateCheck, ToastStatus,
};
use crate::toast_identity;
use crate::tray;
use crate::ui_events::UiEvents;
use crate::update_http::WinHttpFetcher;
use crate::update_manager::UpdateManager;
use crate::windows::show;
use flowdesk::meeting::MeetingStore;
use flowdesk::runtime::{Runtime, RuntimeMode};
use flowdesk::todo::TodoStore;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use tauri::Manager;

pub(crate) fn init_desktop(
    handle: &tauri::AppHandle,
    isolated_root: Option<std::path::PathBuf>,
    runtime_mode: RuntimeMode,
    smoke: bool,
    interactive: bool,
    resource_test: bool,
    tray_only: bool,
) -> Result<(), String> {
    // Portable layout: config.json and logs live beside the executable, and
    // databases live in the sibling `db` directory. Verification modes use an
    // isolated temp root and default config.
    let dir = match &isolated_root {
        Some(root) => root.clone(),
        None => std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|p| p.to_path_buf()))
            .ok_or_else(|| "无法定位可执行文件目录".to_string())?,
    };
    let rt = tauri::async_runtime::block_on(Runtime::start_with_mode(
        dir,
        runtime_mode,
        !smoke,
    ))
    .map_err(|error| error.to_string())?;
    if smoke {
        {
            let mut d = rt.data.write();
            for _ in 0..7 {
                d.record_event(
                    "a",
                    flowdesk::data::EventKind::Keyboard,
                    &std::sync::Arc::from("smoke.exe"),
                );
            }
            for _ in 0..3 {
                d.record_event(
                    "m_left",
                    flowdesk::data::EventKind::MouseClick,
                    &std::sync::Arc::from("smoke.exe"),
                );
            }
        }
        // Smoke starts manually paused through the real gate so status
        // fields and tray toggles behave exactly like a user pause.
        let _ = rt.set_paused(true);
    }
    let panel_placement_file = rt.data_dir.join("panel-placement.json");
    let todo_file = rt.data_dir.join("todos.json");
    let meeting_file = rt.data_dir.join("meetings.json");
    let data_dir_for_reminders = rt.data_dir.clone();
    let data_dir_for_tray = rt.data_dir.clone();
    let quick_capture_file = rt.data_dir.join(quick_capture::QUICK_CAPTURE_FILE);
    let rt_for_tray = rt.clone();
    handle.manage(DesktopState(
        rt,
        smoke && !interactive,
        !smoke,
        AtomicBool::new(false),
    ));
    handle.manage(MainPlacement::default());
    handle.manage(PanelPlacementState::load(panel_placement_file));
    let todo_store = Arc::new(TodoStore::load(todo_file.clone()));
    handle.manage(todo_store.clone());
    let meeting_store = Arc::new(MeetingStore::load(meeting_file));
    handle.manage(meeting_store.clone());
    handle.manage(UiEvents::default());
    handle.manage(DesktopActions::start(handle.clone()));
    handle.manage(ToastStatus::default());
    handle.manage(PendingReminderOpen::default());
    handle.manage(PendingUpdateCheck::default());
    // The first-run guide is offered once per local record and only on a
    // normal manual launch; `--tray` (used by autostart) and verification
    // modes never mark it pending or create a window for it.
    let manual_launch = crate::onboarding::manual_launch_eligible(
        tray_only,
        smoke,
        resource_test,
        interactive,
    );
    handle.manage(crate::onboarding::OnboardingStore::load(
        &rt_for_tray.data_dir,
        manual_launch,
    ));
    handle.manage(PendingSaveError::default());

    // Desktop reminders. The loop is deadline-driven (it sleeps until the next
    // due moment or a list change), so an idle list costs no wake-ups and
    // tray-only mode still gets its reminders. A toast is dropped silently
    // when the app id is unregistered, so this has to happen before any
    // reminder can fire.
    let registration = std::env::current_exe()
        .map_err(|error| error.to_string())
        .and_then(|exe| toast_identity::register(&handle.config().identifier, "FlowDesk", &exe));
    handle.state::<ToastStatus>().set_registration(&registration);
    if let Err(error) = registration {
        flowdesk::log::log_error("toast", &format!("注册通知标识失败：{error}"));
    }
    // Install the opt-in break reminder before notification action types are
    // registered so its action callback can always find the managed state.
    // Its loop is deadline-driven and stays dormant while the feature is off.
    crate::break_reminders::install(
        handle,
        &data_dir_for_reminders,
        &rt_for_tray,
        &meeting_store,
    );
    reminders::install(handle, &data_dir_for_reminders, &todo_store, &meeting_store);

    let tray_status = tray::setup(handle, &data_dir_for_tray)?;
    let tray_for_pause = Arc::clone(&tray_status);
    rt_for_tray.set_pause_observer(Arc::new(move |flags| {
        tray_for_pause.update(flags);
    }));
    // Network budget events reuse the existing tray status and toast path.
    // Registration publishes the persisted progress once immediately; no
    // extra timer or thread is created.
    let tray_for_budget = Arc::clone(&tray_status);
    let budget_handle = handle.clone();
    rt_for_tray
        .network
        .set_budget_observer(Arc::new(move |event| {
            tray_for_budget.update_budget(event.status.clone());
            crate::network_budget::deliver_event_notifications(&budget_handle, &event);
        }));
    handle.manage(QuickCaptureState::load(quick_capture_file));

    // Signed-update state is installed after the tray exists so the tray row
    // can show a verified available version. Nothing here polls: the optional
    // daily check is one delayed shot on startup when the opt-in setting is on
    // and today's date has not been checked yet.
    let update_manager = UpdateManager::new(
        rt_for_tray.data_dir.clone(),
        env!("CARGO_PKG_VERSION").to_string(),
        flowdesk::update::UPDATE_PUBLIC_KEY_B64.to_string(),
        Some(Arc::clone(&tray_status)),
    );
    handle.manage(update_manager.clone());
    if !smoke && !resource_test && !interactive {
        let (today, _) = flowdesk::update::local_update_clock();
        if update_manager.auto_check_due(&today) {
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(10)).await;
                let result = tauri::async_runtime::spawn_blocking(move || {
                    let mut fetcher = WinHttpFetcher::new();
                    let (today, now) = flowdesk::update::local_update_clock();
                    update_manager.run_check(&mut fetcher, &today, &now)
                })
                .await;
                if let Err(error) = result {
                    flowdesk::log::log_warn(
                        "update",
                        &format!("自动检查更新任务失败：{error}"),
                    );
                }
            });
        }
    }

    if resource_test {
        eprintln!("Resource test ready");
        let handle = handle.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(15)).await;
            handle.exit(0);
        });
    }
    // tauri.conf.json sets create=false so no WebView2 exists before startup
    // succeeds. Create/show the main window only when this launch is supposed
    // to display it: not tray-only/resource test mode, and not the
    // non-interactive smoke run (which still needs a hidden page).
    if !tray_only {
        if smoke && !interactive {
            crate::windows::create_main_hidden(handle)?;
        } else {
            show(handle)?;
        }
    }
    Ok(())
}
