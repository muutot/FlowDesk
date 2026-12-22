import { describe, expect, it } from "vitest";
import fs from "node:fs";

const read = (path) => fs.readFileSync(new URL(path, import.meta.url), "utf8");

const page = read("./TodoPage.tsx");
const service = read("./service.ts");
const archive = read("./TodoArchive.tsx");
const mainRs = read("../src-tauri/src/main.rs");
const todoRs = read("../src/todo.rs");

describe("已完成归档独立入口接线", () => {
  it("后端拆出活动/归档列表、摘要与按需子树命令并注册", () => {
    expect(mainRs).toContain("fn list_todos(");
    expect(mainRs).toContain("state.list_active()");
    expect(mainRs).toContain("fn list_archived_todos(");
    expect(mainRs).toContain("state.list_archived()");
    expect(mainRs).toContain("fn get_todo_summary(");
    expect(mainRs).toContain("state.summary()");
    expect(mainRs).toContain("fn get_todo_subtrees(");
    expect(mainRs).toContain("state.subtrees_by_ids(&ids)");
    for (const command of [
      "list_archived_todos,",
      "get_todo_summary,",
      "get_todo_subtrees,",
    ]) {
      expect(mainRs).toContain(command);
    }
    expect(todoRs).toContain("pub fn list_active(&self) -> Vec<TodoItem>");
    expect(todoRs).toContain("pub fn list_archived(&self) -> Vec<TodoItem>");
    expect(todoRs).toContain("pub fn summary(&self) -> TodoSummary");
    expect(todoRs).toContain("pub fn subtrees_by_ids(&self, ids: &[String]) -> Vec<TodoItem>");
  });

  it("service 正常列表只返回活动项，归档与摘要单独按需调用", () => {
    expect(service).toContain('invoke<TodoItem[]>("list_todos")');
    expect(service).toContain('invoke<TodoItem[]>("list_archived_todos")');
    expect(service).toContain('invoke<TodoSummary>("get_todo_summary")');
    expect(service).toContain('invoke<TodoItem[]>("get_todo_subtrees", { ids })');
    expect(service).toContain("(window.__TODO_FIXTURE__ ?? demoFixtures()).filter(");
    expect(service).toContain("export async function listAllTodos()");
    // Exports/backups still include finished rows.
    expect(service).toContain("formatTodosMarkdown(await listAllTodos(), range)");
    expect(service).toContain(
      "JSON.stringify({ version: 8, items: await listAllTodos() }, null, 2)",
    );
  });

  it("TodoPage 增加归档页签，只在打开归档时加载归档列表", () => {
    expect(page).toContain('{ key: "archive", label: "归档", icon: Archive }');
    expect(page).toContain('import TodoArchive from "./TodoArchive";');
    expect(page).toContain("<TodoArchive");
    expect(page).toContain("const loadArchive = useCallback(async () => {");
    expect(page).toContain('if (tab === "archive") void loadArchive();');
    expect(page).toContain("onChanged={refreshCurrent}");
    expect((page.match(/listArchivedTodos\(/g) ?? []).length).toBe(1);
    // Normal load uses the active list + summary, never the archive list.
    expect(page).toContain("service.getTodoSummary()");
    expect(page).toContain("service.listTodos(),");
    expect(page).not.toContain("doneTree");
    expect(page).not.toContain("已完成 {groups.done.length}");
  });

  it("归档视图提供搜索、恢复、删除与清空已完成", () => {
    expect(archive).toContain('title="归档"');
    expect(archive).toContain('eyebrow="ARCHIVE"');
    expect(archive).toContain('aria-label="搜索归档"');
    expect(archive).toContain('aria-label="标记为未完成"');
    expect(archive).toContain('aria-label="打开详情"');
    expect(archive).toContain('aria-label="删除待办"');
    expect(archive).toContain("清空已完成");
    expect(archive).toContain("onRestore(parent)");
    expect(archive).toContain("onDelete(parent)");
    expect(archive).toContain("onOpen(parent)");
  });

  it("详情与摘要联动：子项统计、今天完成与清空计数不再依赖已加载的归档行", () => {
    expect(page).toContain("childStats={summary?.children[detail.id] ?? null}");
    expect(page).toContain("doneToday={summary?.done_today}");
    expect(page).toContain("childStats={summary?.children}");
    expect(page).toContain("summary?.archived ??");
  });
});
