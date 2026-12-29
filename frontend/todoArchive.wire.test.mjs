import { describe, expect, it } from "vitest";
import fs from "node:fs";
import { readRustModule, readRustTree } from "./rustModule.mjs";
import { readModuleSources } from "./sourceFiles.mjs";
import { todoPageSource } from "./todoPageSource.mjs";

const read = (path) => fs.readFileSync(new URL(path, import.meta.url), "utf8");

const page = todoPageSource;
const service = readModuleSources(new URL("./service.ts", import.meta.url));
const archive = read("./TodoArchive.tsx");
const mainRs = readRustTree(new URL("../src-tauri/src/", import.meta.url));
const todoRs = readRustModule(new URL("../todo/src/todo.rs", import.meta.url));

describe("已完成与归档独立管理接线", () => {
  it("后端拆出活动/已完成/归档列表、摘要、显式归档与按需子树命令并注册", () => {
    expect(mainRs).toContain("fn list_todos(");
    expect(mainRs).toContain("state.list_active()");
    expect(mainRs).toContain("fn list_completed_todos(");
    expect(mainRs).toContain("state.list_completed()");
    expect(mainRs).toContain("fn list_archived_todos(");
    expect(mainRs).toContain("state.list_archived()");
    expect(mainRs).toContain("fn archive_completed_todos(");
    expect(mainRs).toContain("store.archive_completed()");
    expect(mainRs).toContain("fn set_todo_archived(");
    expect(mainRs).toContain("store.set_archived(&id, archived)");
    expect(mainRs).toContain("fn clear_archived_todos(");
    expect(mainRs).toContain("store.clear_archived()");
    expect(mainRs).toContain("fn clear_archived_todos_with_snapshot(");
    expect(mainRs).toContain("store.clear_archived_with_snapshot()");
    expect(mainRs).toContain("fn get_todo_summary(");
    expect(mainRs).toContain("state.summary()");
    expect(mainRs).toContain("fn get_todo_subtrees(");
    expect(mainRs).toContain("state.subtrees_by_ids(&ids)");
    for (const command of [
      "list_completed_todos,",
      "list_archived_todos,",
      "archive_completed_todos,",
      "set_todo_archived,",
      "clear_archived_todos,",
      "clear_archived_todos_with_snapshot,",
      "get_todo_summary,",
      "get_todo_subtrees,",
    ]) {
      expect(mainRs).toContain(command);
    }
    expect(todoRs).toContain("pub const TODO_SCHEMA_VERSION: u32 = 10;");
    expect(todoRs).toContain("pub archived: bool,");
    expect(todoRs).toContain("pub completed: usize,");
    expect(todoRs).toContain("pub fn list_active(&self) -> Vec<TodoItem>");
    expect(todoRs).toContain("pub fn list_completed(&self) -> Vec<TodoItem>");
    expect(todoRs).toContain("pub fn list_archived(&self) -> Vec<TodoItem>");
    expect(todoRs).toContain(
      "pub fn archive_completed(&self) -> Result<u32, String>",
    );
    expect(todoRs).toContain(
      "pub fn set_archived(&self, id: &str, archived: bool) -> Result<TodoItem, String>",
    );
    expect(todoRs).toContain("pub fn summary(&self) -> TodoSummary");
    expect(todoRs).toContain(
      "pub fn subtrees_by_ids(&self, ids: &[String]) -> Vec<TodoItem>",
    );
  });

  it("service 正常列表只返回活动项，已完成/归档与摘要单独按需调用", () => {
    expect(service).toContain('invoke<TodoItem[]>("list_todos")');
    expect(service).toContain('invoke<TodoItem[]>("list_completed_todos")');
    expect(service).toContain('invoke<TodoItem[]>("list_archived_todos")');
    expect(service).toContain('invoke<number>("archive_completed_todos")');
    expect(service).toContain(
      'invoke<TodoItem>("set_todo_archived", { id, archived })',
    );
    expect(service).toContain('invoke<TodoSummary>("get_todo_summary")');
    expect(service).toContain(
      'invoke<TodoItem[]>("get_todo_subtrees", { ids })',
    );
    expect(service).toContain(
      "demoFixtures().filter((item) => !item.done && !item.archived)",
    );
    expect(service).toContain("export async function listAllTodos()");
    // Exports/backups still include all rows and use the v10 format.
    expect(service).toContain(
      "formatTodosMarkdown(await listAllTodos(), range)",
    );
    expect(service).toContain(
      "JSON.stringify({ version: 10, items: await listAllTodos() }, null, 2)",
    );
  });

  it("TodoPage 的已完成按需加载，归档页签只在打开时加载显式归档项", () => {
    expect(page).toContain('{ key: "archive", label: "归档", icon: Archive }');
    expect(page).toContain('import TodoArchive from "./TodoArchive";');
    expect(page).toContain("<TodoArchive");
    expect(page).toContain('useState<TodoTab>("workbench")');
    expect(page).toContain("const loadCompleted = useCallback(async () => {");
    expect(page).toContain(
      'if (tab === "list" && smartView === "completed") void loadCompleted();',
    );
    expect(page).toContain("const loadArchive = useCallback(async () => {");
    expect(page).toContain("const openArchive = useCallback(() => {");
    expect(page).toContain('if (entry.key === "archive") openArchive();');
    expect(page).toContain("openArchive();");
    // No effect fetches the archive on mount or when another tab is active.
    expect(page).not.toContain('if (tab === "archive") void loadArchive();');
    expect(page).toContain("onChanged={refreshCurrent}");
    expect((page.match(/listCompletedTodos\(/g) ?? []).length).toBe(1);
    expect((page.match(/listArchivedTodos\(/g) ?? []).length).toBe(1);
    // Normal load uses the active list + summary, never finished lists.
    expect(page).toContain("service.getTodoSummary()");
    expect(page).toContain("service.listTodos(),");
    expect(page).not.toContain("doneTree");
    expect(page).not.toContain("已完成 {groups.done.length}");
  });

  it("已完成智能视图后面提供归档按钮，点击才调用归档动作并打开归档", () => {
    expect(page).toContain('completed: "已完成"');
    expect(page).toContain(
      'className="secondary-button todo-archive-completed"',
    );
    expect(page).toContain('aria-label="归档已完成待办"');
    expect(page).toContain("onClick={() => void archiveCompleted()}");
    expect(page).toContain("await service.archiveCompletedTodos();");
    expect(page).toContain('setTab("archive");');
    expect(page).toContain("service.listCompletedTodos()");
    expect(page).toContain("completedCount === 0");
    expect(page.indexOf('completed: "已完成"')).toBeLessThan(
      page.indexOf('className="secondary-button todo-archive-completed"'),
    );
    // Completing a row no longer archives it.
    expect(page).toContain("service.setTodoDone(item.id, !item.done)");
  });

  it("归档视图提供搜索、恢复、移回已完成、删除与清空归档", () => {
    expect(archive).toContain('title="归档"');
    expect(archive).toContain('eyebrow="ARCHIVE"');
    expect(archive).toContain('aria-label="搜索归档"');
    expect(archive).toContain('aria-label="标记为未完成"');
    expect(archive).toContain('aria-label="移回已完成"');
    expect(archive).toContain('aria-label="打开详情"');
    expect(archive).toContain('aria-label="删除待办"');
    expect(archive).toContain("清空归档");
    expect(archive).toContain("onRestore(parent)");
    expect(archive).toContain("onUnarchive(parent)");
    expect(archive).toContain("onDelete(parent)");
    expect(archive).toContain("onOpen(parent)");
  });

  it("详情与摘要联动：子项统计、今天完成与清空计数不再依赖已加载的归档行", () => {
    expect(page).toContain("childStats={summary?.children[detail.id] ?? null}");
    expect(page).toContain("doneToday={summary?.done_today}");
    expect(page).toContain("childStats={summary?.children}");
    expect(page).toContain("summary?.completed ??");
    expect(page).toContain("summary?.archived ??");
  });
});
