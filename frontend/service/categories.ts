import { invoke } from "@tauri-apps/api/core";
import { desktop } from "./runtime";

// ---- User-defined foreground app categories --------------------------------
export type CategoryDef = {
  id: string;
  name: string;
  color: string;
  sort_order?: number;
  builtin?: boolean;
};
export type AppAssignment = { app: string; category: string };

export const DEMO_CATEGORIES: CategoryDef[] = [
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
