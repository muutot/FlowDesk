import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import TodoCalendar, {
  TodoCalendarChip,
  TodoCalendarDayCard,
} from "./TodoCalendar";
import {
  performCalendarDrop,
  reconcileMyDay,
  resolveCalendarDrop,
  type MyDayState,
} from "./myDay";
import { shiftDay, todayKeyOf, weekStart } from "./todos";
import type { TodoItem } from "./types";

// Freeze the clock so fixtures and the component's own `new Date()` agree even
// if the suite happens to run across local midnight.
const FIXED_NOW = new Date(2026, 11, 22, 12, 0);

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(FIXED_NOW);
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
  created_at: "2020-01-01T09:00:00+08:00",
  done_at: null,
  due_date: null,
  due_time: null,
  planned_date: null,
  repeat_rule: null,
  duration_minutes: null,
  reminder_lead_seconds: null,
  priority: 0,
  tags: [],
  parent_id: null,
  progress: [],
  ...extra,
});

const columnHtml = (html: string, day: string) => {
  const start = html.indexOf(`data-date="${day}"`);
  expect(start).toBeGreaterThanOrEqual(0);
  const next = html.indexOf('data-date="', start + 1);
  return html.slice(start, next < 0 ? undefined : next);
};

const chipMarkup = (html: string, id: string) => {
  const at = html.indexOf(`data-todo-id="${id}"`);
  expect(at).toBeGreaterThanOrEqual(0);
  const start = html.lastIndexOf("<button", at);
  const end = html.indexOf("</button>", at);
  return html.slice(start, end + "</button>".length);
};

const countOf = (text: string, needle: string) => text.split(needle).length - 1;

const allWeekItems = (): TodoItem[] => {
  const today = todayKeyOf(new Date());
  const start = weekStart(today);
  const otherDayInWeek = today === start ? shiftDay(today, 1) : start;
  return [
    item("due-today", { title: "今日到期", due_date: today }),
    item("parent", { title: "父项", due_date: shiftDay(today, 20) }),
    item("selected-child", {
      title: "子项计划",
      parent_id: "parent",
      due_date: otherDayInWeek,
      planned_date: today,
    }),
    item("plain-child", {
      title: "未选子项",
      parent_id: "parent",
      due_date: today,
    }),
    item("focus-future", {
      title: "未来重点",
      due_date: otherDayInWeek,
      due_time: "18:00",
      planned_date: today,
    }),
    item("undated", { title: "无日期计划", planned_date: today }),
    item("done-selected", {
      title: "已完成计划",
      done: true,
      planned_date: today,
    }),
    item("other", { title: "普通待办", due_date: otherDayInWeek }),
  ];
};
// Mirrors the production loaders: `items` holds active rows only, while
// `plannedItems` also carries completed rows that still have a planned day.
const activeOf = (rows: TodoItem[]) => rows.filter((row) => !row.done);
const plannedOf = (rows: TodoItem[]) =>
  rows.filter((row) => !row.archived && Boolean(row.planned_date));
const plannedOrder = [
  "focus-future",
  "selected-child",
  "undated",
  "done-selected",
  "missing",
];
// A stale focus id for a completed row must never win over the done state.
const focusIds = ["focus-future", "done-selected"];

describe("待办日历显示「我的今天」与重点", () => {
  const renderWeek = () => {
    const rows = allWeekItems();
    const today = todayKeyOf(new Date());
    const start = weekStart(today);
    const otherDayInWeek = today === start ? shiftDay(today, 1) : start;
    const html = renderToStaticMarkup(
      <TodoCalendar
        items={activeOf(rows)}
        plannedItems={plannedOf(rows)}
        plannedOrder={plannedOrder}
        focusIds={focusIds}
        onOpen={() => {}}
        onMove={() => {}}
      />,
    );
    return { html, today, otherDayInWeek };
  };

  it("今天的格子按手动顺序显示我的今天（含子项与已完成），再显示当天到期项", () => {
    const { html, today } = renderWeek();
    const todayColumn = columnHtml(html, today);
    const ids = [
      "focus-future",
      "selected-child",
      "undated",
      "done-selected",
      "due-today",
    ];
    const positions = ids.map((id) =>
      todayColumn.indexOf(`data-todo-id="${id}"`),
    );
    for (const position of positions)
      expect(position).toBeGreaterThanOrEqual(0);
    expect([...positions].sort((a, b) => a - b)).toEqual(positions);
    expect(todayColumn).not.toContain('data-todo-id="plain-child"');
    expect(html).not.toContain('data-todo-id="missing"');
  });

  it("我的今天条目在当天格子里只出现一次", () => {
    const { html, today } = renderWeek();
    const todayColumn = columnHtml(html, today);
    for (const id of [
      "focus-future",
      "selected-child",
      "undated",
      "done-selected",
      "due-today",
    ]) {
      expect(countOf(todayColumn, `data-todo-id="${id}"`)).toBe(1);
    }
  });

  it("重点条目带星标与 focus 类，子项与已完成项不可拖且不显示重点", () => {
    const { html, today } = renderWeek();
    const todayColumn = columnHtml(html, today);
    const focusChip = chipMarkup(todayColumn, "focus-future");
    expect(focusChip).toContain(" my-day");
    expect(focusChip).toContain(" focus");
    expect(focusChip).toContain("lucide-star");
    expect(focusChip).not.toContain("meeting-kind-dot");
    expect(focusChip).toContain("，我的今天，今日重点");
    expect(focusChip).toContain('draggable="true"');

    const childChip = chipMarkup(todayColumn, "selected-child");
    expect(childChip).toContain(" my-day");
    expect(childChip).not.toContain(" focus");
    expect(childChip).toContain("meeting-kind-dot");
    expect(childChip).not.toContain("lucide-star");
    expect(childChip).toContain("，我的今天");
    expect(childChip).not.toContain("今日重点");
    expect(childChip).toContain('draggable="false"');

    const doneChip = chipMarkup(todayColumn, "done-selected");
    expect(doneChip).toContain(" done");
    expect(doneChip).toContain(" my-day");
    expect(doneChip).not.toContain(" focus");
    expect(doneChip).not.toContain("今日重点");
    expect(doneChip).not.toContain('data-todo-focus="true"');
    expect(doneChip).toContain('data-todo-my-day="true"');
    expect(doneChip).toContain("lucide-check");
    expect(doneChip).not.toContain("lucide-star");
    expect(doneChip).toContain("，我的今天");
    expect(doneChip).toContain('draggable="false"');

    const plainChip = chipMarkup(todayColumn, "due-today");
    expect(plainChip).not.toContain(" my-day");
    expect(plainChip).not.toContain(" focus");
  });

  it("我的今天条目仍保留截止日期位置，未选子项不进入其他日期", () => {
    const { html, otherDayInWeek } = renderWeek();
    const otherColumn = columnHtml(html, otherDayInWeek);
    expect(otherColumn).toContain('data-todo-id="focus-future"');
    expect(otherColumn).toContain('data-todo-id="other"');
    expect(otherColumn).not.toContain('data-todo-id="selected-child"');
    expect(otherColumn).not.toContain('data-todo-id="done-selected"');
    expect(chipMarkup(otherColumn, "focus-future")).toContain(" focus");
  });

  it("本视图计数按去重后的条目计算", () => {
    const { html } = renderWeek();
    // due-today、selected-child、focus-future、undated、done-selected、other
    // 共 6 条；focus-future 同时落在今天与截止日，只算一次。
    expect(html).toContain("本视图 6 条");
  });

  it("图例包含我的今天、当日计划与重点，并用左侧强调条表示我的今天", () => {
    const { html } = renderWeek();
    expect(html).toContain("todo-legend-myday");
    expect(html).toContain("todo-legend-focus");
    expect(html).toContain("todo-legend-spine");
    expect(html).not.toContain("todo-legend-ring");
    expect(html).toContain("我的今天");
    expect(html).toContain("重点");
  });

  it("我的今天条目带移出按钮，普通条目没有，已完成条目也可移出", () => {
    const rows = allWeekItems();
    const today = todayKeyOf(new Date());
    const start = weekStart(today);
    const otherDayInWeek = today === start ? shiftDay(today, 1) : start;
    const html = renderToStaticMarkup(
      <TodoCalendar
        items={activeOf(rows)}
        plannedItems={plannedOf(rows)}
        plannedOrder={plannedOrder}
        focusIds={focusIds}
        onOpen={() => {}}
        onMove={() => {}}
        onRemoveFromMyDay={() => {}}
      />,
    );
    const todayColumn = columnHtml(html, today);
    expect(todayColumn).toContain('class="todo-cal-chip-wrap has-unplan"');
    expect(countOf(todayColumn, 'class="todo-cal-unplan"')).toBe(4);
    expect(todayColumn).toContain('aria-label="移出今天：未来重点"');
    expect(todayColumn).toContain('aria-label="移出今天：子项计划"');
    expect(todayColumn).toContain('aria-label="移出今天：无日期计划"');
    expect(todayColumn).toContain('aria-label="移出今天：已完成计划"');
    expect(todayColumn).toContain('data-tip="移出今天，只清除计划日期"');
    expect(html).not.toContain('aria-label="移出今天：今日到期"');
    expect(countOf(todayColumn, 'data-todo-id="focus-future"')).toBe(1);
    // 移出按钮是 chip 按钮的兄弟节点，不嵌在打开详情的按钮里。
    expect(chipMarkup(todayColumn, "selected-child")).not.toContain(
      "todo-cal-unplan",
    );
    // 同时落在截止日期格子的我的今天条目也可直接移出。
    const otherColumn = columnHtml(html, otherDayInWeek);
    expect(otherColumn).toContain('aria-label="移出今天：未来重点"');
  });

  it("月视图我的今天 chip 带移出按钮，普通 chip 没有", () => {
    const rows = allWeekItems();
    const today = todayKeyOf(new Date());
    const html = renderToStaticMarkup(
      <TodoCalendar
        items={activeOf(rows)}
        plannedItems={plannedOf(rows)}
        plannedOrder={plannedOrder}
        focusIds={focusIds}
        initialScale="month"
        onOpen={() => {}}
        onMove={() => {}}
        onRemoveFromMyDay={() => {}}
      />,
    );
    const todayCell = columnHtml(html, today);
    expect(todayCell).toContain('class="todo-cal-chip-wrap has-unplan"');
    // Month cells show the first three planned rows; the completed row is
    // behind the "还有" button.
    expect(countOf(todayCell, 'class="todo-cal-unplan"')).toBe(3);
    expect(todayCell).toContain('aria-label="移出今天：未来重点"');
    expect(todayCell).toContain('aria-label="移出今天：子项计划"');
    expect(todayCell).toContain('aria-label="移出今天：无日期计划"');
    expect(todayCell).toContain("还有 2 条");
    expect(html).not.toContain('aria-label="移出今天：今日到期"');
    expect(chipMarkup(todayCell, "focus-future")).not.toContain(
      "todo-cal-unplan",
    );
  });

  it("未提供移出回调时不渲染移出按钮", () => {
    const { html, today } = renderWeek();
    const todayColumn = columnHtml(html, today);
    expect(todayColumn).not.toContain("todo-cal-unplan");
    expect(todayColumn).not.toContain("todo-cal-chip-wrap has-unplan");
  });

  it("日视图我的今天卡片带移出今天按钮，普通卡片没有", () => {
    const rows = allWeekItems();
    const html = renderToStaticMarkup(
      <TodoCalendar
        items={activeOf(rows)}
        plannedItems={plannedOf(rows)}
        plannedOrder={plannedOrder}
        focusIds={focusIds}
        initialScale="day"
        onOpen={() => {}}
        onMove={() => {}}
        onRemoveFromMyDay={() => {}}
      />,
    );
    expect(countOf(html, 'class="todo-cal-unplan-day"')).toBe(4);
    expect(html).toContain('aria-label="移出今天：未来重点"');
    expect(html).toContain('aria-label="移出今天：已完成计划"');
    expect(html).toContain("移出今天");
    expect(html).not.toContain('aria-label="移出今天：今日到期"');
  });

  it("日视图在今天显示我的今天（含子项与已完成），其他日期只显示当天到期的顶层条目", () => {
    const rows = allWeekItems();
    const today = todayKeyOf(new Date());
    const start = weekStart(today);
    const otherDayInWeek = today === start ? shiftDay(today, 1) : start;
    const renderDay = (anchor?: string) =>
      renderToStaticMarkup(
        <TodoCalendar
          items={activeOf(rows)}
          plannedItems={plannedOf(rows)}
          plannedOrder={plannedOrder}
          focusIds={focusIds}
          initialScale="day"
          initialAnchor={anchor}
          onOpen={() => {}}
          onMove={() => {}}
        />,
      );

    const todayHtml = renderDay();
    expect(todayHtml).toContain('data-todo-id="selected-child"');
    expect(todayHtml).toContain('data-todo-id="focus-future"');
    expect(todayHtml).toContain('data-todo-id="undated"');
    expect(todayHtml).toContain('data-todo-id="done-selected"');
    expect(todayHtml).toContain('data-todo-id="due-today"');
    expect(todayHtml).not.toContain('data-todo-id="plain-child"');
    const focusCard = chipMarkup(todayHtml, "focus-future");
    expect(focusCard).toContain("todo-cal-focus");
    expect(focusCard).toContain("todo-cal-myday");
    expect(focusCard).toContain("重点");
    expect(focusCard).toContain("我的今天");
    expect(focusCard).toContain("，我的今天，今日重点");

    const doneCard = chipMarkup(todayHtml, "done-selected");
    expect(doneCard).toContain("todo-cal-day-card done");
    expect(doneCard).toContain("todo-cal-myday");
    expect(doneCard).toContain("我的今天");
    expect(doneCard).toContain("已完成");
    expect(doneCard).toContain("，我的今天");
    expect(doneCard).not.toContain("todo-cal-focus");
    expect(doneCard).not.toContain("今日重点");
    expect(doneCard).not.toContain("todo-cal-priority");

    const otherHtml = renderDay(otherDayInWeek);
    expect(otherHtml).toContain('data-todo-id="other"');
    expect(otherHtml).toContain('data-todo-id="focus-future"');
    expect(otherHtml).not.toContain('data-todo-id="selected-child"');
    expect(otherHtml).not.toContain('data-todo-id="undated"');
    expect(otherHtml).not.toContain('data-todo-id="done-selected"');
  });

  it("月视图的补位日期是今天时仍显示我的今天与当天到期项", () => {
    // 2026-12-30 falls in the leading padding week of the January 2027 grid.
    vi.setSystemTime(new Date(2026, 11, 30, 12, 0));
    const planned = item("planned", {
      title: "计划任务",
      due_date: "2027-02-01",
      planned_date: "2026-12-30",
    });
    const paddingDue = item("padding-due", {
      title: "补位到期",
      due_date: "2026-12-30",
    });
    const html = renderToStaticMarkup(
      <TodoCalendar
        items={[planned, paddingDue]}
        plannedItems={[planned]}
        plannedOrder={["planned"]}
        focusIds={[]}
        initialScale="month"
        initialAnchor="2027-01-15"
        onOpen={() => {}}
        onMove={() => {}}
      />,
    );
    const todayCell = columnHtml(html, "2026-12-30");
    expect(todayCell).toContain('data-todo-id="planned"');
    expect(todayCell).toContain('data-todo-id="padding-due"');
    expect(todayCell).toContain('data-todo-my-day="true"');
    expect(todayCell).toContain(" my-day");
    expect(html).toContain("本视图 2 条");
  });
});

describe("待办日历的当日计划", () => {
  const historyRows = (): TodoItem[] => [
    item("hist-child", {
      title: "历史子项",
      parent_id: "parent",
      planned_date: "2026-12-21",
    }),
    item("hist-undated", { title: "历史无日期", planned_date: "2026-12-21" }),
    item("hist-due", {
      title: "历史到期",
      due_date: "2026-12-21",
      planned_date: "2026-12-21",
    }),
    item("done", {
      title: "已完成历史",
      done: true,
      planned_date: "2026-12-21",
    }),
    item("today-planned", { title: "今天实时", planned_date: "2026-12-22" }),
  ];

  it("过去日期按计划日期显示当日计划，含已完成条目，去重且只读", () => {
    const rows = historyRows();
    const html = renderToStaticMarkup(
      <TodoCalendar
        items={activeOf(rows)}
        plannedItems={plannedOf(rows)}
        plannedOrder={["today-planned"]}
        // Even if an overlay-only row is still listed as focused, yesterday's
        // chips must stay read-only instead of showing My Today or focus.
        focusIds={["hist-child", "today-planned"]}
        onOpen={() => {}}
        onMove={() => {}}
        onRemoveFromMyDay={() => {}}
      />,
    );
    const yesterday = columnHtml(html, "2026-12-21");
    const ids = ["hist-child", "hist-undated", "hist-due", "done"];
    const positions = ids.map((id) =>
      yesterday.indexOf(`data-todo-id="${id}"`),
    );
    for (const position of positions)
      expect(position).toBeGreaterThanOrEqual(0);
    expect([...positions].sort((a, b) => a - b)).toEqual(positions);
    for (const id of ids)
      expect(countOf(yesterday, `data-todo-id="${id}"`)).toBe(1);

    for (const id of ["hist-child", "hist-undated"]) {
      const chip = chipMarkup(yesterday, id);
      expect(chip).toContain(" planned-history");
      expect(chip).toContain('data-todo-history="true"');
      expect(chip).toContain('draggable="false"');
      expect(chip).toContain("，当日计划");
      expect(chip).toContain("· 当日计划");
      expect(chip).not.toContain(" my-day");
      expect(chip).not.toContain(" focus");
      expect(chip).not.toContain("今日重点");
      expect(chip).not.toContain('data-todo-focus="true"');
      expect(chip).not.toContain('data-todo-my-day="true"');
      expect(chip).not.toContain("todo-cal-unplan");
    }
    const doneChip = chipMarkup(yesterday, "done");
    expect(doneChip).toContain(" done");
    expect(doneChip).toContain(" planned-history");
    expect(doneChip).toContain('data-todo-history="true"');
    expect(doneChip).toContain('draggable="false"');
    expect(doneChip).toContain("lucide-check");
    expect(doneChip).toContain("，当日计划");
    expect(doneChip).not.toContain(" my-day");
    expect(doneChip).not.toContain(" focus");
    expect(doneChip).not.toContain("todo-cal-unplan");
    expect(yesterday).not.toContain("todo-cal-unplan");

    // A due-dated item the bucket already places on that day keeps its
    // ordinary draggable chip instead of becoming read-only history.
    const dueChip = chipMarkup(yesterday, "hist-due");
    expect(dueChip).not.toContain("planned-history");
    expect(dueChip).not.toContain("data-todo-history");
    expect(dueChip).toContain('draggable="true"');

    expect(html).toContain("todo-legend-history");
    expect(html).toContain("本视图 5 条");

    // Today's cell shows only today's live plan, not yesterday's rows.
    const today = columnHtml(html, "2026-12-22");
    const live = chipMarkup(today, "today-planned");
    expect(live).toContain(" my-day");
    expect(live).not.toContain("planned-history");
    expect(today).toContain("todo-cal-unplan");
    expect(today).not.toContain('data-todo-id="hist-child"');
    expect(today).not.toContain('data-todo-id="done"');
  });

  it("今天与未来日期的计划不进入历史覆盖层，今天只显示实时计划", () => {
    const todayPlanned = item("today-planned", {
      title: "今天实时",
      planned_date: "2026-12-22",
    });
    const futurePlanned = item("future-planned", {
      title: "未来计划",
      planned_date: "2026-12-23",
    });
    const html = renderToStaticMarkup(
      <TodoCalendar
        items={[todayPlanned, futurePlanned]}
        plannedItems={[todayPlanned, futurePlanned]}
        plannedOrder={["today-planned"]}
        onOpen={() => {}}
        onMove={() => {}}
        onRemoveFromMyDay={() => {}}
      />,
    );
    const today = columnHtml(html, "2026-12-22");
    expect(today).toContain('data-todo-id="today-planned"');
    expect(today).toContain(" my-day");
    expect(today).not.toContain("planned-history");
    expect(today).toContain("todo-cal-unplan");
    expect(html).not.toContain('data-todo-id="future-planned"');
    expect(html).toContain("本视图 1 条");
  });

  it("日视图查看过去日期显示当日计划徽标，计划条目只读且不显示重点与移出", () => {
    const planned = item("planned", {
      title: "昨日计划",
      planned_date: "2026-12-21",
    });
    const html = renderToStaticMarkup(
      <TodoCalendar
        items={[planned]}
        plannedItems={[planned]}
        plannedOrder={["planned"]}
        focusIds={["planned"]}
        initialScale="day"
        initialAnchor="2026-12-21"
        onOpen={() => {}}
        onMove={() => {}}
        onRemoveFromMyDay={() => {}}
      />,
    );
    const card = chipMarkup(html, "planned");
    expect(card).toContain("planned-history");
    expect(card).toContain('data-todo-history="true"');
    expect(card).toContain("todo-cal-history");
    expect(card).toContain("当日计划");
    expect(card).toContain("，当日计划");
    expect(card).not.toContain("my-day");
    expect(card).not.toContain("todo-cal-myday");
    expect(card).not.toContain("todo-cal-focus");
    expect(card).not.toContain("今日重点");
    expect(html).not.toContain("todo-cal-unplan-day");
  });

  it("月视图过去日期同样显示当日计划，今天的实时计划保持不变", () => {
    const planned = item("planned", {
      title: "月历计划",
      planned_date: "2026-12-21",
    });
    const todayPlanned = item("today-planned", {
      title: "今天实时",
      planned_date: "2026-12-22",
    });
    const html = renderToStaticMarkup(
      <TodoCalendar
        items={[planned, todayPlanned]}
        plannedItems={[planned, todayPlanned]}
        plannedOrder={["today-planned"]}
        focusIds={["today-planned"]}
        initialScale="month"
        initialAnchor="2026-12-22"
        onOpen={() => {}}
        onMove={() => {}}
        onRemoveFromMyDay={() => {}}
      />,
    );
    const cell = columnHtml(html, "2026-12-21");
    expect(cell).toContain('data-todo-id="planned"');
    const chip = chipMarkup(cell, "planned");
    expect(chip).toContain("planned-history");
    expect(chip).toContain("当日计划");
    expect(chip).not.toContain(" my-day");
    expect(chip).not.toContain(" focus");
    expect(chip).not.toContain('data-todo-focus="true"');
    expect(chip).not.toContain('data-todo-my-day="true"');
    expect(cell).not.toContain("todo-cal-unplan");
    // Today's month cell keeps the live My Today chip.
    const todayCell = columnHtml(html, "2026-12-22");
    expect(todayCell).toContain(" my-day");
    expect(todayCell).toContain(" focus");
    expect(todayCell).toContain("todo-cal-unplan");
  });

  it("跨过午夜后昨天加入今天的条目仍显示在原日期格子中作为当日计划", () => {
    const planned = item("planned", {
      title: "昨日计划",
      planned_date: "2026-12-21",
    });
    const saved: MyDayState = {
      version: 3,
      day: "2026-12-21",
      focusIds: ["planned"],
      order: ["planned"],
    };

    vi.setSystemTime(new Date(2026, 11, 21, 23, 59));
    const before = reconcileMyDay(saved, [planned], new Date());
    expect(before.rolled).toBe(false);
    expect(before.state.focusIds).toEqual(["planned"]);
    const beforeHtml = renderToStaticMarkup(
      <TodoCalendar
        items={[planned]}
        plannedItems={[planned]}
        plannedOrder={before.state.order}
        focusIds={before.state.focusIds}
        initialScale="day"
        onOpen={() => {}}
        onMove={() => {}}
      />,
    );
    const beforeCard = chipMarkup(beforeHtml, "planned");
    expect(beforeCard).toContain(" my-day");
    expect(beforeCard).toContain("今日重点");
    expect(beforeCard).not.toContain("planned-history");

    vi.setSystemTime(new Date(2026, 11, 22, 0, 1));
    // After midnight the hook derives plannedToday with the new day key.
    const after = reconcileMyDay(before.state, [], new Date());
    expect(after.rolled).toBe(true);
    expect(after.state.order).toEqual([]);
    expect(after.state.focusIds).toEqual([]);
    const afterHtml = renderToStaticMarkup(
      <TodoCalendar
        items={[planned]}
        plannedItems={[planned]}
        plannedOrder={after.state.order}
        focusIds={after.state.focusIds}
        initialScale="week"
        initialAnchor="2026-12-21"
        onOpen={() => {}}
        onMove={() => {}}
      />,
    );
    const yesterday = columnHtml(afterHtml, "2026-12-21");
    expect(yesterday).toContain('data-todo-id="planned"');
    const afterChip = chipMarkup(yesterday, "planned");
    expect(afterChip).toContain("planned-history");
    expect(afterChip).toContain("当日计划");
    expect(afterChip).not.toContain(" my-day");
  });
});

describe("待办日历拖放", () => {
  const parent = item("parent", { title: "父项", due_date: "2026-12-22" });
  const child = item("child", {
    title: "子项",
    parent_id: "parent",
    due_date: "2026-12-22",
  });

  it("顶层条目拖到其他日期，从今天拖走时同时清除计划日期", () => {
    expect(
      resolveCalendarDrop(
        parent,
        "2026-12-22",
        "2026-12-23",
        "2026-12-22",
        true,
      ),
    ).toEqual({ item: parent, day: "2026-12-23", unplan: true });
    expect(
      resolveCalendarDrop(
        parent,
        "2026-12-21",
        "2026-12-23",
        "2026-12-22",
        true,
      ),
    ).toEqual({ item: parent, day: "2026-12-23", unplan: false });
  });

  it("子项、已完成条目、同一格与未知 id 不产生拖放", () => {
    expect(
      resolveCalendarDrop(
        child,
        "2026-12-22",
        "2026-12-23",
        "2026-12-22",
        true,
      ),
    ).toBeNull();
    expect(
      resolveCalendarDrop(
        item("done", { due_date: "2026-12-22", done: true }),
        "2026-12-22",
        "2026-12-23",
        "2026-12-22",
        true,
      ),
    ).toBeNull();
    expect(
      resolveCalendarDrop(
        parent,
        "2026-12-22",
        "2026-12-22",
        "2026-12-22",
        true,
      ),
    ).toBeNull();
    expect(
      resolveCalendarDrop(
        undefined,
        "2026-12-22",
        "2026-12-23",
        "2026-12-22",
        true,
      ),
    ).toBeNull();
  });

  it("改期成功后才清除计划日期，失败或抛错时保留原计划", async () => {
    const decision = resolveCalendarDrop(
      parent,
      "2026-12-22",
      "2026-12-23",
      "2026-12-22",
      true,
    );
    const calls: string[] = [];
    const remove = (id: string) => calls.push(`remove:${id}`);

    await performCalendarDrop(decision, {
      onMove: async () => {
        calls.push("move");
        return true;
      },
      onRemoveFromMyDay: remove,
    });
    expect(calls).toEqual(["move", "remove:parent"]);

    calls.length = 0;
    await performCalendarDrop(decision, {
      onMove: async () => {
        calls.push("move");
        return false;
      },
      onRemoveFromMyDay: remove,
    });
    expect(calls).toEqual(["move"]);

    calls.length = 0;
    await performCalendarDrop(decision, {
      onMove: async () => {
        calls.push("move");
        throw new Error("write failed");
      },
      onRemoveFromMyDay: remove,
    });
    expect(calls).toEqual(["move"]);
  });

  it("不需要清除计划日期的拖放只改期", async () => {
    const decision = resolveCalendarDrop(
      parent,
      "2026-12-21",
      "2026-12-23",
      "2026-12-22",
      true,
    );
    const calls: string[] = [];
    await performCalendarDrop(decision, {
      onMove: () => {
        calls.push("move");
        return true;
      },
      onRemoveFromMyDay: (id) => calls.push(`remove:${id}`),
    });
    expect(calls).toEqual(["move"]);
  });
});

describe("待办日历 chip 与日视图卡片", () => {
  it("重点 chip 用星标替换普通圆点，并记录来源日期", () => {
    const focusHtml = renderToStaticMarkup(
      <TodoCalendarChip
        item={item("focus", { title: "重点任务" })}
        day="2026-12-22"
        focus
        myDay
        onOpen={() => {}}
      />,
    );
    expect(focusHtml).toContain("todo-cal-chip");
    expect(focusHtml).toContain("my-day");
    expect(focusHtml).toContain("focus");
    expect(focusHtml).toContain("lucide-star");
    expect(focusHtml).not.toContain("meeting-kind-dot");
    expect(focusHtml).toContain('draggable="true"');
    expect(focusHtml).toContain('data-todo-focus="true"');
    expect(focusHtml).toContain('data-todo-my-day="true"');
    expect(focusHtml).toContain("，我的今天，今日重点");

    const plainHtml = renderToStaticMarkup(
      <TodoCalendarChip
        item={item("plain", { title: "普通任务" })}
        day="2026-12-22"
        focus={false}
        myDay={false}
        onOpen={() => {}}
      />,
    );
    expect(plainHtml).toContain("meeting-kind-dot");
    expect(plainHtml).not.toContain("lucide-star");
  });

  it("已完成 chip 显示 done 类与勾选图标，且不可拖动", () => {
    const doneHtml = renderToStaticMarkup(
      <TodoCalendarChip
        item={item("done", { title: "已完成计划", done: true })}
        day="2026-12-22"
        focus={false}
        myDay
        onOpen={() => {}}
      />,
    );
    expect(doneHtml).toContain("todo-cal-chip done");
    expect(doneHtml).toContain(" my-day");
    expect(doneHtml).toContain("lucide-check");
    expect(doneHtml).toContain('draggable="false"');
    expect(doneHtml).toContain("，我的今天");
    expect(doneHtml).not.toContain("今日重点");

    const doneHistoryHtml = renderToStaticMarkup(
      <TodoCalendarChip
        item={item("done-history", { title: "已完成历史", done: true })}
        day="2026-12-21"
        focus={false}
        myDay={false}
        historical
        onOpen={() => {}}
      />,
    );
    expect(doneHistoryHtml).toContain("planned-history");
    expect(doneHistoryHtml).toContain(" done");
    expect(doneHistoryHtml).toContain('draggable="false"');
    expect(doneHistoryHtml).toContain("，当日计划");
  });

  it("日视图卡片为重点显示重点徽标，为重点的我的今天同时保留两个徽标", () => {
    const focusHtml = renderToStaticMarkup(
      <TodoCalendarDayCard
        item={item("focus", {
          title: "重点任务",
          due_date: "2026-12-22",
          due_time: "18:00",
        })}
        focus
        myDay
        onOpen={() => {}}
      />,
    );
    expect(focusHtml).toContain("todo-cal-focus");
    expect(focusHtml).toContain("todo-cal-myday");
    expect(focusHtml).toContain("重点");
    expect(focusHtml).toContain("我的今天");
    expect(focusHtml).toContain("，我的今天，今日重点");
    expect(focusHtml).toContain('data-todo-focus="true"');
    expect(focusHtml).toContain('data-todo-my-day="true"');
    expect(focusHtml).toContain("18:00");
    expect(focusHtml).not.toContain("todo-cal-unplan-day");

    const myDayHtml = renderToStaticMarkup(
      <TodoCalendarDayCard
        item={item("planned", { title: "计划任务" })}
        focus={false}
        myDay
        onOpen={() => {}}
      />,
    );
    expect(myDayHtml).toContain("todo-cal-myday");
    expect(myDayHtml).toContain("我的今天");
    expect(myDayHtml).not.toContain("todo-cal-focus");
    expect(myDayHtml).not.toContain("重点");

    const doneHtml = renderToStaticMarkup(
      <TodoCalendarDayCard
        item={item("done", {
          title: "已完成任务",
          done: true,
          priority: 3,
        })}
        focus={false}
        myDay
        onOpen={() => {}}
      />,
    );
    expect(doneHtml).toContain("todo-cal-day-card done");
    expect(doneHtml).toContain("todo-cal-myday");
    expect(doneHtml).toContain("已完成");
    expect(doneHtml).not.toContain("todo-cal-priority");
    expect(doneHtml).not.toContain("todo-cal-focus");
  });

  it("提供移出回调时，我的今天 chip 与日视图卡片渲染移出按钮", () => {
    const chipHtml = renderToStaticMarkup(
      <TodoCalendarChip
        item={item("focus", { title: "重点任务" })}
        day="2026-12-22"
        focus
        myDay
        onOpen={() => {}}
        onRemoveFromMyDay={() => {}}
      />,
    );
    expect(chipHtml).toContain('class="todo-cal-chip-wrap has-unplan"');
    expect(chipHtml).toContain('class="todo-cal-unplan"');
    expect(chipHtml).toContain('aria-label="移出今天：重点任务"');
    expect(chipHtml).toContain('data-tip="移出今天，只清除计划日期"');
    expect(chipHtml).toContain("lucide-x");

    const plainChipHtml = renderToStaticMarkup(
      <TodoCalendarChip
        item={item("plain", { title: "普通任务" })}
        day="2026-12-22"
        focus={false}
        myDay={false}
        onOpen={() => {}}
        onRemoveFromMyDay={() => {}}
      />,
    );
    expect(plainChipHtml).toContain('class="todo-cal-chip-wrap"');
    expect(plainChipHtml).not.toContain("todo-cal-unplan");

    const cardHtml = renderToStaticMarkup(
      <TodoCalendarDayCard
        item={item("planned", { title: "计划任务" })}
        focus={false}
        myDay
        onOpen={() => {}}
        onRemoveFromMyDay={() => {}}
      />,
    );
    expect(cardHtml).toContain('class="todo-cal-day-wrap has-unplan"');
    expect(cardHtml).toContain('class="todo-cal-unplan-day"');
    expect(cardHtml).toContain('aria-label="移出今天：计划任务"');
    expect(cardHtml).toContain("移出今天");
    expect(cardHtml).toContain("lucide-x");
  });
});
