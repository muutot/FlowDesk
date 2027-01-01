use crate::reminders::deliver_toast;
use crate::startup;
use crate::toast_identity;
use std::sync::Arc;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct LaunchOptions {
    pub(crate) interactive: bool,
    pub(crate) resource_test: bool,
    pub(crate) tray_only: bool,
    pub(crate) smoke: bool,
    pub(crate) isolated_root: Option<std::path::PathBuf>,
}

pub(crate) fn parse_launch_options() -> LaunchOptions {
    parse_launch_args(&std::env::args().collect::<Vec<_>>())
}

/// Pure launch-flag parser. Unknown flags (including `--mcp-stdio`, which is
/// routed in `main()` before Tauri starts) are ignored here instead of
/// flipping an unrelated desktop mode, so the stdio MCP entry point cannot
/// interfere with --tray, --smoke-test or single-instance routing.
pub(crate) fn parse_launch_args(args: &[String]) -> LaunchOptions {
    let interactive = args.iter().any(|a| a == "--interaction-test");
    let resource_test = args.iter().any(|a| a == "--resource-test");
    let tray_only = resource_test || args.iter().any(|a| a == "--tray");
    let smoke = interactive || args.iter().any(|a| a == "--smoke-test");
    // Smoke/resource verification always runs under an isolated temp root and
    // ignores user config, cwd databases and WebView profile env overrides.
    let isolated_root = (smoke || resource_test)
        .then(|| std::env::temp_dir().join(format!("flowdesk-smoke-{}", std::process::id())));
    LaunchOptions {
        interactive,
        resource_test,
        tray_only,
        smoke,
        isolated_root,
    }
}

/// What a second launch should do while an instance is already running.
/// `--mcp-stdio` is a standalone stdio entry point (handled before Tauri in
/// `main()`) and must not pop the main window if forwarded by single-instance
/// IPC.
pub(crate) fn single_instance_action(args: &[String]) -> Option<crate::desktop_actions::DesktopAction> {
    if args.iter().any(|arg| arg == "--mcp-stdio") {
        None
    } else {
        Some(crate::desktop_actions::DesktopAction::ShowMain)
    }
}

pub(crate) fn handle_diagnose() -> bool {
    // Diagnostics reads only process permissions; no windows, input listeners,
    // single-instance IPC, or database writes are started.
    if std::env::args().any(|a| a == "--diagnose") {
        let result = startup::diagnostics();
        println!("{}", serde_json::to_string_pretty(&result).unwrap());
        if result["desktop_access"] != true {
            std::process::exit(2);
        }
        return true;
    }
    false
}

pub(crate) fn handle_notify_test() -> bool {
    // `--notify-test` proves the toast path end to end (app id registered,
    // plugin wired, Windows actually showing it) and exits. A dropped toast is
    // otherwise completely silent, which is indistinguishable from a bug in the
    // reminder scheduler. `--dry-run` only verifies registration and prints the
    // same notify_ok line without creating a window or showing a notification.
    if !std::env::args().any(|a| a == "--notify-test") {
        return false;
    }
    let mut context = tauri::generate_context!();
    configure_notify_test_context(&mut context);
    if std::env::args().any(|a| a == "--dry-run") {
        let result = std::env::current_exe()
            .map_err(|error| error.to_string())
            .and_then(|exe| {
                toast_identity::register(&context.config().identifier, "FlowDesk", &exe)
            });
        match &result {
            Ok(()) => println!("notify_ok=true dry_run=true"),
            Err(error) => {
                flowdesk::log::log_error("toast", &format!("注册通知标识失败：{error}"));
                eprintln!("注册通知标识失败：{error}");
                println!("notify_ok=false dry_run=true error={error}");
            }
        }
        std::process::exit(notify_exit_code(result.is_ok()));
    }
    let registration_error = Arc::new(std::sync::Mutex::new(None::<String>));
    let setup_registration_error = registration_error.clone();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .setup(move |app| {
            if let Err(error) = std::env::current_exe()
                .map_err(|error| error.to_string())
                .and_then(|exe| {
                    toast_identity::register(&app.config().identifier, "FlowDesk", &exe)
                })
            {
                flowdesk::log::log_error("toast", &format!("注册通知标识失败：{error}"));
                eprintln!("注册通知标识失败：{error}");
                *setup_registration_error
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(error);
            }
            let handle = app.handle().clone();
            let delivery_registration_error = registration_error.clone();
            tauri::async_runtime::spawn(async move {
                // Give Windows a moment to settle the app id before the toast.
                tokio::time::sleep(std::time::Duration::from_millis(400)).await;
                let result = deliver_toast(
                    &handle,
                    "FlowDesk 提醒测试",
                    "如果你看到这条通知，桌面提醒可以正常工作。",
                );
                let registration_error = delivery_registration_error
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .clone();
                if let Err(error) = &result {
                    println!("notify_ok=false error={error}");
                }
                if let Some(error) = &registration_error {
                    println!("notify_ok=false registration_error={error}");
                }
                if result.is_ok() && registration_error.is_none() {
                    println!("notify_ok=true");
                }
                tokio::time::sleep(std::time::Duration::from_millis(600)).await;
                handle.exit(notify_exit_code(
                    result.is_ok() && registration_error.is_none(),
                ));
            });
            Ok(())
        })
        .build(context);
    match app {
        Ok(app) => app.run(|_, _| {}),
        Err(error) => {
            eprintln!("无法启动通知测试：{error}");
            std::process::exit(4);
        }
    }
    true
}

/// The notify test only needs the plugin/registry path, never a WebView2
/// window. Disable auto-created windows in its context so Ready cannot create
/// a hidden WebView2 (or panic on creation failure) before setup runs.
fn disable_auto_window_creation(windows: &mut [tauri::utils::config::WindowConfig]) {
    for window in windows {
        window.create = false;
    }
}

pub(crate) fn configure_notify_test_context<R: tauri::Runtime>(
    context: &mut tauri::Context<R>,
) {
    disable_auto_window_creation(&mut context.config_mut().app.windows);
}

/// Exit code for `--notify-test`: 0 when registration/toast succeeded, 3 when
/// it failed. App startup failures still exit with code 4.
fn notify_exit_code(ok: bool) -> i32 {
    if ok {
        0
    } else {
        3
    }
}

/// Route a startup result to the normal user-facing error path and non-zero
/// exit without ever returning `Err` to Tauri's setup hook (which would panic
/// with "Failed to setup app").
pub(crate) fn finish_setup(result: Result<(), String>, report: impl FnOnce(&str), exit: impl FnOnce(i32)) {
    if let Err(error) = result {
        report(&format!(
            "启动 FlowDesk 失败：{error}\n请检查上面列出的数据库路径和进程权限。未删除或替换已有数据库。"
        ));
        exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_window_config_does_not_auto_create() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let main = config["app"]["windows"]
            .as_array()
            .and_then(|windows| windows.iter().find(|w| w["label"] == "main"))
            .expect("main window config");
        assert_eq!(main["create"], serde_json::Value::Bool(false));
    }

    #[test]
    fn notify_test_context_disables_window_creation() {
        let mut windows: Vec<tauri::utils::config::WindowConfig> = serde_json::from_value(
            serde_json::json!([{"label": "main", "create": true}, {"label": "other"}]),
        )
        .unwrap();
        assert!(windows.iter().all(|window| window.create));
        disable_auto_window_creation(&mut windows);
        assert!(windows.iter().all(|window| !window.create));
    }

    #[test]
    fn notify_exit_code_is_zero_only_on_success() {
        assert_eq!(notify_exit_code(true), 0);
        assert_eq!(notify_exit_code(false), 3);
    }

    #[test]
    fn finish_setup_reports_once_and_exits_nonzero_on_error() {
        let reported = std::cell::RefCell::new(Vec::new());
        let exited = std::cell::RefCell::new(Vec::new());
        finish_setup(
            Err("boom".to_string()),
            |message| reported.borrow_mut().push(message.to_string()),
            |code| exited.borrow_mut().push(code),
        );
        let reported = reported.into_inner();
        assert_eq!(reported.len(), 1);
        assert!(reported[0].contains("启动 FlowDesk 失败：boom"));
        assert!(reported[0].contains("未删除或替换已有数据库"));
        assert_eq!(exited.into_inner(), vec![1]);
    }

    #[test]
    fn launch_flags_keep_tray_and_mcp_stdio_independent() {
        let args = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let tray = parse_launch_args(&args(&["flowdesk-desktop.exe", "--tray"]));
        assert!(tray.tray_only);
        assert!(!tray.smoke);
        assert!(!tray.resource_test);
        assert!(!tray.interactive);
        assert_eq!(tray.isolated_root, None);

        let reserved = parse_launch_args(&args(&["flowdesk-desktop.exe", "--tray", "--mcp-stdio"]));
        assert_eq!(reserved, tray, "--mcp-stdio must not change desktop launch modes");
        let plain = parse_launch_args(&args(&["flowdesk-desktop.exe"]));
        assert!(!plain.tray_only && !plain.smoke);

        let smoke = parse_launch_args(&args(&["flowdesk-desktop.exe", "--smoke-test"]));
        assert!(smoke.smoke && !smoke.tray_only);
        assert!(smoke
            .isolated_root
            .as_ref()
            .is_some_and(|path| path.to_string_lossy().contains("flowdesk-smoke-")));
        let resource = parse_launch_args(&args(&["flowdesk-desktop.exe", "--resource-test"]));
        assert!(resource.resource_test && resource.tray_only && resource.isolated_root.is_some());
        let interactive = parse_launch_args(&args(&["flowdesk-desktop.exe", "--interaction-test"]));
        assert!(interactive.interactive && interactive.smoke);
    }

    #[test]
    fn single_instance_ignores_mcp_stdio_arguments() {
        use crate::desktop_actions::DesktopAction;
        let args = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            single_instance_action(&args(&["flowdesk-desktop.exe"])),
            Some(DesktopAction::ShowMain)
        );
        assert_eq!(
            single_instance_action(&args(&["flowdesk-desktop.exe", "--tray"])),
            Some(DesktopAction::ShowMain)
        );
        assert_eq!(
            single_instance_action(&args(&["flowdesk-desktop.exe", "--mcp-stdio"])),
            None
        );
    }

    #[test]
    fn finish_setup_leaves_success_untouched() {
        let mut reported = false;
        let mut exited: Option<i32> = None;
        finish_setup(
            Ok(()),
            |_| reported = true,
            |code| exited = Some(code),
        );
        assert!(!reported);
        assert_eq!(exited, None);
    }
}
