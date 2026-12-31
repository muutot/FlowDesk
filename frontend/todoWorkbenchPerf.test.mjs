import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const read = (name) =>
  readFileSync(fileURLToPath(new URL("./" + name, import.meta.url)), "utf8");

const workbench = read("TodoWorkbench.tsx");
const model = read("useTodoListModel.ts");
const page = read("TodoPage.tsx");

describe("待办列表与工作台渲染热路径", () => {
  it("工作台按 items 记忆化统计、树、根统计与到期分桶", () => {
    expect(workbench).toMatch(
      /const \{ stats, tree, rootStats, dueToday, upcoming \} = useMemo\(/,
    );
    expect(workbench).toContain("}, [items, nowMinute]);");
    expect(workbench).toMatch(
      /useMemo\(\(\) => \{[\s\S]*?const tree = buildTodoTree\(items\);/,
    );
  });

  it("拖动开始时缓存行矩形，pointermove 不再每次查询 DOM", () => {
    expect(workbench).toContain("cacheDragRowRects(");
    expect(
      workbench.match(
        /querySelectorAll<HTMLElement>\("li\.todo-my-day-row\[data-todo-id\]"\)/g,
      ) ?? [],
    ).toHaveLength(1);
    expect(workbench).toMatch(/onMove = \(event: PointerEvent\)/);
    expect(workbench).toContain("requestAnimationFrame(");
    expect(workbench).toContain("cancelAnimationFrame(");
  });

  it("列表模型记忆化 stats 与 detailNav", () => {
    expect(model).toMatch(
      /const stats = useMemo\(\(\) => todoStats\(items, now\)/,
    );
    expect(model).toMatch(/const detailNav = useMemo\(/);
  });

  it("TodoPage 提供稳定的 onReorder 回调", () => {
    expect(page).toMatch(/const handleReorder = useCallback\(/);
    expect(page).toContain("onReorder={handleReorder}");
    expect(page).not.toContain("onReorder={(id, targetIndex) =>");
  });
});
