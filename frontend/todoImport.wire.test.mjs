import { describe, expect, it } from "vitest";
import fs from "node:fs";
import { readRustModule, readRustTree } from "./rustModule.mjs";
import { readModuleSources } from "./sourceFiles.mjs";
import { appSource } from "./appSource.mjs";

const read = (name) =>
  fs.readFileSync(new URL(`./${name}`, import.meta.url), "utf8");
const service = readModuleSources(new URL("./service.ts", import.meta.url));
const app = appSource;
const helper = read("todoImport.ts");
const main = readRustTree(new URL("../src-tauri/src/", import.meta.url));
const todo = readRustModule(new URL("../todo/src/todo.rs", import.meta.url));

describe("待办导入安全接线", () => {
  it("先读取并预览，确认后才提交", () => {
    expect(service).toContain("export async function readTodosImport()");
    expect(service).toContain("export async function commitTodosImport(");
    expect(service).toContain(
      'invoke<TodoImportPreview>("preview_todo_import", { text })',
    );
    expect(service).toContain('invoke<number>("import_todos", { text })');
    expect(service).not.toContain("importTodosFile");
    expect(app).toContain("service.readTodosImport()");
    expect(app).toContain('setModal("todos-import")');
    expect(app).toContain("service.commitTodosImport(");
    expect(app).toContain("确认导入待办");
  });

  it("桌面命令与快照写入后端并注册", () => {
    expect(main).toContain("fn preview_todo_import(");
    expect(main).toContain("fn import_todos(");
    expect(main).toContain("store.preview_import_json(&text)");
    expect(main).toContain("fn restore_todos_snapshot(");
    expect(main).toContain("store.restore_todos_snapshot()");
    expect(main).toContain("preview_todo_import,");
    expect(main).toContain("restore_todos_snapshot,");
    expect(todo).toContain("pub fn import_json_with_snapshot(");
    expect(todo).toContain("pub fn restore_todos_snapshot(");
    expect(service).toContain('invoke<number>("restore_todos_snapshot")');
  });

  it("预览弹窗显示版本与分层条数，并说明快照可恢复", () => {
    expect(app).toContain("todoImportDraft.preview.version");
    expect(app).toContain("todoImportDraft.preview.top_level");
    expect(app).toContain("todoImportDraft.preview.children");
    expect(app).toContain("todoImportDraft.preview.total");
    expect(app).toContain("恢复清单快照");
    expect(app).toContain("导入前会自动保存一份本地快照");
  });

  it("浏览器演示只计数，恢复按钮禁用且不调用 Tauri", () => {
    expect(helper).toContain("export function previewTodoImportText(");
    expect(service).toContain(
      'if (!desktop) throw new Error("演示模式不访问本地待办数据")',
    );
    expect(service).toContain(": previewTodoImportText(text)");
    expect(app).toContain("disabled={!service.desktop || busy}");
    expect(app).toContain("浏览器演示只预览数量，不会写入本地数据");
  });

  it("前端导入版本上限与 Rust TODO_SCHEMA_VERSION 保持同步", () => {
    const frontendMax = Number(
      helper.match(/export const TODO_IMPORT_MAX_VERSION = (\d+);/)?.[1],
    );
    const rustVersion = Number(
      todo.match(/pub const TODO_SCHEMA_VERSION: u32 = (\d+);/)?.[1],
    );
    expect(frontendMax).toBe(11);
    expect(rustVersion).toBe(11);
    expect(rustVersion).toBe(frontendMax);
    expect(helper).toContain("file.version > TODO_IMPORT_MAX_VERSION");
  });
});
