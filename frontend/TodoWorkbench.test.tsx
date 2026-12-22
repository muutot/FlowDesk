import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import TodoWorkbench from "./TodoWorkbench";
import type { TodoItem } from "./types";

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date(2026, 11, 22, 12, 0));
});
afterEach(() => {
  vi.useRealTimers();
});

const item = (id: string, extra: Partial<TodoItem> = {}): TodoItem => ({
  id,
  title: id,
  notes: "",
  done: false,
  archived: false,
  created_at: "2026-12-01T09:00:00+08:00",
  done_at: null,
  due_date: null,
  due_time: null,
  repeat_rule: null,
  duration_minutes: null,
  reminder_lead_seconds: null,
  priority: 0,
  tags: [],
  parent_id: null,
  progress: [],
  ...extra,
});

describe("工作台「我的今天」单行行", () => {
  const focus = item("focus", {
    title: "重点任务",
    due_date: "2026-12-31",
    due_time: "18:00:00",
  });
  const plain = item("plain", { title: "普通任务" });
  const html = renderToStaticMarkup(
    <TodoWorkbench
      items={[focus, plain]}
      onOpen={() => {}}
      selectedIds={["focus", "plain"]}
      selectedItems={[focus, plain]}
      focusIds={["focus"]}
    />,
  );

  it("标题、截止日期、重点星标与操作按钮在同一个单行结构里", () => {
    expect(html).toContain('class="todo-row todo-my-day-row"');
    expect(html).toContain('class="todo-body todo-my-day-body"');
    expect(html).toContain("todo-my-day-focus");
    expect(html).toContain("todo-my-day-actions");
    expect(html).toContain("上移");
    expect(html).toContain("下移");
    expect(html).toContain("重点");
    expect(html).toContain("移出");
  });

  it("打开按钮与重点按钮的无障碍名称包含今日重点状态", () => {
    expect(html).toContain('aria-label="打开待办：重点任务，今日重点"');
    expect(html).toContain('aria-label="打开待办：普通任务"');
    expect(html).toContain('aria-label="取消今日重点：重点任务"');
    expect(html).toContain('aria-label="设为今日重点：普通任务"');
  });
});

describe("工作台提示收进悬浮弹窗", () => {
  const focus = item("focus", { title: "重点任务", due_date: "2026-12-31" });
  const due = item("due", { title: "今日到期", due_date: "2026-12-22" });
  const leftover = item("leftover", { title: "昨日任务" });
  // Render inside each test so the fake clock in beforeEach applies before the
  // workbench buckets items into due-today vs upcoming.
  const render = () =>
    renderToStaticMarkup(
      <TodoWorkbench
        items={[focus, due, leftover]}
        onOpen={() => {}}
        selectedIds={["focus"]}
        selectedItems={[focus]}
        leftoverItems={[leftover]}
      />,
    );

  it("面板说明不再常显，改为标题旁 info 按钮上的共享悬浮提示", () => {
    const html = render();
    expect(html).not.toContain('class="note"');
    expect(html).toContain('class="panel-title-row"');
    expect(html).toContain('class="panel-hint" aria-label="我的今天说明"');
    expect(html).toContain('class="panel-hint" aria-label="今天与逾期说明"');
    expect(html).toContain(
      'data-tip="这是本地当天选择；加入和移出都不会修改截止日期，未做完的选择次日进入待整理。用「上移/下移」调整执行顺序。"',
    );
    expect(html).toContain(
      'data-tip="截止日期算到当天结束；填了截止时间的条目过了那一刻即算逾期。"',
    );
  });

  it("行内操作按钮使用自绘 data-tip，不渲染浏览器原生 title 属性", () => {
    const html = render();
    expect(html).toContain('data-tip="只改本地今天选择，不改截止日期"');
    expect(html).toContain(
      'data-tip="完成会保留截止记录；重复任务按现有规则生成下一实例"',
    );
    expect(html).toContain('data-tip="最多选三项重点"');
    expect(html).toContain('data-tip="只移除当天选择，不改截止日期"');
    expect(html).toContain('data-tip="加入今天，不改截止日期"');
    expect(html).not.toContain(" title=");
  });

  it("日期回退警示仍保留为常显说明", () => {
    const clockBack = renderToStaticMarkup(
      <TodoWorkbench
        items={[focus]}
        onOpen={() => {}}
        selectedIds={["focus"]}
        selectedItems={[focus]}
        clockBack
      />,
    );
    expect(clockBack).toContain('class="note"');
    expect(clockBack).toContain("系统日期早于上次选择日期");
  });
});
