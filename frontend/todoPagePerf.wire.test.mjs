import { describe, expect, it } from "vitest";
import fs from "node:fs";

const page = fs.readFileSync(
  new URL("./TodoPage.tsx", import.meta.url),
  "utf8",
);

describe("TodoPage 列表派生数据缓存与行渲染隔离", () => {
  it("搜索过滤、嵌套树只按各自输入 memo，且嵌套树只构建一次", () => {
    expect(page).toContain("const searched = useMemo(");
    expect(page).toContain("() => filterTodos(listSource, query),");
    expect(page).toMatch(
      /\[searched,\s*smartView,\s*activeFilter,\s*myDaySelectedIds,\s*todayKey\]/,
    );
    expect(page).toContain("const { tree, nestedRoots } = useMemo(() => {");
    expect(page.match(/buildTodoTreeNested\(ordered\)/g)).toHaveLength(1);
    expect(page).toContain("const nestedRoots = new Map(");
    expect(page).toContain("return { tree, nestedRoots };");
  });

  it("行组件使用 React.memo 并通过 Set 查询我的今天与显式 now", () => {
    expect(page).toContain("const TodoListRow = memo(function TodoListRow(");
    expect(page).toContain("const inMyDay = myDaySelectedIds.has(item.id);");
    expect(page).not.toContain("myDayView.state.selectedIds.includes(");
    expect(page).toContain("const now = new Date();");
    expect(page).toContain("dueState(item, now)");
    expect(page).toContain("formatDueLabel(item, now)");
    expect(page).toContain("todoStats(items, now)");
    expect(page).toContain("rowPointerDown");
  });

  it("周回顾数据与目标列表只在回顾弹窗打开时计算并 memo", () => {
    const reviewStart = page.indexOf(
      "const reviewData = useMemo<WeeklyReview>(",
    );
    const targetsStart = page.indexOf(
      "const reviewTargets: Record<WeeklyReviewStep, TodoItem[]> = useMemo(() => {",
    );
    expect(reviewStart).toBeGreaterThan(-1);
    expect(targetsStart).toBeGreaterThan(reviewStart);
    const reviewBlock = page.slice(reviewStart, targetsStart);
    expect(reviewBlock).toContain('dialog?.kind === "review"');
    expect(reviewBlock).toContain("weeklyReview(items, new Date())");
    const targetsBlock = page.slice(
      targetsStart,
      page.indexOf("const reviewTargetButton", targetsStart),
    );
    expect(targetsBlock).toContain('dialog?.kind !== "review"');
    expect(targetsBlock).toContain("[dialog?.kind, items, reviewData]");
  });
});
