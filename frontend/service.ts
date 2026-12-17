import { invoke, isTauri } from "@tauri-apps/api/core";
import type {
  ForegroundReport,
  MeetingInput,
  MeetingItem,
  Report,
  Status,
  TodoDoneResult,
  TodoInput,
  TodoItem,
  TodoPatch,
} from "./types";
import { demoReport, dateKey, reportCSV } from "./lib";
import type { WeeklyListKind } from "./todos";
import {
  formatTodosMarkdown,
  formatWeeklyList,
  selectWeeklyTodos,
} from "./todos";
import { previewTodoImportText } from "./todoImport";
import type { TodoImportPreview } from "./todoImport";
export type { TodoImportPreview } from "./todoImport";
import { IconCache, MAX_ICON_CACHE_ENTRIES, mergeIconState } from "./iconCache";
export const desktop = isTauri();
export const initialDemo =
  !desktop && new URLSearchParams(location.search).get("demo") === "1";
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
  for (let d = start; d <= end; d = shiftDate(d, 1)) {
    const wd = weekdayOf(d);
    const isWeekend = wd === 0 || wd === 6;
    const dayRand = fgSeedRandom("fg-day-" + d);
    const scale = isWeekend ? 0.35 : 0.8 + dayRand() * 0.4;
    const daySeconds = Math.round(6 * 3600 * scale);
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
  const byHour = Array.from({ length: 24 }, (_, hour) => {
    const names = HOUR_MIX[hour];
    if (!names) return { hour, categories: [] };
    const cats = new Map<string, number>();
    for (const app of names) {
      const profile = PROFILE.find((pr) => pr.app === app)!;
      const dayRand = fgSeedRandom(`fg-hour-${start}-${hour}-${app}`);
      const secs = Math.round(900 + dayRand() * 2100);
      cats.set(profile.category, (cats.get(profile.category) ?? 0) + secs);
    }
    return {
      hour,
      categories: [...cats].map(([category, seconds]) => ({
        category,
        seconds,
      })),
    };
  });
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
  const text = formatTodosMarkdown(await listTodos(), range);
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
 * browser download. The text is the same v4 file format used on disk. */
export async function exportTodosFile(): Promise<boolean> {
  const name =
    "flowdesk-todos-" + new Date().toISOString().slice(0, 10) + ".json";
  const text = desktop
    ? await invoke<string>("export_todos")
    : JSON.stringify({ version: 4, items: await listTodos() }, null, 2);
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
/** Opt-in browser fixture for the todo page: ?todos-demo=1. Desktop is untouched. */
const todosDemoNow = () =>
  !desktop &&
  (new URLSearchParams(location.search).get("todos-demo") === "1" ||
    (typeof window !== "undefined" &&
      window.localStorage.getItem("todos-demo") === "1"));
// Debug/inspection hook: set window.__TODO_FIXTURE__ before the app loads to
// supply exact items for visual verification. Never read in desktop mode.
declare global {
  interface Window {
    __TODO_FIXTURE__?: TodoItem[];
  }
}
export const todosDemo = todosDemoNow();

let demoItems: TodoItem[] | null = null;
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
    created_at: new Date().toISOString(),
    done_at: null,
    due_date: null,
    due_time: null,
    repeat_rule: null,
    duration_minutes: null,
    reminder_lead_seconds: null,
    priority: 0,
    tags: [],
    parent_id: null,
    progress: [],
    ...extra,
  };
}
/**
 * Default demo todos. These mirror the original screenshot demo (four research
 * parents with their children, plus one nested second-level child) so ?demo=1
 * always starts with a full example.
 * Browser-only: never read or written in desktop mode.
 */
function demoFixtures(): TodoItem[] {
  if (demoItems) return demoItems;
  const now = Date.now();
  const hoursAgo = (hours: number) =>
    new Date(now - hours * 3_600_000).toISOString();
  demoItems = [
    demoItem("demo-paper", "论文阅读", {
      progress: [{ at: hoursAgo(2), text: "梳理完引言与相关工作" }],
    }),
    demoItem("demo-torch", "Torchtitan", {
      progress: [{ at: hoursAgo(28), text: "确认训练配置与基线" }],
    }),
    demoItem("demo-profile", "Profile 分析"),
    demoItem("demo-review", "CodeReview"),
    demoItem("demo-paper-pangu", "Pangu", {
      parent_id: "demo-paper",
      sort_order: 0,
      progress: [{ at: hoursAgo(5), text: "读完摘要，整理三条结论" }],
    }),
    demoItem("demo-paper-minimax", "Minimax M4", {
      parent_id: "demo-paper",
      sort_order: 1,
    }),
    demoItem("demo-paper-attention", "Attention", {
      parent_id: "demo-paper",
      sort_order: 2,
    }),
    demoItem("demo-paper-megamoe", "MegaMoe", {
      parent_id: "demo-paper",
      sort_order: 3,
    }),
    demoItem("demo-paper-kvu", "KVU", {
      parent_id: "demo-paper",
      sort_order: 4,
    }),
    demoItem("demo-torch-hif8", "deepseek v4.1 HiF8", {
      parent_id: "demo-torch",
      sort_order: 0,
      priority: 2,
      progress: [
        { at: hoursAgo(50), text: "完成量化方案对比" },
        { at: hoursAgo(3), text: "复测吞吐与显存" },
      ],
    }),
    demoItem("demo-torch-mxfp8", "deepseek v4.1 mxfp8", {
      parent_id: "demo-torch",
      sort_order: 1,
      done: true,
      done_at: new Date().toISOString(),
      progress: [{ at: hoursAgo(26), text: "确认精度达标并归档结果" }],
    }),
    demoItem("demo-torch-w4a8", "deepseek v4.1 W4a8", {
      parent_id: "demo-torch",
      sort_order: 2,
    }),
    demoItem("demo-profile-deepseek", "Deepseek 4P", {
      parent_id: "demo-profile",
      sort_order: 0,
    }),
    demoItem("demo-review-gemm", "custom_gemm", {
      parent_id: "demo-review",
      sort_order: 0,
    }),
    demoItem("demo-paper-pangu-notes", "整理三条结论", {
      parent_id: "demo-paper-pangu",
      sort_order: 0,
    }),
  ];
  return demoItems;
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

export async function listTodos(): Promise<TodoItem[]> {
  if (!desktop)
    return todosDemoNow() ? (window.__TODO_FIXTURE__ ?? demoFixtures()) : [];
  return invoke<TodoItem[]>("list_todos");
}
export async function createTodo(input: TodoInput): Promise<TodoItem> {
  if (todosDemoNow()) {
    const fixtures = demoFixtures();
    // A fixture supplied through __TODO_FIXTURE__ is read-only by design: don't
    // silently mutate a caller-owned array; take a local copy first.
    if (fixtures === window.__TODO_FIXTURE__) demoItems = [...fixtures];
    const item = demoItem(
      "demo-" + Date.now(),
      input.title,
      input as Partial<TodoItem>,
    );
    if (item.parent_id) {
      const siblings = fixtures.filter(
        (entry) => entry.parent_id === item.parent_id,
      );
      item.sort_order =
        siblings.reduce(
          (max, entry) => Math.max(max, entry.sort_order ?? -1),
          -1,
        ) + 1;
    }
    demoItems!.push(item);
    return item;
  }
  return invoke<TodoItem>("create_todo", { input });
}
export async function updateTodo(
  id: string,
  patch: TodoPatch,
): Promise<TodoItem> {
  if (todosDemoNow()) {
    const item = demoFixtures().find((i) => i.id === id);
    if (item) Object.assign(item, patch);
    return item as TodoItem;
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
    // ancestors complete/reopen so parent and children never disagree.
    const now = new Date().toISOString();
    const apply = (target: TodoItem, value: boolean) => {
      if (target.done === value) return;
      target.done = value;
      target.done_at = value ? now : null;
    };
    apply(item, done);
    for (const childId of demoDescendantIds(items, id)) {
      const child = items.find((i) => i.id === childId);
      if (child) apply(child, done);
    }
    const seen = new Set([id]);
    let parentId = item.parent_id;
    while (parentId && !seen.has(parentId)) {
      seen.add(parentId);
      const parent = items.find((i) => i.id === parentId);
      if (!parent) break;
      if (done) {
        const allDone = items
          .filter((child) => child.parent_id === parentId)
          .every((child) => child.done);
        if (!allDone || parent.done) break;
        apply(parent, true);
      } else {
        if (!parent.done) break;
        apply(parent, false);
      }
      parentId = parent.parent_id;
    }
    return { item, cascaded: [] };
  }
  return invoke<TodoDoneResult>("set_todo_done", { id, done });
}
/** Returns how many rows went away with it (an item takes its whole subtree). */
export async function deleteTodo(id: string): Promise<number> {
  if (todosDemoNow()) {
    const items = demoFixtures();
    const ids = new Set([id, ...demoDescendantIds(items, id)]);
    const before = items.length;
    const next = items.filter((item) => !ids.has(item.id));
    if (items === window.__TODO_FIXTURE__) demoItems = next;
    else items.splice(0, items.length, ...next);
    return before - next.length;
  }
  return invoke<number>("delete_todo", { id });
}
export async function clearDoneTodos(): Promise<number> {
  if (!desktop) return 0;
  return invoke<number>("clear_done_todos");
}
/** Clear finished todos after saving the recovery snapshot used by imports.
 *  Returns how many rows were removed, including finished children. Browser
 *  demo has no snapshot file, so this desktop-only action does nothing. */
export async function clearDoneTodosWithSnapshot(): Promise<number> {
  if (!desktop) return 0;
  return invoke<number>("clear_done_todos_with_snapshot");
}
/** Persist the complete child order for one parent. */
export async function reorderTodoChildren(
  parentId: string,
  orderedIds: string[],
): Promise<TodoItem[]> {
  if (todosDemoNow()) {
    const items = demoFixtures();
    const position = new Map(orderedIds.map((id, index) => [id, index]));
    const siblings = items.filter((item) => item.parent_id === parentId);
    if (
      siblings.length !== orderedIds.length ||
      orderedIds.some(
        (id) =>
          !position.has(id) ||
          !items.some((item) => item.id === id && item.parent_id === parentId),
      )
    ) {
      throw new Error("子项顺序必须包含该父项下的全部子项，且不重复");
    }
    for (const item of siblings)
      item.sort_order = position.get(item.id) ?? null;
    // listTodos() returns the caller-owned fixture verbatim. Clone it so a
    // reorder mutates the same store the next reload reads.
    if (items === window.__TODO_FIXTURE__)
      demoItems = items.map((item) => ({ ...item }));
    return siblings.sort((a, b) => (a.sort_order ?? 0) - (b.sort_order ?? 0));
  }
  return invoke<TodoItem[]>("reorder_todo_children", { parentId, orderedIds });
}
export async function addTodoProgress(
  id: string,
  text: string,
): Promise<TodoItem> {
  if (todosDemoNow()) {
    const item = demoFixtures().find((i) => i.id === id);
    if (!item) throw new Error("待办不存在");
    item.progress.push({ at: new Date().toISOString(), text });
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
    item.progress[index] = { ...item.progress[index], text };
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
  return {
    ...item,
    repeat_weekdays: [...item.repeat_weekdays],
    todo_ids: [...(item.todo_ids ?? [])],
  };
}

function demoMeetingFixtures(): MeetingItem[] {
  if (demoMeetings) return demoMeetings;
  const now = new Date();
  const stamp = now.toISOString();
  const today = dateKey(now);
  const weekday = ((now.getDay() + 6) % 7) + 1;
  const tomorrowDate = new Date(
    now.getFullYear(),
    now.getMonth(),
    now.getDate() + 1,
    12,
  );
  const tomorrow = dateKey(tomorrowDate);
  demoMeetings = [
    {
      id: "demo-meeting-weekly",
      title: "项目周会",
      date: today,
      start_time: "10:00",
      duration_minutes: 60,
      location: "会议室 A / 线上",
      notes: "同步进度、风险与下周计划",
      repeat: "weekly",
      repeat_interval: 1,
      repeat_weekdays: [weekday],
      repeat_until: null,
      todo_ids: ["demo-torch", "demo-profile"],
      created_at: stamp,
      updated_at: stamp,
    },
    {
      id: "demo-meeting-once",
      title: "需求评审",
      date: tomorrow,
      start_time: "14:30",
      duration_minutes: 90,
      location: "3F 会议室",
      notes: "确认本期范围与负责人",
      repeat: "none",
      repeat_interval: 1,
      repeat_weekdays: [],
      repeat_until: null,
      todo_ids: ["demo-review"],
      created_at: stamp,
      updated_at: stamp,
    },
  ];
  return demoMeetings;
}

function demoMeetingFields(input: MeetingInput) {
  const repeat = input.repeat ?? "none";
  return {
    title: input.title.trim(),
    date: input.date,
    start_time: input.start_time,
    duration_minutes: input.duration_minutes,
    location: (input.location ?? "").trim(),
    notes: (input.notes ?? "").trim(),
    repeat,
    repeat_interval: repeat === "none" ? 1 : (input.repeat_interval ?? 1),
    repeat_weekdays:
      repeat === "weekly"
        ? Array.from(new Set(input.repeat_weekdays ?? [])).sort((a, b) => a - b)
        : [],
    repeat_until:
      repeat !== "none" && input.repeat_until ? input.repeat_until : null,
    todo_ids: Array.from(
      new Set(
        (input.todo_ids ?? [])
          .map((id) => id.trim())
          .filter((id) => id.length > 0),
      ),
    ).slice(0, 50),
  };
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

function demoMeetingFromInput(id: string, input: MeetingInput): MeetingItem {
  const stamp = new Date().toISOString();
  return {
    id,
    ...demoMeetingFields(input),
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

export async function createMeeting(input: MeetingInput): Promise<MeetingItem> {
  if (todosDemoNow()) {
    demoMeetingSeq += 1;
    const item = demoMeetingFromInput(
      "demo-meeting-" + Date.now() + "-" + demoMeetingSeq,
      input,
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
    const items = demoMeetingFixtures();
    const item = items.find((entry) => entry.id === id);
    if (!item) throw new Error("会议不存在");
    Object.assign(item, demoMeetingFields(input), {
      updated_at: new Date().toISOString(),
    });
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
