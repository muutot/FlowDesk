import { describe, expect, it } from "vitest";
import type { TodoItem, TodoRecurrenceTemplate } from "../types";
import {
  buildTodoPatch,
  draftFromTodo,
  draftTouchesRecurrenceRule,
  type TodoDetailDraft,
} from "./draft";
import {
  cleanTodoRecurrenceItem,
  isRecurringTodo,
  normalizeCatchUp,
  normalizeMonthMode,
  normalizeWeekdays,
  patchTouchesRecurrenceRule,
  todoRecurrencePreview,
  todoRecurrenceRule,
  todoRecurrenceRuleFromItem,
  todoRecurrenceTemplateFromItem,
} from "./recurrence";
import { validateTodoRecurrenceOptions } from "./validation";

function todo(overrides: Partial<TodoItem> = {}): TodoItem {
  return {
    id: "todo-1",
    title: "每日站会",
    notes: "",
    done: false,
    archived: false,
    created_at: "2026-01-01T09:00:00+08:00",
    done_at: null,
    due_date: "2026-01-01",
    due_time: null,
    planned_date: null,
    repeat_rule: "daily",
    repeat_interval: 1,
    repeat_weekdays: [],
    repeat_month_mode: null,
    repeat_month_nth: null,
    repeat_month_weekday: null,
    repeat_basis: null,
    repeat_catch_up: null,
    repeat_until: null,
    repeat_count: null,
    repeat_paused: false,
    recurrence_series_id: "todo-1",
    recurrence_index: 1,
    recurrence_cursor_date: "2026-01-01",
    recurrence_template: null,
    recurrence_anchor_day: null,
    duration_minutes: null,
    reminder_lead_seconds: null,
    priority: 0,
    tags: [],
    parent_id: null,
    progress: [],
    ...overrides,
  };
}

function draftWith(
  item: TodoItem,
  overrides: Partial<TodoDetailDraft> = {},
): TodoDetailDraft {
  return { ...draftFromTodo(item), ...overrides };
}

describe("待办重复规则映射与预览（与后端 item_preview_dates 对齐）", () => {
  it("旧版缺省字段归一化为默认规则", () => {
    const legacy = todo({
      repeat_rule: "weekly",
      repeat_interval: undefined,
      repeat_weekdays: undefined,
      repeat_basis: undefined,
      repeat_catch_up: undefined,
      repeat_paused: undefined,
    });
    const rule = todoRecurrenceRuleFromItem(legacy);
    expect(rule).not.toBeNull();
    expect(rule!).toMatchObject({
      frequency: "weekly",
      interval: 1,
      weekdays: [],
      monthMode: "day",
      basis: "due",
      catchUp: "keep_all",
      until: null,
      count: null,
      paused: false,
    });
    expect(todoRecurrenceRule({ ...legacy, repeat_rule: null })).toBeNull();
    expect(isRecurringTodo(legacy)).toBe(true);
    expect(
      isRecurringTodo(todo({ repeat_rule: null, recurrence_series_id: null })),
    ).toBe(false);
    expect(
      isRecurringTodo(
        todo({ repeat_rule: null, recurrence_series_id: "series" }),
      ),
    ).toBe(true);
  });

  it("规则字段规范化星期、月布局与选项", () => {
    const rule = todoRecurrenceRule({
      repeat_rule: "monthly",
      due_date: "2026-01-31",
      repeat_interval: 2,
      repeat_weekdays: [5, 1],
      repeat_month_mode: "nth_weekday",
      repeat_month_nth: 2,
      repeat_month_weekday: 2,
      repeat_basis: "completion",
      repeat_catch_up: "latest_only",
      repeat_until: "2026-12-31",
      repeat_count: 5,
      repeat_paused: true,
    });
    expect(rule).toMatchObject({
      frequency: "monthly",
      interval: 2,
      weekdays: [],
      monthMode: "nth_weekday",
      monthNth: 2,
      monthWeekday: 2,
      anchorDay: null,
      basis: "completion",
      catchUp: "latest_only",
      until: "2026-12-31",
      count: 5,
      paused: true,
    });
    expect(normalizeWeekdays([5, 1, 5, 8, 0, 3])).toEqual([1, 3, 5]);
    expect(normalizeMonthMode("nth_weekday", "daily")).toBe("day");
    expect(normalizeMonthMode("last_day", "monthly")).toBe("last_day");
    expect(normalizeCatchUp("bogus")).toBe("keep_all");
    expect(normalizeCatchUp("wait_done")).toBe("wait_done");
  });

  it("每周多选星期预览与生成日期一致", () => {
    const item = todo({
      due_date: "2026-01-05",
      repeat_rule: "weekly",
      repeat_weekdays: [5, 1, 3],
      recurrence_cursor_date: "2026-01-05",
    });
    const preview = todoRecurrencePreview(
      item,
      draftFromTodo(item),
      "2026-01-01",
      3,
    );
    expect(preview?.dates).toEqual(["2026-01-05", "2026-01-07", "2026-01-09"]);
    expect(todoRecurrenceRuleFromItem(item)?.weekdays).toEqual([1, 3, 5]);
  });

  it("月锚点、最后一天与第 N 个周几预览覆盖闰年与短月", () => {
    const monthly = todo({
      due_date: "2026-01-31",
      repeat_rule: "monthly",
      recurrence_anchor_day: 31,
      recurrence_cursor_date: "2026-01-31",
    });
    expect(
      todoRecurrencePreview(monthly, draftFromTodo(monthly), "2026-01-01", 3)
        ?.dates,
    ).toEqual(["2026-01-31", "2026-02-28", "2026-03-31"]);
    const leap = todo({
      ...monthly,
      due_date: "2024-01-31",
      recurrence_cursor_date: "2024-01-31",
    });
    expect(
      todoRecurrencePreview(leap, draftFromTodo(leap), "2024-01-01", 3)?.dates,
    ).toEqual(["2024-01-31", "2024-02-29", "2024-03-31"]);

    const lastDay = todo({
      due_date: "2026-01-31",
      repeat_rule: "monthly",
      repeat_month_mode: "last_day",
      recurrence_anchor_day: null,
      recurrence_cursor_date: "2026-01-31",
    });
    expect(
      todoRecurrencePreview(lastDay, draftFromTodo(lastDay), "2026-01-01", 3)
        ?.dates,
    ).toEqual(["2026-01-31", "2026-02-28", "2026-03-31"]);

    const nth = todo({
      due_date: "2026-01-13",
      repeat_rule: "monthly",
      repeat_month_mode: "nth_weekday",
      repeat_month_nth: 2,
      repeat_month_weekday: 2,
      recurrence_anchor_day: null,
      recurrence_cursor_date: "2026-01-13",
    });
    expect(
      todoRecurrencePreview(nth, draftFromTodo(nth), "2026-01-01", 3)?.dates,
    ).toEqual(["2026-01-13", "2026-02-10", "2026-03-10"]);
  });

  it("结束条件、暂停与按完成日预览", () => {
    const counted = todo({ repeat_count: 2 });
    expect(
      todoRecurrencePreview(counted, draftFromTodo(counted), "2026-01-01", 3)
        ?.dates,
    ).toEqual(["2026-01-01", "2026-01-02"]);

    const bounded = todo({ repeat_until: "2026-01-02" });
    expect(
      todoRecurrencePreview(bounded, draftFromTodo(bounded), "2026-01-01", 3)
        ?.dates,
    ).toEqual(["2026-01-01", "2026-01-02"]);

    const paused = todo({ repeat_paused: true });
    const pausedPreview = todoRecurrencePreview(
      paused,
      draftFromTodo(paused),
      "2026-01-01",
      3,
    );
    expect(pausedPreview?.dates).toEqual([]);
    expect(pausedPreview?.label).toContain("已暂停");

    const completion = todo({
      repeat_interval: 3,
      repeat_basis: "completion",
    });
    expect(
      todoRecurrencePreview(
        completion,
        draftFromTodo(completion),
        "2026-03-01",
        3,
      )?.dates,
    ).toEqual(["2026-03-04", "2026-03-07", "2026-03-10"]);
  });

  it("旧版 v10 行按截止日推导预览，并与生成一致", () => {
    const legacy = todo({
      id: "legacy-repeat",
      repeat_rule: "monthly",
      due_date: "2026-01-31",
      repeat_interval: undefined,
      recurrence_series_id: undefined,
      recurrence_index: undefined,
      recurrence_cursor_date: undefined,
      recurrence_anchor_day: undefined,
      recurrence_template: undefined,
    });
    const draft = draftFromTodo(legacy);
    expect(
      todoRecurrencePreview(legacy, draft, "2026-01-01", 3)?.dates,
    ).toEqual(["2026-01-31", "2026-02-28", "2026-03-31"]);
  });

  it("本次及以后改期预览从新日期起算，与后端重排一致", () => {
    const fourth = todo({
      due_date: "2026-01-04",
      recurrence_index: 4,
      recurrence_cursor_date: "2026-01-04",
    });
    const draft = draftWith(fourth, { due_date: "2026-02-01" });
    expect(
      todoRecurrencePreview(fourth, draft, "2026-01-20", 3)?.dates,
    ).toEqual(["2026-02-01", "2026-02-02", "2026-02-03"]);
  });

  it("月锚点在未改规则的后续期次预览中保持，改期或改规则后重新推导", () => {
    const feb = todo({
      due_date: "2026-02-28",
      repeat_rule: "monthly",
      recurrence_anchor_day: 31,
      recurrence_index: 2,
      recurrence_cursor_date: "2026-02-28",
    });
    // Title-only future edit keeps the stored 31 anchor (backend does not
    // treat it as a schedule change).
    const titleDraft = draftWith(feb, { title: "改名" });
    expect(
      todoRecurrencePreview(feb, titleDraft, "2026-02-01", 3)?.dates,
    ).toEqual(["2026-02-28", "2026-03-31", "2026-04-30"]);

    // Ending date / paused / count are not schedule changes either.
    const untilDraft = draftWith(feb, { repeat_until: "2026-03-31" });
    expect(
      todoRecurrencePreview(feb, untilDraft, "2026-02-01", 3)?.dates,
    ).toEqual(["2026-02-28", "2026-03-31"]);

    // Changing the interval or due date resets the anchor to that due day,
    // matching Rust schedule_changed.
    const intervalDraft = draftWith(feb, { repeat_interval: "2" });
    expect(
      todoRecurrencePreview(feb, intervalDraft, "2026-02-01", 3)?.dates,
    ).toEqual(["2026-02-28", "2026-04-28", "2026-06-28"]);
    const movedDraft = draftWith(feb, { due_date: "2026-03-15" });
    expect(
      todoRecurrencePreview(feb, movedDraft, "2026-02-01", 3)?.dates,
    ).toEqual(["2026-03-15", "2026-04-15", "2026-05-15"]);
    const nthDraft = draftWith(feb, {
      repeat_month_mode: "nth_weekday",
      repeat_month_nth: "2",
      repeat_month_weekday: "2",
    });
    expect(
      todoRecurrencePreview(feb, nthDraft, "2026-02-01", 3)?.dates,
    ).toEqual(["2026-02-28", "2026-03-10", "2026-04-14"]);
  });

  it("仅本次改期保留系列游标并按时序列出未来日期", () => {
    const second = todo({
      due_date: "2026-01-02",
      recurrence_index: 2,
      recurrence_cursor_date: "2026-01-02",
    });
    const draft = draftWith(second, {
      due_date: "2026-01-05",
      recurrence_scope: "this",
    });
    expect(
      todoRecurrencePreview(second, draft, "2026-01-02", 3)?.dates,
    ).toEqual(["2026-01-03", "2026-01-04", "2026-01-05"]);
    const sameDay = draftWith(second, {
      title: "仅改标题",
      recurrence_scope: "this",
    });
    expect(
      todoRecurrencePreview(second, sameDay, "2026-01-02", 3)?.dates,
    ).toEqual(["2026-01-02", "2026-01-03", "2026-01-04"]);
  });
});

describe("重复选项校验（与 Rust clean_recurrence_fields 文案一致）", () => {
  const base = { repeat_rule: "daily", repeat_interval: 1 };

  it("非重复待办跳过选项校验", () => {
    expect(
      validateTodoRecurrenceOptions({ repeat_rule: null }, null),
    ).toBeNull();
    expect(validateTodoRecurrenceOptions({}, null)).toBeNull();
  });

  it("间隔、星期与月布局错误", () => {
    expect(
      validateTodoRecurrenceOptions({ ...base, repeat_interval: "0" }, null),
    ).toBe("重复间隔必须是 1 到 99 的整数");
    expect(
      validateTodoRecurrenceOptions({ ...base, repeat_interval: 100 }, null),
    ).toBe("重复间隔必须是 1 到 99 的整数");
    expect(
      validateTodoRecurrenceOptions({ ...base, repeat_interval: "abc" }, null),
    ).toBe("重复间隔必须是 1 到 99 的整数");
    expect(
      validateTodoRecurrenceOptions(
        { ...base, repeat_rule: "weekly", repeat_weekdays: [1, 8] },
        null,
      ),
    ).toBe("每周重复日期必须是周一到周日");
    expect(
      validateTodoRecurrenceOptions(
        { ...base, repeat_rule: "monthly", repeat_month_mode: "weird" },
        null,
      ),
    ).toBe("每月重复方式只能是按日/第 N 个周几/最后一天");
    expect(
      validateTodoRecurrenceOptions(
        {
          ...base,
          repeat_rule: "monthly",
          repeat_month_mode: "nth_weekday",
          repeat_month_nth: 2,
        },
        null,
      ),
    ).toBe("每月第 N 个周几需要设置序号和星期");
    expect(
      validateTodoRecurrenceOptions(
        {
          ...base,
          repeat_rule: "monthly",
          repeat_month_mode: "nth_weekday",
          repeat_month_nth: "6",
          repeat_month_weekday: "2",
        },
        null,
      ),
    ).toBe("每月第 N 个周几的序号必须是 1 到 5");
    expect(
      validateTodoRecurrenceOptions(
        {
          ...base,
          repeat_rule: "monthly",
          repeat_month_mode: "nth_weekday",
          repeat_month_nth: "2",
          repeat_month_weekday: "0",
        },
        null,
      ),
    ).toBe("每月第 N 个周几的星期必须是周一到周日");
  });

  it("基准、落后策略、结束日期与次数错误", () => {
    expect(
      validateTodoRecurrenceOptions({ ...base, repeat_basis: "weekly" }, null),
    ).toBe("重复基准只能是按截止日期或按完成日");
    expect(
      validateTodoRecurrenceOptions(
        { ...base, repeat_catch_up: "never" },
        null,
      ),
    ).toBe("落后策略只能是保留全部、只保留最新或等完成再做");
    expect(
      validateTodoRecurrenceOptions(
        { ...base, repeat_until: "2026-02-30" },
        "2026-01-01",
      ),
    ).toBe("结束日期格式应为 YYYY-MM-DD");
    expect(
      validateTodoRecurrenceOptions(
        { ...base, repeat_until: "2025-12-31" },
        "2026-01-01",
      ),
    ).toBe("结束日期不能早于截止日期");
    expect(
      validateTodoRecurrenceOptions({ ...base, repeat_count: 0 }, null),
    ).toBe("重复次数必须是 1 到 999 的整数");
    expect(
      validateTodoRecurrenceOptions({ ...base, repeat_count: "abc" }, null),
    ).toBe("重复次数必须是 1 到 999 的整数");
  });

  it("合法组合通过", () => {
    expect(
      validateTodoRecurrenceOptions(
        {
          repeat_rule: "monthly",
          repeat_interval: 99,
          repeat_month_mode: "nth_weekday",
          repeat_month_nth: 5,
          repeat_month_weekday: 7,
          repeat_basis: "completion",
          repeat_catch_up: "wait_done",
          repeat_until: "2026-01-31",
          repeat_count: 999,
        },
        "2026-01-01",
      ),
    ).toBeNull();
  });
});

describe("详情草稿到稀疏 patch 与编辑范围", () => {
  it("未修改的草稿生成空 patch", () => {
    expect(buildTodoPatch(todo(), draftFromTodo(todo()))).toEqual({});
    const plain = todo({ repeat_rule: null, recurrence_series_id: null });
    expect(buildTodoPatch(plain, draftFromTodo(plain))).toEqual({});
    expect(draftTouchesRecurrenceRule(todo(), draftFromTodo(todo()))).toBe(
      false,
    );
  });

  it("只发送变化的重复字段并规范化周几/月布局", () => {
    const item = todo();
    const weekly = buildTodoPatch(
      item,
      draftWith(item, { repeat_rule: "weekly", repeat_weekdays: [5, 1, 5] }),
    );
    expect(weekly).toEqual({
      repeat_rule: "weekly",
      repeat_weekdays: [1, 5],
    });

    const interval = buildTodoPatch(
      item,
      draftWith(item, { repeat_interval: "3" }),
    );
    expect(interval).toEqual({ repeat_interval: 3 });

    const invalid = buildTodoPatch(
      item,
      draftWith(item, { repeat_interval: "abc" }),
    );
    expect(Number.isNaN(invalid.repeat_interval as number)).toBe(true);

    const basis = buildTodoPatch(
      item,
      draftWith(item, { repeat_basis: "completion" }),
    );
    expect(basis).toEqual({ repeat_basis: "completion" });

    const catchUp = buildTodoPatch(
      item,
      draftWith(item, { repeat_catch_up: "latest_only" }),
    );
    expect(catchUp).toEqual({ repeat_catch_up: "latest_only" });

    const cleared = buildTodoPatch(
      todo({
        repeat_until: "2026-02-01",
        repeat_count: 5,
        repeat_paused: true,
        repeat_basis: "completion",
        repeat_catch_up: "latest_only",
      }),
      draftWith(
        todo({
          repeat_until: "2026-02-01",
          repeat_count: 5,
          repeat_paused: true,
          repeat_basis: "completion",
          repeat_catch_up: "latest_only",
        }),
        {
          repeat_until: "",
          repeat_count: "",
          repeat_paused: false,
          repeat_basis: "due",
          repeat_catch_up: "keep_all",
        },
      ),
    );
    expect(cleared).toEqual({
      repeat_basis: null,
      repeat_catch_up: null,
      repeat_until: null,
      repeat_count: null,
      repeat_paused: false,
    });
  });

  it("每月布局切换时显式清空不再适用的字段", () => {
    const nthItem = todo({
      due_date: "2026-01-13",
      repeat_rule: "monthly",
      repeat_month_mode: "nth_weekday",
      repeat_month_nth: 2,
      repeat_month_weekday: 2,
      recurrence_anchor_day: null,
      recurrence_cursor_date: "2026-01-13",
    });
    const lastDay = buildTodoPatch(
      nthItem,
      draftWith(nthItem, { repeat_month_mode: "last_day" }),
    );
    expect(lastDay).toEqual({
      repeat_month_mode: "last_day",
      repeat_month_nth: null,
      repeat_month_weekday: null,
    });

    const day = buildTodoPatch(
      nthItem,
      draftWith(nthItem, { repeat_month_mode: "day" }),
    );
    expect(day).toEqual({
      repeat_month_mode: null,
      repeat_month_nth: null,
      repeat_month_weekday: null,
    });

    const switchToWeekly = buildTodoPatch(
      nthItem,
      draftWith(nthItem, { repeat_rule: "weekly", repeat_weekdays: [1] }),
    );
    expect(switchToWeekly).toEqual({
      repeat_rule: "weekly",
      repeat_weekdays: [1],
      repeat_month_mode: null,
      repeat_month_nth: null,
      repeat_month_weekday: null,
    });
  });

  it("仅本次只带内容/日期字段，修改规则字段会被识别", () => {
    const second = todo({
      due_date: "2026-01-02",
      recurrence_index: 2,
      recurrence_cursor_date: "2026-01-02",
    });
    const content = draftWith(second, {
      title: "仅本次改名",
      due_date: "2026-01-05",
      recurrence_scope: "this",
    });
    expect(buildTodoPatch(second, content)).toEqual({
      title: "仅本次改名",
      due_date: "2026-01-05",
      recurrence_scope: "this",
    });
    expect(draftTouchesRecurrenceRule(second, content)).toBe(false);

    const ruleEdit = draftWith(second, {
      recurrence_scope: "this",
      repeat_interval: "2",
    });
    expect(draftTouchesRecurrenceRule(second, ruleEdit)).toBe(true);

    const future = draftWith(second, {
      recurrence_scope: "future",
      repeat_interval: "2",
    });
    expect(draftTouchesRecurrenceRule(second, future)).toBe(false);
    expect(buildTodoPatch(second, future)).toEqual({
      repeat_interval: 2,
    });
  });

  it("新建非系列待办不会带 recurrence_scope", () => {
    const plain = todo({
      repeat_rule: null,
      recurrence_series_id: null,
      due_date: null,
    });
    const draft = draftWith(plain, {
      title: "新待办",
      recurrence_scope: "this",
    });
    expect(buildTodoPatch(plain, draft)).toEqual({ title: "新待办" });
    expect(draftTouchesRecurrenceRule(plain, draft)).toBe(false);
  });

  it("patch 规则字段识别涵盖所有系列级字段", () => {
    expect(patchTouchesRecurrenceRule({ title: "x" })).toBe(false);
    expect(patchTouchesRecurrenceRule({ recurrence_scope: "future" })).toBe(
      false,
    );
    for (const key of [
      "repeat_rule",
      "repeat_interval",
      "repeat_weekdays",
      "repeat_month_mode",
      "repeat_month_nth",
      "repeat_month_weekday",
      "repeat_basis",
      "repeat_catch_up",
      "repeat_until",
      "repeat_count",
      "repeat_paused",
    ] as const) {
      expect(patchTouchesRecurrenceRule({ [key]: null } as never)).toBe(true);
    }
  });
});

describe("演示仓库共用的系列字段清洗", () => {
  it("非重复待办清除全部系列元数据", () => {
    const item = todo({
      repeat_rule: null,
      repeat_interval: 5,
      repeat_weekdays: [1, 2],
      repeat_month_mode: "last_day",
      repeat_basis: "completion",
      repeat_catch_up: "wait_done",
      repeat_until: "2026-03-01",
      repeat_count: 4,
      repeat_paused: true,
      recurrence_anchor_day: 31,
      recurrence_series_id: "s",
      recurrence_index: 2,
      recurrence_cursor_date: "2026-01-02",
      recurrence_template: todoRecurrenceTemplateFromItem(todo()),
    });
    cleanTodoRecurrenceItem(item);
    expect(item).toMatchObject({
      repeat_interval: 1,
      repeat_weekdays: [],
      repeat_month_mode: null,
      repeat_month_nth: null,
      repeat_month_weekday: null,
      repeat_basis: null,
      repeat_catch_up: null,
      repeat_until: null,
      repeat_count: null,
      repeat_paused: false,
      recurrence_anchor_day: null,
      recurrence_series_id: null,
      recurrence_index: null,
      recurrence_cursor_date: null,
      recurrence_template: null,
    });
  });

  it("重复待办补齐系列身份、游标与模板", () => {
    const item = todo({
      id: "demo-1",
      title: "周清理",
      due_date: "2026-01-05",
      repeat_rule: "weekly",
      repeat_interval: 0,
      repeat_weekdays: [5, 1, 1],
      repeat_month_mode: "last_day",
      recurrence_series_id: null,
      recurrence_index: undefined,
      recurrence_cursor_date: "bad-date",
      recurrence_template: null,
    });
    cleanTodoRecurrenceItem(item);
    expect(item.repeat_interval).toBe(1);
    expect(item.repeat_weekdays).toEqual([1, 5]);
    expect(item.repeat_month_mode).toBeNull();
    expect(item.recurrence_series_id).toBe("demo-1");
    expect(item.recurrence_index).toBe(1);
    expect(item.recurrence_cursor_date).toBe("2026-01-05");
    expect(item.recurrence_template).toMatchObject({
      title: "周清理",
      repeat_rule: "weekly",
      repeat_weekdays: [1, 5],
      repeat_interval: 1,
    });
  });

  it("月锚点在按日模式保留，在最后一天/第 N 个周几模式清空", () => {
    const day = todo({
      repeat_rule: "monthly",
      due_date: "2026-01-31",
      recurrence_anchor_day: null,
    });
    cleanTodoRecurrenceItem(day);
    expect(day.recurrence_anchor_day).toBe(31);
    expect(day.repeat_month_mode).toBeNull();

    const lastDay = todo({
      repeat_rule: "monthly",
      repeat_month_mode: "last_day",
      recurrence_anchor_day: 31,
      repeat_month_nth: 2,
      repeat_month_weekday: 2,
    });
    cleanTodoRecurrenceItem(lastDay);
    expect(lastDay.recurrence_anchor_day).toBeNull();
    expect(lastDay.repeat_month_nth).toBeNull();
    expect(lastDay.repeat_month_weekday).toBeNull();
    expect(lastDay.repeat_month_mode).toBe("last_day");

    const nth = todo({
      repeat_rule: "monthly",
      repeat_month_mode: "nth_weekday",
      repeat_month_nth: 9,
      repeat_month_weekday: 2,
    });
    cleanTodoRecurrenceItem(nth);
    expect(nth.repeat_month_nth).toBeNull();
    expect(nth.repeat_month_weekday).toBe(2);
    expect(nth.recurrence_anchor_day).toBeNull();
  });

  it("清洗只同步模板规则，不覆盖模板里的内容快照", () => {
    const base = todo({ title: "原标题", repeat_rule: "daily" });
    const template: TodoRecurrenceTemplate = {
      ...todoRecurrenceTemplateFromItem(base),
      title: "模板标题",
    };
    const edited = todo({
      title: "本次改名",
      repeat_rule: "weekly",
      repeat_weekdays: [3],
      recurrence_template: template,
    });
    cleanTodoRecurrenceItem(edited);
    expect(edited.recurrence_template?.title).toBe("模板标题");
    expect(edited.recurrence_template?.repeat_rule).toBe("weekly");
    expect(edited.recurrence_template?.repeat_weekdays).toEqual([3]);
    expect(edited.repeat_basis).toBeNull();
    expect(edited.repeat_catch_up).toBeNull();
  });
});
