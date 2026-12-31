import { describe, expect, it } from "vitest";
import type { TodoItem } from "./types";
import { todoPageSource } from "./todoPageSource.mjs";
import { canJoinMyDay, shiftDay } from "./todos";
import {
  MY_DAY_FOCUS_MAX,
  MY_DAY_IDS_MAX,
  TODO_MY_DAY_KEY,
  emptyMyDayState,
  formatMyDayState,
  legacyMigrationReloaded,
  legacyMyDayPlan,
  legacyToMyDayState,
  matchesTodaySmartView,
  mergeMyDayIntoDay,
  mergePlannedIntoDay,
  migrateLegacyMyDay,
  myDayEstimatedMinutes,
  myDayLeftovers,
  orderedMyDayItems,
  parseLegacyMyDayState,
  parseMyDayState,
  performCalendarDrop,
  plannedTodayItems,
  reconcileLoadedMyDay,
  reconcileMyDay,
  reorderMyDaySelection,
  reorderTargetForKey,
  resolveCalendarDrop,
  sameIdOrder,
  shouldUnplanOnDrop,
  toggleMyDayFocus,
  type LegacyMyDayState,
  type MyDayState,
} from "./myDay";

const now = new Date(2026, 11, 31, 23, 30);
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

const state = (extra: Partial<MyDayState> = {}): MyDayState => ({
  ...emptyMyDayState(now),
  ...extra,
});

describe("我的今天偏好状态（v3：只存重点与手动顺序）", () => {
  it("解析与格式化往返，并拒绝旧版或坏数据", () => {
    const saved = state({
      focusIds: ["a", "b"],
      order: ["a", "b", "c"],
    });
    expect(parseMyDayState(formatMyDayState(saved))).toEqual(saved);
    for (const raw of [
      null,
      "",
      "not json",
      "[]",
      // v1/v2 membership states are migrated separately, never parsed as v3.
      '{"version":2,"day":"2026-12-31","selectedIds":["a"],"focusIds":[],"leftoverIds":[],"leftoverFrom":null,"history":{}}',
      '{"version":1,"day":"2026-12-31","selectedIds":["a"],"focusIds":[],"leftoverIds":[],"leftoverFrom":null}',
      '{"version":3,"day":"bad","focusIds":[],"order":[]}',
      '{"version":3,"day":"2026-12-31","focusIds":[]}',
      '{"version":3,"day":"2026-12-31","order":[]}',
      '{"version":3,"day":"2026-12-31","focusIds":"a","order":[]}',
    ])
      expect(parseMyDayState(raw)).toBeNull();
  });

  it("解析时清理空白、重复与超限 ID，焦点只保留在顺序列表里的条目", () => {
    const ids = Array.from({ length: MY_DAY_IDS_MAX - 1 }, (_, i) => `t${i}`);
    const parsed = parseMyDayState(
      JSON.stringify({
        version: 3,
        day: "2026-12-31",
        order: [...ids, " a ", "a", ""],
        focusIds: [" a ", "missing", "t0", "t1", "t2", "t3"],
      }),
    );
    expect(parsed?.order).toHaveLength(MY_DAY_IDS_MAX);
    expect(parsed?.order).toContain("a");
    expect(parsed?.focusIds).toEqual(["a", "t0", "t1"]);
  });

  it("旧版 v1/v2 本地选择可单独解析，用于一次性迁移到 planned_date", () => {
    const v2 = parseLegacyMyDayState(
      JSON.stringify({
        version: 2,
        day: "2026-12-31",
        selectedIds: [" a ", "a", ""],
        focusIds: [" a ", "missing", "t0", "t1", "t2", "t3"],
        leftoverIds: ["x", "x", " "],
        leftoverFrom: "2026-12-30",
        history: {
          "2026-12-30": [" y ", "y", " "],
          "2026-12-29": [],
          bad: ["z"],
        },
      }),
    );
    expect(v2?.version).toBe(2);
    expect(v2?.selectedIds).toEqual(["a"]);
    expect(v2?.focusIds).toEqual(["a"]);
    expect(v2?.leftoverIds).toEqual(["x"]);
    expect(v2?.leftoverFrom).toBe("2026-12-30");
    expect(v2?.history).toEqual({ "2026-12-30": ["y"] });

    const v1 = parseLegacyMyDayState(
      JSON.stringify({
        version: 1,
        day: "2026-12-31",
        selectedIds: ["a"],
        focusIds: ["a"],
        leftoverIds: ["b", "b", "c"],
        leftoverFrom: "2026-12-30",
      }),
    );
    expect(v1?.version).toBe(1);
    // v1 had no per-day history: leftoverIds are recorded on leftoverFrom.
    expect(v1?.history).toEqual({ "2026-12-30": ["b", "c"] });

    const v1NoFrom = parseLegacyMyDayState(
      JSON.stringify({
        version: 1,
        day: "2026-12-31",
        selectedIds: ["a"],
        focusIds: [],
        leftoverIds: ["b"],
        leftoverFrom: null,
      }),
    );
    expect(v1NoFrom?.history).toEqual({});

    for (const raw of [
      null,
      "",
      "not json",
      "[]",
      '{"version":3,"day":"2026-12-31","focusIds":[],"order":[]}',
      '{"version":2,"day":"2026-12-31","selectedIds":[],"focusIds":[],"leftoverIds":[],"leftoverFrom":null}',
      '{"version":2,"day":"2026-12-31","selectedIds":[],"focusIds":[],"leftoverIds":[],"leftoverFrom":null,"history":[]}',
      '{"version":1,"day":"bad","selectedIds":[],"focusIds":[],"leftoverIds":[],"leftoverFrom":null}',
      '{"version":1,"day":"2026-12-31","selectedIds":[],"focusIds":[],"leftoverIds":[],"leftoverFrom":"bad"}',
      '{"version":1,"day":"2026-12-31","selectedIds":"a","focusIds":[],"leftoverIds":[],"leftoverFrom":null}',
    ])
      expect(parseLegacyMyDayState(raw)).toBeNull();
  });

  it("旧版选择按历史日期、待整理、当天选择的先后映射到计划日期，后者覆盖前者", () => {
    const legacy: LegacyMyDayState = {
      version: 2,
      day: "2026-12-31",
      selectedIds: ["a", "shared"],
      focusIds: ["a"],
      leftoverIds: ["b", "shared"],
      leftoverFrom: "2026-12-30",
      history: {
        "2026-12-29": ["a"],
        "2026-12-30": ["b"],
      },
    };
    expect([...legacyMyDayPlan(legacy)]).toEqual([
      ["a", "2026-12-31"],
      ["b", "2026-12-30"],
      ["shared", "2026-12-31"],
    ]);

    const noLeftoverDay = legacyMyDayPlan({
      ...legacy,
      leftoverFrom: null,
      leftoverIds: ["c"],
    });
    expect(noLeftoverDay.get("c")).toBe("2026-12-31");
  });

  it("迁移只给仍存在且未归档的条目写入计划日期，失败返回 false 以便重试", async () => {
    const legacy: LegacyMyDayState = {
      version: 2,
      day: "2026-12-31",
      selectedIds: ["a", "gone", "archived"],
      focusIds: ["a"],
      leftoverIds: ["b"],
      leftoverFrom: "2026-12-30",
      history: { "2026-12-29": ["c"] },
    };
    const planned: Array<[string, string]> = [];
    const ok = await migrateLegacyMyDay(legacy, {
      listExisting: async (ids) => {
        expect(ids).toEqual(["c", "b", "a", "gone", "archived"]);
        return [
          item("a"),
          item("b"),
          item("c"),
          item("archived", { archived: true }),
        ];
      },
      plan: async (id, day) => {
        planned.push([id, day]);
      },
    });
    expect(ok).toBe(true);
    expect(planned).toEqual([
      ["c", "2026-12-29"],
      ["b", "2026-12-30"],
      ["a", "2026-12-31"],
    ]);

    const noEntries = await migrateLegacyMyDay(
      { ...legacy, selectedIds: [], leftoverIds: [], history: {} },
      {
        listExisting: async () => {
          throw new Error("should not be called");
        },
        plan: async () => {},
      },
    );
    expect(noEntries).toBe(true);

    const failed = await migrateLegacyMyDay(legacy, {
      listExisting: async () => [item("a")],
      plan: async () => {
        throw new Error("write failed");
      },
    });
    expect(failed).toBe(false);
  });

  it("迁移后只有更新的计划列表加载成功才解除 reconcile 门禁", () => {
    expect(legacyMigrationReloaded(null, 4)).toBe(false);
    // 迁移成功但 follow-up reload 失败：tick 未前进，仍保持门禁。
    expect(legacyMigrationReloaded(4, 4)).toBe(false);
    // 后续任一次 listPlannedTodos 成功都会推进 tick 并解除门禁。
    expect(legacyMigrationReloaded(4, 5)).toBe(true);
  });

  it("迁移后的 v3 偏好保留当天的焦点与顺序", () => {
    const legacy: LegacyMyDayState = {
      version: 2,
      day: "2026-12-31",
      selectedIds: ["b", "a"],
      focusIds: ["a", "missing", "b"],
      leftoverIds: ["c", "a"],
      leftoverFrom: "2026-12-30",
      history: {},
    };
    expect(legacyToMyDayState(legacy)).toEqual({
      version: 3,
      day: "2026-12-31",
      focusIds: ["a", "b"],
      order: ["b", "a", "c"],
    });
  });
});

describe("计划日期驱动的我的今天", () => {
  it("计划在今天的未归档条目进入我的今天，含已完成与子项，不含归档或其他日期", () => {
    const today = "2026-12-31";
    const planned = [
      item("a", { planned_date: today }),
      item("child", { parent_id: "a", planned_date: today }),
      item("done", { done: true, planned_date: today }),
      item("archived", { archived: true, planned_date: today }),
      item("yesterday", { planned_date: "2026-12-30" }),
      item("unplanned"),
    ];
    expect(plannedTodayItems(planned, today).map((entry) => entry.id)).toEqual([
      "a",
      "child",
      "done",
    ]);
    expect(plannedTodayItems([], today)).toEqual([]);
  });

  it("按保存的手动顺序排列，未记录的条目按后端顺序排在后面", () => {
    const items = [item("a"), item("b"), item("c"), item("d")];
    expect(
      orderedMyDayItems(items, ["c", "missing", "a"]).map((e) => e.id),
    ).toEqual(["c", "a", "b", "d"]);
    expect(orderedMyDayItems(items, []).map((e) => e.id)).toEqual([
      "a",
      "b",
      "c",
      "d",
    ]);
  });

  it("昨日待整理是计划日期早于今天且未完成的条目，最新的日期在前", () => {
    const today = "2026-12-31";
    const planned = [
      item("older", { planned_date: "2026-12-29" }),
      item("newer", { planned_date: "2026-12-30" }),
      item("today", { planned_date: today }),
      item("future", { planned_date: "2027-01-01" }),
      item("done", { done: true, planned_date: "2026-12-30" }),
      item("blank", { title: "   ", planned_date: "2026-12-30" }),
      item("archived", { archived: true, planned_date: "2026-12-30" }),
    ];
    const result = myDayLeftovers(planned, today);
    expect(result.items.map((entry) => entry.id)).toEqual(["newer", "older"]);
    expect(result.from).toBe("2026-12-30");
    expect(myDayLeftovers([], today)).toEqual({ items: [], from: null });
    expect(
      myDayLeftovers(
        [item("only-done", { done: true, planned_date: "2026-12-30" })],
        today,
      ),
    ).toEqual({ items: [], from: null });
  });

  it("同日重算按计划条目保留顺序并追加新条目，已完成条目保留但不能作为重点", () => {
    const today = new Date(2026, 11, 31, 9, 0);
    const saved = state({
      order: ["a", "gone", "done", "child"],
      focusIds: ["a", "done", "gone"],
    });
    const planned = [
      item("a", { planned_date: "2026-12-31" }),
      item("done", { done: true, planned_date: "2026-12-31" }),
      item("child", { parent_id: "a", planned_date: "2026-12-31" }),
      item("new", { planned_date: "2026-12-31" }),
    ];
    const result = reconcileMyDay(saved, planned, today);
    expect(result.state.order).toEqual(["a", "done", "child", "new"]);
    expect(result.state.focusIds).toEqual(["a"]);
    expect(result.changed).toBe(true);
    expect(result.rolled).toBe(false);
    expect(result.clockBack).toBe(false);
    expect(result.state.day).toBe("2026-12-31");
  });

  it("顺序与计划条目一致时重算不误判为变化", () => {
    const ordered = state({
      order: ["c", "a", "b"],
      focusIds: ["a"],
    });
    const planned = [
      item("a", { planned_date: "2026-12-31" }),
      item("b", { planned_date: "2026-12-31" }),
      item("c", { planned_date: "2026-12-31" }),
    ];
    const result = reconcileMyDay(ordered, planned, now);
    expect(result.changed).toBe(false);
    expect(result.state.order).toEqual(["c", "a", "b"]);
    expect(result.state.focusIds).toEqual(["a"]);
  });

  it("任意层级的未完成子项都可加入今天，已完成或空白条目不加入", () => {
    expect(canJoinMyDay(item("root"))).toBe(true);
    expect(canJoinMyDay(item("child", { parent_id: "root" }))).toBe(true);
    expect(canJoinMyDay(item("grand", { parent_id: "child" }))).toBe(true);
    expect(
      canJoinMyDay(item("done-child", { parent_id: "root", done: true })),
    ).toBe(false);
    expect(canJoinMyDay(item("blank", { title: "   " }))).toBe(false);
  });

  it("跨天重置当天的重点与手动顺序，昨天的计划仍由条目的 planned_date 保留", () => {
    const saved = state({
      day: "2026-12-30",
      focusIds: ["a"],
      order: ["b", "a"],
    });
    const yesterdayPlan = [
      item("a", { planned_date: "2026-12-30" }),
      item("b", { planned_date: "2026-12-30" }),
    ];
    const result = reconcileMyDay(saved, [], now);
    expect(result.state.day).toBe("2026-12-31");
    expect(result.state.order).toEqual([]);
    expect(result.state.focusIds).toEqual([]);
    expect(result.rolled).toBe(true);
    expect(reconcileMyDay(result.state, [], now).changed).toBe(false);
    // The items themselves still carry yesterday's plan date.
    expect(yesterdayPlan.map((entry) => entry.planned_date)).toEqual([
      "2026-12-30",
      "2026-12-30",
    ]);
  });

  it("跨天后今天已有计划条目时按后端顺序重建顺序且不保留昨天的重点", () => {
    const saved = state({
      day: "2026-12-30",
      focusIds: ["a"],
      order: ["b", "a"],
    });
    const plannedToday = [
      item("a", { planned_date: "2026-12-31" }),
      item("c", { planned_date: "2026-12-31" }),
    ];
    const result = reconcileMyDay(saved, plannedToday, now);
    expect(result.rolled).toBe(true);
    expect(result.state.day).toBe("2026-12-31");
    expect(result.state.order).toEqual(["a", "c"]);
    expect(result.state.focusIds).toEqual([]);
  });

  it("时钟回拨保留偏好并标记 clockBack", () => {
    const saved = state({
      day: "2027-01-01",
      focusIds: ["a"],
      order: ["a"],
    });
    const result = reconcileMyDay(saved, [], now);
    expect(result.state).toBe(saved);
    expect(result.state.day).toBe("2027-01-01");
    expect(result.state.focusIds).toEqual(["a"]);
    expect(result.clockBack).toBe(true);
    expect(result.rolled).toBe(false);
    expect(result.changed).toBe(false);
  });

  it("焦点只接受当前顺序里的条目，最多三项且保留最后选中的三项", () => {
    const ids = ["a", "b", "c", "d"];
    let current = state({ order: ids });
    for (const id of ids) current = toggleMyDayFocus(current, id);
    expect(current.focusIds).toEqual(ids.slice(-MY_DAY_FOCUS_MAX));

    const untouched = toggleMyDayFocus(current, "missing");
    expect(untouched).toBe(current);
    const removed = toggleMyDayFocus(current, "d");
    expect(removed.focusIds).toEqual(["b", "c"]);
    expect(TODO_MY_DAY_KEY).toBe("flowdesk-todo-my-day");
  });

  it("手动排序只改 order，返回新状态且不修改原数组", () => {
    const selected = state({
      order: ["a", "b", "c", "d"],
      focusIds: ["a"],
    });
    const movedUp = reorderMyDaySelection(selected, 0, "c");
    expect(movedUp.order).toEqual(["c", "a", "b", "d"]);
    expect(movedUp.focusIds).toEqual(["a"]);
    expect(selected.order).toEqual(["a", "b", "c", "d"]);

    const movedDown = reorderMyDaySelection(movedUp, 2, "a");
    expect(movedDown.order).toEqual(["c", "b", "a", "d"]);

    const saved = parseMyDayState(formatMyDayState(movedDown));
    expect(saved?.order).toEqual(["c", "b", "a", "d"]);
    expect(saved?.focusIds).toEqual(["a"]);

    expect(reorderMyDaySelection(selected, 0, "a").order).toEqual(
      selected.order,
    );
    expect(reorderMyDaySelection(selected, 4, "a")).toBe(selected);
    expect(reorderMyDaySelection(selected, 1, "missing")).toBe(selected);
  });

  it("今天的预估负荷只累加未完成且有效的正数分钟", () => {
    const items = [
      item("a", { duration_minutes: 30 }),
      item("none"),
      item("zero", { duration_minutes: 0 }),
      item("b", { duration_minutes: 90 }),
      item("negative", { duration_minutes: -5 }),
      item("nan", { duration_minutes: Number.NaN }),
      item("infinite", { duration_minutes: Number.POSITIVE_INFINITY }),
      item("done", { done: true, duration_minutes: 45 }),
    ];
    const before = JSON.stringify(items);
    expect(myDayEstimatedMinutes(items)).toBe(120);
    expect(myDayEstimatedMinutes([])).toBe(0);
    expect(JSON.stringify(items)).toBe(before);
  });

  it("键盘排序方向键只在列表内部给出目标索引，边界与其他按键返回 null", () => {
    expect(reorderTargetForKey(0, "ArrowDown", 3)).toBe(1);
    expect(reorderTargetForKey(1, "ArrowUp", 3)).toBe(0);
    expect(reorderTargetForKey(1, "ArrowDown", 3)).toBe(2);
    expect(reorderTargetForKey(2, "ArrowUp", 3)).toBe(1);
    expect(reorderTargetForKey(0, "ArrowUp", 3)).toBeNull();
    expect(reorderTargetForKey(2, "ArrowDown", 3)).toBeNull();
    expect(reorderTargetForKey(0, "ArrowDown", 1)).toBeNull();
    expect(reorderTargetForKey(0, "ArrowDown", 0)).toBeNull();
    expect(reorderTargetForKey(1, "Home", 3)).toBeNull();
    expect(reorderTargetForKey(1, "Enter", 3)).toBeNull();
  });

  it("拖动基线比较同时检查长度与顺序", () => {
    expect(sameIdOrder(["a", "b", "c"], ["a", "b", "c"])).toBe(true);
    expect(sameIdOrder([], [])).toBe(true);
    expect(sameIdOrder(["a", "b"], ["b", "a"])).toBe(false);
    expect(sameIdOrder(["a", "b"], ["a", "b", "c"])).toBe(false);
    expect(sameIdOrder(["a", "b", "c"], ["a", "b"])).toBe(false);
    expect(sameIdOrder(["a"], ["b"])).toBe(false);
  });

  it("今天智能视图同时包含今天到期与计划日期是今天的条目（含子项）", () => {
    const today = "2026-12-31";
    const dueToday = item("due-today", { due_date: today });
    const future = item("future", { due_date: "2027-01-02" });
    const undated = item("undated");
    const child = item("child", {
      parent_id: "root",
      due_date: "2027-01-01",
    });
    const other = item("other", { due_date: "2027-01-01" });
    const plannedIds = new Set(["future", "undated", "child"]);
    expect(
      [dueToday, future, undated, child, other].filter((entry) =>
        matchesTodaySmartView(entry, today, plannedIds),
      ),
    ).toEqual([dueToday, future, undated, child]);
    expect(matchesTodaySmartView(dueToday, today, new Set())).toBe(true);
    expect(matchesTodaySmartView(other, today, plannedIds)).toBe(false);
  });

  it("日历把今天的计划条目按手动顺序放到今天最前，不重复当天到期项，其他日期不变", () => {
    const dueToday = item("due-today", { due_date: "2026-12-31" });
    const other = item("other", { due_date: "2026-12-31" });
    const child = item("child", { parent_id: "root" });
    expect(
      mergeMyDayIntoDay(
        "2026-12-31",
        "2026-12-31",
        [dueToday, other],
        [child, dueToday],
      ),
    ).toEqual([child, dueToday, other]);
    expect(
      mergeMyDayIntoDay("2026-12-30", "2026-12-31", [dueToday], [child]),
    ).toEqual([dueToday]);
    expect(
      mergeMyDayIntoDay("2026-12-31", "2026-12-31", [dueToday], []),
    ).toEqual([dueToday]);
  });

  it("过去日期的计划同样按顺序放在该日最前并去重，空计划不改动当天条目", () => {
    const planned = item("planned", { parent_id: "root" });
    const due = item("due", { due_date: "2026-12-30" });
    const other = item("other", { due_date: "2026-12-30" });
    expect(mergePlannedIntoDay([due, other], [planned, due])).toEqual([
      planned,
      due,
      other,
    ]);
    expect(mergePlannedIntoDay([due], [])).toEqual([due]);
  });

  it("只有从今天的格子拖到其他日期才清除计划日期", () => {
    expect(
      shouldUnplanOnDrop("2026-12-31", "2027-01-01", "2026-12-31", true),
    ).toBe(true);
    expect(
      shouldUnplanOnDrop("2026-12-31", "2026-12-31", "2026-12-31", true),
    ).toBe(false);
    expect(
      shouldUnplanOnDrop("2026-12-30", "2027-01-01", "2026-12-31", true),
    ).toBe(false);
    expect(
      shouldUnplanOnDrop("2026-12-31", "2027-01-01", "2026-12-31", false),
    ).toBe(false);
    expect(shouldUnplanOnDrop("", "2027-01-01", "2026-12-31", true)).toBe(
      false,
    );
  });

  it("日历拖放只接受未完成的顶层条目跨格移动，并从今天拖走时标记清除计划日期", () => {
    const parent = item("parent", { due_date: "2026-12-31" });
    const child = item("child", {
      parent_id: "parent",
      due_date: "2026-12-31",
    });
    const done = item("done", {
      due_date: "2026-12-31",
      done: true,
    });
    expect(
      resolveCalendarDrop(
        parent,
        "2026-12-31",
        "2027-01-01",
        "2026-12-31",
        true,
      ),
    ).toEqual({ item: parent, day: "2027-01-01", unplan: true });
    expect(
      resolveCalendarDrop(
        parent,
        "2026-12-30",
        "2027-01-01",
        "2026-12-31",
        true,
      ),
    ).toEqual({ item: parent, day: "2027-01-01", unplan: false });
    expect(
      resolveCalendarDrop(
        child,
        "2026-12-31",
        "2027-01-01",
        "2026-12-31",
        true,
      ),
    ).toBeNull();
    expect(
      resolveCalendarDrop(done, "2026-12-31", "2027-01-01", "2026-12-31", true),
    ).toBeNull();
    expect(
      resolveCalendarDrop(
        parent,
        "2026-12-31",
        "2026-12-31",
        "2026-12-31",
        true,
      ),
    ).toBeNull();
    expect(
      resolveCalendarDrop(
        undefined,
        "2026-12-31",
        "2027-01-01",
        "2026-12-31",
        true,
      ),
    ).toBeNull();
  });

  it("改期成功后才清除计划日期，失败或抛错时保留原计划", async () => {
    const parent = item("parent", { due_date: "2026-12-31" });
    const decision = resolveCalendarDrop(
      parent,
      "2026-12-31",
      "2027-01-01",
      "2026-12-31",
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
});

describe("我的今天首屏加载生命周期", () => {
  it("计划条目尚未加载时不按空列表剔除已保存的顺序与重点", () => {
    const saved = state({
      order: ["a", "b"],
      focusIds: ["a"],
    });
    const beforeLoad = reconcileLoadedMyDay(saved, [], false, now);
    expect(beforeLoad.state).toBe(saved);
    expect(beforeLoad.changed).toBe(false);
    expect(beforeLoad.rolled).toBe(false);

    const afterLoad = reconcileLoadedMyDay(
      beforeLoad.state,
      [
        item("a", { planned_date: "2026-12-31" }),
        item("b", { planned_date: "2026-12-31" }),
      ],
      true,
      now,
    );
    expect(afterLoad.state.order).toEqual(["a", "b"]);
    expect(afterLoad.state.focusIds).toEqual(["a"]);
    expect(afterLoad.changed).toBe(false);
  });

  it("跨天启动在计划条目加载完成后才重置当天的重点与顺序", () => {
    const saved = state({
      day: "2026-12-30",
      order: ["a"],
      focusIds: ["a"],
    });
    expect(reconcileLoadedMyDay(saved, [], false, now).state).toBe(saved);
    const loaded = reconcileLoadedMyDay(saved, [], true, now);
    expect(loaded.rolled).toBe(true);
    expect(loaded.state.day).toBe("2026-12-31");
    expect(loaded.state.order).toEqual([]);
    expect(loaded.state.focusIds).toEqual([]);
  });

  it("同一计划列表引用在跨午夜重算时滚动当天的偏好", () => {
    const beforeMidnight = new Date(2026, 11, 31, 23, 59);
    const afterMidnight = new Date(2027, 0, 1, 0, 1);
    const planned = [item("a", { planned_date: "2026-12-31" })];
    const saved = state({
      day: "2026-12-31",
      order: ["a"],
      focusIds: ["a"],
    });
    const before = reconcileLoadedMyDay(saved, planned, true, beforeMidnight);
    expect(before.rolled).toBe(false);
    expect(before.state.order).toEqual(["a"]);
    // After midnight the hook derives plannedToday with the new day key.
    const plannedAfterMidnight = plannedTodayItems(planned, "2027-01-01");
    expect(plannedAfterMidnight).toEqual([]);
    const after = reconcileLoadedMyDay(
      saved,
      plannedAfterMidnight,
      true,
      afterMidnight,
    );
    expect(after.rolled).toBe(true);
    expect(after.state.order).toEqual([]);
    expect(after.state.focusIds).toEqual([]);
    expect(after.clockBack).toBe(false);
  });

  it("页面在计划列表首次加载成功前不 reconcile，加入与移出通过 planned_date 写回条目", () => {
    expect(todoPageSource).toMatch(
      /reconcileLoadedMyDay\(\s*myDay,\s*plannedToday,\s*plannedLoaded && !legacyPending,\s*now,?\s*\)/,
    );
    expect(todoPageSource).toContain("const todayKey = todayKeyOf(now);");
    expect(todoPageSource).toMatch(
      /\[plannedLoaded,\s*legacyPending,\s*plannedToday,\s*myDay,\s*todayKey\]/,
    );
    expect(todoPageSource).toMatch(
      /\[searched,\s*smartView,\s*activeFilter,\s*myDaySelectedIds,\s*todayKey\]/,
    );
    expect(todoPageSource).toMatch(
      /if \(todoResult\.status === "fulfilled"\) \{\s*setItems\(todoResult\.value\);\s*setItemsLoaded\(true\);/,
    );
    expect(todoPageSource).toMatch(
      /if \(plannedResult\.status === "fulfilled"\) \{\s*setPlannedItems\(plannedResult\.value\);\s*setPlannedLoaded\(true\);/,
    );
    expect(todoPageSource).toContain(
      "service.updateTodo(id, { planned_date: planned ? todayKey : null })",
    );
    expect(todoPageSource).toContain("planned_date: inMyDay ? null : todayKey");
    expect(todoPageSource).toContain(
      "...(joinMyDay ? { planned_date: todayKey } : {})",
    );
    // Legacy localStorage choices are written onto the items, not kept as membership.
    expect(todoPageSource).toContain("migrateLegacyMyDay(legacy, {");
    expect(todoPageSource).toContain(
      "plan: (id, day) => service.updateTodo(id, { planned_date: day })",
    );
    expect(todoPageSource).toContain(
      "listExisting: (ids) => service.getTodoSubtrees(ids)",
    );
    expect(todoPageSource).toContain(
      "setPlannedLoadTick((value) => value + 1);",
    );
    expect(todoPageSource).toContain(
      "useTodoMyDay({ plannedItems, plannedLoaded, plannedLoadTick, reload })",
    );
    expect(todoPageSource).toContain(
      "legacyMigrationReloaded(legacyReloadTickRef.current, plannedLoadTick)",
    );
    // 迁移/跟进 effect 依赖成功加载令牌，失败后后续成功加载可重试并解除门禁。
    expect(todoPageSource).toMatch(
      /\[\s*plannedLoaded,\s*plannedLoadTick,\s*legacyPending,\s*legacy,\s*legacyMigrated,\s*storeMyDay,?\s*\]/,
    );
    expect(todoPageSource).toMatch(
      /\[\s*plannedLoaded,\s*plannedLoadTick,\s*legacyPending,\s*legacy,\s*legacyMigrated,\s*reload,?\s*\]/,
    );
  });
});
