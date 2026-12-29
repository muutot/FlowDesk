import { describe, expect, it } from "vitest";
import fs from "node:fs";
import { readModuleSources } from "./sourceFiles.mjs";
import { todoPageSource } from "./todoPageSource.mjs";
import { todoDetailSource } from "./todoDetailSource.mjs";

const read = (name) =>
  fs.readFileSync(new URL(`./${name}`, import.meta.url), "utf8");
const page = todoPageSource;
const detail = todoDetailSource;
const picker = read("TodoParentPicker.tsx");
const todos = readModuleSources(new URL("./todos.ts", import.meta.url));
const types = read("types.ts");
const service = readModuleSources(new URL("./service.ts", import.meta.url));
const styles = read("styles.css");
const readme = read("../README.md");

describe("修改父项：纯函数与 IPC 补丁", () => {
  it("前端镜像后端的父项校验规则", () => {
    expect(todos).toContain("export const TODO_MAX_CHILDREN = 100;");
    expect(todos).toContain("export const TODO_MAX_ITEMS = 500;");
    expect(todos).toContain(
      'export const TODO_CYCLE_ERROR = "待办文件存在循环引用";',
    );
    expect(todos).toContain(
      'export const TODO_FULL_ERROR = "待办数量已达上限 500 条";',
    );
    expect(todos).toContain("export function todoSubtreeHeight(");
    expect(todos).toContain("export function isTodoDescendant(");
    expect(todos).toContain("export function reparentTodoError(");
    expect(todos).toContain("export function todoParentTree(");
    expect(todos).toContain("export function todoParentOptions(");
    expect(todos).toContain("export function todoParentCounts(");
    expect(todos).toContain("export function todoParentTopBlockedReason(");
    expect(todos).toContain("export function filterTodoParentTree(");
    expect(todos).toContain("export function todoParentAncestorIds(");
    expect(todos).toContain("export function flattenTodoParentRows(");
    expect(todos).toContain("export function resolveTodoParentDrop(");
    expect(types).toContain("parent_id?: string | null;");
    expect(todos).toContain(
      "if (parent !== item.parent_id) next.parent_id = parent;",
    );
  });

  it("详情草稿携带父项，校验使用草稿里的新父项", () => {
    expect(detail).toContain('parent_id: item.parent_id ?? "",');
    expect(detail).toContain("const nextParentId = draft.parent_id || null;");
    expect(detail).toContain("const parentError = reparentTodoError(");
    expect(detail).toContain(
      "nextParentId,\n        draft.repeat_rule || null,",
    );
    expect(detail).toContain(
      "validateTodoRepeat(\n      draft.repeat_rule,\n      draft.due_date,\n      nextParentId !== null,\n    )",
    );
    expect(detail).toContain("onReparented?.(patch.parent_id)");
  });

  it("详情页提供可搜索的层级父项选择器，完成/归档条目只读", () => {
    expect(detail).toContain("todoParentTree(");
    expect(detail).toContain(
      "draft.repeat_rule || null,\n        parentCounts,",
    );
    expect(detail).toContain("todoParentTopBlockedReason(item, parentCounts)");
    expect(detail).toContain("<TodoParentPicker");
    expect(detail).toContain('ariaLabel="父项"');
    expect(detail).toContain('searchPlaceholder="搜索父项标题"');
    expect(detail).toContain("topDisabledReason={topDisabledReason}");
    expect(detail).toContain("const selectedParentTitle = draft.parent_id");
    expect(detail).toContain("fallbackTitle={selectedParentTitle}");
    expect(detail).toContain("setDraft({ ...draft, parent_id: next })");
    expect(detail).toContain("已完成或已归档的待办不能修改父项");
    expect(detail).toContain("重复任务需先取消重复");
  });

  it("父项选择器默认折叠，点击箭头逐级展开并支持搜索", () => {
    expect(picker).toContain('const TODO_PARENT_TOP_LABEL = "无（顶层）";');
    expect(picker).toContain("buildTodoParentMenuRows");
    expect(picker).toContain("filterTodoParentTree(nodes, query)");
    expect(picker).toContain("openTodoParentExpansion(nodes, value)");
    expect(picker).toContain("todoParentAncestorIds(nodes, value)");
    expect(picker).toContain("firstTodoParentMatch(rows, query)");
    expect(picker).toContain(
      'document.addEventListener("keydown", onDocumentKeyDown)',
    );
    expect(picker).toContain("resetTodoParentSearch");
    expect(picker).toContain("toggleTodoParentExpansion");
    expect(picker).toContain("flattenTodoParentRows(filtered, isExpanded)");
    expect(picker).toContain(
      "searchOverrides.get(id) ?? searchDefaultExpanded.has(id)",
    );
    expect(picker).toContain('role="tree"');
    expect(picker).toContain('role="treeitem"');
    expect(picker).toContain("aria-level={node.depth}");
    expect(picker).toContain(
      "aria-expanded={hasChildren ? expanded : undefined}",
    );
    expect(picker).toContain('aria-haspopup="tree"');
    expect(picker).toContain("selectable: !topDisabledReason");
    expect(picker).toContain("nextTodoParentFocusIndex");
    expect(picker).toContain("event.nativeEvent.isComposing");
    expect(picker).toContain("createPortal(menu, document.body)");
  });

  it("清单页按拖动落点提交 parent_id 并支持设为顶层", () => {
    expect(page).toContain("resolveTodoParentDrop,");
    expect(page).toMatch(
      /import \{[^}]*\btodoParentCounts\b[^}]*\} from "\.\/todos";/,
    );
    expect(page).toContain("todoParentCounts(summary)");
    expect(page).toContain("parentCounts={parentCounts}");
    expect(page).toContain("const onRowPointerDown = (");
    expect(page).toContain("isTodoRowDragTarget(event.target)");
    expect(page).toContain(
      "document.elementFromPoint(event.clientX, event.clientY)",
    );
    expect(page).toContain('hit?.closest?.("li.todo-row[data-todo-id]")');
    expect(page).toContain("service.updateTodo(id, { parent_id: parentId })");
    expect(page).toContain("data-todo-drop=");
    expect(page).toContain("data-todo-dragging=");
    expect(page).toContain("data-todo-root-drop");
    expect(page).toContain("data-window-drag-block");
    expect(page).toContain("拖到此处设为顶层");
    expect(page).toContain("松开设为子项");
    expect(page).toContain("ref={listRef}");
    expect(page).toContain("onReparented={(parentId) => {");
    // No handle button in front of list rows: the row itself starts the drag.
    expect(page).not.toContain("todo-list-drag-handle");
    expect(page).not.toContain("GripVertical");
  });

  it("清单页从空白处拖动可调整同级顺序", () => {
    expect(todos).toContain("export function reorderIdsByPosition(");
    expect(todos).toContain("export function todoRowDropZone(");
    expect(todos).toContain("export function isTodoRowDragTarget(");
    expect(page).toContain("compareTodoBySavedOrder,");
    expect(page).toContain("reorderIdsByPosition,");
    expect(page).toContain("todoRowDropZone,");
    expect(page).toContain("commitSiblingReorder");
    expect(page).toContain("const onRowPointerDown = (");
    expect(page).toContain("service.reorderTopLevelTodos(next)");
    expect(page).toContain("service.reorderTodoChildren(parentId, next)");
    expect(page).toContain("service.getTodoSubtrees([parentId])");
    expect(page).toContain('sortByRef.current === "smart"');
    expect(page).toContain("data-todo-draggable=");
    expect(page).toContain("todo-list-dragging");
    expect(page).toContain("todo-reorder-status");
    expect(service).toContain("export async function reorderTopLevelTodos(");
    expect(service).toContain("demoActiveOrder(");
    expect(service).toContain('invoke<TodoItem[]>("reorder_todo_roots"');
  });

  it("演示模式同样校验并前置新子项", () => {
    expect(service).toContain(
      "reparentTodoError(store, id, nextParent, nextRepeat)",
    );
    expect(service).toContain("item.sort_order = 0;");
    expect(service).toContain("validateTodoRepeat(");
  });

  it("拖动与父项字段有独立样式", () => {
    expect(styles).toContain('.todo-row[data-todo-drop="child"]');
    expect(styles).toContain('.todo-row[data-todo-drop="before"]::before');
    expect(styles).toContain('.todo-row[data-todo-drop="after"]::after');
    expect(styles).toContain('.todo-row[data-todo-draggable="true"]');
    expect(styles).toContain(".todo-drop-label {");
    expect(styles).toContain(".todo-root-drop {");
    expect(styles).toContain(".todo-root-drop.over {");
    expect(styles).toContain(".todo-field-hint {");
    expect(styles).toContain(".todo-parent-row {");
    expect(styles).toContain(".app-sort-menu button.todo-parent-toggle {");
    expect(styles).toContain(".app-sort-menu button.todo-parent-option {");
    expect(styles).toContain(".app-sort-menu button.unavailable {");
    expect(styles).toContain(
      ".app-sort-trigger:active:not(:disabled) { transform: none; }",
    );
    expect(styles).toMatch(/\.fg-tip\s*\{[^}]*z-index:\s*1100/);
  });

  it("README 说明修改父项与拖动层级", () => {
    expect(readme).toContain("详情页「父项」选择器");
    expect(readme).toContain("按层级逐级展开");
    expect(readme).toContain("拖到顶部「拖到此处设为顶层」区域");
  });
});
