import { invoke } from "@tauri-apps/api/core";
import type { AppConfig, ConfigSnapshot } from "../config";
import { desktop } from "./runtime";

export type TraySettings = {
  single_click_overview: boolean;
  double_click_main: boolean;
};
const DEFAULT_TRAY_SETTINGS: TraySettings = {
  single_click_overview: true,
  double_click_main: false,
};
export async function getTraySettings(): Promise<TraySettings> {
  if (!desktop) return { ...DEFAULT_TRAY_SETTINGS };
  return invoke<TraySettings>("get_tray_settings");
}
export async function setTraySettings(
  singleClickOverview: boolean,
  doubleClickMain: boolean,
): Promise<TraySettings> {
  if (!desktop) {
    return {
      single_click_overview: singleClickOverview,
      double_click_main: doubleClickMain,
    };
  }
  return invoke<TraySettings>("set_tray_settings", {
    singleClickOverview,
    doubleClickMain,
  });
}
export type ReminderSettings = { enabled: boolean; lead_minutes: number };
export async function getReminderSettings(): Promise<ReminderSettings> {
  if (!desktop) return { enabled: false, lead_minutes: 15 };
  return invoke<ReminderSettings>("get_reminder_settings");
}
export async function setReminderSettings(
  enabled: boolean,
  leadMinutes: number,
): Promise<ReminderSettings> {
  return invoke<ReminderSettings>("set_reminder_settings", {
    enabled,
    leadMinutes,
  });
}
export type QuickCaptureStatus = {
  enabled: boolean;
  shortcut: string;
  registered: boolean;
  error: string | null;
};
export const DEFAULT_QUICK_CAPTURE_SETTINGS = {
  enabled: true,
  shortcut: "Ctrl+Shift+A",
};
export const QUICK_CAPTURE_STATUS_EVENT = "quick-capture-status";
export async function getQuickCaptureStatus(): Promise<QuickCaptureStatus> {
  if (!desktop)
    return {
      ...DEFAULT_QUICK_CAPTURE_SETTINGS,
      registered: false,
      error: null,
    };
  return invoke<QuickCaptureStatus>("get_quick_capture_status");
}
export async function setQuickCaptureSettings(
  enabled: boolean,
  shortcut: string,
): Promise<QuickCaptureStatus> {
  if (!desktop) return { enabled, shortcut, registered: false, error: null };
  return invoke<QuickCaptureStatus>("set_quick_capture_settings", {
    enabled,
    shortcut,
  });
}
export async function getAutostart(): Promise<boolean> {
  if (!desktop) return false;
  return invoke<boolean>("get_autostart");
}
export async function setAutostart(enabled: boolean): Promise<boolean> {
  if (!desktop) return false;
  return invoke<boolean>("set_autostart", { enabled });
}
export type OnboardingStatus = { completed: boolean };
export async function getOnboardingStatus(): Promise<OnboardingStatus> {
  if (!desktop) return { completed: true };
  return invoke<OnboardingStatus>("get_onboarding_status");
}
export async function takePendingOnboarding(): Promise<boolean> {
  if (!desktop) return false;
  return invoke<boolean>("take_pending_onboarding");
}
export async function completeOnboarding(): Promise<OnboardingStatus> {
  if (!desktop) return { completed: true };
  return invoke<OnboardingStatus>("complete_onboarding");
}

export type BreakReminderSettings = {
  enabled: boolean;
  workMinutes: number;
  breakMinutes: number;
  idleResetSeconds: number;
  suppressDuringTaskSession: boolean;
};
export type BreakReminderStatus = BreakReminderSettings & {
  workActiveSeconds: number;
  workTargetSeconds: number;
  workRemainingSeconds: number;
  resting: boolean;
  restStartedAt: number | null;
  restEndsAt: number | null;
  restRemainingSeconds: number;
  reminderShown: boolean;
  snoozeUntil: number | null;
  suppressedReasons: string[];
  pendingSuppressionSince: number | null;
  suppressionWarningAt: number | null;
  suppressionCapAt: number | null;
  todayBreaks: number;
  todayDate: string;
  nextWakeAt: number | null;
};
export const DEFAULT_BREAK_REMINDER_SETTINGS: BreakReminderSettings = {
  enabled: false,
  workMinutes: 50,
  breakMinutes: 5,
  idleResetSeconds: 300,
  suppressDuringTaskSession: false,
};
export const BREAK_REMINDER_STATUS_EVENT = "break-reminder-status";
export function defaultBreakReminderStatus(
  settings: BreakReminderSettings = DEFAULT_BREAK_REMINDER_SETTINGS,
): BreakReminderStatus {
  const target = settings.workMinutes * 60;
  return {
    ...settings,
    workActiveSeconds: 0,
    workTargetSeconds: target,
    workRemainingSeconds: target,
    resting: false,
    restStartedAt: null,
    restEndsAt: null,
    restRemainingSeconds: 0,
    reminderShown: false,
    snoozeUntil: null,
    suppressedReasons: [],
    pendingSuppressionSince: null,
    suppressionWarningAt: null,
    suppressionCapAt: null,
    todayBreaks: 0,
    todayDate: "",
    nextWakeAt: null,
  };
}
export async function getBreakReminderSettings(): Promise<BreakReminderSettings> {
  if (!desktop) return { ...DEFAULT_BREAK_REMINDER_SETTINGS };
  return invoke<BreakReminderSettings>("get_break_reminder_settings");
}
export async function setBreakReminderSettings(
  settings: BreakReminderSettings,
): Promise<BreakReminderSettings> {
  if (!desktop) return { ...settings };
  return invoke<BreakReminderSettings>("set_break_reminder_settings", {
    enabled: settings.enabled,
    workMinutes: settings.workMinutes,
    breakMinutes: settings.breakMinutes,
    idleResetSeconds: settings.idleResetSeconds,
    suppressDuringTaskSession: settings.suppressDuringTaskSession,
  });
}
export async function getBreakReminderStatus(): Promise<BreakReminderStatus> {
  if (!desktop) return defaultBreakReminderStatus();
  return invoke<BreakReminderStatus>("get_break_reminder_status");
}
export async function startBreakRest(): Promise<BreakReminderStatus> {
  if (!desktop) return defaultBreakReminderStatus();
  return invoke<BreakReminderStatus>("start_break_rest");
}
export async function endBreakRest(): Promise<BreakReminderStatus> {
  if (!desktop) return defaultBreakReminderStatus();
  return invoke<BreakReminderStatus>("end_break_rest");
}
export async function snoozeBreakReminder(
  minutes: number,
): Promise<BreakReminderStatus> {
  if (!desktop) return defaultBreakReminderStatus();
  return invoke<BreakReminderStatus>("snooze_break_reminder", { minutes });
}
export async function skipBreakReminder(): Promise<BreakReminderStatus> {
  if (!desktop) return defaultBreakReminderStatus();
  return invoke<BreakReminderStatus>("skip_break_reminder");
}

export type PanelPlacement = { remember: boolean; hasSaved: boolean };
export async function getPanelPlacement(): Promise<PanelPlacement> {
  if (!desktop) return { remember: true, hasSaved: false };
  return invoke<PanelPlacement>("get_panel_placement");
}
export async function setPanelRemember(enabled: boolean): Promise<void> {
  if (!desktop) return;
  return invoke("set_panel_remember", { enabled });
}
export async function resetPanelPlacement(): Promise<void> {
  if (!desktop) return;
  return invoke("reset_panel_placement");
}
/** Raw `config.json` for the Preferences editor; `null` in browser preview. */
export async function getConfig(): Promise<ConfigSnapshot | null> {
  if (!desktop) return null;
  return invoke<ConfigSnapshot>("get_config");
}
export async function saveConfig(config: AppConfig): Promise<AppConfig> {
  if (!desktop) throw new Error("请在 FlowDesk 桌面端保存 config.json");
  return invoke<AppConfig>("save_config", { config });
}
