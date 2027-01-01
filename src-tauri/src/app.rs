use crate::cli::{self, LaunchOptions};
use crate::commands;
use crate::desktop_actions::{dispatch, DesktopAction};
use crate::init;
use crate::paths::{crash_log_path, webview_data_dir};
use crate::smoke;
use crate::startup;
use crate::state::{DesktopState, PendingSaveError};
use crate::windows;
use flowdesk::runtime::RuntimeMode;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
use tauri::utils::config::{AppDirectoriesOverride, AppDirectoryOverrides};
use tauri::{Emitter, Manager};

pub(crate) fn run() {
    // Resolve verification roots and install the crash logger before any early
    // exit or runtime construction, so panics in every path are recorded.
    // Manual interaction verification gets an isolated DB and no global input hooks.
    let options = cli::parse_launch_options();
    flowdesk::log::install_panic_logger(
        &crash_log_path(options.isolated_root.as_deref()),
        flowdesk::log::CRASH_LOG_MAX_BYTES,
    );
    if cli::handle_diagnose() {
        return;
    }
    if cli::handle_notify_test() {
        return;
    }
    if let Err(error) = startup::verify_permissions() {
        startup::report_error(&error);
        std::process::exit(1);
    }
    let LaunchOptions {
        interactive,
        resource_test,
        tray_only,
        smoke,
        isolated_root,
    } = options;
    let async_runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(4)
        .thread_keep_alive(std::time::Duration::from_secs(10))
        .enable_all()
        .build()
        .expect("Cannot start async runtime");
    tauri::async_runtime::set(async_runtime.handle().clone());
    let runtime_mode = if isolated_root.is_some() {
        RuntimeMode::TestIsolated
    } else {
        RuntimeMode::DesktopPortable
    };
    let exiting = Arc::new(AtomicU8::new(0));
    let mut context = tauri::generate_context!();

    // Keep WebView2's profile out of the default local-data location, which can
    // become locked/corrupted and make the window fail to create (0x800700AA).
    let webview_dir = match &isolated_root {
        Some(root) => root.join("webview"),
        None => webview_data_dir(),
    };
    let _ = std::fs::create_dir_all(&webview_dir);
    context.config_mut().app.app_directories_override =
        Some(AppDirectoriesOverride::Directories(AppDirectoryOverrides {
            local_data: Some(webview_dir),
            ..Default::default()
        }));

    if smoke && !interactive {
        context.config_mut().app.windows[0].visible = false;
    }
    // Quick-capture shortcut registration is started on RunEvent::Ready
    // below: the plugin dispatches to the main thread and blocks for the
    // reply, which would deadlock during synchronous setup.

    // Disable Tao's own raw device stream before setup. Windows permits only
    // one Raw Input target per device class/process; our collector registers
    // keyboard/mouse afterwards, and UI events use ordinary window messages.
    let mut builder =
        tauri::Builder::default().device_event_filter(tauri::DeviceEventFilter::Always);
    if !smoke && !resource_test {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _| {
            if let Some(action) = cli::single_instance_action(&args) {
                dispatch(app, action);
            }
        }));
    }
    let app = builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            commands::runtime::set_input_feedback,
            commands::runtime::set_live_key_counts,
            commands::runtime::sync_ui_events,
            commands::runtime::get_report,
            commands::runtime::get_foreground_time,
            commands::network::get_network_report,
            commands::network::set_network_selection,
            commands::network::set_network_budget,
            commands::network::reset_network_budget_alerts,
            commands::network::set_network_live,
            commands::network::preview_traffic_monitor_import,
            commands::network::import_traffic_monitor_history,
            commands::network::export_network_traffic,
            commands::icons::get_app_icons,
            commands::categories::list_categories,
            commands::categories::create_category,
            commands::categories::update_category,
            commands::categories::delete_category,
            commands::categories::assign_app_category,
            commands::categories::unassign_app,
            commands::categories::merge_app,
            commands::categories::list_unclassified_apps,
            commands::todos::list_todos,
            commands::todos::list_completed_todos,
            commands::todos::list_archived_todos,
            commands::todos::list_planned_todos,
            commands::todos::archive_completed_todos,
            commands::todos::set_todo_archived,
            commands::todos::get_todo_summary,
            commands::todos::get_todo_subtrees,
            commands::todos::create_todo,
            commands::todos::update_todo,
            commands::todos::set_todo_done,
            commands::todos::delete_todo,
            commands::todos::clear_done_todos,
            commands::todos::clear_done_todos_with_snapshot,
            commands::todos::clear_archived_todos,
            commands::todos::clear_archived_todos_with_snapshot,
            commands::todos::reorder_todo_children,
            commands::todos::reorder_todo_roots,
            commands::todos::export_todos,
            commands::todos::import_todos,
            commands::todos::preview_todo_import,
            commands::todos::restore_todos_snapshot,
            commands::meetings::list_meetings,
            commands::meetings::create_meeting,
            commands::meetings::update_meeting,
            commands::meetings::delete_meeting,
            commands::todos::add_todo_progress,
            commands::todos::update_todo_progress,
            commands::todos::delete_todo_progress,
            commands::settings::get_tray_settings,
            commands::settings::set_tray_settings,
            commands::settings::get_reminder_settings,
            commands::settings::set_reminder_settings,
            commands::break_reminders::get_break_reminder_settings,
            commands::break_reminders::set_break_reminder_settings,
            commands::break_reminders::get_break_reminder_status,
            commands::break_reminders::start_break_rest,
            commands::break_reminders::end_break_rest,
            commands::break_reminders::snooze_break_reminder,
            commands::break_reminders::skip_break_reminder,
            commands::settings::get_quick_capture_status,
            commands::settings::set_quick_capture_settings,
            commands::runtime::get_status,
            commands::runtime::get_store_health,
            commands::runtime::take_pending_save_error,
            commands::runtime::set_paused,
            commands::runtime::get_privacy_settings,
            commands::runtime::set_ignored_apps,
            commands::runtime::list_observed_apps,
            commands::runtime::flush_data,
            commands::runtime::export_data,
            commands::runtime::import_data,
            commands::archive::export_archive_to,
            commands::archive::preview_archive_file,
            commands::archive::restore_archive_file,
            commands::archive::list_restore_points,
            commands::archive::restore_restore_point,
            commands::timeline::get_day_overview,
            commands::reports::open_period_report,
            commands::reports::get_weekly_review,
            commands::reports::save_weekly_review,
            commands::sessions::list_task_sessions,
            commands::sessions::start_task_session,
            commands::sessions::pause_task_session,
            commands::sessions::resume_task_session,
            commands::sessions::stop_task_session,
            commands::sessions::resolve_recovered_task_session,
            commands::sessions::add_manual_task_session,
            commands::sessions::update_task_session,
            commands::sessions::resolve_task_session_idle,
            commands::sessions::delete_task_session,
            commands::sessions::get_task_session_settings,
            commands::sessions::set_task_session_settings,
            commands::settings::quit_app,
            commands::settings::get_autostart,
            commands::settings::set_autostart,
            commands::settings::get_panel_placement,
            commands::settings::set_panel_remember,
            commands::settings::reset_panel_placement,
            commands::settings::get_config,
            commands::settings::save_config,
            commands::onboarding::get_onboarding_status,
            commands::onboarding::take_pending_onboarding,
            commands::onboarding::complete_onboarding,
            commands::update::get_update_status,
            commands::update::set_update_auto_check,
            commands::update::check_for_update,
            commands::update::download_update,
            commands::update::install_update,
            commands::update::take_pending_update_check,
            commands::windows::open_overview_panel,
            commands::windows::hide_overview_panel,
            commands::windows::show_main_window,
            commands::windows::minimize_main_window,
            commands::windows::toggle_maximize_main_window,
            commands::windows::hide_main_window,
            commands::windows::hide_quick_capture,
            commands::windows::take_pending_reminder_open,
            smoke::smoke_complete,
            smoke::smoke_desktop_actions,
            smoke::is_smoke_test,
        ])
        .setup(move |app| {
            let result = init::init_desktop(
                app.handle(),
                isolated_root,
                runtime_mode,
                smoke,
                interactive,
                resource_test,
                tray_only,
            );
            cli::finish_setup(result, startup::report_error, |code| {
                std::process::exit(code);
            });
            Ok(())
        })
        .on_page_load(move |_, payload| {
            if smoke {
                eprintln!("Smoke WebView loaded: {}", payload.url());
            }
        })
        .on_window_event(|w, event| windows::handle_window_event(w, event))
        .build(context)
        .unwrap_or_else(|error| {
            startup::report_error(&format!("启动 FlowDesk 失败：{error}\n请检查上面列出的数据库路径和进程权限。未删除或替换已有数据库。"));
            std::process::exit(1);
        });
    app.run(move |app, event| {
        if matches!(&event, tauri::RunEvent::Ready) {
            crate::quick_capture::start_registration(app.clone());
        }
        if matches!(&event, tauri::RunEvent::Exit) {
            // Windows shutdown/logoff reaches Exit without ExitRequested, so
            // the async stop() never ran. Finalize synchronously when no stop
            // is already in progress (exiting 0); 1/2 mean stop owns the flush.
            if exiting.load(Ordering::SeqCst) == 0 {
                if let Some(state) = app.try_state::<DesktopState>() {
                    if let Err(error) = state.0.finalize_on_exit() {
                        flowdesk::log::log_error(
                            "desktop",
                            &format!("退出时保存失败: {error}"),
                        );
                    }
                }
            }
            if let Err(error) = flowdesk::log::flush_logs() {
                eprintln!("日志刷新失败: {error}");
            }
        }
        if let tauri::RunEvent::ExitRequested { api, code, .. } = event {
            // Last window destroyed means tray mode, not an explicit Quit.
            if code.is_none() {
                api.prevent_exit();
                return;
            }
            if exiting.load(Ordering::SeqCst) == 2 {
                return;
            }
            api.prevent_exit();
            if exiting
                .compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
            {
                return;
            }
            let rt = app.state::<DesktopState>().0.clone();
            let handle = app.clone();
            let exiting = exiting.clone();
            tauri::async_runtime::spawn(async move {
                match rt.stop().await {
                    Ok(()) => {
                        exiting.store(2, Ordering::SeqCst);
                        handle.exit(0);
                    }
                    Err(error) => {
                        exiting.store(0, Ordering::SeqCst);
                        flowdesk::log::log_error(
                            "desktop",
                            &format!("退出时保存失败: {error}"),
                        );
                        // The recreated main window loads asynchronously, so
                        // persist the error for the frontend to drain after it
                        // registers its listener.
                        if let Some(pending) = handle.try_state::<PendingSaveError>() {
                            pending.store(error.clone());
                        }
                        dispatch(&handle, DesktopAction::ShowMain);
                        let _ = handle.emit("save-error", error);
                    }
                }
            });
        }
    });
}
