import { describe, expect, it } from "vitest";
import fs from "node:fs";
import { readModuleSources } from "./sourceFiles.mjs";
import { todoPageSource } from "./todoPageSource.mjs";
import { todoDetailSource } from "./todoDetailSource.mjs";

const read = (name) =>
  fs.readFileSync(new URL(`./${name}`, import.meta.url), "utf8");
const page = todoPageSource;
const detail = todoDetailSource;
const todos = readModuleSources(new URL("./todos.ts", import.meta.url));
const service = readModuleSources(new URL("./service.ts", import.meta.url));
const styles = read("styles.css");
const calendar = read("TodoCalendar.tsx");
const readme = read("../README.md");
const changelog = read("../CHANGELOG.md");

describe("多层子项：存储与导出", () => {
  it("前端树模型与后端层级上限一致", () => {
    expect(todos).toContain("export const TODO_MAX_DEPTH = 5;");
    expect(todos).toContain("export function buildTodoTreeNested(");
    expect(todos).toContain("export function todoSubtree(");
    expect(todos).toContain("export function descendantStats(");
    expect(todos).toContain("export const TODO_DEPTH_ERROR");
  });

  it("日历普通分桶只展示顶层条目，计划日期是今天的子项显示在今天的格子里", () => {
    expect(calendar).toContain("items.filter((item) => !item.parent_id)");
    expect(calendar).toContain("plannedTodayItems(plannedItems, today)");
    expect(calendar).toContain("mergeMyDayIntoDay(");
  });
});

describe("多层子项：清单页与详情页", () => {
  it("清单页按嵌套树逐层渲染同一 listRow", () => {
    expect(page).toContain("const { tree, nestedRoots } = useMemo(() => {");
    expect(page).toContain("const nestedRoots = new Map(");
    expect(page).toContain("buildTodoTreeNested(ordered)");
    expect(page.match(/buildTodoTreeNested\(ordered\)/g)).toHaveLength(1);
    expect(page).toContain("const renderNodeChildren = (node: TodoNode) => {");
    expect(page).toContain("const renderNodeBranch = (node: TodoNode) => {");
    expect(page).toContain("{rootNode && renderNodeChildren(rootNode)}");
    expect(page).toContain("items={items}");
  });

  it("详情页只列出直接子项，并在任意层级添加/排序/删除", () => {
    expect(detail).toContain("items: TodoItem[];");
    expect(detail).toContain("todoSubtree(items, item.id)");
    expect(detail).toContain("for (const node of rootChildren)");
    expect(detail).not.toContain("descendantStats");
    expect(detail).not.toContain("todo-children");
    expect(detail).toContain("TODO_MAX_DEPTH");
    expect(detail).toContain("TODO_DEPTH_ERROR");
    expect(detail).toContain("const renderChildBranch = (");
    expect(detail).toContain("data-todo-parent={parentId}");
    expect(detail).toContain("row.dataset.todoParent === parentId");
    expect(detail).toContain("service.reorderTodoChildren(parentId, next)");
    expect(detail).toContain('aria-label="添加子项"');
    expect(detail).toContain("setSubTargetId(child.id)");
    expect(detail).toContain(
      "service.createTodo({ title, parent_id: effectiveSubTargetId })",
    );
    expect(detail).toContain("disabled={busy || !canAddBelow}");
    expect(detail).toContain('aria-label="取消指定父项"');
    expect(detail).toContain('data-tip="打开子项详情"');
    expect(detail).toContain("onClick={() => onOpenChild(child)}");
    expect(detail).toContain("onClick={() => onDelete(child)}");
  });

  it("子项行容器与目标提示有独立样式", () => {
    expect(styles).toContain(".todo-detail-branch { display: block; }");
    expect(styles).toContain(".todo-sub-target {");
  });
});

describe("多层子项：浏览器演示模式", () => {
  it("演示数据含第二层子项，完成级联与删除覆盖整棵子树", () => {
    expect(service).toContain('demoItem("demo-paper-pangu-notes"');
    expect(service).toContain("function demoDescendantIds(");
    expect(service).toContain(
      "for (const childId of demoDescendantIds(items, id))",
    );
    expect(service).toContain(
      "const ids = new Set([id, ...demoDescendantIds(items, id)]);",
    );
    expect(service).toContain("let parentId = item.parent_id;");
  });
});

describe("多层子项：文档", () => {
  it("README 与 CHANGELOG 说明多层限制且不再写一层子项", () => {
    expect(readme).toContain("含顶层最多 5 层");
    expect(readme).toContain("每个父项最多 100 个直接子项");
    expect(readme).not.toContain("子项只允许一层");
    expect(changelog).toContain("子项支持多层嵌套");
    expect(changelog).toContain("schema 仍为 v6、IPC 不变");
  });
});
