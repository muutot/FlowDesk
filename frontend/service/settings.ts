import { invoke } from "@tauri-apps/api/core";
import { desktop } from "./runtime";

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
