import { describe, expect, it } from "vitest";
import fs from "node:fs";

const page = fs.readFileSync(
  new URL("./TodoPage.tsx", import.meta.url),
  "utf8",
);
const workbench = fs.readFileSync(
  new URL("./TodoWorkbench.tsx", import.meta.url),
  "utf8",
);
const css = fs.readFileSync(new URL("./styles.css", import.meta.url), "utf8");

describe("我的今天接线", () => {
  it("本地选择只写入 localStorage，演示模式不写", () => {
    expect(page).toContain('from "./myDay"');
    expect(page).toContain(
      "parseMyDayState(localStorage.getItem(TODO_MY_DAY_KEY))",
    );
    expect(page).toContain(
      "localStorage.setItem(TODO_MY_DAY_KEY, formatMyDayState(next))",
    );
    expect(page).toContain("if (service.todosDemo) return;");
    expect(page).toContain("reconcileLoadedMyDay(myDay, items, itemsLoaded)");
    expect(page).toContain("toggleMyDaySelection(myDayView.state, item.id)");
  });

  it("工作台显示今天与昨日待整理，保留原四个页签并新增会议页签", () => {
    expect(workbench).toContain('title="我的今天"');
    expect(workbench).toContain('eyebrow="MY TODAY"');
    expect(workbench).toContain('title="昨日待整理"');
    expect(workbench).toContain('eyebrow="CARRY OVER"');
    expect(workbench).toContain("aria-label={`加入今天：${item.title}`}");
    expect(workbench).toContain("onToggleFocus?.(item.id)");
    expect(page).toContain(
      'type TodoTab = "workbench" | "calendar" | "quadrants" | "list" | "meetings"',
    );
    expect(page).toContain('{ key: "meetings", label: "会议"');
    expect(css).toContain(".todo-my-day-grid {");
    expect(css).toContain(".todo-my-day-actions {");
  });

  it("我的今天通过上移/下移按钮手动排序，只改本地 selectedIds 顺序", () => {
    expect(workbench).toContain(
      "onReorder?: (id: string, targetIndex: number) => void;",
    );
    expect(workbench).toContain("onReorder?.(item.id, index - 1)");
    expect(workbench).toContain("onReorder?.(item.id, index + 1)");
    expect(workbench).toContain("aria-label={`上移：${item.title}`}");
    expect(workbench).toContain("aria-label={`下移：${item.title}`}");
    expect(workbench).toContain("disabled={index === 0}");
    expect(workbench).toContain("selectedItems.map((item, index) =>");
    expect(page).toContain(
      "reorderMyDaySelection(myDayView.state, targetIndex, id)",
    );
    expect(page).toContain(
      "storeMyDay(\n                reorderMyDaySelection(myDayView.state, targetIndex, id),\n              )",
    );
    expect(css).toContain(".todo-my-day-actions button:disabled {");
    expect(workbench).not.toContain("sort_order");
    expect(page).not.toContain("setTodoSortOrder");
  });

  it("我的今天显示预估负荷但不设置任意容量阈值", () => {
    expect(workbench).toContain('from "./myDay"');
    expect(workbench).toContain("myDayEstimatedMinutes(selectedItems)");
    expect(workbench).toContain("aria-label={selectedLabel}");
    expect(workbench).toContain("预估 {selectedMinutes} 分钟");
    expect(workbench).not.toContain("overload");
    expect(workbench).not.toContain("budget");
  });

  it("新待办在刷新后加入今天，避免旧 items 清掉新 ID", () => {
    expect(page).toContain(
      "const joinMyDay = quickAddJoinMyDay && quickAddCanJoinMyDay;",
    );
    expect(page).toContain(".then((created) => {");
    expect(page).toContain("return reload().then(() => {");
    expect(page).toContain("if (joinMyDay && canJoinMyDay(created))");
    expect(page).toContain(
      "storeMyDay((prev) => toggleMyDaySelection(prev, created.id));",
    );
    expect(page).toContain('aria-label="保存并加入我的今天"');
  });

  it("到期行可直接加入今天或完成，未来截止行仍只读", () => {
    expect(workbench).toContain("onToggleJoin?: (id: string) => void;");
    expect(workbench).toContain("onComplete?: (id: string) => void;");
    expect(workbench).toContain("disabled={busy || !canJoinMyDay(parent)}");
    expect(workbench).toContain("aria-label={`标记为已完成：${parent.title}`}");
    expect(workbench).toContain("dueToday.map((entry) => row(entry, true))");
    expect(workbench).toContain("upcoming.map((entry) => row(entry))");
    expect(page).toContain("selectedIds={myDayView.state.selectedIds}");
    expect(page).toContain("onToggleJoin={(id) =>");
    expect(page).toContain(
      "storeMyDay(toggleMyDaySelection(myDayView.state, id))",
    );
    expect(css).toContain(".todo-workbench-actions {");
    expect(css).toContain(".todo-workbench-actions button:disabled {");
  });

  it("清单子项行与父项共用行操作，可直接加入今天", () => {
    expect(page).toContain("{canJoinMyDay(item) && (");
    expect(page).toContain("{rowActions(item)}");
    expect(page).toContain(
      "listRow(node.item, children, expandedParents.includes(node.item.id))",
    );
    expect(page).not.toContain("item.parent_id === null");
  });

  it("新功能不引入计时器、订阅或动画", () => {
    expect(workbench).not.toContain("setInterval");
    expect(workbench).not.toContain("addEventListener");
    expect(workbench).not.toContain("animate(");
    expect(workbench).not.toContain("useEffect");
    expect(page).not.toContain("animate(");
  });
});
