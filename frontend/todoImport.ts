import type { TodoItem } from "./types";

/** Highest todo export schema version the browser preview accepts; kept in
 *  sync with Rust `TODO_SCHEMA_VERSION` by the wire test. */
export const TODO_IMPORT_MAX_VERSION = 10;

/** Counts shown to the user before a todo JSON import replaces the list. */
export type TodoImportPreview = {
  version: number;
  top_level: number;
  children: number;
  total: number;
};

/**
 * Count a todo export without touching the live list. `children` counts every
 * row with a parent_id across all nesting levels; `top_level` counts roots.
 * Only the version and items array matter for the preview: item-level
 * validation stays with the desktop importer, which rejects malformed files
 * before saving anything. Browser demo uses this helper so it never calls a
 * Tauri command and never claims that a preview has been persisted.
 */
export function previewTodoImportText(text: string): TodoImportPreview {
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    throw new Error("待办 JSON 文件解析失败，请先检查文件内容");
  }
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed))
    throw new Error("待办 JSON 格式不正确：应为包含 version 和 items 的对象");
  const file = parsed as { version?: unknown; items?: unknown };
  if (
    typeof file.version !== "number" ||
    !Number.isInteger(file.version) ||
    file.version < 1 ||
    file.version > TODO_IMPORT_MAX_VERSION
  )
    throw new Error("待办文件版本不支持，请使用 FlowDesk 导出的待办 JSON");
  if (!Array.isArray(file.items))
    throw new Error("待办 JSON 格式不正确：items 必须是数组");
  const items = file.items as TodoItem[];
  let children = 0;
  for (const item of items) {
    if (item && typeof item === "object" && item.parent_id) children++;
  }
  return {
    version: file.version,
    top_level: items.length - children,
    children,
    total: items.length,
  };
}
