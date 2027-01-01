import { describe, expect, it } from "vitest";
import fs from "node:fs";
import { readModuleSources } from "./sourceFiles.mjs";
import { appSource } from "./appSource.mjs";

const read = (path) => fs.readFileSync(new URL(path, import.meta.url), "utf8");

const coreRs = read("../src/break_reminder.rs");
const desktopRs = read("../src-tauri/src/break_reminders.rs");
const commandsRs = read("../src-tauri/src/commands/break_reminders.rs");
const commandsMod = read("../src-tauri/src/commands/mod.rs");
const reminderActionsRs = read("../src-tauri/src/reminder_actions.rs");
const remindersRs = read("../src-tauri/src/reminders.rs");
const initRs = read("../src-tauri/src/init.rs");
const appRs = read("../src-tauri/src/app.rs");
const mainRs = read("../src-tauri/src/main.rs");
const smokeRs = read("../src-tauri/src/smoke.rs");
const archiveRs = read("../src/runtime/archive.rs");
const archiveTests = read("../src/runtime/archive/tests.rs");
const commandsArchive = read("../src-tauri/src/commands/archive.rs");
const listenerRs = read("../capture/src/listener/mod.rs");
const listenerCommon = read("../capture/src/listener/common.rs");
const runtimeRs = read("../src/runtime.rs");
const sessionsApi = read("../src/runtime/sessions_api.rs");
const service = readModuleSources(new URL("./service.ts", import.meta.url));
const desktop = read("./useDesktopSettings.ts");
const startup = read("./StartupSettings.tsx");
const panel = read("./BreakReminderSettings.tsx");
const mainTsx = read("./main.tsx");
const css = read("./breakReminder.css");
const smoke = read("./smokeTest.ts");
const app = appSource;

describe("休息提醒（活动加权 + 抑制栈 + 渐进提醒）接线", () => {
  it("核心状态机用假时钟覆盖活跃累计、空闲重置、稍后/跳过与抑制上限", () => {
    expect(coreRs).toContain("pub struct BreakReminderEngine");
    expect(coreRs).toContain("pub struct BreakReminderSettings");
    expect(coreRs).toContain("pub struct BreakReminderStatus");
    expect(coreRs).toContain("pub struct SuppressionStack");
    expect(coreRs).toContain("MAX_SUPPRESSION_SECONDS: i64 = 60 * 60");
    expect(coreRs).toContain("SUPPRESSION_WARNING_LEAD_SECONDS: i64 = 5 * 60");
    expect(coreRs).toContain(
      "pub const SNOOZE_MINUTES: [u32; 3] = [5, 10, 15]",
    );
    expect(coreRs).toContain("pub fn needs_suppression_probe");
    expect(coreRs).toContain("pub fn next_wake");
    expect(coreRs).toContain("pub fn active_meeting");
    expect(coreRs).toContain(
      "fn active_accumulation_fires_once_at_work_target",
    );
    expect(coreRs).toContain("fn idle_gap_resets_work_and_does_not_fire");
    expect(coreRs).toContain("fn snooze_defers_and_skip_resets_cycle");
    expect(coreRs).toContain("fn every_suppression_source_is_recognized");
    expect(coreRs).toContain(
      "fn suppression_warns_before_cap_then_expires_without_sticking",
    );
    expect(coreRs).toContain(
      "fn clearing_suppression_before_cap_resumes_without_warning",
    );
    expect(coreRs).toContain(
      "fn active_meeting_reads_occurrences_and_cross_midnight",
    );
    // Default off, explicit opt-in, no streak/score fields.
    expect(coreRs).toMatch(
      /impl Default for BreakReminderSettings \{[\s\S]*?enabled: false,/,
    );
    expect(coreRs).not.toContain("streak_days");
    expect(coreRs).not.toContain("productivity_score");
  });

  it("输入活跃信号按秒合并，并在暂停或忽略应用时不产生伪活跃", () => {
    expect(listenerRs).toContain("pub fn subscribe_activity");
    expect(listenerRs).toContain("note_activity_at");
    expect(listenerRs).toContain("last_activity_second");
    expect(listenerRs).toContain(
      "fn activity_watch_coalesces_same_second_and_bumps_on_new_activity",
    );
    expect(listenerCommon).toContain("feedback.note_activity()");
    expect(listenerCommon).toContain("!activity.has_changed().unwrap()");
    expect(runtimeRs).toContain("session_changes");
    expect(sessionsApi).toContain("pub fn subscribe_task_sessions");
    expect(sessionsApi).toContain("pub fn has_running_task_session");
  });

  it("桌面调度单循环按截止时刻与事件唤醒，不轮询也不创建 WebView", () => {
    expect(mainRs).toContain("mod break_reminders;");
    expect(commandsMod).toContain("pub(crate) mod break_reminders;");
    expect(desktopRs).toContain("rt.input_feedback.subscribe_activity()");
    expect(desktopRs).toContain("rt.change_receiver()");
    expect(desktopRs).toContain("rt.subscribe_task_sessions()");
    expect(desktopRs).toContain("meetings.subscribe()");
    expect(desktopRs).toContain("fn probe_fullscreen_or_dnd");
    expect(desktopRs).toContain("fn notification_state_flags");
    expect(desktopRs).toContain("fn build_observation");
    expect(desktopRs).toContain("needs_suppression_probe(now)");
    expect(desktopRs).toContain("active_meeting(meetings, now)");
    expect(desktopRs).toContain("tokio::select!");
    expect(desktopRs).not.toContain("tokio::time::interval");
    expect(desktopRs).not.toContain("WebviewWindowBuilder");
    expect(desktopRs).not.toContain("get_webview_window");
    expect(desktopRs).not.toContain("open_main");
    // Disabled mode waits only for a settings/action wake, without arming a
    // timer or waking for input/meetings/sessions.
    const disabledBranch = desktopRs.slice(
      desktopRs.indexOf("if !enabled {"),
      desktopRs.indexOf(
        "let now = now_secs();",
        desktopRs.indexOf("if !enabled {"),
      ),
    );
    expect(disabledBranch).toContain("wake_rx.changed().await");
    expect(disabledBranch).not.toContain("sleep_until");
    expect(disabledBranch).not.toContain("activity_rx.changed");
    expect(desktopRs).toContain("save_break_persisted");
    expect(desktopRs).toContain("std::fs::rename(&tmp, file)");
    expect(desktopRs).toContain("fn reload_from_file");
    expect(desktopRs).toContain(
      "fn notification_actions_drive_the_engine_without_a_window",
    );
    expect(desktopRs).toContain("不会锁定键鼠或强制全屏");
    expect(desktopRs).toContain(
      "fn shell_notification_states_map_to_suppression_reasons",
    );
  });

  it("通知动作复用 X1 动作类型，提供现在休息/稍后/跳过且不打开窗口", () => {
    expect(reminderActionsRs).toContain(
      'ACTION_TYPE_BREAK: &str = "flowdesk-break-reminder"',
    );
    expect(reminderActionsRs).toContain('ACTION_BREAK_NOW: &str = "break_now"');
    for (const id of [
      "break_snooze_5m",
      "break_snooze_10m",
      "break_snooze_15m",
      "break_skip",
    ]) {
      expect(reminderActionsRs).toContain(id);
    }
    for (const label of [
      "现在休息",
      "稍后 5 分钟",
      "稍后 10 分钟",
      "稍后 15 分钟",
      "本次跳过",
    ]) {
      expect(reminderActionsRs).toContain(label);
    }
    expect(reminderActionsRs).toContain("pub(crate) fn is_break_action");
    expect(reminderActionsRs).toContain(
      "ActionType::builder(ACTION_TYPE_BREAK)",
    );
    expect(remindersRs).toContain(
      "reminder_actions::is_break_action(&event.action_id)",
    );
    expect(remindersRs).toContain(
      "crate::break_reminders::handle_notification_action(",
    );
    expect(desktopRs).toContain("pub(crate) fn handle_notification_action");
    expect(desktopRs).toContain("reminder_actions::ACTION_TYPE_BREAK");
    expect(initRs).toContain("crate::break_reminders::install(");
    expect(initRs.indexOf("crate::break_reminders::install(")).toBeLessThan(
      initRs.indexOf("reminders::install("),
    );
  });

  it("IPC 命令、service、设置 hook 与启动页全部接线", () => {
    expect(commandsRs).toContain("pub(crate) fn get_break_reminder_settings(");
    expect(commandsRs).toContain("pub(crate) fn set_break_reminder_settings(");
    expect(commandsRs).toContain("pub(crate) fn get_break_reminder_status(");
    expect(commandsRs).toContain("pub(crate) fn start_break_rest(");
    expect(commandsRs).toContain("pub(crate) fn end_break_rest(");
    expect(commandsRs).toContain("pub(crate) fn snooze_break_reminder(");
    expect(commandsRs).toContain("pub(crate) fn skip_break_reminder(");
    for (const command of [
      "commands::break_reminders::get_break_reminder_settings,",
      "commands::break_reminders::set_break_reminder_settings,",
      "commands::break_reminders::get_break_reminder_status,",
      "commands::break_reminders::start_break_rest,",
      "commands::break_reminders::end_break_rest,",
      "commands::break_reminders::snooze_break_reminder,",
      "commands::break_reminders::skip_break_reminder,",
    ]) {
      expect(appRs).toContain(command);
    }
    expect(service).toContain(
      'invoke<BreakReminderSettings>("get_break_reminder_settings")',
    );
    expect(service).toContain(
      'invoke<BreakReminderSettings>("set_break_reminder_settings", {',
    );
    expect(service).toContain("workMinutes: settings.workMinutes");
    expect(service).toContain("suppressDuringTaskSession");
    expect(service).toContain(
      'invoke<BreakReminderStatus>("get_break_reminder_status")',
    );
    expect(service).toContain(
      'invoke<BreakReminderStatus>("start_break_rest")',
    );
    expect(service).toContain('invoke<BreakReminderStatus>("end_break_rest")');
    expect(service).toContain(
      'invoke<BreakReminderStatus>("snooze_break_reminder", { minutes })',
    );
    expect(service).toContain(
      'invoke<BreakReminderStatus>("skip_break_reminder")',
    );
    expect(service).toContain("BREAK_REMINDER_STATUS_EVENT");
    expect(service).toContain("DEFAULT_BREAK_REMINDER_SETTINGS");
    expect(desktop).toContain("service\n      .getBreakReminderSettings()");
    expect(desktop).toContain("service.setBreakReminderSettings(next)");
    expect(desktop).toContain("service.BREAK_REMINDER_STATUS_EVENT");
    expect(desktop).toContain("service.startBreakRest()");
    expect(desktop).toContain("service.snoozeBreakReminder(minutes)");
    expect(desktop).toContain("service.skipBreakReminder()");
    expect(startup).toContain("BreakReminderSettings");
    expect(startup).toContain("settings={breakReminder}");
    expect(panel).toContain('title="休息提醒"');
    expect(panel).toContain('aria-label="启用休息提醒"');
    expect(panel).toContain("默认关闭");
    expect(panel).toContain("50 分钟工作 / 5 分钟微休息");
    expect(panel).toContain("保存自定义时长");
    expect(panel).toContain("今日休息");
    expect(panel).toContain("本次跳过");
    expect(panel).not.toContain("setInterval");
    expect(mainTsx).toContain('import "./breakReminder.css"');
    expect(css).toContain(".break-reminder-custom");
    expect(app).toMatch(
      /startup=\{\{[\s\S]*?quickCapture,[\s\S]*?quickCaptureReady,[\s\S]*?commitQuickCapture,[\s\S]*?breakReminder,[\s\S]*?breakReminderStatus,[\s\S]*?breakReminderReady,[\s\S]*?commitBreakReminder,/,
    );
  });

  it("完整归档包含 break-reminders.json，恢复后重载内存状态", () => {
    expect(archiveRs).toContain('("break_reminders", 1)');
    expect(archiveRs).toContain("break-reminders.json");
    expect(archiveRs).toContain(
      '"break_reminders" => parse_break_reminders_module',
    );
    expect(archiveRs).toContain("fn parse_break_reminders_module");
    expect(archiveRs).toContain("BreakReminderPersisted");
    expect(archiveTests).toContain("break-reminders.json");
    expect(archiveTests).toContain("已开启 · 45 分钟工作 / 10 分钟休息");
    expect(commandsArchive).toContain("BreakReminderState");
    expect(commandsArchive).toContain("break_reminders.reload_from_file");
  });

  it("冒烟测试覆盖休息提醒设置往返、开始/结束休息与无 WebView 动作", () => {
    expect(smoke).toContain("service.getBreakReminderSettings()");
    expect(smoke).toContain("service.setBreakReminderSettings(");
    expect(smoke).toContain("service.startBreakRest()");
    expect(smoke).toContain("service.endBreakRest()");
    expect(smoke).toContain("breakInvalidRejected");
    expect(smoke).toContain("breakOk");
    expect(smoke).toContain("breakReminder: {");
    expect(smokeRs).toContain("ACTION_BREAK_NOW");
    expect(smokeRs).toContain(
      "handle_notification_action(app, ACTION_BREAK_NOW)",
    );
    expect(smokeRs).toContain("break_no_webview");
    expect(smokeRs).toContain("break_action_ok");
  });
});
