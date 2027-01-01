import { invoke } from "@tauri-apps/api/core";
import type { PrivacySettings } from "../types";
import { desktop } from "./runtime";

/** Foreground process basenames excluded from input and foreground sampling. */
export async function getPrivacySettings(): Promise<PrivacySettings> {
  if (!desktop) return { ignored_apps: [] };
  return invoke<PrivacySettings>("get_privacy_settings");
}

/**
 * Persist and apply the ignore list. The desktop core normalizes basenames,
 * deduplicates and validates before writing `privacy-settings.json`; a failed
 * save leaves the previous list and collector policy untouched.
 */
export async function setIgnoredApps(apps: string[]): Promise<PrivacySettings> {
  if (!desktop) return { ignored_apps: apps };
  return invoke<PrivacySettings>("set_ignored_apps", { apps });
}

/** Apps already present in local foreground usage history, for the picker. */
export async function listObservedApps(): Promise<string[]> {
  if (!desktop) return [];
  return invoke<string[]>("list_observed_apps");
}
