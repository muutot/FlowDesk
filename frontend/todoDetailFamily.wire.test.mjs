import { describe, expect, it } from "vitest";
import fs from "node:fs";
import { todoPageSource } from "./todoPageSource.mjs";
import { todoDetailSource } from "./todoDetailSource.mjs";

const read = (name) =>
  fs.readFileSync(new URL(`./${name}`, import.meta.url), "utf8");
const page = todoPageSource;
const detail = todoDetailSource;
const family = read("todoDetailFamily.ts");

describe("待办详情显示已完成子项：接线", () => {
  it("页面按摘要缺口按需拉取当前详情的家族，清单仍只读活动行", () => {
    expect(page).toContain(
      'import { mergeTodoDetailRows, todoDetailNeedsFamily } from "./todoDetailFamily";',
    );
    expect(page).toContain(
      "todoDetailNeedsFamily(detailId, items, familyExtras, summary)",
    );
    expect(page).toContain(".getTodoSubtrees([detailId])");
    // The old detail path handed active rows only to an active detail.
    expect(page).not.toContain("if (!detail || !detail.done) return items;");
    // Closing the detail drops the family copy so it cannot leak into a later
    // detail as a stale snapshot.
    expect(page).toContain(
      "setDetailExtras((prev) => (prev === null ? prev : null));",
    );
    // The main list keeps reading active rows only (plus the completed view).
    expect(page).toContain(
      "const listSource = completedView ? (completedItems ?? []) : items;",
    );
    expect(page).toContain("items={items}");
    // Only the detail receives the merged family rows.
    expect(page).toContain("items={detailItems}");
    expect(page).toContain("childrenLoading={detailFamilyLoading}");
  });

  it("按需家族行绑定到拉取时的详情 id，导航到其他详情时不复用旧快照", () => {
    expect(page).toContain(
      "const [detailExtras, setDetailExtras] = useState<{",
    );
    expect(page).toContain("forId: string;");
    expect(page).toContain("rows: TodoItem[];");
    expect(page).toContain("detailExtras && detailExtras.forId === detailId");
    expect(page).toContain("prev.forId === detailId &&");
    expect(page).toContain("{ forId: detailId, rows: fetched }");
    // Navigating from a parent detail to a finished child keeps the child row
    // on hand as the snapshot while its own family loads.
    expect(page).toContain(
      "detailExtras?.rows.find((row) => row.id === id) ??",
    );
  });

  it("详情的合并规则：只用活动行与按需家族行，不合并整表已完成/归档缓存", () => {
    expect(family).toContain(
      "export function mergeTodoDetailRows(\n  active: TodoItem[],\n  extras: TodoItem[],\n  detail?: TodoItem | null,\n): TodoItem[] {",
    );
    expect(family).toContain(
      "export function todoDetailNeedsFamily(\n  id: string,\n  active: TodoItem[],\n  extras: TodoItem[],\n  summary: TodoSummary | null,\n): boolean {",
    );
    expect(family).toContain(
      "for (const item of active) map.set(item.id, item);",
    );
    expect(family).toContain("if (detail) map.set(detail.id, detail);");
    expect(page).toContain("mergeTodoDetailRows(items, familyExtras, detail)");
    // Whole-table caches must not re-enter the detail rows.
    expect(page).not.toContain("mergeTodoDetailRows(items, detailExtras");
    expect(page).not.toContain(
      "mergeTodoDetailRows(items, detailExtras, completedItems",
    );
    // A root that left the active list always refreshes so writes to finished
    // rows show up instead of being served from a stale extras copy.
    expect(family).toContain(
      "if (!active.some((row) => row.id === id)) return true;",
    );
    expect(family).toContain("if (root.done || root.archived) return true;");
  });

  it("完成根待办或自动完成时详情保持挂载，等家族行回来再更新", () => {
    expect(page).toContain("const [detailSnapshot, setDetailSnapshot] =");
    expect(page).toContain(
      "const liveDetail = detailId ? (byId.get(detailId) ?? null) : null;",
    );
    expect(page).toContain(
      "detailSnapshot && detailSnapshot.id === detailId ? detailSnapshot : null",
    );
  });

  it("详情在加载中显示加载提示，完成后直接列出已完成/已归档子项", () => {
    expect(detail).toContain("childrenLoading?: boolean;");
    expect(detail).toContain("childrenLoading = false,");
    expect(detail).toContain(
      "`正在加载 ${hiddenChildCount} 个已完成或已归档子项…`",
    );
    expect(detail).toContain(
      "`另有 ${hiddenChildCount} 个已完成或已归档子项在「已完成」/「归档」中管理，不在这里加载。`",
    );
    expect(detail).toContain(
      "const hiddenChildCount = Math.max(0, stats.total - rootChildren.length);",
    );
  });

  it("已完成/已归档的子项与父项不能新增子项，列表未确认完整时不能拖动排序", () => {
    expect(detail).toContain(
      'const TODO_FINISHED_SUB_ERROR = "已完成或已归档的待办不能添加子项";',
    );
    expect(detail).toContain(
      "const childFinished = child.done || child.archived;",
    );
    expect(detail).toContain(
      "const canAddBelow = childNode.depth < TODO_MAX_DEPTH && !childFinished;",
    );
    expect(detail).toContain("disabled={busy || !canAddBelow}");
    expect(detail).toContain("if (subParentFinished) {");
    // Drag needs the summary, no refresh in flight and an exact count match.
    expect(detail).toContain("const childrenComplete =");
    expect(detail).toContain("childStats != null &&");
    expect(detail).toContain("!childrenLoading &&");
    expect(detail).toContain("rootChildren.length === stats.total;");
    expect(detail).toContain("!childrenComplete ||");
    expect(detail).toContain(
      "const dragDisabled = busy || siblingCount < 2 || !childrenComplete;",
    );
    expect(detail).toContain("disabled={dragDisabled}");
    expect(detail).not.toContain("childrenMismatch");
    // Finished children stay toggleable: unchecking reopens the row.
    expect(detail).toContain("service.setTodoDone(child.id, !child.done)");
    // A finished leaf does not invite splitting into sub-items.
    expect(detail).toContain('"已完成或已归档，不能再添加子项"');
  });
});
