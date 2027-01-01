import { describe, expect, it } from "vitest";
import fs from "node:fs";
import { readModuleSources } from "./sourceFiles.mjs";
import { appSource } from "./appSource.mjs";

const read = (path) => fs.readFileSync(new URL(path, import.meta.url), "utf8");
const readText = (path) =>
  fs.readFileSync(new URL(path, import.meta.url), "utf8");

const quickRs = read("../src-tauri/src/quick_capture.rs");
const reminderActionsRs = read("../src-tauri/src/reminder_actions.rs");
const remindersRs = read("../src-tauri/src/reminders.rs");
const trayRs = read("../src-tauri/src/tray.rs");
const windowsRs = read("../src-tauri/src/windows.rs");
const placementRs = read("../src-tauri/src/placement.rs");
const desktopActionsRs = read("../src-tauri/src/desktop_actions.rs");
const stateRs = read("../src-tauri/src/state.rs");
const appRs = read("../src-tauri/src/app.rs");
const cliRs = read("../src-tauri/src/cli.rs");
const initRs = read("../src-tauri/src/init.rs");
const commandsSettings = read("../src-tauri/src/commands/settings.rs");
const commandsWindows = read("../src-tauri/src/commands/windows.rs");
const commandsArchive = read("../src-tauri/src/commands/archive.rs");
const smokeRs = read("../src-tauri/src/smoke.rs");
const archiveRs = read("../src/runtime/archive.rs");
const snoozeRs = readText("../todo/src/todo_reminder/snooze.rs");
const scheduleRs = readText("../todo/src/todo_reminder/schedule.rs");
const reminderTestsRs = readText("../todo/src/todo_reminder/tests.rs");
const capability = read("../src-tauri/capabilities/capture.json");
const service = readModuleSources(new URL("./service.ts", import.meta.url));
const desktop = read("./useDesktopSettings.ts");
const startup = read("./StartupSettings.tsx");
const app = appSource;
const mainTsx = read("./main.tsx");
const capturePage = read("./QuickCapturePage.tsx");
const captureHelper = read("./quickCapture.ts");
const captureCss = read("./quickCapture.css");
const windowCommands = read("./windowCommands.ts");
const todoPage = read("./TodoPage.tsx");
const smoke = read("./smokeTest.ts");
const types = read("./types.ts");

describe("通知动作与全局快速捕获接线", () => {
  it("通知动作注册完成/稍后/打开，完成与稍后不打开窗口", () => {
    expect(reminderActionsRs).toContain('ACTION_COMPLETE: &str = "complete"');
    expect(reminderActionsRs).toContain(
      'ACTION_SNOOZE_10M: &str = "snooze_10m"',
    );
    expect(reminderActionsRs).toContain('ACTION_SNOOZE_1H: &str = "snooze_1h"');
    expect(reminderActionsRs).toContain(
      'ACTION_SNOOZE_MORNING: &str = "snooze_morning"',
    );
    expect(reminderActionsRs).toContain('ACTION_OPEN: &str = "open"');
    expect(reminderActionsRs).toContain('ACTION_TAP: &str = "tap"');
    expect(remindersRs).toContain("notification.register_action_types(");
    expect(remindersRs).toContain("notification.on_action(");
    expect(reminderActionsRs).toContain(
      "pub(crate) fn registered_action_types",
    );
    expect(remindersRs).toContain(
      ".action_type_id(reminder_actions::action_type_id(&reminder))",
    );
    expect(remindersRs).toContain('"reminder-snoozes.json"');
    expect(remindersRs).toContain("SnoozeState");
    expect(remindersRs).toContain("remove_fired");
    // Completing/snoozing never invokes the open_main callback in unit tests.
    expect(reminderActionsRs).toContain(
      "complete_action_completes_todo_removes_snooze_and_never_opens_a_window",
    );
    expect(reminderActionsRs).toContain(
      "snooze_actions_persist_future_until_and_never_open_a_window",
    );
    expect(reminderActionsRs).toContain(
      "open_action_signals_main_window_once_and_reports_target",
    );
    expect(reminderActionsRs).toContain(
      "plugin_action_performed_deserializes_into_event_with_extras",
    );
  });

  it("snooze 在核心调度器中持久化、重启后仍生效且只唤醒不轮询", () => {
    expect(snoozeRs).toContain("pub struct SnoozeEntry");
    expect(snoozeRs).toContain("pub fn snooze_key");
    expect(snoozeRs).toContain("pub fn upsert_snooze");
    expect(snoozeRs).toContain("pub fn prune_stale_snoozes");
    expect(snoozeRs).toContain("tomorrow_morning_with");
    expect(scheduleRs).toContain("snoozes: Vec<&'a SnoozeEntry>");
    expect(scheduleRs).toContain("spend_past");
    expect(reminderTestsRs).toContain(
      "stored_snooze_arms_the_loop_and_fires_once",
    );
    expect(reminderTestsRs).toContain(
      "snooze_fires_once_at_until_and_is_scheduled_as_next_wake",
    );
    expect(remindersRs).toContain("save_snooze_entries");
    expect(remindersRs).toContain("std::fs::rename(&tmp, file)");
    expect(remindersRs).toContain("reload_from_file");
    expect(commandsArchive).toContain("snoozes.reload_from_file()");
  });

  it("打开动作通过待处理目标定位主窗，并由前端取出后打开待办/会议", () => {
    expect(reminderActionsRs).toContain("pending.store(target)");
    expect(reminderActionsRs).toContain("DesktopAction::ShowMain");
    expect(stateRs).toContain("pub(crate) struct PendingReminderOpen");
    expect(stateRs).toContain("struct PendingReminderOpen");
    expect(reminderActionsRs).toContain("pending.store(target)");
    expect(desktopActionsRs).toContain('window.emit("reminder-open", ())');
    expect(appRs).toContain("commands::windows::take_pending_reminder_open,");
    expect(commandsWindows).toContain(
      "pub(crate) fn take_pending_reminder_open",
    );
    expect(windowCommands).toContain("takePendingReminderOpen");
    expect(windowCommands).toContain(
      'invoke<ReminderOpenTarget | null>("take_pending_reminder_open")',
    );
    expect(types).toContain("export type ReminderOpenTarget");
    expect(app).toContain('listen("reminder-open"');
    expect(app).toContain("takePendingReminderOpen()");
    expect(app).toContain("setReminderOpenTarget(target)");
    expect(app).toContain('setPage("todos")');
    expect(todoPage).toContain("openTarget?: ReminderOpenTarget | null");
    expect(todoPage).toContain("getTodoSubtrees([todoId])");
    expect(todoPage).toContain('openDetail(local.id, "detail", local)');
    expect(todoPage).toContain(
      "openMeeting(meeting, openTarget.meetingDate || todayKey)",
    );
  });

  it("全局快速捕获后端：默认快捷键、强修饰键校验、冲突提示与持久化", () => {
    expect(quickRs).toContain('DEFAULT_SHORTCUT: &str = "Ctrl+Shift+A"');
    expect(quickRs).toContain("fn validate_shortcut");
    expect(quickRs).toContain("全局快捷键必须包含至少一个修饰键");
    expect(quickRs).toContain("fn registration_error_message");
    expect(quickRs).toContain("可能已被其他应用占用");
    expect(quickRs).toContain("fn apply_with");
    expect(quickRs).toContain("std::fs::rename(&tmp, file)");
    expect(quickRs).toContain(
      "fn shortcut_validation_requires_a_modifier_and_explains_errors",
    );
    expect(quickRs).toContain(
      "fn apply_registration_handles_success_conflict_and_disable",
    );
    expect(quickRs).toContain("ShortcutState::Pressed");
    expect(quickRs).toContain("DesktopAction::OpenQuickCapture");
    expect(appRs).toContain(
      "tauri_plugin_global_shortcut::Builder::new().build()",
    );
    expect(appRs).toContain("quick_capture::start_registration(app.clone())");
    expect(initRs).toContain("QuickCaptureState::load(quick_capture_file)");
    expect(commandsSettings).toContain(
      "pub(crate) fn get_quick_capture_status(",
    );
    expect(commandsSettings).toContain(
      "pub(crate) async fn set_quick_capture_settings(",
    );
    expect(appRs).toContain("commands::settings::get_quick_capture_status,");
    expect(appRs).toContain("commands::settings::set_quick_capture_settings,");
    expect(service).toContain(
      'invoke<QuickCaptureStatus>("get_quick_capture_status")',
    );
    expect(service).toContain(
      'invoke<QuickCaptureStatus>("set_quick_capture_settings", {',
    );
    expect(service).toContain("QUICK_CAPTURE_STATUS_EVENT");
  });

  it("捕获窗靠近光标打开，Esc/失焦/关闭都会销毁 WebView 并保持托盘零 WebView", () => {
    expect(trayRs).toContain('"quick-capture"');
    expect(trayRs).toContain("快速添加待办");
    expect(desktopActionsRs).toContain(
      '"quick-capture" => Some(Self::OpenQuickCapture)',
    );
    expect(desktopActionsRs).toContain(
      "DesktopAction::OpenQuickCapture => super::show_quick_capture(app)",
    );
    expect(desktopActionsRs).toContain(
      'DesktopAction::CloseQuickCapture => super::destroy_ui(app, "capture")',
    );
    expect(windowsRs).toContain("pub(crate) fn show_quick_capture");
    expect(windowsRs).toContain('"index.html#capture"');
    expect(windowsRs).toContain("plan_capture_rect");
    expect(windowsRs).toContain('w.label() == "capture"');
    expect(windowsRs).toContain("DesktopAction::CloseQuickCapture");
    expect(windowsRs).toContain("WindowEvent::Focused(false)");
    expect(placementRs).toContain("pub(crate) fn plan_capture_rect");
    expect(placementRs).toContain("CAPTURE_WIDTH");
    expect(placementRs).toContain(
      "capture_rect_opens_near_cursor_on_its_own_monitor",
    );
    expect(placementRs).toContain(
      "capture_rect_scales_for_hidpi_and_fits_tiny_monitors",
    );
    expect(capability).toContain('"capture"');
    expect(capability).toContain("core:window:allow-set-position");
    expect(commandsWindows).toContain("pub(crate) async fn hide_quick_capture");
    expect(appRs).toContain("commands::windows::hide_quick_capture,");
    expect(windowCommands).toContain('invoke("hide_quick_capture")');
    expect(mainTsx).toContain('location.hash === "#capture"');
    expect(mainTsx).toContain("<QuickCapturePage />");
    expect(mainTsx).toContain('import "./quickCapture.css"');
    expect(capturePage).toContain("hideQuickCapture");
    expect(capturePage).toContain("consumeEscape(event)");
    expect(capturePage).toContain("buildQuickCaptureInput(draft)");
    expect(capturePage).toContain("TODO_TITLE_MAX");
    expect(capturePage).toContain("TODO_NOTES_MAX");
    expect(capturePage).toContain("<DateField");
    expect(capturePage).toContain("<PriorityPicker");
    expect(capturePage).not.toContain("parseQuickAdd");
    expect(captureHelper).not.toContain("parseQuickAdd");
    expect(captureCss).toContain("html.capture-window");
    expect(captureCss).toContain(".quick-capture-card");
  });

  it("偏好设置启动页提供全局快速捕获开关、快捷键输入与状态提示", () => {
    expect(startup).toContain('title="全局快速捕获"');
    expect(startup).toContain('aria-label="全局快速捕获"');
    expect(startup).toContain('aria-label="快速捕获快捷键"');
    expect(startup).toContain("commitQuickCapture(");
    expect(startup).toContain("quickCapture.error");
    expect(startup).toContain("已注册全局快捷键");
    expect(startup).toContain("保存快捷键");
    expect(desktop).toContain("service\n      .getQuickCaptureStatus()");
    expect(desktop).toContain("service.setQuickCaptureSettings(");
    expect(desktop).toContain("service.QUICK_CAPTURE_STATUS_EVENT");
    expect(app).toMatch(
      /startup=\{\{[\s\S]*?quickCapture,[\s\S]*?quickCaptureReady,[\s\S]*?commitQuickCapture,/,
    );
  });

  it("单实例与 --tray、未来 --mcp-stdio 参数互不干扰", () => {
    expect(cliRs).toContain("pub(crate) fn parse_launch_args");
    expect(cliRs).toContain("pub(crate) fn single_instance_action");
    expect(cliRs).toContain('if args.iter().any(|arg| arg == "--mcp-stdio")');
    expect(cliRs).toContain(
      "launch_flags_keep_tray_and_reserved_mcp_stdio_independent",
    );
    expect(cliRs).toContain(
      "single_instance_ignores_reserved_mcp_stdio_arguments",
    );
    expect(appRs).toContain("cli::single_instance_action(&args)");
    expect(cliRs).toContain('"--tray"');
  });

  it("冒烟测试覆盖动作路径、捕获窗销毁、快速捕获设置与字面量保存", () => {
    expect(smokeRs).toContain("smoke_reminder_and_capture");
    expect(smokeRs).toContain("complete_no_webview");
    expect(smokeRs).toContain("snooze_no_webview");
    expect(smokeRs).toContain("capture_created");
    expect(smokeRs).toContain("capture_released");
    expect(smokeRs).toContain("open_restored_main");
    expect(smoke).toContain("service.getQuickCaptureStatus()");
    expect(smoke).toContain("service.setQuickCaptureSettings(");
    expect(smoke).toContain("quickCaptureLiteralOk");
  });

  it("完整归档包含 snooze 与快速捕获设置", () => {
    expect(archiveRs).toContain('("reminder_snoozes", 1)');
    expect(archiveRs).toContain('("quick_capture", 1)');
    expect(archiveRs).toContain("reminder-snoozes.json");
    expect(archiveRs).toContain("quick-capture.json");
    expect(archiveRs).toContain("parse_reminder_snoozes_module");
    expect(archiveRs).toContain("parse_quick_capture_module");
    expect(commandsArchive).toContain("capture.reload_from_file()");
    expect(commandsArchive).toContain("reapply_quick_capture");
  });
});
