import { describe, expect, it } from "vitest";
import fs from "node:fs";
import { readRustTree } from "./rustModule.mjs";
import { readModuleSources } from "./sourceFiles.mjs";
import { appSource } from "./appSource.mjs";
import { todoPageSource } from "./todoPageSource.mjs";

const read = (name) =>
  fs.readFileSync(new URL(`./${name}`, import.meta.url), "utf8");
const service = readModuleSources(new URL("./service.ts", import.meta.url));
const page = todoPageSource;
const app = appSource;
const main = readRustTree(new URL("../src-tauri/src/", import.meta.url));

describe("清空已完成前确认并保存快照", () => {
  it("桌面命令保持原清空动作不变，另注册快照版本与归档清空命令", () => {
    expect(main).toContain("fn clear_done_todos(");
    expect(main).toContain("store.clear_done()");
    expect(main).toContain("fn clear_done_todos_with_snapshot(");
    expect(main).toContain("store.clear_done_with_snapshot()");
    expect(main).toContain("clear_done_todos,");
    expect(main).toContain("clear_done_todos_with_snapshot,");
    expect(main).toContain("fn clear_archived_todos(");
    expect(main).toContain("store.clear_archived()");
    expect(main).toContain("fn clear_archived_todos_with_snapshot(");
    expect(main).toContain("store.clear_archived_with_snapshot()");
    expect(main).toContain("clear_archived_todos,");
    expect(main).toContain("clear_archived_todos_with_snapshot,");
  });

  it("service 保留原动作并新增桌面专用快照包装", () => {
    expect(service).toContain("export async function clearDoneTodos()");
    expect(service).toContain('invoke<number>("clear_done_todos")');
    expect(service).toContain(
      "export async function clearDoneTodosWithSnapshot()",
    );
    expect(service).toContain(
      'invoke<number>("clear_done_todos_with_snapshot")',
    );
    expect(service).toContain("export async function clearArchivedTodos()");
    expect(service).toContain('invoke<number>("clear_archived_todos")');
    expect(service).toContain(
      "export async function clearArchivedTodosWithSnapshot()",
    );
    expect(service).toContain(
      'invoke<number>("clear_archived_todos_with_snapshot")',
    );
    expect(service).toContain("if (!desktop) return 0;");
  });

  it("确认弹窗显示完整已完成行数与快照说明后调用快照动作", () => {
    expect(page).toContain('setDialog({ kind: "clear-done" })');
    expect(page).toContain(
      "将删除 ${completedCount} 条已完成的待办（含已完成父项和子项），不会影响已归档的待办。",
    );
    expect(page).toContain("summary?.completed ??");
    expect(page).toContain(
      "completedItems?.filter((item) => item.done && !item.archived).length",
    );
    expect(page).toContain("清空已完成？");
    expect(page).toContain("删除前会在本机保存一份快照");
    expect(page).toContain("确认清空");
    expect(page).toContain("service.clearDoneTodosWithSnapshot()");
    expect(page).not.toContain(
      "onClick={() => void run(() => service.clearDoneTodos())}",
    );
    // Archive clearing is a separate action with its own snapshot.
    expect(page).toContain('setDialog({ kind: "clear-archived" })');
    expect(page).toContain("清空归档？");
    expect(page).toContain("service.clearArchivedTodosWithSnapshot()");
    expect(read("TodoArchive.tsx")).toContain("清空归档");
  });

  it("设置页说明同一份快照覆盖导入与清空，恢复入口不变", () => {
    expect(app).toContain('setModal("todos-restore")');
    expect(app).toContain("恢复清单快照");
    expect(app).toContain("导入或“清空已完成”前会保存同一份本地快照");
    expect(app).toContain("恢复待办清单快照？");
  });
});
