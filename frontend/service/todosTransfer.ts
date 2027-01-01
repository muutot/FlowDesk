import { invoke } from "@tauri-apps/api/core";
import { formatTodosMarkdown } from "../todos";
import { previewTodoImportText } from "../todoImport";
import type { TodoImportPreview } from "../todoImport";
import { desktop, todosDemoNow } from "./runtime";
import { listAllTodos } from "./todos";
import { replaceDemoTodos } from "./demo/todoFixtures";
import { download } from "./files";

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
 * browser download. The text uses the same v11 file format as todos.json. */
export async function exportTodosFile(): Promise<boolean> {
  const name =
    "flowdesk-todos-" + new Date().toISOString().slice(0, 10) + ".json";
  const text = desktop
    ? await invoke<string>("export_todos")
    : JSON.stringify({ version: 11, items: await listAllTodos() }, null, 2);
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
    replaceDemoTodos(items);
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
