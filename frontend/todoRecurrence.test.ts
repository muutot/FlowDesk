import { afterEach, describe, expect, it, vi } from "vitest";
import type { TodoItem } from "./types";
import {
  bucketByDay,
  buildTodoPatch,
  draftFromTodo,
  todoRecurrencePreview,
  todoRecurrenceRuleFromItem,
  validateTodoRecurrenceOptions,
} from "./todos";
import type { TodoDetailDraft } from "./todos";
import { matchesTodaySmartView, plannedTodayItems } from "./myDay";
import { weeklyReview } from "./weeklyReview";

async function loadService(search: string, fixture?: TodoItem[]) {
  vi.stubGlobal("location", new URL("http://127.0.0.1:1420/" + search));
  vi.stubGlobal("window", {
    __TODO_FIXTURE__: fixture,
    localStorage: {
      getItem: () => null,
      setItem: () => {
        throw new Error("demo mode must not write localStorage");
      },
    },
  });
  vi.resetModules();
  return import("./service");
}

function freezeNow(year: number, month: number, day: number, hour = 9) {
  vi.useFakeTimers();
  vi.setSystemTime(new Date(year, month - 1, day, hour, 0, 0));
}

function demoItem(overrides: Partial<TodoItem> & { id: string }): TodoItem {
  return {
    title: overrides.id,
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
    recurrence_series_id: "series-1",
    recurrence_index: 1,
    recurrence_cursor_date: "2026-01-01",
    recurrence_template: null,
    recurrence_anchor_day: null,
    duration_minutes: null,
    reminder_lead_seconds: null,
    priority: 0,
    tags: [],
    parent_id: null,
    manual_complete: false,
    progress: [],
    ...overrides,
  };
}

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.resetModules();
});

describe("浏览器演示：重复待办创建、校验与预览", () => {
  it("创建时归一化 v11 字段并补齐系列身份和模板", async () => {
    freezeNow(2026, 1, 5);
    const service = await loadService("?demo=1", []);
    const item = await service.createTodo({
      title: "月底总结",
      due_date: "2026-01-31",
      repeat_rule: "monthly",
      repeat_month_mode: "last_day",
      repeat_interval: 2,
      repeat_basis: "completion",
      repeat_catch_up: "latest_only",
      repeat_until: "2026-12-31",
      repeat_count: 6,
      repeat_paused: true,
    });
    expect(item).toMatchObject({
      repeat_rule: "monthly",
      repeat_month_mode: "last_day",
      repeat_interval: 2,
      repeat_basis: "completion",
      repeat_catch_up: "latest_only",
      repeat_until: "2026-12-31",
      repeat_count: 6,
      repeat_paused: true,
      recurrence_anchor_day: null,
      recurrence_series_id: item.id,
      recurrence_index: 1,
      recurrence_cursor_date: "2026-01-31",
    });
    expect(item.recurrence_template).toMatchObject({
      title: "月底总结",
      repeat_rule: "monthly",
      repeat_month_mode: "last_day",
      repeat_interval: 2,
      repeat_paused: true,
    });

    const weekly = await service.createTodo({
      title: "一三五",
      due_date: "2026-01-05",
      repeat_rule: "weekly",
      repeat_weekdays: [5, 1, 3, 3],
    });
    expect(weekly.repeat_weekdays).toEqual([1, 3, 5]);
    const preview = todoRecurrencePreview(
      weekly,
      draftFromTodo(weekly),
      "2026-01-05",
      3,
    );
    expect(preview?.dates).toEqual(["2026-01-05", "2026-01-07", "2026-01-09"]);
    expect(todoRecurrenceRuleFromItem(weekly)?.weekdays).toEqual([1, 3, 5]);
  });

  it("创建与更新沿用后端重复选项校验文案", async () => {
    freezeNow(2026, 1, 5);
    const service = await loadService("?demo=1", []);
    await expect(
      service.createTodo({
        title: "非法间隔",
        due_date: "2026-01-01",
        repeat_rule: "daily",
        repeat_interval: 0,
      }),
    ).rejects.toThrow("重复间隔必须是 1 到 99 的整数");
    await expect(
      service.createTodo({
        title: "非法星期",
        due_date: "2026-01-05",
        repeat_rule: "weekly",
        repeat_weekdays: [1, 8],
      }),
    ).rejects.toThrow("每周重复日期必须是周一到周日");
    await expect(
      service.createTodo({
        title: "缺序号",
        due_date: "2026-01-05",
        repeat_rule: "monthly",
        repeat_month_mode: "nth_weekday",
        repeat_month_weekday: 2,
      }),
    ).rejects.toThrow("每月第 N 个周几需要设置序号和星期");
    await expect(
      service.createTodo({
        title: "结束太早",
        due_date: "2026-01-05",
        repeat_rule: "daily",
        repeat_until: "2025-12-31",
      }),
    ).rejects.toThrow("结束日期不能早于截止日期");
    await expect(
      service.createTodo({
        title: "次数非法",
        due_date: "2026-01-05",
        repeat_rule: "daily",
        repeat_count: 0,
      }),
    ).rejects.toThrow("重复次数必须是 1 到 999 的整数");
    const created = await service.createTodo({
      title: "校验更新",
      due_date: "2026-01-05",
      repeat_rule: "daily",
    });
    await expect(
      service.updateTodo(created.id, { repeat_count: 1000 }),
    ).rejects.toThrow("重复次数必须是 1 到 999 的整数");
    await expect(
      service.updateTodo(created.id, {
        repeat_interval: 2,
        recurrence_scope: "this",
      }),
    ).rejects.toThrow("仅本次编辑不能修改重复规则，请选择本次及以后");
  });

  it("草稿校验与后端选项规则一致", () => {
    const item = demoItem({ id: "draft" });
    const draft: TodoDetailDraft = {
      ...draftFromTodo(item),
      repeat_rule: "weekly",
      repeat_weekdays: [1, 7],
      repeat_interval: "2",
      repeat_until: "2026-02-01",
    };
    expect(validateTodoRecurrenceOptions(draft, draft.due_date)).toBeNull();
    expect(buildTodoPatch(item, draft)).toEqual({
      repeat_rule: "weekly",
      repeat_interval: 2,
      repeat_weekdays: [1, 7],
      repeat_until: "2026-02-01",
    });
    expect(
      validateTodoRecurrenceOptions(
        { ...draft, repeat_weekdays: [0] },
        draft.due_date,
      ),
    ).toBe("每周重复日期必须是周一到周日");
  });
});

describe("浏览器演示：生成下一期与幂等", () => {
  it("每周多选星期按间隔推进，重开再完成不重复生成", async () => {
    freezeNow(2026, 1, 5);
    const service = await loadService("?demo=1", []);
    const root = await service.createTodo({
      title: "一三五",
      due_date: "2026-01-05",
      repeat_rule: "weekly",
      repeat_interval: 2,
      repeat_weekdays: [5, 1, 3],
    });
    const series = root.recurrence_series_id!;
    const activeAt = async (index: number) =>
      (await service.listTodos()).find(
        (item) =>
          item.recurrence_series_id === series &&
          item.recurrence_index === index,
      );

    await service.setTodoDone(root.id, true);
    const wed = await activeAt(2);
    expect(wed?.due_date).toBe("2026-01-07");
    expect(wed?.recurrence_cursor_date).toBe("2026-01-07");
    expect(wed?.planned_date).toBeNull();

    // Reopening and re-completing the same occurrence must not create another
    // index-2 copy.
    await service.setTodoDone(root.id, false);
    await service.setTodoDone(root.id, true);
    expect(
      (await service.listAllTodos()).filter(
        (item) =>
          item.recurrence_series_id === series && item.recurrence_index === 2,
      ),
    ).toHaveLength(1);

    await service.setTodoDone(wed!.id, true);
    const fri = await activeAt(3);
    expect(fri?.due_date).toBe("2026-01-09");
    await service.setTodoDone(fri!.id, true);
    const nextBlock = await activeAt(4);
    expect(nextBlock?.due_date).toBe("2026-01-19");
    // Only one active occurrence is ever open for the series.
    expect(
      (await service.listTodos()).filter(
        (item) => item.recurrence_series_id === series,
      ),
    ).toHaveLength(1);
  });

  it("迟完成每次只生成一期，三种落后策略各自生效", async () => {
    const cases: [string, string][] = [
      ["keep_all", "2026-01-02"],
      ["latest_only", "2026-03-01"],
      ["wait_done", "2026-03-02"],
    ];
    freezeNow(2026, 3, 1);
    for (const [policy, expectedDue] of cases) {
      const service = await loadService("?demo=1", []);
      const root = await service.createTodo({
        title: `迟完成-${policy}`,
        due_date: "2026-01-01",
        repeat_rule: "daily",
        repeat_catch_up: policy,
      });
      await service.setTodoDone(root.id, true);
      const active = await service.listTodos();
      expect(active, policy).toHaveLength(1);
      expect(active[0], policy).toMatchObject({
        due_date: expectedDue,
        recurrence_index: 2,
        recurrence_series_id: root.id,
      });
      expect(
        (await service.listCompletedTodos()).filter(
          (item) => item.recurrence_series_id === root.id,
        ),
      ).toHaveLength(1);
    }
  });

  it("结束条件与暂停系列阻止生成，恢复后继续", async () => {
    freezeNow(2026, 1, 1);
    const service = await loadService("?demo=1", []);

    const counted = await service.createTodo({
      title: "只做两次",
      due_date: "2026-01-01",
      repeat_rule: "daily",
      repeat_count: 2,
    });
    expect(
      todoRecurrencePreview(counted, draftFromTodo(counted), "2026-01-01", 3)
        ?.dates,
    ).toEqual(["2026-01-01", "2026-01-02"]);
    await service.setTodoDone(counted.id, true);
    const second = (await service.listTodos()).find(
      (item) => item.recurrence_series_id === counted.recurrence_series_id,
    )!;
    expect(second.due_date).toBe("2026-01-02");
    await service.setTodoDone(second.id, true);
    expect(
      (await service.listTodos()).filter(
        (item) => item.recurrence_series_id === counted.recurrence_series_id,
      ),
    ).toHaveLength(0);

    const bounded = await service.createTodo({
      title: "到二号为止",
      due_date: "2026-01-01",
      repeat_rule: "daily",
      repeat_until: "2026-01-02",
    });
    await service.setTodoDone(bounded.id, true);
    const boundedSecond = (await service.listTodos()).find(
      (item) => item.recurrence_series_id === bounded.recurrence_series_id,
    )!;
    expect(boundedSecond.due_date).toBe("2026-01-02");
    await service.setTodoDone(boundedSecond.id, true);
    expect(
      (await service.listTodos()).filter(
        (item) => item.recurrence_series_id === bounded.recurrence_series_id,
      ),
    ).toHaveLength(0);

    const paused = await service.createTodo({
      title: "暂停的系列",
      due_date: "2026-01-01",
      repeat_rule: "daily",
      repeat_paused: true,
    });
    expect(
      todoRecurrencePreview(paused, draftFromTodo(paused), "2026-01-01", 3)
        ?.dates,
    ).toEqual([]);
    await service.setTodoDone(paused.id, true);
    expect(await service.listTodos()).toHaveLength(0);
    await service.updateTodo(paused.id, { repeat_paused: false });
    await service.setTodoDone(paused.id, false);
    await service.setTodoDone(paused.id, true);
    const resumed = (await service.listTodos()).find(
      (item) => item.recurrence_series_id === paused.recurrence_series_id,
    );
    expect(resumed?.due_date).toBe("2026-01-02");
  });

  it("按完成日重复从本地完成日计算下一期", async () => {
    freezeNow(2026, 3, 10);
    const service = await loadService("?demo=1", []);
    const item = await service.createTodo({
      title: "完成后三天",
      due_date: "2026-01-01",
      repeat_rule: "daily",
      repeat_interval: 3,
      repeat_basis: "completion",
    });
    expect(
      todoRecurrencePreview(item, draftFromTodo(item), "2026-03-10", 3)?.dates,
    ).toEqual(["2026-03-13", "2026-03-16", "2026-03-19"]);
    await service.setTodoDone(item.id, true);
    const next = (await service.listTodos()).find(
      (entry) => entry.recurrence_series_id === item.recurrence_series_id,
    );
    expect(next).toMatchObject({
      due_date: "2026-03-13",
      recurrence_cursor_date: "2026-03-13",
      recurrence_index: 2,
    });
  });
});

describe("浏览器演示：仅本次与本次及以后编辑", () => {
  it("仅本次改名/改期保留系列模板与游标，下一期用原模板", async () => {
    freezeNow(2026, 1, 2);
    const service = await loadService("?demo=1", []);
    const root = await service.createTodo({
      title: "原标题",
      due_date: "2026-01-01",
      repeat_rule: "daily",
    });
    const series = root.recurrence_series_id!;
    await service.setTodoDone(root.id, true);
    const second = (await service.listTodos()).find(
      (item) => item.recurrence_series_id === series,
    )!;
    expect(second.due_date).toBe("2026-01-02");

    const edited = await service.updateTodo(second.id, {
      title: "仅本次改名",
      due_date: "2026-01-05",
      recurrence_scope: "this",
    });
    expect(edited).toMatchObject({
      title: "仅本次改名",
      due_date: "2026-01-05",
      recurrence_cursor_date: "2026-01-02",
      recurrence_index: 2,
    });
    expect(edited.recurrence_template?.title).toBe("原标题");
    expect(
      todoRecurrencePreview(edited, draftFromTodo(edited), "2026-01-02", 3)
        ?.dates,
    ).toEqual(["2026-01-03", "2026-01-04", "2026-01-05"]);

    await expect(
      service.updateTodo(second.id, {
        repeat_interval: 2,
        recurrence_scope: "this",
      }),
    ).rejects.toThrow("仅本次编辑不能修改重复规则，请选择本次及以后");

    await service.setTodoDone(edited.id, true);
    const third = (await service.listTodos()).find(
      (item) => item.recurrence_series_id === series,
    )!;
    expect(third.title).toBe("原标题");
    expect(third.due_date).toBe("2026-01-03");
  });

  it("本次及以后更新待生成期次内容并重排日期", async () => {
    freezeNow(2026, 1, 1);
    const service = await loadService("?demo=1", []);
    const fixture = [
      demoItem({
        id: "s1",
        title: "旧标题",
        due_date: "2026-01-01",
        recurrence_series_id: "series-1",
        recurrence_index: 1,
        recurrence_cursor_date: "2026-01-01",
      }),
      demoItem({
        id: "s2",
        title: "旧标题",
        due_date: "2026-01-02",
        recurrence_series_id: "series-1",
        recurrence_index: 2,
        recurrence_cursor_date: "2026-01-02",
      }),
      demoItem({
        id: "s3",
        title: "旧标题",
        due_date: "2026-01-03",
        recurrence_series_id: "series-1",
        recurrence_index: 3,
        recurrence_cursor_date: "2026-01-03",
      }),
    ];
    await service.commitTodosImport(
      JSON.stringify({ version: 11, items: fixture }),
    );

    const edited = await service.updateTodo("s1", {
      title: "新标题",
      due_date: "2026-02-01",
      recurrence_scope: "future",
    });
    expect(edited).toMatchObject({
      title: "新标题",
      due_date: "2026-02-01",
      recurrence_cursor_date: "2026-02-01",
    });
    const all = await service.listTodos();
    const byId = new Map(all.map((item) => [item.id, item]));
    expect(byId.get("s2")).toMatchObject({
      title: "新标题",
      due_date: "2026-02-02",
      recurrence_cursor_date: "2026-02-02",
    });
    expect(byId.get("s3")).toMatchObject({
      title: "新标题",
      due_date: "2026-02-03",
      recurrence_cursor_date: "2026-02-03",
    });
    expect(byId.get("s3")?.recurrence_template?.title).toBe("新标题");
  });

  it("本次及以后按次数和结束日期裁剪待生成期次，也可关闭重复", async () => {
    freezeNow(2026, 1, 1);
    const service = await loadService("?demo=1", []);
    const fixture = () => [
      demoItem({
        id: "p1",
        due_date: "2026-01-01",
        recurrence_series_id: "series-p",
        recurrence_index: 1,
        recurrence_cursor_date: "2026-01-01",
      }),
      demoItem({
        id: "p2",
        due_date: "2026-01-02",
        recurrence_series_id: "series-p",
        recurrence_index: 2,
        recurrence_cursor_date: "2026-01-02",
      }),
      demoItem({
        id: "p3",
        due_date: "2026-01-03",
        recurrence_series_id: "series-p",
        recurrence_index: 3,
        recurrence_cursor_date: "2026-01-03",
      }),
    ];

    await service.commitTodosImport(
      JSON.stringify({ version: 11, items: fixture() }),
    );
    await service.updateTodo("p1", {
      repeat_count: 2,
      recurrence_scope: "future",
    });
    expect((await service.listTodos()).map((item) => item.id).sort()).toEqual([
      "p1",
      "p2",
    ]);

    await service.commitTodosImport(
      JSON.stringify({ version: 11, items: fixture() }),
    );
    await service.updateTodo("p1", {
      repeat_until: "2026-01-02",
      recurrence_scope: "future",
    });
    expect((await service.listTodos()).map((item) => item.id).sort()).toEqual([
      "p1",
      "p2",
    ]);

    await service.commitTodosImport(
      JSON.stringify({ version: 11, items: fixture() }),
    );
    await service.updateTodo("p1", {
      repeat_rule: null,
      recurrence_scope: "future",
    });
    const plain = await service.listTodos();
    expect(plain.map((item) => item.id).sort()).toEqual(["p1", "p2", "p3"]);
    expect(
      plain.every(
        (item) =>
          item.repeat_rule === null && item.recurrence_series_id === null,
      ),
    ).toBe(true);

    await expect(
      service.updateTodo("p1", {
        recurrence_scope: "everything" as never,
      }),
    ).rejects.toThrow("编辑范围只能是仅本次或本次及以后");
  });
});

describe("下一期在周回顾、我的今天与日历中的展示", () => {
  it("完成后生成的下一期进入清单、日历日期桶、周回顾与我的今天", async () => {
    freezeNow(2026, 1, 5);
    const service = await loadService("?demo=1", []);
    const root = await service.createTodo({
      title: "每日站会",
      due_date: "2026-01-05",
      repeat_rule: "daily",
      duration_minutes: 30,
    });
    await service.setTodoDone(root.id, true);
    const active = await service.listTodos();
    expect(active).toHaveLength(1);
    const next = active[0];
    expect(next).toMatchObject({
      title: "每日站会",
      due_date: "2026-01-06",
      due_time: null,
      recurrence_index: 2,
      planned_date: null,
    });

    // 今天智能视图按截止日匹配，下一期到 01-06 当天才进入「今天」。
    expect(matchesTodaySmartView(next, "2026-01-06", new Set())).toBe(true);
    expect(matchesTodaySmartView(next, "2026-01-05", new Set())).toBe(false);

    // 日历按截止日期把下一期放到 01-06，而不是完成日 01-05。
    const buckets = bucketByDay(active, "2026-01-05", "2026-01-11");
    expect(buckets.get("2026-01-05")).toBeUndefined();
    expect(buckets.get("2026-01-06")?.map((item) => item.id)).toEqual([
      next.id,
    ]);

    // 周回顾的负荷按下一期截止日统计，到期未完成时进入逾期一步。
    const duringWeek = weeklyReview(active, new Date(2026, 0, 6, 9));
    expect(
      duringWeek.load.byDay.find((day) => day.date === "2026-01-06"),
    ).toMatchObject({ minutes: 30, count: 1 });
    expect(duringWeek.overdue).toHaveLength(0);
    const afterDue = weeklyReview(active, new Date(2026, 0, 7, 9));
    expect(afterDue.overdue.map((item) => item.id)).toEqual([next.id]);

    // 默认不自动加入「我的今天」；显式加入后按计划日期出现在今天。
    expect(await service.listPlannedTodos()).toHaveLength(0);
    expect(plannedTodayItems([], "2026-01-06")).toHaveLength(0);
    await service.updateTodo(next.id, { planned_date: "2026-01-06" });
    const planned = await service.listPlannedTodos();
    expect(planned.map((item) => item.id)).toEqual([next.id]);
    expect(
      plannedTodayItems(planned, "2026-01-06").map((item) => item.id),
    ).toEqual([next.id]);
    expect(plannedTodayItems(planned, "2026-01-05")).toHaveLength(0);
  });
});
