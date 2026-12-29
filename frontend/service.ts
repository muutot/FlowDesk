import { invoke, isTauri } from "@tauri-apps/api/core";
import type {
  ForegroundReport,
  MeetingInput,
  MeetingItem,
  MeetingOccurrenceData,
  MeetingOccurrenceInput,
  MeetingRepeat,
  NetworkReport,
  NetworkSelection,
  Report,
  Status,
  StoreHealth,
  TodoDoneResult,
  TodoInput,
  TodoItem,
  TodoPatch,
  TodoSummary,
} from "./types";
import { demoReport, dateKey, reportCSV } from "./lib";
import { demoNetworkReport } from "./networkDemo";
import {
  MEETING_COUNT_MAX,
  MEETING_FULL_ERROR,
  MEETING_OCCURRENCE_RECORDS_ERROR,
  MEETING_OCCURRENCE_RECORDS_MAX,
  firstOccurrenceDate,
  isMeetingOccurrenceDate,
  validateMeetingInput,
  validateMeetingOccurrence,
} from "./meetings";
import {
  compareTodoBySavedOrder,
  formatTodosMarkdown,
  reparentTodoError,
  todoStats,
  validateDueDate,
  validateDueTime,
  validateTodoDuration,
  validateTodoNotes,
  validateTodoProgress,
  validateTodoRepeat,
  validateTodoTitle,
  validateTags,
} from "./todos";
import { previewTodoImportText } from "./todoImport";
import type { TodoImportPreview } from "./todoImport";
export type { TodoImportPreview } from "./todoImport";
import { IconCache, MAX_ICON_CACHE_ENTRIES, mergeIconState } from "./iconCache";
import type { MyDayState } from "./myDay";
import type { TodoSavedFilter } from "./savedFilters";
export const desktop = isTauri();
const demoParam = () =>
  typeof location !== "undefined" &&
  new URLSearchParams(location.search).get("demo") === "1";
export const initialDemo = !desktop && demoParam();
let paused = false;
export async function getReport(
  start: string,
  end: string,
  demo: boolean,
): Promise<Report> {
  if (demo) return demoReport(start, end);
  if (!desktop)
    throw new Error("请在 Tauri 桌面端连接真实采集数据，或打开演示预览。");
  return invoke("get_report", { start, end });
}
/** Deterministic pseudo-random from a string seed (demo data only). */
function fgSeedRandom(seed: string): () => number {
  let h = 2166136261;
  for (let i = 0; i < seed.length; i++) {
    h ^= seed.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return () => {
    h = Math.imul(h ^ (h >>> 15), 2246822507);
    h = Math.imul(h ^ (h >>> 13), 3266489909);
    return ((h ^= h >>> 16) >>> 0) / 4294967296;
  };
}

/// Synthetic foreground data for the demo preview (browser has no sampler):
/// a plausible workday shape — IDE after breakfast, meetings midday, browser
/// throughout, some game at night. Same seed for a date always yields the
/// same shape, so switching ranges stays stable.
function demoForeground(start: string, end: string): ForegroundReport {
  const dayMs = (d: string) => new Date(d + "T12:00:00").getTime();
  const shiftDate = (d: string, days: number) =>
    dateKey(new Date(dayMs(d) + days * 86400000));
  const weekdayOf = (d: string) => new Date(d + "T12:00:00").getDay();
  const PROFILE = [
    { app: "Code.exe", category: "code", weight: 0.34 },
    { app: "chrome.exe", category: "browse", weight: 0.26 },
    { app: "WINWORD.EXE", category: "office", weight: 0.14 },
    { app: "Telegram.exe", category: "talk", weight: 0.1 },
    { app: "steam.exe", category: "game", weight: 0.1 },
    { app: "explorer.exe", category: "other", weight: 0.06 },
  ];
  const HOUR_MIX: Record<number, string[]> = {
    9: ["Code.exe", "chrome.exe"],
    10: ["Code.exe", "chrome.exe"],
    11: ["Code.exe", "Telegram.exe"],
    14: ["WINWORD.EXE", "chrome.exe"],
    15: ["Code.exe", "chrome.exe"],
    16: ["Code.exe", "Telegram.exe"],
    20: ["steam.exe", "chrome.exe"],
    21: ["steam.exe", "chrome.exe"],
  };
  const byDate: ForegroundReport["by_date"] = [];
  const perApp = new Map<string, number>();
  const hourCats = Array.from({ length: 24 }, () => new Map<string, number>());
  for (let d = start; d <= end; d = shiftDate(d, 1)) {
    const wd = weekdayOf(d);
    const isWeekend = wd === 0 || wd === 6;
    const dayRand = fgSeedRandom("fg-day-" + d);
    const cats = new Map<string, number>();
    for (const [hourStr, apps] of Object.entries(HOUR_MIX)) {
      const hour = Number(hourStr);
      const slot = Math.round(
        ((isWeekend ? 0.4 : 1) * (0.6 + dayRand() * 0.8) * 3600) / 2,
      );
      for (const app of apps) {
        const profile = PROFILE.find((pr) => pr.app === app)!;
        const secs = Math.round(
          slot * profile.weight * 2 * (0.7 + dayRand() * 0.6),
        );
        if (secs <= 0) continue;
        cats.set(profile.category, (cats.get(profile.category) ?? 0) + secs);
        perApp.set(app, (perApp.get(app) ?? 0) + secs);
        const hourMap = hourCats[hour];
        hourMap.set(
          profile.category,
          (hourMap.get(profile.category) ?? 0) + secs,
        );
      }
    }
    byDate.push({
      date: d,
      categories: [...cats].map(([category, seconds]) => ({
        category,
        seconds,
      })),
    });
  }
  const total = [...perApp.values()].reduce((s, v) => s + v, 0);
  const categories = new Map<string, number>();
  for (const day of byDate) {
    for (const c of day.categories) {
      categories.set(c.category, (categories.get(c.category) ?? 0) + c.seconds);
    }
  }
  const apps = [...perApp]
    .map(([app, seconds]) => ({
      app,
      seconds,
      category: PROFILE.find((pr) => pr.app === app)?.category ?? "other",
    }))
    .sort((a, b) => b.seconds - a.seconds);
  const byHour = hourCats.map((cats, hour) => ({
    hour,
    categories: [...cats].map(([category, seconds]) => ({
      category,
      seconds,
    })),
  }));
  return {
    start,
    end,
    total_seconds: total,
    apps,
    categories: [...categories]
      .map(([category, seconds]) => ({ category, seconds }))
      .sort((a, b) => b.seconds - a.seconds),
    by_date: byDate,
    by_hour: byHour,
    categories_meta: DEMO_CATEGORIES,
    assignments: [
      { app: "Code.exe", category: "code" },
      { app: "chrome.exe", category: "browse" },
      { app: "steam.exe", category: "game" },
    ],
  };
}

/// Foreground app usage time. Only the desktop collector records this (it
/// needs a 5s sampler + GetLastInputInfo); demo/browser previews get synthetic
/// data shaped like a plausible workday so the charts are not empty.
export async function getForegroundTime(
  start: string,
  end: string,
  demo: boolean,
): Promise<ForegroundReport> {
  if (demo) return demoForeground(start, end);
  if (!desktop)
    return {
      start,
      end,
      total_seconds: 0,
      apps: [],
      categories: [],
      by_date: [],
      by_hour: [],
    };
  return invoke("get_foreground_time", { start, end });
}

// ---- Aggregate daily network traffic (upload/download bytes) ---------------
let demoNetworkSelection: NetworkSelection = { mode: "auto", adapter: null };

export async function getNetworkReport(
  start: string,
  end: string,
  demo: boolean,
): Promise<NetworkReport> {
  if (demo) return demoNetworkReport(start, end, demoNetworkSelection);
  if (!desktop)
    throw new Error("请在 Tauri 桌面端连接真实采集数据，或打开演示预览。");
  return invoke("get_network_report", { start, end });
}

/** Persist the adapter selection (`auto`, `all`, or `specific` + GUID). */
export async function setNetworkSelection(
  mode: NetworkSelection["mode"],
  adapter: string | null,
): Promise<NetworkSelection> {
  if (!desktop) {
    demoNetworkSelection = {
      mode,
      adapter: mode === "specific" ? adapter : null,
    };
    return demoNetworkSelection;
  }
  return invoke("set_network_selection", { mode, adapter });
}

/** Enable/disable the `network-live` event stream for the calling window. */
export async function setNetworkLive(enabled: boolean): Promise<void> {
  if (desktop) await invoke("set_network_live", { enabled });
}

// ---- User-defined foreground app categories --------------------------------
export type CategoryDef = {
  id: string;
  name: string;
  color: string;
  sort_order?: number;
  builtin?: boolean;
};
export type AppAssignment = { app: string; category: string };

const DEMO_CATEGORIES: CategoryDef[] = [
  { id: "code", name: "开发", color: "#a78bfa", builtin: true },
  { id: "browse", name: "浏览", color: "#60a5fa", builtin: true },
  { id: "office", name: "办公", color: "#fbbf24", builtin: true },
  { id: "talk", name: "沟通", color: "#34d399", builtin: true },
  { id: "design", name: "设计", color: "#fb7185", builtin: true },
  { id: "video", name: "影音", color: "#c084fc", builtin: true },
  { id: "game", name: "游戏", color: "#f472b6", builtin: true },
  { id: "other", name: "其它", color: "#94a3b8", builtin: true },
];
export async function listCategories(): Promise<CategoryDef[]> {
  if (!desktop) return DEMO_CATEGORIES;
  return invoke("list_categories");
}
export async function createCategory(input: {
  id: string;
  name: string;
  color: string;
}): Promise<CategoryDef> {
  if (!desktop) return { ...input, sort_order: 0 };
  return invoke("create_category", { input });
}
export async function updateCategory(
  id: string,
  patch: { name?: string; color?: string },
): Promise<void> {
  if (desktop) await invoke("update_category", { id, patch });
}
export async function deleteCategory(id: string): Promise<void> {
  if (desktop) await invoke("delete_category", { id });
}
export async function assignAppCategory(
  app: string,
  category: string,
): Promise<void> {
  if (desktop) await invoke("assign_app_category", { app, category });
}
export async function unassignApp(app: string): Promise<void> {
  if (desktop) await invoke("unassign_app", { app });
}
/** Redirect a renamed app to another identity, including all stored usage. */
export async function mergeApp(from: string, to: string): Promise<void> {
  if (desktop) await invoke("merge_app", { from, to });
}
export async function listUnclassifiedApps(): Promise<string[]> {
  if (!desktop) return [];
  return invoke("list_unclassified_apps");
}

export async function getStatus(demo: boolean): Promise<Status> {
  if (demo) {
    return {
      paused,
      backend: "演示数据",
      listener: "未连接采集器",
      data_dir: "演示模式 · 不访问本地统计数据库",
      last_saved: null,
      save_error: null,
      save_interval_secs: 60,
    };
  }
  if (!desktop) throw new Error("桌面采集器未连接");
  return invoke("get_status");
}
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
  isCancelled: () => boolean,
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
      if (!isCancelled() && Object.keys(resolved).length > 0)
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
export async function pause(value: boolean, demo: boolean) {
  if (demo) {
    paused = value;
    return getStatus(true);
  }
  return invoke<Status>("set_paused", { paused: value });
}
function download(text: string, name: string, type: string) {
  const url = URL.createObjectURL(new Blob([text], { type }));
  const link = document.createElement("a");
  link.href = url;
  link.download = name;
  link.click();
  URL.revokeObjectURL(url);
}
export async function exportFile(
  report: Report,
  demo: boolean,
  format: "json" | "csv",
) {
  if (format === "json" && !desktop && !demo)
    throw new Error(
      "JSON 备份仅在桌面端或演示预览中可用；普通浏览器预览请导出 CSV。",
    );
  const name = "input-" + report.start + "_" + report.end + "." + format;
  const text =
    format === "csv"
      ? reportCSV(report)
      : demo
        ? JSON.stringify({ schema: "flowdesk-preview/v1", report }, null, 2)
        : await invoke<string>("export_data");
  if (!desktop) {
    download(
      text,
      name,
      format === "csv" ? "text/csv;charset=utf-8" : "application/json",
    );
    return true;
  }
  const { save } = await import("@tauri-apps/plugin-dialog");
  const { writeTextFile } = await import("@tauri-apps/plugin-fs");
  const file = await save({
    defaultPath: name,
    filters: [
      {
        name: format === "csv" ? "CSV 统计报表" : "JSON 键鼠统计备份",
        extensions: [format],
      },
    ],
  });
  if (!file) return false;
  await writeTextFile(file, text);
  return true;
}
export async function selectImport(): Promise<string | null> {
  const { open } = await import("@tauri-apps/plugin-dialog");
  const file = await open({
    multiple: false,
    filters: [{ name: "FlowDesk JSON 备份", extensions: ["json"] }],
  });
  if (!file) return null;
  const { readTextFile } = await import("@tauri-apps/plugin-fs");
  return readTextFile(file);
}
/** Export todos as Markdown: one item per line, completion time only, with
 *  children/progress nested. An optional date range filters by activity. */
export async function exportTodosMarkdown(
  range: {
    start: string;
    end: string;
  } | null,
): Promise<boolean> {
  const name =
    "flowdesk-todos-" +
    (range
      ? `${range.start}-${range.end}`
      : new Date().toISOString().slice(0, 10)) +
    ".md";
  const text = formatTodosMarkdown(await listAllTodos(), range);
  if (!desktop) {
    download(text, name, "text/markdown");
    return true;
  }
  const { save } = await import("@tauri-apps/plugin-dialog");
  const { writeTextFile } = await import("@tauri-apps/plugin-fs");
  const file = await save({
    defaultPath: name,
    filters: [{ name: "待办清单 Markdown", extensions: ["md"] }],
  });
  if (!file) return false;
  await writeTextFile(file, text);
  return true;
}

/** Export the whole todo list to a user-chosen JSON file (desktop) or a
 * browser download. The text uses the same v9 file format as todos.json. */
export async function exportTodosFile(): Promise<boolean> {
  const name =
    "flowdesk-todos-" + new Date().toISOString().slice(0, 10) + ".json";
  const text = desktop
    ? await invoke<string>("export_todos")
    : JSON.stringify({ version: 9, items: await listAllTodos() }, null, 2);
  if (!desktop) {
    download(text, name, "application/json");
    return true;
  }
  const { save } = await import("@tauri-apps/plugin-dialog");
  const { writeTextFile } = await import("@tauri-apps/plugin-fs");
  const file = await save({
    defaultPath: name,
    filters: [{ name: "待办清单 JSON", extensions: ["json"] }],
  });
  if (!file) return false;
  await writeTextFile(file, text);
  return true;
}

/**
 * Pick a todo JSON without changing anything. Desktop previews through the
 * backend (which applies the same validation as import); the browser demo only
 * counts rows locally and never calls Tauri. `null` means the user cancelled.
 */
export async function readTodosImport(): Promise<{
  text: string;
  preview: TodoImportPreview;
} | null> {
  let text: string | null;
  if (desktop) {
    const { open } = await import("@tauri-apps/plugin-dialog");
    const file = await open({
      multiple: false,
      filters: [{ name: "待办清单 JSON", extensions: ["json"] }],
    });
    if (!file) return null;
    const { readTextFile } = await import("@tauri-apps/plugin-fs");
    text = await readTextFile(file);
  } else {
    text = await new Promise<string | null>((resolve) => {
      const input = document.createElement("input");
      input.type = "file";
      input.accept = "application/json,.json";
      input.onchange = () => {
        const f = input.files?.[0];
        if (!f) return resolve(null);
        const reader = new FileReader();
        reader.onload = () => resolve(String(reader.result ?? ""));
        reader.onerror = () => resolve(null);
        reader.readAsText(f);
      };
      input.click();
    });
  }
  if (text === null) return null;
  const preview = desktop
    ? await invoke<TodoImportPreview>("preview_todo_import", { text })
    : previewTodoImportText(text);
  return { text, preview };
}

/** Replace the whole todo list after an explicit confirmation. The backend
 *  takes a recoverable snapshot of the previous list first; browser demo only
 *  swaps the local fixture and persists nothing. */
export async function commitTodosImport(text: string): Promise<number> {
  if (todosDemoNow()) {
    const parsed = JSON.parse(text);
    const items = Array.isArray(parsed?.items) ? parsed.items : [];
    demoItems = items;
    return items.length;
  }
  return invoke<number>("import_todos", { text });
}

/** Restore the snapshot taken before the last todo import. Desktop only: the
 *  browser demo has no on-disk list to recover. */
export async function restoreTodosSnapshot(): Promise<number> {
  if (!desktop) throw new Error("演示模式不访问本地待办数据");
  return invoke<number>("restore_todos_snapshot");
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
/** Opt-in browser fixtures: ?demo=1 (the full demo mode), the older
 *  ?todos-demo=1 switch, or the todos-demo localStorage flag. Desktop is
 *  untouched. */
const searchFlag = (name: string) =>
  typeof location !== "undefined" &&
  new URLSearchParams(location.search).get(name) === "1";
const todosDemoNow = () =>
  !desktop &&
  (searchFlag("demo") ||
    searchFlag("todos-demo") ||
    (typeof window !== "undefined" &&
      window.localStorage.getItem("todos-demo") === "1"));
// Debug/inspection hook: set window.__TODO_FIXTURE__ before the app loads to
// supply exact items for visual verification. Never read in desktop mode.
declare global {
  interface Window {
    __TODO_FIXTURE__?: TodoItem[];
  }
}
// Live binding so the app's demo toggle can switch the todo/meeting fixture
// gate without a page reload. Every service call re-reads the URL itself.
export let todosDemo = todosDemoNow();
export function syncTodosDemoMode(): boolean {
  todosDemo = todosDemoNow();
  return todosDemo;
}

let demoItems: TodoItem[] | null = null;

/** Local wall-clock RFC 3339 timestamp (with numeric offset), matching the
 *  timestamps written by the Rust stores. */
function localStamp(date: Date = new Date()): string {
  const offset = -date.getTimezoneOffset();
  const sign = offset >= 0 ? "+" : "-";
  const abs = Math.abs(offset);
  const pad2 = (value: number) => String(value).padStart(2, "0");
  return `${String(date.getFullYear()).padStart(4, "0")}-${pad2(
    date.getMonth() + 1,
  )}-${pad2(date.getDate())}T${pad2(date.getHours())}:${pad2(
    date.getMinutes(),
  )}:${pad2(date.getSeconds())}${sign}${pad2(Math.floor(abs / 60))}:${pad2(
    abs % 60,
  )}`;
}

function cleanDemoTags(tags: string[]): string[] {
  const cleaned: string[] = [];
  const seen = new Set<string>();
  for (const raw of tags) {
    const tag = raw.trim();
    if (!tag || seen.has(tag)) continue;
    seen.add(tag);
    cleaned.push(tag);
  }
  const error = validateTags(cleaned);
  if (error) throw new Error(error);
  return cleaned;
}

/** Trim and validate a due date/time pair. Clearing the date clears the time;
 *  a non-empty time without a date is rejected like the Rust store. */
function cleanDemoDue(
  rawDate: string | null | undefined,
  rawTime: string | null | undefined,
  currentDate: string | null = null,
  currentTime: string | null = null,
): { due_date: string | null; due_time: string | null } {
  let dueDate: string | null;
  if (rawDate === undefined) {
    dueDate = currentDate;
  } else {
    const trimmed = (rawDate ?? "").trim();
    dueDate = trimmed || null;
    if (dueDate !== null) {
      const error = validateDueDate(dueDate);
      if (error) throw new Error(error);
    }
  }
  let dueTime: string | null;
  if (rawTime === undefined) {
    dueTime = currentTime;
  } else {
    const trimmed = (rawTime ?? "").trim();
    dueTime = trimmed || null;
    if (dueTime !== null) {
      if (dueDate === null) throw new Error("截止时间必须配合截止日期");
      const error = validateDueTime(dueTime);
      if (error) throw new Error(error);
    }
  }
  if (dueDate === null) dueTime = null;
  return { due_date: dueDate, due_time: dueTime };
}

function cleanDemoRepeat(
  raw: string | null | undefined,
  dueDate: string | null,
  isChild: boolean,
): string | null {
  const trimmed = (raw ?? "").trim();
  const rule = trimmed || null;
  const error = validateTodoRepeat(rule, dueDate, isChild);
  if (error) throw new Error(error);
  return rule;
}

function shiftDemoIsoDate(date: string, days: number): string | null {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(date);
  if (!match) return null;
  const probe = new Date(0);
  probe.setUTCFullYear(
    Number(match[1]),
    Number(match[2]) - 1,
    Number(match[3]) + days,
  );
  const year = probe.getUTCFullYear();
  if (year < 1 || year > 9999) return null;
  return `${String(year).padStart(4, "0")}-${String(
    probe.getUTCMonth() + 1,
  ).padStart(2, "0")}-${String(probe.getUTCDate()).padStart(2, "0")}`;
}

function demoDaysInMonth(year: number, month: number): number {
  if (month === 2) {
    const leap = (year % 4 === 0 && year % 100 !== 0) || year % 400 === 0;
    return leap ? 29 : 28;
  }
  return [31, 0, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][month - 1];
}

/** Next due date for a completed recurring root, mirroring `next_occurrence`
 *  in src/todo.rs (monthly uses the stored anchor day when available). */
function nextDemoOccurrenceDate(
  date: string,
  rule: string,
  anchorDay: number | null,
): string | null {
  if (rule === "daily") return shiftDemoIsoDate(date, 1);
  if (rule === "weekly") return shiftDemoIsoDate(date, 7);
  if (rule !== "monthly") return null;
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(date);
  if (!match) return null;
  const year = Number(match[1]);
  const month = Number(match[2]);
  const day = Number(match[3]);
  const nextYear = month === 12 ? year + 1 : year;
  const nextMonth = month === 12 ? 1 : month + 1;
  if (nextYear > 9999) return null;
  const anchor =
    anchorDay !== null && anchorDay >= 1 && anchorDay <= 31 ? anchorDay : day;
  const nextDay = Math.min(anchor, demoDaysInMonth(nextYear, nextMonth));
  return `${String(nextYear).padStart(4, "0")}-${String(nextMonth).padStart(
    2,
    "0",
  )}-${String(nextDay).padStart(2, "0")}`;
}

function demoItem(
  id: string,
  title: string,
  extra: Partial<TodoItem> = {},
): TodoItem {
  return {
    id,
    title,
    notes: "",
    done: false,
    archived: false,
    created_at: localStamp(),
    done_at: null,
    due_date: null,
    due_time: null,
    repeat_rule: null,
    duration_minutes: null,
    reminder_lead_seconds: null,
    priority: 0,
    tags: [],
    parent_id: null,
    manual_complete: false,
    progress: [],
    ...extra,
  };
}
/**
 * Default demo todos: every field the todo feature supports (dates, times,
 * priorities 0-3, tags, notes, estimates, lead reminders, daily/weekly/monthly
 * repeats, progress notes and a five-level subtree) plus overdue, due-today,
 * upcoming and completed states. Dates stay relative to the local day the
 * fixture is built so every workbench, calendar and review view has content.
 * Browser-only: never read or written in desktop mode.
 */
function demoFixtures(): TodoItem[] {
  if (demoItems) return demoItems;
  const supplied =
    typeof window !== "undefined" ? window.__TODO_FIXTURE__ : undefined;
  if (supplied) {
    // Clone once so writes stay in this store and never touch the caller's
    // fixture array or objects.
    demoItems = supplied.map((item) => ({
      ...item,
      tags: [...(item.tags ?? [])],
      progress: (item.progress ?? []).map((entry) => ({ ...entry })),
    }));
    return demoItems;
  }
  const now = new Date();
  const nowIso = localStamp(now);
  /** Local `YYYY-MM-DD` at noon `offset` days from today. */
  const day = (offset: number) => {
    const d = new Date(
      now.getFullYear(),
      now.getMonth(),
      now.getDate() + offset,
      12,
    );
    return dateKey(d);
  };
  /** Local-time stamp `offset` days from today at `hour:minute`. */
  const stamp = (offset: number, hour = 9, minute = 0) =>
    localStamp(
      new Date(
        now.getFullYear(),
        now.getMonth(),
        now.getDate() + offset,
        hour,
        minute,
      ),
    );
  demoItems = [
    demoItem("demo-release-fix", "修复发布阻断问题", {
      notes: "线上回归集中在批量导入后的索引刷新：先回滚，再补修复与回归用例。",
      created_at: stamp(-2, 9, 30),
      due_date: day(-1),
      due_time: "18:00",
      duration_minutes: 90,
      reminder_lead_seconds: 1800,
      priority: 3,
      tags: ["工作", "发布"],
      progress: [{ at: nowIso, text: "已定位到索引刷新时的空批次判断" }],
    }),
    demoItem("demo-weekly-materials", "准备周会材料", {
      notes: "汇总本周进度、风险与下周计划，提前发到项目群。",
      created_at: stamp(-1, 14, 0),
      due_date: day(0),
      duration_minutes: 45,
      reminder_lead_seconds: 900,
      priority: 2,
      tags: ["会议", "准备"],
      progress: [{ at: stamp(-1, 16, 20), text: "已收集各组进展摘要" }],
    }),
    demoItem("demo-daily-review", "每日代码审查", {
      notes: "每天下班前清空待审 PR 队列。",
      created_at: stamp(-5, 10, 0),
      due_date: day(0),
      repeat_rule: "daily",
      duration_minutes: 30,
      reminder_lead_seconds: 600,
      priority: 1,
      tags: ["评审", "日常"],
    }),
    demoItem("demo-paper", "论文阅读", {
      notes: "精读长上下文注意力与 MoE 推理优化，整理成组内分享材料。",
      created_at: stamp(-6, 9, 0),
      due_date: day(2),
      due_time: "18:00",
      duration_minutes: 90,
      reminder_lead_seconds: 3600,
      priority: 3,
      tags: ["研究", "论文"],
      progress: [{ at: stamp(-1, 15, 0), text: "梳理完引言与相关工作" }],
    }),
    demoItem("demo-torch", "Torchtitan", {
      notes: "跟进训练配置迁移，对比 HiF8 / mxfp8 / W4a8 三种量化方案。",
      created_at: stamp(-10, 9, 0),
      due_date: day(4),
      due_time: "17:00",
      duration_minutes: 180,
      reminder_lead_seconds: 86400,
      priority: 2,
      tags: ["工作", "训练"],
      progress: [{ at: stamp(-1, 16, 0), text: "确认训练配置与基线" }],
    }),
    demoItem("demo-profile", "Profile 分析", {
      notes: "分析训练吞吐瓶颈，定位注意力 kernel 的主要耗时。",
      created_at: stamp(-25, 10, 0),
      duration_minutes: 60,
      priority: 1,
      tags: ["性能"],
      progress: [
        { at: stamp(-20, 11, 0), text: "定位到注意力 kernel 为主要耗时" },
      ],
    }),
    demoItem("demo-review", "CodeReview", {
      notes: "本周待评审 PR 清单，重点看自定义算子与内存占用。",
      created_at: stamp(-4, 9, 0),
      duration_minutes: 60,
      priority: 3,
      tags: ["评审", "团队"],
      progress: [{ at: stamp(-1, 18, 0), text: "已评审两个算子 PR" }],
    }),
    demoItem("demo-arch-doc", "提交架构评审文档", {
      notes: "补充容量评估、故障演练与回滚方案后提交评审。",
      created_at: stamp(-3, 11, 0),
      due_date: day(1),
      due_time: "16:00",
      duration_minutes: 120,
      reminder_lead_seconds: 3600,
      priority: 3,
      tags: ["工作", "文档"],
      progress: [{ at: stamp(-1, 10, 30), text: "完成容量评估章节" }],
    }),
    demoItem("demo-quarter-review", "季度规划复盘", {
      notes: "复盘本季度目标完成度，确定下季度重点方向。",
      created_at: stamp(-2, 10, 0),
      due_date: day(5),
      duration_minutes: 90,
      reminder_lead_seconds: 7200,
      priority: 3,
      tags: ["规划", "团队"],
    }),
    demoItem("demo-weekly-plan", "每周复盘与计划", {
      notes: "回顾本周完成事项，安排下周重点。",
      created_at: stamp(-7, 9, 0),
      due_date: day(2),
      repeat_rule: "weekly",
      duration_minutes: 45,
      reminder_lead_seconds: 1800,
      priority: 2,
      tags: ["规划", "日常"],
    }),
    demoItem("demo-monthly-bills", "月度账单核对", {
      notes: "核对订阅服务与云资源账单，记录异常项。",
      created_at: stamp(-22, 9, 0),
      due_date: day(7),
      repeat_rule: "monthly",
      duration_minutes: 30,
      priority: 1,
      tags: ["生活", "财务"],
      progress: [{ at: stamp(-18, 10, 0), text: "上次核对的异常项已记录" }],
    }),
    demoItem("demo-desktop-tidy", "整理桌面截图", {
      priority: 0,
    }),
    demoItem("demo-clean-deps", "清理过期依赖", {
      notes: "移除未使用的依赖并确认构建通过。",
      created_at: stamp(-2, 10, 0),
      due_date: day(0),
      done: true,
      done_at: nowIso,
      duration_minutes: 20,
      priority: 1,
      tags: ["维护"],
      progress: [{ at: nowIso, text: "移除两个未使用的包" }],
    }),
    demoItem("demo-release-notes", "编写接入文档", {
      notes: "补充快速接入步骤与常见问题。",
      created_at: stamp(-8, 9, 0),
      due_date: day(-2),
      done: true,
      archived: true,
      done_at: stamp(-2, 16, 0),
      duration_minutes: 60,
      priority: 2,
      tags: ["文档"],
      progress: [{ at: stamp(-2, 15, 0), text: "完成初稿并校对" }],
    }),
    demoItem("demo-done-parent", "发布 3.6.0 检查清单", {
      notes: "发布前检查项已全部确认。",
      created_at: stamp(-5, 9, 0),
      due_date: day(-1),
      done: true,
      done_at: stamp(-1, 18, 30),
      priority: 2,
      tags: ["发布"],
    }),
    demoItem("demo-paper-pangu", "Pangu", {
      parent_id: "demo-paper",
      sort_order: 0,
      notes: "重点看 KV 压缩与长上下文评测部分。",
      created_at: stamp(-5, 10, 0),
      due_date: day(1),
      due_time: "16:00",
      duration_minutes: 45,
      reminder_lead_seconds: 1800,
      priority: 2,
      tags: ["论文", "长上下文"],
      progress: [{ at: stamp(-2, 11, 0), text: "读完摘要，整理三条结论" }],
    }),
    demoItem("demo-paper-minimax", "Minimax M4", {
      parent_id: "demo-paper",
      sort_order: 1,
      notes: "对比稀疏注意力实现细节。",
      created_at: stamp(-5, 10, 30),
      done: true,
      done_at: stamp(-1, 17, 30),
      priority: 1,
      tags: ["论文"],
    }),
    demoItem("demo-paper-attention", "Attention", {
      parent_id: "demo-paper",
      sort_order: 2,
      notes: "关注 FlashAttention 变体的显存访问模式。",
      created_at: stamp(-5, 11, 0),
      priority: 2,
      tags: ["论文"],
    }),
    demoItem("demo-paper-megamoe", "MegaMoe", {
      parent_id: "demo-paper",
      sort_order: 3,
      notes: "记录 MoE 路由与负载均衡实验结论。",
      created_at: stamp(-5, 11, 30),
      priority: 1,
      tags: ["论文"],
    }),
    demoItem("demo-paper-kvu", "KVU", {
      parent_id: "demo-paper",
      sort_order: 4,
      notes: "确认 KV 缓存复用方案的评测指标。",
      created_at: stamp(-5, 12, 0),
      priority: 2,
      tags: ["论文", "长上下文"],
    }),
    demoItem("demo-paper-pangu-notes", "整理三条结论", {
      parent_id: "demo-paper-pangu",
      sort_order: 0,
      notes: "三条结论同步到组内文档，并附上对比表格。",
      created_at: stamp(-2, 12, 0),
      due_date: day(1),
      duration_minutes: 30,
      priority: 1,
      tags: ["论文", "文档"],
    }),
    demoItem("demo-paper-pangu-notes-table", "制作对比表格", {
      parent_id: "demo-paper-pangu-notes",
      sort_order: 0,
      notes: "列出 Pangu 与基线在长上下文任务上的指标。",
      created_at: stamp(-1, 10, 0),
      due_date: day(1),
      duration_minutes: 20,
      priority: 1,
      tags: ["论文"],
    }),
    demoItem("demo-paper-pangu-notes-check", "核对表格数据", {
      parent_id: "demo-paper-pangu-notes-table",
      sort_order: 0,
      notes: "逐项核对数字与实验日志。",
      created_at: stamp(-1, 11, 0),
      due_date: day(1),
      duration_minutes: 10,
      priority: 0,
      tags: ["论文"],
    }),
    demoItem("demo-torch-hif8", "deepseek v4.1 HiF8", {
      parent_id: "demo-torch",
      sort_order: 0,
      notes: "复测吞吐与显存占用。",
      created_at: stamp(-8, 10, 0),
      due_date: day(3),
      duration_minutes: 60,
      priority: 2,
      tags: ["训练", "量化"],
      progress: [
        { at: stamp(-3, 14, 0), text: "完成量化方案对比" },
        { at: stamp(-1, 17, 0), text: "复测吞吐与显存" },
      ],
    }),
    demoItem("demo-torch-mxfp8", "deepseek v4.1 mxfp8", {
      parent_id: "demo-torch",
      sort_order: 1,
      notes: "精度达标，结果已归档。",
      created_at: stamp(-8, 10, 30),
      done: true,
      done_at: stamp(-1, 18, 0),
      priority: 2,
      tags: ["训练", "量化"],
      progress: [{ at: stamp(-2, 16, 0), text: "确认精度达标并归档结果" }],
    }),
    demoItem("demo-torch-w4a8", "deepseek v4.1 W4a8", {
      parent_id: "demo-torch",
      sort_order: 2,
      notes: "低比特精度损失评估，整理回退阈值。",
      created_at: stamp(-8, 11, 0),
      duration_minutes: 45,
      priority: 1,
      tags: ["训练", "量化"],
    }),
    demoItem("demo-profile-deepseek", "Deepseek 4P", {
      parent_id: "demo-profile",
      sort_order: 0,
      notes: "整理 4P 并行配置下的 profiler 时间线。",
      created_at: stamp(-12, 10, 0),
      due_date: day(3),
      duration_minutes: 45,
      priority: 2,
      tags: ["性能"],
    }),
    demoItem("demo-review-gemm", "custom_gemm", {
      parent_id: "demo-review",
      sort_order: 0,
      notes: "检查边界处理与显存对齐。",
      created_at: stamp(-3, 10, 0),
      due_date: day(1),
      duration_minutes: 30,
      priority: 2,
      tags: ["评审"],
    }),
    demoItem("demo-done-parent-smoke", "回归冒烟测试", {
      parent_id: "demo-done-parent",
      sort_order: 0,
      notes: "核心流程与升级路径均已验证。",
      created_at: stamp(-3, 10, 0),
      done: true,
      done_at: stamp(-1, 16, 0),
      priority: 2,
      tags: ["发布"],
    }),
    demoItem("demo-done-parent-changelog", "更新变更日志", {
      parent_id: "demo-done-parent",
      sort_order: 1,
      notes: "补充新功能与修复项。",
      created_at: stamp(-3, 11, 0),
      done: true,
      done_at: stamp(-1, 17, 30),
      priority: 1,
      tags: ["发布", "文档"],
    }),
  ];
  return demoItems;
}

/** Demo "My today": three chosen tasks (with focus and estimates) plus one
 *  yesterday leftover and its plan history, so both workbench panels and the
 *  calendar's past-day history have content in memory. */
export function demoMyDayState(now: Date = new Date()): MyDayState {
  const yesterday = new Date(
    now.getFullYear(),
    now.getMonth(),
    now.getDate() - 1,
    12,
  );
  const yesterdayKey = dateKey(yesterday);
  return {
    version: 2,
    day: dateKey(now),
    selectedIds: ["demo-weekly-materials", "demo-paper", "demo-review"],
    focusIds: ["demo-weekly-materials", "demo-paper"],
    leftoverIds: ["demo-profile"],
    leftoverFrom: yesterdayKey,
    history: { [yesterdayKey]: ["demo-profile"] },
  };
}

/** Demo saved filters covering priority, tags, relative dates and status. */
export function demoSavedFilters(): TodoSavedFilter[] {
  return [
    {
      id: "demo-filter-important",
      name: "高优先级未完成",
      match: "all",
      conditions: [
        { field: "priority", operator: "gte", value: 3 },
        { field: "status", operator: "equals", value: "active" },
      ],
    },
    {
      id: "demo-filter-papers",
      name: "待读论文",
      match: "all",
      conditions: [
        { field: "tags", operator: "contains", value: "论文" },
        { field: "status", operator: "not_equals", value: "done" },
      ],
    },
    {
      id: "demo-filter-week",
      name: "本周到期",
      match: "all",
      conditions: [
        { field: "due_date", operator: "relative", value: "this_week" },
        { field: "status", operator: "equals", value: "active" },
      ],
    },
  ];
}

/** Every id below `id` in the demo fixtures, nearest level first. */
function demoDescendantIds(items: TodoItem[], id: string): string[] {
  const out: string[] = [];
  const seen = new Set([id]);
  const queue = [id];
  for (let cursor = 0; cursor < queue.length; cursor++) {
    const parentId = queue[cursor];
    for (const item of items) {
      if (item.parent_id === parentId && !seen.has(item.id)) {
        seen.add(item.id);
        out.push(item.id);
        queue.push(item.id);
      }
    }
  }
  return out;
}

/** Stable saved-order view for demo rows: roots first (manual slots before
 *  rows without one), then children in saved sibling order, matching the Rust
 *  store's active list. Ties keep the fixture order like the backend fallback. */
function demoActiveOrder(items: TodoItem[]): TodoItem[] {
  const roots = items.filter((item) => !item.parent_id);
  const children = items.filter((item) => item.parent_id);
  roots.sort(compareTodoBySavedOrder);
  children.sort(compareTodoBySavedOrder);
  return [...roots, ...children];
}
/** Open todos only. Normal views never load finished rows; the completed view
 *  and archive fetch their rows on demand through `listCompletedTodos` and
 *  `listArchivedTodos`. */
export async function listTodos(): Promise<TodoItem[]> {
  if (!desktop)
    return todosDemoNow()
      ? demoActiveOrder(
          demoFixtures().filter((item) => !item.done && !item.archived),
        )
      : [];
  return invoke<TodoItem[]>("list_todos");
}
/** Completed but not yet archived todos, loaded on demand by the completed
 *  view. */
export async function listCompletedTodos(): Promise<TodoItem[]> {
  if (!desktop)
    return todosDemoNow()
      ? demoFixtures().filter((item) => item.done && !item.archived)
      : [];
  return invoke<TodoItem[]>("list_completed_todos");
}
/** Explicitly archived todos only, loaded on demand by the archive view. */
export async function listArchivedTodos(): Promise<TodoItem[]> {
  if (!desktop)
    return todosDemoNow() ? demoFixtures().filter((item) => item.archived) : [];
  return invoke<TodoItem[]>("list_archived_todos");
}
/** Active + completed + archived rows for whole-list exports and backups. Not
 *  used by normal views: loading finished rows stays an explicit action. */
export async function listAllTodos(): Promise<TodoItem[]> {
  if (!desktop) return todosDemoNow() ? [...demoFixtures()] : [];
  const [active, completed, archived] = await Promise.all([
    listTodos(),
    listCompletedTodos(),
    listArchivedTodos(),
  ]);
  return [...active, ...completed, ...archived];
}
function demoTodoSummary(items: TodoItem[]): TodoSummary {
  const stats = todoStats(items);
  let completed = 0;
  let archived = 0;
  const children: TodoSummary["children"] = {};
  for (const item of items) {
    if (item.archived) archived += 1;
    else if (item.done) completed += 1;
    if (!item.parent_id) continue;
    const stat = (children[item.parent_id] ??= { total: 0, done: 0 });
    stat.total += 1;
    if (item.done) stat.done += 1;
  }
  return {
    active: stats.active,
    completed,
    archived,
    done_today: stats.doneToday,
    children,
  };
}
/** Counts for normal views without loading completed or archived rows. */
export async function getTodoSummary(): Promise<TodoSummary> {
  if (!desktop)
    return todosDemoNow()
      ? demoTodoSummary(demoFixtures())
      : { active: 0, completed: 0, archived: 0, done_today: 0, children: {} };
  return invoke<TodoSummary>("get_todo_summary");
}
function demoSubtrees(ids: string[]): TodoItem[] {
  const items = demoFixtures();
  const wanted = new Set<string>();
  for (const id of ids) {
    const item = items.find((entry) => entry.id === id);
    if (!item) continue;
    wanted.add(item.id);
    let parentId = item.parent_id;
    const seen = new Set<string>();
    while (parentId && !seen.has(parentId)) {
      seen.add(parentId);
      const parent = items.find((entry) => entry.id === parentId);
      if (!parent) break;
      wanted.add(parent.id);
      parentId = parent.parent_id;
    }
  }
  let grew = true;
  while (grew) {
    grew = false;
    for (const item of items) {
      if (
        item.parent_id &&
        wanted.has(item.parent_id) &&
        !wanted.has(item.id)
      ) {
        wanted.add(item.id);
        grew = true;
      }
    }
  }
  return items.filter((item) => wanted.has(item.id));
}
/** Resolve specific rows (e.g. completed todos linked from a meeting) without
 *  loading the whole archive. Mirrors the backend's family closure. */
export async function getTodoSubtrees(ids: string[]): Promise<TodoItem[]> {
  if (ids.length === 0) return [];
  if (!desktop) return todosDemoNow() ? demoSubtrees(ids) : [];
  return invoke<TodoItem[]>("get_todo_subtrees", { ids });
}
export async function createTodo(input: TodoInput): Promise<TodoItem> {
  if (todosDemoNow()) {
    const title = input.title.trim();
    const titleError = validateTodoTitle(title);
    if (titleError) throw new Error(titleError);
    const notes = (input.notes ?? "").trim();
    const notesError = validateTodoNotes(notes);
    if (notesError) throw new Error(notesError);
    const due = cleanDemoDue(input.due_date, input.due_time);
    const parentId = input.parent_id?.trim() || null;
    const repeatRule = cleanDemoRepeat(
      input.repeat_rule,
      due.due_date,
      parentId !== null,
    );
    const tags = cleanDemoTags(input.tags ?? []);
    const store = demoFixtures();
    // Several in-memory creates can land in the same millisecond; keep their
    // ids unique so cascades and deletes only touch their own subtree.
    const idBase = "demo-" + Date.now();
    let id = idBase;
    let suffix = 0;
    while (store.some((entry) => entry.id === id)) {
      suffix += 1;
      id = `${idBase}-${suffix}`;
    }
    const item = demoItem(id, title, {
      notes,
      due_date: due.due_date,
      due_time: due.due_time,
      repeat_rule: repeatRule,
      recurrence_anchor_day:
        repeatRule === "monthly" && due.due_date
          ? Number(due.due_date.slice(8, 10))
          : null,
      duration_minutes: input.duration_minutes ?? null,
      reminder_lead_seconds: input.reminder_lead_seconds ?? null,
      priority: input.priority ?? 0,
      tags,
      parent_id: parentId,
      manual_complete: input.manual_complete ?? false,
    });
    if (item.parent_id) {
      // New sub-items go to the top of their sibling group, mirroring the
      // Rust store: existing siblings shift down one slot.
      for (let index = 0; index < store.length; index++) {
        const sibling = store[index];
        if (sibling.parent_id === item.parent_id) {
          store[index] = {
            ...sibling,
            sort_order: (sibling.sort_order ?? 0) + 1,
          };
        }
      }
      item.sort_order = 0;
    }
    store.push(item);
    return item;
  }
  return invoke<TodoItem>("create_todo", { input });
}
export async function updateTodo(
  id: string,
  patch: TodoPatch,
): Promise<TodoItem> {
  if (todosDemoNow()) {
    const store = demoFixtures();
    const item = store.find((i) => i.id === id);
    if (!item) throw new Error("待办不存在");
    const parentPatch = patch.parent_id;
    const nextParent =
      typeof parentPatch === "string" && parentPatch.trim()
        ? parentPatch.trim()
        : parentPatch === undefined
          ? item.parent_id
          : null;
    const title = patch.title === undefined ? item.title : patch.title.trim();
    if (patch.title !== undefined) {
      const error = validateTodoTitle(title);
      if (error) throw new Error(error);
    }
    const notes = patch.notes === undefined ? item.notes : patch.notes.trim();
    if (patch.notes !== undefined) {
      const error = validateTodoNotes(notes);
      if (error) throw new Error(error);
    }
    const tags =
      patch.tags === undefined ? item.tags : cleanDemoTags(patch.tags);
    const due = cleanDemoDue(
      patch.due_date,
      patch.due_time,
      item.due_date,
      item.due_time,
    );
    const nextRepeat =
      patch.repeat_rule === undefined
        ? item.repeat_rule
        : cleanDemoRepeat(patch.repeat_rule, due.due_date, nextParent !== null);
    const repeatError = validateTodoRepeat(
      nextRepeat,
      due.due_date,
      nextParent !== null,
    );
    if (repeatError) throw new Error(repeatError);
    if (nextParent !== item.parent_id) {
      const bad = reparentTodoError(store, id, nextParent, nextRepeat);
      if (bad) throw new Error(bad);
    }
    const scheduleChanged =
      due.due_date !== item.due_date || nextRepeat !== item.repeat_rule;
    if (nextParent !== item.parent_id) {
      if (nextParent) {
        // Same rule as the Rust store and createTodo: the moved row takes slot
        // 0 and existing siblings shift down one slot.
        for (let index = 0; index < store.length; index++) {
          const sibling = store[index];
          if (sibling.parent_id === nextParent) {
            store[index] = {
              ...sibling,
              sort_order: (sibling.sort_order ?? 0) + 1,
            };
          }
        }
        item.parent_id = nextParent;
        item.sort_order = 0;
      } else {
        item.parent_id = null;
        item.sort_order = null;
      }
    }
    item.title = title;
    item.notes = notes;
    item.tags = tags;
    item.due_date = due.due_date;
    item.due_time = due.due_time;
    item.repeat_rule = nextRepeat;
    if (
      scheduleChanged ||
      item.recurrence_anchor_day == null ||
      nextRepeat !== "monthly"
    )
      item.recurrence_anchor_day =
        nextRepeat === "monthly" && due.due_date
          ? Number(due.due_date.slice(8, 10))
          : null;
    if (patch.priority !== undefined) item.priority = patch.priority;
    if (patch.duration_minutes !== undefined) {
      if (patch.duration_minutes !== null) {
        const error = validateTodoDuration(String(patch.duration_minutes));
        if (error) throw new Error(error);
      }
      item.duration_minutes = patch.duration_minutes;
    }
    if (patch.reminder_lead_seconds !== undefined)
      item.reminder_lead_seconds = patch.reminder_lead_seconds;
    if (patch.manual_complete !== undefined)
      item.manual_complete = patch.manual_complete;
    return item;
  }
  return invoke<TodoItem>("update_todo", { id, patch });
}
export async function setTodoDone(
  id: string,
  done: boolean,
): Promise<TodoDoneResult> {
  if (todosDemoNow()) {
    const items = demoFixtures();
    const item = items.find((i) => i.id === id);
    if (!item) throw new Error("待办不存在");
    // Mirror the backend cascade: the whole subtree follows the toggle, then
    // ancestors complete/reopen so parent and children never disagree. A parent
    // with manual_complete set is never completed by its children; it has to be
    // toggled itself (reopening any child still reopens it).
    const now = new Date();
    const stamp = localStamp(now);
    const apply = (target: TodoItem, value: boolean): boolean => {
      if (target.done === value) return false;
      target.done = value;
      target.done_at = value ? stamp : null;
      if (!value) target.archived = false;
      // Mirror apply_done in src/todo.rs: a finished root leaves the manual
      // top-level order so reopening it falls back to the view order.
      if (value && !target.parent_id) target.sort_order = null;
      return true;
    };
    const rootWasDone = new Map<string, boolean>();
    for (const entry of items) {
      if (!entry.parent_id) rootWasDone.set(entry.id, entry.done);
    }
    const cascaded: TodoItem[] = [];
    apply(item, done);
    for (const childId of demoDescendantIds(items, id)) {
      const child = items.find((i) => i.id === childId);
      if (!child) continue;
      if (apply(child, done)) cascaded.push({ ...child });
    }
    const seen = new Set([id]);
    let parentId = item.parent_id;
    while (parentId && !seen.has(parentId)) {
      seen.add(parentId);
      const parent = items.find((i) => i.id === parentId);
      if (!parent) break;
      if (done) {
        if (parent.manual_complete) break;
        const allDone = items
          .filter((child) => child.parent_id === parentId)
          .every((child) => child.done);
        if (!allDone || parent.done) break;
        apply(parent, true);
        cascaded.push({ ...parent });
      } else {
        if (!parent.done) break;
        apply(parent, false);
        cascaded.push({ ...parent });
      }
      parentId = parent.parent_id;
    }
    if (done) {
      const completedRoots = items.filter(
        (entry) =>
          !entry.parent_id && entry.done && rootWasDone.get(entry.id) === false,
      );
      for (const root of completedRoots) {
        if (!root.repeat_rule || !root.due_date) continue;
        const anchorDay =
          root.repeat_rule === "monthly"
            ? (root.recurrence_anchor_day ?? Number(root.due_date.slice(8, 10)))
            : null;
        const nextDate = nextDemoOccurrenceDate(
          root.due_date,
          root.repeat_rule,
          anchorDay,
        );
        if (!nextDate) continue;
        const idBase = "demo-" + now.getTime();
        let nextId = idBase;
        let suffix = 0;
        while (items.some((entry) => entry.id === nextId)) {
          suffix += 1;
          nextId = `${idBase}-${suffix}`;
        }
        items.push({
          ...root,
          id: nextId,
          done: false,
          archived: false,
          done_at: null,
          created_at: localStamp(now),
          due_date: nextDate,
          recurrence_anchor_day: anchorDay,
          progress: [],
          tags: [...root.tags],
        });
      }
    }
    return { item, cascaded };
  }
  return invoke<TodoDoneResult>("set_todo_done", { id, done });
}
/** Move every completed, not-yet-archived row into the archive. Returns how
 *  many rows moved; active and already archived rows are untouched. */
export async function archiveCompletedTodos(): Promise<number> {
  if (todosDemoNow()) {
    const items = demoFixtures();
    let count = 0;
    for (const item of items) {
      if (item.done && !item.archived) {
        item.archived = true;
        count += 1;
      }
    }
    return count;
  }
  if (!desktop) return 0;
  return invoke<number>("archive_completed_todos");
}
/** Archive or unarchive one completed row. */
export async function setTodoArchived(
  id: string,
  archived: boolean,
): Promise<TodoItem> {
  if (todosDemoNow()) {
    const items = demoFixtures();
    const item = items.find((entry) => entry.id === id);
    if (!item) throw new Error("待办不存在");
    if (archived && !item.done) throw new Error("只有已完成的待办才能归档");
    item.archived = archived;
    return item;
  }
  return invoke<TodoItem>("set_todo_archived", { id, archived });
}
/** Returns how many rows went away with it (an item takes its whole subtree). */
export async function deleteTodo(id: string): Promise<number> {
  if (todosDemoNow()) {
    const items = demoFixtures();
    const ids = new Set([id, ...demoDescendantIds(items, id)]);
    const before = items.length;
    const next = items.filter((item) => !ids.has(item.id));
    items.splice(0, items.length, ...next);
    return before - next.length;
  }
  return invoke<number>("delete_todo", { id });
}
/** Browser demo clears completed, unarchived rows from the in-memory fixture. */
function clearDemoDoneTodos(): number {
  const items = demoFixtures();
  const before = items.length;
  const next = items.filter((item) => !(item.done && !item.archived));
  items.splice(0, items.length, ...next);
  return before - next.length;
}
export async function clearDoneTodos(): Promise<number> {
  if (todosDemoNow()) return clearDemoDoneTodos();
  if (!desktop) return 0;
  return invoke<number>("clear_done_todos");
}
/** Clear completed (not archived) todos after saving the recovery snapshot
 *  used by imports. Returns how many rows were removed, including finished
 *  children. Browser demo removes them from memory only. */
export async function clearDoneTodosWithSnapshot(): Promise<number> {
  if (todosDemoNow()) return clearDemoDoneTodos();
  if (!desktop) return 0;
  return invoke<number>("clear_done_todos_with_snapshot");
}
/** Browser demo clears archived rows from the in-memory fixture. */
function clearDemoArchivedTodos(): number {
  const items = demoFixtures();
  const before = items.length;
  const next = items.filter((item) => !item.archived);
  items.splice(0, items.length, ...next);
  return before - next.length;
}
export async function clearArchivedTodos(): Promise<number> {
  if (todosDemoNow()) return clearDemoArchivedTodos();
  if (!desktop) return 0;
  return invoke<number>("clear_archived_todos");
}
/** Clear archived todos after saving the same recovery snapshot used before
 *  imports and clear-completed. */
export async function clearArchivedTodosWithSnapshot(): Promise<number> {
  if (todosDemoNow()) return clearDemoArchivedTodos();
  if (!desktop) return 0;
  return invoke<number>("clear_archived_todos_with_snapshot");
}
/** Persist the complete child order for one parent. */
export async function reorderTodoChildren(
  parentId: string,
  orderedIds: string[],
): Promise<TodoItem[]> {
  if (todosDemoNow()) {
    const items = demoFixtures();
    if (!items.some((item) => item.id === parentId))
      throw new Error("父待办不存在");
    const siblings = items.filter((item) => item.parent_id === parentId);
    const siblingIds = new Set(siblings.map((item) => item.id));
    if (
      new Set(orderedIds).size !== orderedIds.length ||
      orderedIds.length !== siblings.length ||
      orderedIds.some((id) => !siblingIds.has(id))
    ) {
      throw new Error("子项顺序必须包含该父项下的全部子项，且不重复");
    }
    const position = new Map(orderedIds.map((id, index) => [id, index]));
    for (const item of siblings)
      item.sort_order = position.get(item.id) ?? null;
    return siblings.sort((a, b) => (a.sort_order ?? 0) - (b.sort_order ?? 0));
  }
  return invoke<TodoItem[]>("reorder_todo_children", { parentId, orderedIds });
}
/** Persist the complete manual order of the active top-level todos. Finished
 *  and archived roots stay outside the list, matching the Rust store. */
export async function reorderTopLevelTodos(
  orderedIds: string[],
): Promise<TodoItem[]> {
  if (todosDemoNow()) {
    const items = demoFixtures();
    const roots = items.filter(
      (item) => !item.parent_id && !item.done && !item.archived,
    );
    const rootIds = new Set(roots.map((item) => item.id));
    if (
      new Set(orderedIds).size !== orderedIds.length ||
      orderedIds.length !== roots.length ||
      orderedIds.some((id) => !rootIds.has(id))
    ) {
      throw new Error("顶层顺序必须包含全部未完成顶层待办，且不重复");
    }
    const position = new Map(orderedIds.map((id, index) => [id, index]));
    for (const item of roots) item.sort_order = position.get(item.id) ?? null;
    return roots.sort((a, b) => (a.sort_order ?? 0) - (b.sort_order ?? 0));
  }
  return invoke<TodoItem[]>("reorder_todo_roots", { orderedIds });
}
export async function addTodoProgress(
  id: string,
  text: string,
): Promise<TodoItem> {
  if (todosDemoNow()) {
    const item = demoFixtures().find((i) => i.id === id);
    if (!item) throw new Error("待办不存在");
    const trimmed = text.trim();
    const error = validateTodoProgress(trimmed);
    if (error) throw new Error(error);
    item.progress.push({ at: localStamp(), text: trimmed });
    return item;
  }
  return invoke<TodoItem>("add_todo_progress", { id, text });
}
export async function updateTodoProgress(
  id: string,
  index: number,
  text: string,
): Promise<TodoItem> {
  if (todosDemoNow()) {
    const item = demoFixtures().find((i) => i.id === id);
    if (!item?.progress[index]) throw new Error("进展不存在");
    const trimmed = text.trim();
    const error = validateTodoProgress(trimmed);
    if (error) throw new Error(error);
    item.progress[index] = { ...item.progress[index], text: trimmed };
    return item;
  }
  return invoke<TodoItem>("update_todo_progress", { id, index, text });
}
export async function deleteTodoProgress(
  id: string,
  index: number,
): Promise<TodoItem> {
  if (todosDemoNow()) {
    const item = demoFixtures().find((i) => i.id === id);
    if (!item?.progress[index]) throw new Error("进展不存在");
    item.progress.splice(index, 1);
    return item;
  }
  return invoke<TodoItem>("delete_todo_progress", { id, index });
}

// ---- Meetings --------------------------------------------------------------

let demoMeetings: MeetingItem[] | null = null;

function cloneMeeting(item: MeetingItem): MeetingItem {
  const occurrences: Record<string, MeetingOccurrenceData> = {};
  for (const [date, data] of Object.entries(item.occurrences ?? {})) {
    occurrences[date] = { ...data, todo_ids: [...(data.todo_ids ?? [])] };
  }
  return {
    ...item,
    repeat_weekdays: [...item.repeat_weekdays],
    occurrences,
  };
}

function demoOccurrence(
  location: string,
  notes: string,
  summary = "",
  todoIds: string[] = [],
): MeetingOccurrenceData {
  return { location, notes, summary, todo_ids: [...todoIds] };
}

function demoMeetingFixtures(): MeetingItem[] {
  if (demoMeetings) return demoMeetings;
  const now = new Date();
  const stamp = now.toISOString();
  const today = dateKey(now);
  const weekday = ((now.getDay() + 6) % 7) + 1;
  const day = (offset: number) => {
    const d = new Date(
      now.getFullYear(),
      now.getMonth(),
      now.getDate() + offset,
      12,
    );
    return dateKey(d);
  };
  const weekdayOf = (date: string) => {
    const d = new Date(date + "T12:00:00");
    return ((d.getDay() + 6) % 7) + 1;
  };
  const weekStart = day(-((now.getDay() + 6) % 7));
  const monthStart = today.slice(0, 7) + "-01";
  const endedStart = day(-14);
  const endedWeekday = weekdayOf(endedStart);
  const forumDate = today.slice(0, 7) + "-10";
  const onceDate = day(1);
  const demoDate = day(6);
  demoMeetings = [
    {
      id: "demo-meeting-weekly",
      title: "项目周会",
      date: today,
      start_time: "10:00",
      duration_minutes: 60,
      repeat: "weekly",
      repeat_interval: 1,
      repeat_weekdays: [weekday],
      repeat_until: null,
      occurrences: {
        [today]: demoOccurrence(
          "会议室 A / 线上",
          "同步进度、风险与下周计划",
          "本周结论：范围不变，风险项继续跟踪。",
          ["demo-torch", "demo-profile"],
        ),
        [day(7)]: demoOccurrence("会议室 B", "下周：评审发布清单"),
      },
      created_at: stamp,
      updated_at: stamp,
    },
    {
      id: "demo-meeting-once",
      title: "需求评审",
      date: onceDate,
      start_time: "14:30",
      duration_minutes: 90,
      repeat: "none",
      repeat_interval: 1,
      repeat_weekdays: [],
      repeat_until: null,
      occurrences: {
        [onceDate]: demoOccurrence(
          "3F 会议室",
          "确认本期范围与负责人，输出评审结论与待办。",
          "",
          ["demo-review"],
        ),
      },
      created_at: stamp,
      updated_at: stamp,
    },
    {
      id: "demo-meeting-daily",
      title: "每日站会",
      date: today,
      start_time: "09:30",
      duration_minutes: 15,
      repeat: "daily",
      repeat_interval: 1,
      repeat_weekdays: [],
      repeat_until: day(14),
      occurrences: {
        [today]: demoOccurrence(
          "线上 · 会议链接",
          "同步昨日进展与今日阻塞。",
          "",
          ["demo-torch-hif8"],
        ),
      },
      created_at: stamp,
      updated_at: stamp,
    },
    {
      id: "demo-meeting-biweekly-design",
      title: "双周设计评审",
      date: weekStart,
      start_time: "11:00",
      duration_minutes: 60,
      repeat: "weekly",
      repeat_interval: 2,
      repeat_weekdays: [1, 3, 5],
      repeat_until: day(60),
      occurrences: {
        [weekStart]: demoOccurrence(
          "设计工坊",
          "隔周一/三/五评审设计稿与交互细节。",
          "",
          ["demo-paper"],
        ),
      },
      created_at: stamp,
      updated_at: stamp,
    },
    {
      id: "demo-meeting-monthly",
      title: "月度回顾会",
      date: monthStart,
      start_time: "16:00",
      duration_minutes: 120,
      repeat: "monthly",
      repeat_interval: 1,
      repeat_weekdays: [],
      repeat_until: day(90),
      occurrences: {
        [monthStart]: demoOccurrence(
          "大会议室",
          "回顾本月目标完成情况，确定下月计划。",
        ),
      },
      created_at: stamp,
      updated_at: stamp,
    },
    {
      id: "demo-meeting-bimonthly-forum",
      title: "双月架构论坛",
      date: forumDate,
      start_time: "19:00",
      duration_minutes: 90,
      repeat: "monthly",
      repeat_interval: 2,
      repeat_weekdays: [],
      repeat_until: null,
      occurrences: {
        [forumDate]: demoOccurrence("报告厅", "双月一次的技术分享与架构讨论。"),
      },
      created_at: stamp,
      updated_at: stamp,
    },
    {
      id: "demo-meeting-ended-sprint",
      title: "冲刺复盘",
      date: endedStart,
      start_time: "17:00",
      duration_minutes: 45,
      repeat: "weekly",
      repeat_interval: 1,
      repeat_weekdays: [endedWeekday],
      repeat_until: day(-3),
      occurrences: {
        [endedStart]: demoOccurrence(
          "线上 · 回顾板",
          "上一轮冲刺的复盘与改进项跟踪。",
        ),
      },
      created_at: stamp,
      updated_at: stamp,
    },
    {
      id: "demo-meeting-once-demo",
      title: "客户演示与培训",
      date: demoDate,
      start_time: "15:00",
      duration_minutes: 120,
      repeat: "none",
      repeat_interval: 1,
      repeat_weekdays: [],
      repeat_until: null,
      occurrences: {
        [demoDate]: demoOccurrence(
          "客户现场 / 线上",
          "演示新版本功能并培训管理员。",
        ),
      },
      created_at: stamp,
      updated_at: stamp,
    },
  ];
  return demoMeetings;
}

type DemoMeetingFields = {
  title: string;
  date: string;
  start_time: string;
  duration_minutes: number;
  repeat: MeetingRepeat;
  repeat_interval: number;
  repeat_weekdays: number[];
  repeat_until: string | null;
  occurrence_date: string | null;
  occurrence?: MeetingOccurrenceInput;
};

function demoMeetingFields(input: MeetingInput): DemoMeetingFields {
  const result = validateMeetingInput(input);
  if (!result.ok) throw new Error(result.error);
  const next = result.input;
  const requested = (input.occurrence_date ?? "").trim();
  return {
    title: next.title,
    date: next.date,
    start_time: next.start_time,
    duration_minutes: next.duration_minutes,
    repeat: next.repeat ?? "none",
    repeat_interval: next.repeat_interval ?? 1,
    repeat_weekdays: next.repeat_weekdays ?? [],
    repeat_until: next.repeat_until ?? null,
    occurrence_date: requested || null,
    ...(next.occurrence !== undefined ? { occurrence: next.occurrence } : {}),
  };
}

/** Mirror `apply_occurrence` in src/meeting.rs: omitted fields keep the stored
 *  value, explicit empty strings/lists clear them. */
function applyDemoOccurrence(
  existing: MeetingOccurrenceData | undefined,
  input: MeetingOccurrenceInput,
): MeetingOccurrenceData {
  const result = validateMeetingOccurrence(input);
  if (!result.ok) throw new Error(result.error);
  const next = result.occurrence;
  const base: MeetingOccurrenceData = existing ?? {
    location: "",
    notes: "",
    summary: "",
    todo_ids: [],
  };
  return {
    location: next.location === undefined ? base.location : next.location,
    notes: next.notes === undefined ? base.notes : next.notes,
    summary: next.summary === undefined ? base.summary : next.summary,
    todo_ids:
      next.todo_ids === undefined
        ? [...base.todo_ids]
        : Array.from(next.todo_ids),
  };
}

function demoOccurrenceEmpty(data: MeetingOccurrenceData): boolean {
  return (
    !data.location && !data.notes && !data.summary && data.todo_ids.length === 0
  );
}

function demoFirstOccurrenceDate(fields: {
  date: string;
  repeat: MeetingRepeat;
  repeat_interval: number;
  repeat_weekdays: number[];
}): string {
  if (fields.repeat === "none") return fields.date;
  return (
    firstOccurrenceDate(
      fields.date,
      fields.repeat,
      fields.repeat_interval,
      fields.repeat_weekdays,
    ) ?? fields.date
  );
}

function sortDemoMeetings(items: MeetingItem[]): MeetingItem[] {
  return [...items].sort(
    (a, b) =>
      a.date.localeCompare(b.date) ||
      a.start_time.localeCompare(b.start_time) ||
      a.title.localeCompare(b.title) ||
      a.id.localeCompare(b.id),
  );
}

let demoMeetingSeq = 0;

function demoMeetingFromInput(
  id: string,
  fields: DemoMeetingFields,
): MeetingItem {
  const stamp = new Date().toISOString();
  const occurrences: Record<string, MeetingOccurrenceData> = {};
  // Creation content always belongs to the first real occurrence (one-off:
  // its own date), matching `MeetingStore::create`.
  if (fields.occurrence) {
    const content = applyDemoOccurrence(undefined, fields.occurrence);
    if (!demoOccurrenceEmpty(content)) {
      occurrences[demoFirstOccurrenceDate(fields)] = content;
    }
  }
  return {
    id,
    title: fields.title,
    date: fields.date,
    start_time: fields.start_time,
    duration_minutes: fields.duration_minutes,
    repeat: fields.repeat,
    repeat_interval: fields.repeat_interval,
    repeat_weekdays: fields.repeat_weekdays,
    repeat_until: fields.repeat_until,
    occurrences,
    created_at: stamp,
    updated_at: stamp,
  };
}

export async function listMeetings(): Promise<MeetingItem[]> {
  if (!desktop)
    return todosDemoNow()
      ? sortDemoMeetings(demoMeetingFixtures()).map(cloneMeeting)
      : [];
  return invoke<MeetingItem[]>("list_meetings");
}

/** Load-time health of the local todo and meeting JSON files. Browser previews
 *  have no on-disk store, so they report a healthy empty list. */
export async function getStoreHealth(): Promise<StoreHealth[]> {
  if (!desktop) return [];
  return invoke<StoreHealth[]>("get_store_health");
}

export async function createMeeting(input: MeetingInput): Promise<MeetingItem> {
  if (todosDemoNow()) {
    const fields = demoMeetingFields(input);
    if (demoMeetingFixtures().length >= MEETING_COUNT_MAX)
      throw new Error(MEETING_FULL_ERROR);
    demoMeetingSeq += 1;
    const item = demoMeetingFromInput(
      "demo-meeting-" + Date.now() + "-" + demoMeetingSeq,
      fields,
    );
    demoMeetings = sortDemoMeetings([...demoMeetingFixtures(), item]);
    return cloneMeeting(item);
  }
  if (!desktop) throw new Error("仅桌面端可保存会议");
  return invoke<MeetingItem>("create_meeting", { input });
}

export async function updateMeeting(
  id: string,
  input: MeetingInput,
): Promise<MeetingItem> {
  if (todosDemoNow()) {
    const fields = demoMeetingFields(input);
    const items = demoMeetingFixtures();
    const item = items.find((entry) => entry.id === id);
    if (!item) throw new Error("会议不存在");
    const oldRepeat = item.repeat;
    const oldDate = item.date;
    const newRepeat = fields.repeat;
    // Mirror src/meeting.rs: collapsing to a one-off drops other dates, and
    // expanding a one-off seeds only the first occurrence of the new series.
    const occurrences: Record<string, MeetingOccurrenceData> =
      oldRepeat === "none" || newRepeat === "none"
        ? {}
        : cloneMeeting(item).occurrences;
    const requested = fields.occurrence_date;
    let targetDate: string;
    if (newRepeat === "none") {
      targetDate = fields.date;
    } else if (oldRepeat === "none") {
      targetDate = demoFirstOccurrenceDate(fields);
    } else if (requested) {
      const oldSpec = {
        date: item.date,
        repeat: item.repeat,
        repeat_interval: item.repeat_interval,
        repeat_weekdays: item.repeat_weekdays,
        repeat_until: item.repeat_until,
      };
      const allowed =
        isMeetingOccurrenceDate(fields, requested) ||
        item.occurrences[requested] !== undefined ||
        isMeetingOccurrenceDate(oldSpec, requested);
      if (!allowed) throw new Error("会议周期日期不在该会议的日程内");
      targetDate = requested;
    } else {
      targetDate = demoFirstOccurrenceDate(fields);
    }
    const existing =
      oldRepeat === "none"
        ? item.occurrences[oldDate]
        : item.occurrences[targetDate];
    if (fields.occurrence) {
      const content = applyDemoOccurrence(existing, fields.occurrence);
      if (demoOccurrenceEmpty(content)) delete occurrences[targetDate];
      else occurrences[targetDate] = content;
    } else if (oldRepeat === "none") {
      if (existing) {
        occurrences[targetDate] = {
          ...existing,
          todo_ids: [...existing.todo_ids],
        };
      }
    } else if (newRepeat === "none") {
      const kept = item.occurrences[fields.date];
      if (kept) {
        occurrences[fields.date] = {
          ...kept,
          todo_ids: [...kept.todo_ids],
        };
      }
    }
    if (Object.keys(occurrences).length > MEETING_OCCURRENCE_RECORDS_MAX)
      throw new Error(MEETING_OCCURRENCE_RECORDS_ERROR);
    item.title = fields.title;
    item.date = fields.date;
    item.start_time = fields.start_time;
    item.duration_minutes = fields.duration_minutes;
    item.repeat = fields.repeat;
    item.repeat_interval = fields.repeat_interval;
    item.repeat_weekdays = fields.repeat_weekdays;
    item.repeat_until = fields.repeat_until;
    item.occurrences = occurrences;
    item.updated_at = new Date().toISOString();
    demoMeetings = sortDemoMeetings(items);
    return cloneMeeting(item);
  }
  if (!desktop) throw new Error("仅桌面端可保存会议");
  return invoke<MeetingItem>("update_meeting", { id, input });
}

export async function deleteMeeting(id: string): Promise<number> {
  if (todosDemoNow()) {
    const items = demoMeetingFixtures();
    const before = items.length;
    const next = items.filter((item) => item.id !== id);
    if (next.length === before) throw new Error("会议不存在");
    demoMeetings = next;
    return 1;
  }
  if (!desktop) throw new Error("仅桌面端可保存会议");
  return invoke<number>("delete_meeting", { id });
}
