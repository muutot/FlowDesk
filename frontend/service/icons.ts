import { invoke } from "@tauri-apps/api/core";
import { desktop } from "./runtime";
import {
  IconCache,
  MAX_ICON_CACHE_ENTRIES,
  mergeIconState,
} from "../iconCache";

/// Display icons for foreground apps (exe name -> PNG data URL). Running apps
/// resolve fresh from their process; apps that are merely closed come back
/// from the persistent icons/ disk cache; never-seen apps come back absent.
export async function getAppIcons(
  apps: string[],
): Promise<Record<string, string>> {
  if (!desktop || apps.length === 0) return {};
  return invoke<Record<string, string>>("get_app_icons", { apps });
}

/**
 * Merge freshly resolved icons into an icon cache state. A `""` value marks a
 * request that came back empty (the app was never seen, not even on disk); it
 * is retried on the next report refresh instead of being treated as
 * permanent — an app launched later (e.g. Qoder) then picks up its icon
 * without a restart. Shared by the report and foreground effects — both feed
 * the same one cache.
 */
// Dedupe StrictMode's double-invocation of effects and share one cache across
// every caller (report + foreground effects feed the same icon state).
const iconRequestsInFlight = new Set<string>();
// Mirror of the React icon state so `missing` can be computed OUTSIDE a state
// updater: side effects inside updaters are unsafe under Concurrent React
// (a discarded updater would still fire its IPC request).
const iconCache = new IconCache();
let iconCacheGeneration = 0;
let iconRequestOffset = 0;

export function clearAppIconMemoryCache(): void {
  iconCache.clear();
  iconRequestsInFlight.clear();
  iconCacheGeneration++;
  iconRequestOffset = 0;
}

export function ingestAppIcons(
  setIcons: (
    updater: (prev: Record<string, string>) => Record<string, string>,
  ) => void,
  names: string[],
) {
  // Falsy (`""` placeholder or absent) = still needs resolving; a real data
  // URL is truthy and is never re-requested.
  const missing: string[] = [];
  const updates: Record<string, string> = {};
  const available = MAX_ICON_CACHE_ENTRIES - iconRequestsInFlight.size;
  const uniqueNames = [...new Set(names)];
  const offset =
    uniqueNames.length > MAX_ICON_CACHE_ENTRIES
      ? iconRequestOffset % uniqueNames.length
      : 0;
  for (let i = 0; i < uniqueNames.length; i++) {
    const app = uniqueNames[(offset + i) % uniqueNames.length];
    if (!app) continue;
    const cached = iconCache.get(app);
    if (cached) updates[app] = cached;
    else if (!iconRequestsInFlight.has(app) && missing.length < available)
      missing.push(app);
  }
  if (uniqueNames.length > MAX_ICON_CACHE_ENTRIES && missing.length > 0)
    iconRequestOffset = (offset + missing.length) % uniqueNames.length;
  if (missing.length === 0 && Object.keys(updates).length === 0) return;
  for (const app of missing) {
    iconRequestsInFlight.add(app);
    updates[app] = "";
  }
  // Pure updater: marks placeholders only, no side effects.
  setIcons((prev) => mergeIconState(prev, updates, names));
  if (missing.length === 0) return;
  const generation = iconCacheGeneration;
  // One batched IPC for all newly unresolved apps.
  getAppIcons(missing)
    .then((icons) => {
      if (generation !== iconCacheGeneration) return;
      const resolved: Record<string, string> = {};
      for (const app of missing) {
        const url = icons[app] ?? icons[app.toLowerCase()];
        if (!url) continue;
        iconCache.set(app, url);
        resolved[app] = url;
      }
      // Apply even when the caller that started the IPC was cancelled: a
      // newer ingest skips in-flight names, so skipping here would leave its
      // placeholders empty until a later report; the App-level icon state is
      // shared and a resolved icon is valid for every caller.
      if (Object.keys(resolved).length > 0)
        setIcons((cur) => mergeIconState(cur, resolved, names));
    })
    .catch(() => {
      // Keep placeholders so a later report can retry; never leave an
      // unhandled rejection from a failed IPC call.
    })
    .finally(() => {
      if (generation === iconCacheGeneration)
        for (const app of missing) iconRequestsInFlight.delete(app);
    });
}
