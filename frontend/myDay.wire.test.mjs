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
const calendar = fs.readFileSync(
  new URL("./TodoCalendar.tsx", import.meta.url),
  "utf8",
);
const css = fs.readFileSync(new URL("./styles.css", import.meta.url), "utf8");
const app = fs.readFileSync(new URL("./App.tsx", import.meta.url), "utf8");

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
    expect(page).toContain("toggleMyDaySelection(prev, item.id)");
  });

  it("工作台显示今天与昨日待整理，保留原四个页签并新增会议页签", () => {
    expect(workbench).toContain('title="我的今天"');
    expect(workbench).toContain('eyebrow="MY TODAY"');
    expect(workbench).toContain('title="昨日待整理"');
    expect(workbench).toContain('eyebrow="CARRY OVER"');
    expect(workbench).toContain("aria-label={`加入今天：${item.title}`}");
    expect(workbench).toContain("onToggleFocus?.(item.id)");
    expect(page).toMatch(
      /type TodoTab =\s*\|\s*"workbench"\s*\|\s*"calendar"\s*\|\s*"quadrants"\s*\|\s*"list"\s*\|\s*"archive"\s*\|\s*"meetings";/,
    );
    expect(page).toContain('{ key: "archive", label: "归档", icon: Archive }');
    expect(page).toContain('{ key: "meetings", label: "会议"');
    expect(css).toContain(".todo-my-day-grid {");
    expect(css).toContain(".todo-my-day-actions {");
  });

  it("我的今天通过行首拖动手柄手动排序，只改本地 selectedIds 顺序", () => {
    expect(workbench).toContain(
      "onReorder?: (id: string, targetIndex: number) => void;",
    );
    expect(workbench).toContain("GripVertical");
    expect(workbench).toContain('className="todo-drag-handle"');
    expect(workbench).toContain(
      "aria-label={`拖动排序：${item.title}，第 ${index + 1} 项，共 ${total} 项`}",
    );
    expect(workbench).toContain('aria-keyshortcuts="ArrowUp ArrowDown"');
    expect(workbench).toContain(
      "onPointerDown={(e) => onDragHandlePointerDown(e, item)}",
    );
    expect(workbench).toContain("list.setPointerCapture(event.pointerId)");
    expect(workbench).toContain("reorderByTargetIndex");
    expect(workbench).toContain(
      'list.querySelectorAll<HTMLElement>("li.todo-my-day-row[data-todo-id]")',
    );
    expect(workbench).toContain("onReorder?.(dragged, targetIndex)");
    // 键盘排序路径直接调用（不做可选链短路），并由纯函数决定目标索引与边界。
    expect(workbench).toContain("onReorder(item.id, targetIndex)");
    expect(workbench).not.toContain("onReorder?.(item.id, targetIndex)");
    expect(workbench).toContain("reorderTargetForKey(index, e.key, total)");
    expect(workbench).toContain(
      "if (draggingId.current || busy || total < 2 || !onReorder) return;",
    );
    expect(workbench).not.toContain("上移");
    expect(workbench).not.toContain("下移");
    expect(workbench).not.toContain("在今天的清单中上移");
    expect(workbench).not.toContain("在今天的清单中下移");
    expect(page).toContain(
      "reorderMyDaySelection(myDayView.state, targetIndex, id)",
    );
    expect(page).toMatch(
      /storeMyDay\(\s*reorderMyDaySelection\(myDayView\.state, targetIndex, id\),\s*\)/,
    );
    expect(workbench).not.toContain("sort_order");
    expect(page).not.toContain("setTodoSortOrder");
  });

  it("拖动中途选择变化会取消提交，高亮跟随预览槽位，指针态与读屏反馈有样式与接线", () => {
    // 按下时记录基线；移动中若选择集合已变（如第二根手指移出一行），取消手势而不是按旧快照提交。
    expect(workbench).toContain(
      "savedOrderRef.current = currentIdsRef.current;",
    );
    expect(workbench).toContain(
      "if (!sameIdOrder(currentIdsRef.current, savedOrderRef.current)) {",
    );
    expect(workbench).toContain("finishDrag(true);");
    expect(workbench).toContain("const finishDrag = (cancel = false) => {");
    expect(workbench).toContain("if (cancel || !dragged || !next) return;");
    expect(workbench).toContain(
      "if (!sameIdOrder(currentIdsRef.current, savedOrderRef.current)) return;",
    );
    expect(workbench).not.toContain(
      "next.length !== savedOrderRef.current.length",
    );
    expect(workbench).toContain(
      "if (targetIndex < 0 || targetIndex >= currentIdsRef.current.length) return;",
    );
    // 高亮按预览后的目标槽位 id 计算，避免切到被拖行自身后反复翻转。
    expect(workbench).toContain("setDropTargetId(next[targetIndex] ?? null);");
    expect(workbench).not.toContain("rows[targetIndex].dataset.todoId");
    // 拖动时给手柄和整张列表加 grabbing 指针态，结束时清除。
    expect(workbench).toContain("setDraggingHandleId(item.id);");
    expect(workbench).toContain("setDraggingHandleId(null);");
    expect(workbench).toMatch(
      /data-todo-drag-pointer=\{\s*draggingHandleId === item\.id \? "true" : undefined\s*\}/,
    );
    expect(workbench).toMatch(
      /"todo-list" \+ \(draggingHandleId \? " todo-list-dragging" : ""\)/,
    );
    expect(css).toContain(
      ".todo-list.todo-list-dragging, .todo-list.todo-list-dragging * { cursor: grabbing; }",
    );
    // 键盘排序后在新 DOM 顺序上重新锚定聚焦提示。
    expect(workbench).toContain('import { refreshTip } from "./tip";');
    expect(workbench).toContain("tipSyncRef.current = true;");
    expect(workbench).toMatch(
      /useLayoutEffect\(\(\) => \{\s*if \(!tipSyncRef\.current\) return;\s*tipSyncRef\.current = false;\s*refreshTip\(\);\s*\}, \[selectedItems\]\);/,
    );
    // 排序结果与边界无操作通过 polite 状态区播报，播报区视觉隐藏。
    expect(workbench).toContain('role="status"');
    expect(workbench).toContain('aria-live="polite"');
    expect(workbench).toContain(
      "已将「${title}」移到第 ${index + 1} 项，共 ${total} 项",
    );
    expect(workbench).toContain(
      '`「${item.title}」已在${e.key === "ArrowUp" ? "最前" : "最后"}`',
    );
    expect(css).toContain(".todo-reorder-status {");
    expect(css).toMatch(
      /\.todo-reorder-status \{[^}]*clip-path:\s*inset\(50%\)/,
    );
    // 浅色主题的拖放目标保留边框高亮。
    expect(css).toContain(
      ':root[data-theme="light"] .todo-row.drop-target { border-color: var(--accent-blue); background: rgba(86,156,214,.14); }',
    );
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
    expect(page).toContain("{rowActions(item, inMyDay)}");
    expect(page).toContain(
      "listRow(node.item, children, expandedParents.includes(node.item.id))",
    );
    expect(page).not.toContain("item.parent_id === null");
  });

  it("清单行加入今天有可见反馈：按下态按钮与提示", () => {
    expect(page).toContain('className="todo-my-day-toggle"');
    expect(page).toContain("aria-pressed={inMyDay}");
    expect(page).toContain("CalendarCheck");
    expect(page).toContain("CalendarPlus");
    expect(page).toContain("已加入我的今天，可在「日历」查看");
    expect(page).toContain("已移出我的今天");
    expect(page).toContain("onToast?.(");
    expect(app).toContain("onToast={setToast}");
    expect(css).toContain(
      '.todo-actions button.todo-my-day-toggle[aria-pressed="true"] {',
    );
  });

  it("拖动手柄不引入计时器、轮询或动画，指针监听随组件卸载清理", () => {
    expect(workbench).not.toContain("setInterval");
    expect(workbench).not.toContain("setTimeout");
    expect(workbench).not.toContain("animate(");
    expect(workbench).toContain(
      'window.addEventListener("pointermove", onMove, { passive: false })',
    );
    expect(workbench).toContain('window.addEventListener("pointerup", onUp)');
    expect(workbench).toContain(
      'window.addEventListener("pointercancel", onCancel)',
    );
    expect(workbench).toContain('window.addEventListener("blur", onBlur)');
    expect(workbench).toContain(
      'window.removeEventListener("pointermove", onMove)',
    );
    expect(workbench).toContain(
      'window.removeEventListener("pointerup", onUp)',
    );
    expect(workbench).toContain(
      'window.removeEventListener("pointercancel", onCancel)',
    );
    expect(workbench).toContain('window.removeEventListener("blur", onBlur)');
    // Idle pointer movement returns before touching the list or state.
    expect(workbench).toContain("dragPointerId.current !== event.pointerId");
    expect(workbench).toContain(
      "Math.abs(event.clientY - dragStartY.current) < 4",
    );
    expect(page).not.toContain("animate(");
  });

  it("我的今天每行单行显示：手柄与标题同行，右侧按钮不换行，窄屏回退", () => {
    expect(workbench).toContain('className="todo-body todo-my-day-body"');
    expect(workbench).toContain('className="todo-drag-handle"');
    expect(workbench).toContain("todo-my-day-focus");
    expect(css).toMatch(
      /\.todo-my-day-row \.todo-my-day-body \{[^}]*flex-direction:\s*row/,
    );
    expect(css).toMatch(
      /\.todo-my-day-row \.todo-my-day-body \{[^}]*text-align:\s*left/,
    );
    expect(css).toMatch(
      /\.todo-my-day-row \.todo-my-day-body b \{[^}]*flex:\s*1 1 auto[^}]*min-width:\s*0/,
    );
    expect(css).toMatch(/\.todo-my-day-actions \{[^}]*flex-wrap:\s*nowrap/);
    expect(css).toMatch(
      /\.todo-my-day-row \.todo-my-day-body small \{[^}]*flex:\s*0 0 auto[^}]*white-space:\s*nowrap/,
    );
    // 省略号来自通用标题规则；单行布局依赖它截断过长标题。
    const titleRule = css.match(/\.todo-body b\s*\{([^}]*)\}/)?.[1] ?? "";
    expect(titleRule).toMatch(/overflow:\s*hidden/);
    expect(titleRule).toMatch(/text-overflow:\s*ellipsis/);
    expect(titleRule).toMatch(/white-space:\s*nowrap/);
    // 窄屏浏览器预览允许操作按钮换到下一行，手柄与标题留在第一行。
    expect(css).toMatch(
      /@media \(max-width: 640px\) \{[\s\S]*?\.todo-row\.todo-my-day-row \{ flex-wrap: wrap; \}/,
    );
    expect(css).toMatch(
      /@media \(max-width: 640px\) \{[\s\S]*?\.todo-my-day-row \.todo-my-day-body \{ flex: 1 1 0; \}/,
    );
    // 两列「我的今天」在 1280px 以下改为单列，避免标题被按钮挤成几个字。
    expect(css).toMatch(
      /@media \(max-width: 1280px\) \{\s*\.todo-my-day-grid \{ grid-template-columns: minmax\(0, 1fr\); \}/,
    );
  });

  it("日历在今天显示我的今天（含子项）与重点，拖放成功后才移出选择", () => {
    const calendarStart = page.indexOf("<TodoCalendar");
    expect(calendarStart).toBeGreaterThanOrEqual(0);
    const calendarEnd = page.indexOf("/>", calendarStart);
    expect(calendarEnd).toBeGreaterThan(calendarStart);
    const calendarBlock = page.slice(calendarStart, calendarEnd + 2);
    expect(calendarBlock).toContain(
      "selectedIds={myDayView.state.selectedIds}",
    );
    expect(calendarBlock).toContain("focusIds={myDayView.state.focusIds}");
    expect(calendarBlock).toMatch(
      /onRemoveFromMyDay=\{\(id\)\s*=>[\s\S]*removeMyDaySelection\(prev,\s*id\)/,
    );
    expect(calendarBlock).toMatch(/onMove=\{\(item,\s*day\)\s*=>\s*run\(/);
    expect(calendar).toContain("myDaySelectedItems(items, selectedIds)");
    expect(calendar).toMatch(
      /mergeMyDayIntoDay\(\s*day,\s*today,\s*buckets\.get\(day\) \?\? \[\],\s*myDayItems,?\s*\)/,
    );
    expect(calendar).toContain("resolveCalendarDrop(");
    expect(calendar).toContain("performCalendarDrop(");
    expect(calendar).toContain(
      'e.dataTransfer.setData("application/x-todo-day", day)',
    );
    expect(calendar).toContain("todo-cal-focus");
    expect(calendar).toContain("todo-cal-myday");
    expect(calendar).toContain('className="todo-cal-unplan"');
    expect(calendar).toContain('className="todo-cal-unplan-day"');
    expect(calendar.match(/onRemoveFromMyDay\?\.\(item\.id\)/g)).toHaveLength(
      2,
    );
    expect(calendar.match(/data-tip="移出今天，不改截止日期"/g)).toHaveLength(
      2,
    );
    expect(calendar).toContain("移出今天：${item.title}");
    expect(css).toContain(".todo-cal-chip.my-day,");
    expect(css).toContain(".todo-legend-spine");
    expect(css).toContain(".todo-cal-unplan {");
    expect(css).toContain(".todo-cal-unplan-day {");
    expect(css).toContain(".todo-legend-focus");
  });
});
