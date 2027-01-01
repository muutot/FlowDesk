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
