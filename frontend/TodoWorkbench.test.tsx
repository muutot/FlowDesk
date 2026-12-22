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
