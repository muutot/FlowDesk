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
  const leftover = item("leftover", { title: "昨日任务" });
  // Render inside each test so the fake clock in beforeEach applies first.
  const render = () =>
    renderToStaticMarkup(
      <TodoWorkbench
        items={[focus, plain, leftover]}
        onOpen={() => {}}
        selectedIds={["focus", "plain"]}
        selectedItems={[focus, plain]}
        leftoverItems={[leftover]}
        focusIds={["focus"]}
      />,
    );

  it("标题、截止日期、重点星标与操作按钮在同一个单行结构里", () => {
    const html = render();
    expect(html).toContain('class="todo-row todo-my-day-row"');
    expect(html).toContain('class="todo-body todo-my-day-body"');
    expect(html).toContain("todo-my-day-focus");
    expect(html).toContain("todo-my-day-actions");
    expect(html).toContain("重点");
    expect(html).toContain("移出");
    expect(html).not.toContain("上移");
    expect(html).not.toContain("下移");
  });

  it("选中行在行首渲染拖动手柄，昨日待整理行没有手柄", () => {
    const html = render();
    expect(html.match(/class="todo-drag-handle"/g) ?? []).toHaveLength(2);
    expect(html).toContain('aria-label="拖动排序：重点任务，第 1 项，共 2 项"');
    expect(html).toContain('aria-label="拖动排序：普通任务，第 2 项，共 2 项"');
    expect(html).not.toContain('aria-label="拖动排序：昨日任务');
    expect(html).toContain('data-todo-id="focus"');
    expect(html).not.toContain('data-todo-id="leftover"');
    const firstHandle = html.indexOf('class="todo-drag-handle"');
    const firstBody = html.indexOf('class="todo-body todo-my-day-body"');
    expect(firstHandle).toBeGreaterThanOrEqual(0);
    expect(firstHandle).toBeLessThan(firstBody);
    expect(html).toMatch(
      /<button[^>]*class="todo-drag-handle"[^>]*draggable="false"[^>]*>/,
    );
  });

  it("手柄声明方向键快捷键，静止时不带拖动指针标记，并提供读屏播报区域", () => {
    const html = render();
    const handles = html.match(/<button[^>]*class="todo-drag-handle"[^>]*>/g);
    expect(handles).toHaveLength(2);
    for (const handle of handles ?? []) {
      expect(handle).toContain('aria-keyshortcuts="ArrowUp ArrowDown"');
      expect(handle).not.toContain("data-todo-drag-pointer");
    }
    expect(html).toContain(
      '<p class="todo-reorder-status" role="status" aria-live="polite"></p>',
    );
    expect(html).not.toContain("todo-list-dragging");
  });

  it("只有一个选中条目或忙碌时禁用手柄", () => {
    const html = render();
    const single = renderToStaticMarkup(
      <TodoWorkbench
        items={[plain]}
        onOpen={() => {}}
        selectedIds={["plain"]}
        selectedItems={[plain]}
      />,
    );
    const singleHandle = single.match(
      /<button[^>]*class="todo-drag-handle"[^>]*>/,
    )?.[0];
    expect(singleHandle).toBeDefined();
    expect(singleHandle).toContain("disabled");
    const busyHtml = renderToStaticMarkup(
      <TodoWorkbench
        items={[focus, plain]}
        onOpen={() => {}}
        busy
        selectedIds={["focus", "plain"]}
        selectedItems={[focus, plain]}
      />,
    );
    const busyHandle = busyHtml.match(
      /<button[^>]*class="todo-drag-handle"[^>]*>/,
    )?.[0];
    expect(busyHandle).toBeDefined();
    expect(busyHandle).toContain("disabled");
    const enabledHandle = html.match(
      /<button[^>]*class="todo-drag-handle"[^>]*>/,
    )?.[0];
    expect(enabledHandle).toBeDefined();
    expect(enabledHandle).not.toContain("disabled");
  });

  it("打开按钮与重点按钮的无障碍名称包含今日重点状态", () => {
    const html = render();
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
      'data-tip="这是本地当天选择；加入和移出都不会修改截止日期，未做完的选择次日进入待整理。拖动条目左侧的手柄调整执行顺序，也可聚焦手柄后按 ↑ / ↓。"',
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
    expect(html).toContain('data-tip="按住拖动排序，或聚焦后按 ↑ / ↓ 调整"');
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

describe("工作台概览卡片与到期面板口径一致", () => {
  const cardCount = (html: string, label: string) => {
    const match = new RegExp(
      `<span>${label}</span>\\s*<strong>\\s*(\\d+)\\s*<small>条</small>`,
    ).exec(html);
    return Number(match?.[1] ?? NaN);
  };
  const panelCount = (html: string, title: string) => {
    const at = html.indexOf(`<h2>${title}</h2>`);
    expect(at).toBeGreaterThan(-1);
    const match = /<span class="panel-tag">(\d+) 条<\/span>/.exec(
      html.slice(at),
    );
    return Number(match?.[1] ?? NaN);
  };
  const render = (items: TodoItem[]) =>
    renderToStaticMarkup(<TodoWorkbench items={items} onOpen={() => {}} />);

  it("只有子项到期时卡片与面板都不计数", () => {
    const html = render([
      item("parent", { title: "无截止父项" }),
      item("child-today", {
        title: "子项今日",
        parent_id: "parent",
        due_date: "2026-12-22",
      }),
      item("child-overdue", {
        title: "子项昨日",
        parent_id: "parent",
        due_date: "2026-12-21",
      }),
      item("child-past-time", {
        title: "子项今日已过时刻",
        parent_id: "parent",
        due_date: "2026-12-22",
        due_time: "09:00:00",
      }),
      item("child-future", {
        title: "子项明日",
        parent_id: "parent",
        due_date: "2026-12-23",
      }),
    ]);
    expect(cardCount(html, "今天到期")).toBe(0);
    expect(cardCount(html, "已过期")).toBe(0);
    expect(panelCount(html, "今天与逾期")).toBe(0);
    expect(html).toContain("今天没有到期或逾期条目。");
    expect(panelCount(html, "接下来")).toBe(0);
    expect(html).toContain("没有设置未来截止日期的待办。");
  });

  it("根条目的今天、逾期与当天已过时刻合计匹配今天与逾期面板", () => {
    const items = [
      item("parent", { title: "父项无日期" }),
      item("root-today", {
        title: "根项今日全天",
        due_date: "2026-12-22",
      }),
      item("root-evening", {
        title: "根项今日傍晚",
        due_date: "2026-12-22",
        due_time: "18:00:00",
      }),
      item("root-overdue", {
        title: "根项昨日全天",
        due_date: "2026-12-21",
      }),
      item("root-past-time", {
        title: "根项今日已过时刻",
        due_date: "2026-12-22",
        due_time: "09:00:00",
      }),
      item("root-future", {
        title: "根项明日",
        due_date: "2026-12-23",
      }),
      item("root-later", {
        title: "根项下周",
        due_date: "2026-12-28",
      }),
      item("child-today", {
        title: "子项今日",
        parent_id: "parent",
        due_date: "2026-12-22",
      }),
      item("child-overdue", {
        title: "子项昨日",
        parent_id: "parent",
        due_date: "2026-12-21",
      }),
      item("child-future", {
        title: "子项明日",
        parent_id: "parent",
        due_date: "2026-12-23",
      }),
    ];
    const html = render(items);
    const dueTodayCard = cardCount(html, "今天到期");
    const overdueCard = cardCount(html, "已过期");
    const duePanel = panelCount(html, "今天与逾期");
    expect(dueTodayCard).toBe(2);
    expect(overdueCard).toBe(2);
    expect(dueTodayCard + overdueCard).toBe(duePanel);
    expect(html).toContain("根项今日全天");
    expect(html).toContain("根项今日傍晚");
    expect(html).toContain("根项昨日全天");
    expect(html).toContain("根项今日已过时刻");
    expect(html).not.toContain("子项今日");
    expect(html).not.toContain("子项昨日");
    expect(panelCount(html, "接下来")).toBe(2);
    expect(html).toContain("根项明日");
    expect(html).toContain("根项下周");
    expect(html).not.toContain("子项明日");
    // 待完成卡片仍统计全部条目（含子项），只有到期分桶按根条目对齐。
    expect(cardCount(html, "待完成")).toBe(items.length);
  });
});
