import { describe, expect, it } from "vitest";
import type { TodoItem } from "./types";
import { todoPageSource } from "./todoPageSource.mjs";
import { canJoinMyDay, shiftDay } from "./todos";
import {
  MY_DAY_FOCUS_MAX,
  MY_DAY_HISTORY_DAYS_MAX,
  MY_DAY_IDS_MAX,
  TODO_MY_DAY_KEY,
  dismissMyDayLeftover,
  emptyMyDayState,
  formatMyDayState,
  matchesTodaySmartView,
  mergeMyDayIntoDay,
  mergePlannedIntoDay,
  myDayEstimatedMinutes,
  myDaySelectedItems,
  parseMyDayState,
  performCalendarDrop,
  promoteMyDayLeftover,
  reconcileLoadedMyDay,
  reconcileMyDay,
  removeMyDaySelection,
  reorderMyDaySelection,
  reorderTargetForKey,
  resolveCalendarDrop,
  sameIdOrder,
  shouldUnplanOnDrop,
  toggleMyDayFocus,
  toggleMyDaySelection,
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

describe("我的今天本地选择状态", () => {
  it("解析与格式化往返，并拒绝坏数据", () => {
    const saved = state({
      selectedIds: ["a", "b"],
      focusIds: ["a"],
      leftoverIds: ["c"],
      leftoverFrom: "2026-12-30",
      history: { "2026-12-29": ["b"], "2026-12-30": ["a", "c"] },
    });
    expect(parseMyDayState(formatMyDayState(saved))).toEqual(saved);
    for (const raw of [
      null,
      "",
      "not json",
      "[]",
      '{"version":3,"day":"2026-12-31","selectedIds":[],"focusIds":[],"leftoverIds":[],"leftoverFrom":null,"history":{}}',
      '{"version":2,"day":"2026-12-31","selectedIds":[],"focusIds":[],"leftoverIds":[],"leftoverFrom":null}',
      '{"version":2,"day":"2026-12-31","selectedIds":[],"focusIds":[],"leftoverIds":[],"leftoverFrom":null,"history":[]}',
      '{"version":1,"day":"bad","selectedIds":[],"focusIds":[],"leftoverIds":[],"leftoverFrom":null}',
      '{"version":1,"day":"2026-12-31","selectedIds":[],"focusIds":[],"leftoverIds":[],"leftoverFrom":"bad"}',
      '{"version":1,"day":"2026-12-31","selectedIds":"a","focusIds":[],"leftoverIds":[],"leftoverFrom":null}',
    ])
      expect(parseMyDayState(raw)).toBeNull();
  });

  it("v1 状态迁移时把昨日待整理记为该日期的计划历史", () => {
    const parsed = parseMyDayState(
      JSON.stringify({
        version: 1,
        day: "2026-12-31",
        selectedIds: [],
        focusIds: [],
        leftoverIds: ["a", "a", "b"],
        leftoverFrom: "2026-12-30",
      }),
    );
    expect(parsed?.version).toBe(2);
    expect(parsed?.history).toEqual({ "2026-12-30": ["a", "b"] });
    const none = parseMyDayState(
      JSON.stringify({
        version: 1,
        day: "2026-12-31",
        selectedIds: ["a"],
        focusIds: ["a"],
        leftoverIds: [],
        leftoverFrom: null,
      }),
    );
    expect(none?.history).toEqual({});
    expect(none?.selectedIds).toEqual(["a"]);
  });

  it("解析时清理空白、重复与超限 ID，焦点只保留已选任务", () => {
    const ids = Array.from({ length: MY_DAY_IDS_MAX - 1 }, (_, i) => `t${i}`);
    const parsed = parseMyDayState(
      JSON.stringify({
        version: 2,
        day: "2026-12-31",
        selectedIds: [...ids, " a ", "a", ""],
        focusIds: [" a ", "missing", "t0", "t1", "t2", "t3"],
        leftoverIds: ["x", "x", " "],
        leftoverFrom: null,
        history: {
          "2026-12-30": [" y ", "y", " "],
          "2026-12-29": [],
          bad: ["z"],
        },
      }),
    );
    expect(parsed?.selectedIds).toHaveLength(MY_DAY_IDS_MAX);
    expect(parsed?.selectedIds).toContain("a");
    expect(parsed?.focusIds).toEqual(["a", "t0", "t1"]);
    expect(parsed?.leftoverIds).toEqual(["x"]);
    expect(parsed?.history).toEqual({ "2026-12-30": ["y"] });
  });

  it("计划历史只保留最近的有计划日期，按日期排序并跳过空列表", () => {
    const history: Record<string, string[]> = {
      "2026-12-30": ["newest"],
      // Newer empty placeholders must not consume cap slots from real plans.
      "2026-12-31": [],
      "2027-01-01": [],
    };
    for (let i = 0; i < MY_DAY_HISTORY_DAYS_MAX + 2; i += 1)
      history[shiftDay("2026-01-01", i)] = [`d${i}`];
    const parsed = parseMyDayState(
      JSON.stringify({
        version: 2,
        day: "2026-12-31",
        selectedIds: [],
        focusIds: [],
        leftoverIds: [],
        leftoverFrom: null,
        history,
      }),
    );
    const days = Object.keys(parsed?.history ?? {});
    expect(days).toHaveLength(MY_DAY_HISTORY_DAYS_MAX);
    expect(days[0]).toBe(shiftDay("2026-01-01", 3));
    expect(days[days.length - 1]).toBe("2026-12-30");
    expect(parsed?.history["2026-12-30"]).toEqual(["newest"]);
    expect(parsed?.history["2026-12-31"]).toBeUndefined();
    expect(parsed?.history["2027-01-01"]).toBeUndefined();
  });

  it("同日剔除已删除/已完成，保留子项与孤儿，保持保存顺序", () => {
    const today = new Date(2026, 11, 31, 9, 0);
    const saved = state({
      selectedIds: ["a", "gone", "done", "child", "orphan"],
      focusIds: ["a", "done"],
      leftoverIds: ["b", "a"],
    });
    const items = [
      item("a"),
      item("done", { done: true }),
      item("child", { parent_id: "a" }),
      item("orphan", { parent_id: "missing" }),
      item("b"),
    ];
    const result = reconcileMyDay(saved, items, today);
    expect(result.state.selectedIds).toEqual(["a", "child", "orphan"]);
    expect(result.state.focusIds).toEqual(["a"]);
    expect(result.state.leftoverIds).toEqual(["b"]);
    expect(result.changed).toBe(true);
    expect(result.rolled).toBe(false);
  });

  it("任意层级的未完成子项都可加入今天，已完成或空白条目不加入", () => {
    expect(canJoinMyDay(item("root"))).toBe(true);
    expect(canJoinMyDay(item("child", { parent_id: "root" }))).toBe(true);
    expect(canJoinMyDay(item("grand", { parent_id: "child" }))).toBe(true);
    expect(
      canJoinMyDay(item("done-child", { parent_id: "root", done: true })),
    ).toBe(false);
    expect(canJoinMyDay(item("blank", { title: "   " }))).toBe(false);

    const saved = state({ selectedIds: ["child", "grand"] });
    const result = reconcileMyDay(
      saved,
      [
        item("root"),
        item("child", { parent_id: "root" }),
        item("grand", { parent_id: "child" }),
      ],
      now,
    );
    expect(result.state.selectedIds).toEqual(["child", "grand"]);
    expect(result.changed).toBe(false);
  });

  it("跨天只把未完成选择放入昨日待整理，不自动选入今天", () => {
    const saved = state({
      day: "2026-12-30",
      selectedIds: ["a", "b", "gone"],
      focusIds: ["a"],
      leftoverIds: ["c", "b"],
      leftoverFrom: "2026-12-29",
    });
    const result = reconcileMyDay(
      saved,
      [item("a"), item("b"), item("c")],
      now,
    );
    expect(result.state.day).toBe("2026-12-31");
    expect(result.state.selectedIds).toEqual([]);
    expect(result.state.focusIds).toEqual([]);
    expect(result.state.leftoverIds).toEqual(["a", "b", "c"]);
    expect(result.state.leftoverFrom).toBe("2026-12-30");
    expect(result.state.history).toEqual({ "2026-12-30": ["a", "b"] });
    expect(result.rolled).toBe(true);
    expect(
      reconcileMyDay(result.state, [item("a"), item("b"), item("c")], now)
        .changed,
    ).toBe(false);
  });

  it("多次跨天按日期分别保留当日计划历史，不影响各自待整理", () => {
    const items = [item("a"), item("b"), item("c")];
    const day2 = new Date(2026, 11, 30, 9, 0);
    const day3 = new Date(2026, 11, 31, 9, 0);
    const rolled1 = reconcileMyDay(
      state({ day: "2026-12-29", selectedIds: ["a"], focusIds: ["a"] }),
      items,
      day2,
    );
    expect(rolled1.state.day).toBe("2026-12-30");
    expect(rolled1.state.history).toEqual({ "2026-12-29": ["a"] });
    expect(rolled1.state.leftoverIds).toEqual(["a"]);
    expect(rolled1.state.leftoverFrom).toBe("2026-12-29");

    const rolled2 = reconcileMyDay(
      { ...rolled1.state, selectedIds: ["b"], focusIds: ["b"] },
      items,
      day3,
    );
    expect(rolled2.state.day).toBe("2026-12-31");
    expect(rolled2.state.history).toEqual({
      "2026-12-29": ["a"],
      "2026-12-30": ["b"],
    });
    expect(rolled2.state.leftoverIds).toEqual(["b", "a"]);
    expect(rolled2.state.leftoverFrom).toBe("2026-12-30");

    // 之后的加入/忽略待整理不会删掉日期历史。
    const promoted = promoteMyDayLeftover(rolled2.state, "a");
    expect(promoted.history).toEqual(rolled2.state.history);
    const dismissed = dismissMyDayLeftover(rolled2.state, "a");
    expect(dismissed.history).toEqual(rolled2.state.history);
  });

  it("时钟回拨保留选择与待整理并标记 clockBack", () => {
    const saved = state({ day: "2027-01-01", selectedIds: ["a"] });
    const result = reconcileMyDay(saved, [item("a")], now);
    expect(result.state.day).toBe("2027-01-01");
    expect(result.state.selectedIds).toEqual(["a"]);
    expect(result.clockBack).toBe(true);
  });

  it("切换选择、焦点、提升与忽略待整理都保持 ID 一致", () => {
    let current = state({ selectedIds: ["a", "b"], leftoverIds: ["c", "d"] });
    current = toggleMyDaySelection(current, "a");
    expect(current.selectedIds).toEqual(["b"]);
    current = toggleMyDaySelection(current, "b");
    expect(current.selectedIds).toEqual([]);

    current = toggleMyDaySelection(state({ selectedIds: ["a", "b"] }), "a");
    current = toggleMyDaySelection(current, "a");
    expect(current.focusIds).toEqual([]);
    current = state({ selectedIds: ["a", "b"], leftoverIds: ["c", "d"] });
    current = toggleMyDayFocus(current, "a");
    current = toggleMyDayFocus(current, "b");
    expect(current.focusIds).toEqual(["a", "b"]);

    current = promoteMyDayLeftover(current, "c");
    expect(current.selectedIds).toEqual(["a", "b", "c"]);
    expect(current.leftoverIds).toEqual(["d"]);
    current = dismissMyDayLeftover(current, "d");
    expect(current.leftoverIds).toEqual([]);
    expect(current.leftoverFrom).toBeNull();
  });

  it("焦点最多三项，重排返回新状态且不修改原数组", () => {
    const ids = ["a", "b", "c", "d"];
    let current = state({ selectedIds: ids });
    for (const id of ids) current = toggleMyDayFocus(current, id);
    expect(current.focusIds).toEqual(ids.slice(-MY_DAY_FOCUS_MAX));

    const original = current.selectedIds;
    const reordered = reorderMyDaySelection(current, 2, "a");
    expect(reordered.selectedIds).toEqual(["b", "c", "a", "d"]);
    expect(original).toEqual(ids);
    expect(TODO_MY_DAY_KEY).toBe("flowdesk-todo-my-day");
  });

  it("今天的预估负荷只累加有效的正数分钟", () => {
    const items = [
      item("a", { duration_minutes: 30 }),
      item("none"),
      item("zero", { duration_minutes: 0 }),
      item("b", { duration_minutes: 90 }),
      item("negative", { duration_minutes: -5 }),
      item("nan", { duration_minutes: Number.NaN }),
      item("infinite", { duration_minutes: Number.POSITIVE_INFINITY }),
    ];
    const before = JSON.stringify(items);
    expect(myDayEstimatedMinutes(items)).toBe(120);
    expect(myDayEstimatedMinutes([])).toBe(0);
    expect(JSON.stringify(items)).toBe(before);
  });

  it("到期任务加入今天和完成都不会改写任务本身", () => {
    const due = item("due", { due_date: "2026-12-31" });
    const saved = state({ selectedIds: ["due"], focusIds: ["due"] });
    const joined = toggleMyDaySelection(state(), due.id);
    expect(joined.selectedIds).toEqual(["due"]);
    expect(due.due_date).toBe("2026-12-31");
    expect(due.done).toBe(false);

    const completed = reconcileMyDay(
      saved,
      [item("due", { due_date: "2026-12-31", done: true })],
      now,
    );
    expect(completed.state.selectedIds).toEqual([]);
    expect(completed.state.focusIds).toEqual([]);
    expect(completed.changed).toBe(true);
    expect(due.due_date).toBe("2026-12-31");
  });

  it("手动排序保留被移动项之外的顺序、焦点与其余状态，并持久化往返", () => {
    const selected = state({
      selectedIds: ["a", "b", "c", "d"],
      focusIds: ["a"],
      leftoverIds: ["z"],
    });
    const movedUp = reorderMyDaySelection(selected, 0, "c");
    expect(movedUp.selectedIds).toEqual(["c", "a", "b", "d"]);
    expect(movedUp.focusIds).toEqual(["a"]);
    expect(movedUp.leftoverIds).toEqual(["z"]);
    expect(selected.selectedIds).toEqual(["a", "b", "c", "d"]);

    const movedDown = reorderMyDaySelection(movedUp, 2, "a");
    expect(movedDown.selectedIds).toEqual(["c", "b", "a", "d"]);

    const saved = parseMyDayState(formatMyDayState(movedDown));
    expect(saved?.selectedIds).toEqual(["c", "b", "a", "d"]);
    expect(saved?.focusIds).toEqual(["a"]);

    expect(reorderMyDaySelection(selected, 0, "a").selectedIds).toEqual(
      selected.selectedIds,
    );
    expect(reorderMyDaySelection(selected, 4, "a")).toBe(selected);
    expect(reorderMyDaySelection(selected, 1, "missing")).toBe(selected);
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

  it("排序后的选择经跨天重算不误判为变化", () => {
    const ordered = reorderMyDaySelection(
      state({ day: "2026-12-31", selectedIds: ["a", "b", "c"] }),
      0,
      "c",
    );
    const reconcile = reconcileMyDay(
      ordered,
      [item("a"), item("b"), item("c")],
      now,
    );
    expect(reconcile.changed).toBe(false);
    expect(reconcile.state.selectedIds).toEqual(["c", "a", "b"]);
  });

  it("已选 ID 按保存顺序解析为未完成条目，含任意层级子项并跳过缺失/已完成", () => {
    const root = item("root");
    const child = item("child", { parent_id: "root" });
    const grand = item("grand", { parent_id: "child" });
    const done = item("done", { done: true });
    const blank = item("blank", { title: "  " });
    expect(
      myDaySelectedItems(
        [root, done, child, grand, blank],
        ["grand", "child", "missing", "done", "blank", "root"],
      ),
    ).toEqual([grand, child, root]);
    expect(myDaySelectedItems([root], [])).toEqual([]);
  });

  it("今天智能视图同时包含今天到期与已加入「我的今天」的条目（含子项）", () => {
    const today = "2026-12-31";
    const dueToday = item("due-today", { due_date: today });
    const future = item("future", { due_date: "2027-01-02" });
    const undated = item("undated");
    const child = item("child", {
      parent_id: "root",
      due_date: "2027-01-01",
    });
    const other = item("other", { due_date: "2027-01-01" });
    const selected = new Set(["future", "undated", "child"]);
    expect(
      [dueToday, future, undated, child, other].filter((entry) =>
        matchesTodaySmartView(entry, today, selected),
      ),
    ).toEqual([dueToday, future, undated, child]);
    expect(matchesTodaySmartView(dueToday, today, new Set())).toBe(true);
    expect(matchesTodaySmartView(other, today, selected)).toBe(false);
  });

  it("日历把「我的今天」按手动顺序放到今天最前，不重复当天到期项，其他日期不变", () => {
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

  it("当日计划历史同样按顺序放在该日最前并去重，空历史不改动当天条目", () => {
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

  it("只有从今天的格子拖到其他日期才移出「我的今天」", () => {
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

  it("移出我的今天幂等，不会把已移出的条目重新加回", () => {
    const selected = state({ selectedIds: ["a", "b"], focusIds: ["a"] });
    const removed = removeMyDaySelection(selected, "a");
    expect(removed.selectedIds).toEqual(["b"]);
    expect(removed.focusIds).toEqual([]);
    expect(removeMyDaySelection(removed, "a")).toBe(removed);
  });

  it("日历拖放只接受顶层条目跨格移动，并从今天拖走时标记移出", () => {
    const parent = item("parent", { due_date: "2026-12-31" });
    const child = item("child", {
      parent_id: "parent",
      due_date: "2026-12-31",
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

  it("改期成功后才移出我的今天，失败或抛错时保留原选择", async () => {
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
  it("items 尚未加载时不按空列表剔除已保存的选择", () => {
    const saved = state({
      selectedIds: ["a", "b"],
      focusIds: ["a"],
      leftoverIds: ["c"],
      leftoverFrom: "2026-12-30",
    });
    const beforeLoad = reconcileLoadedMyDay(saved, [], false, now);
    expect(beforeLoad.state).toBe(saved);
    expect(beforeLoad.changed).toBe(false);
    expect(beforeLoad.rolled).toBe(false);

    const afterLoad = reconcileLoadedMyDay(
      beforeLoad.state,
      [item("a"), item("b"), item("c")],
      true,
      now,
    );
    expect(afterLoad.state.selectedIds).toEqual(["a", "b"]);
    expect(afterLoad.state.focusIds).toEqual(["a"]);
    expect(afterLoad.state.leftoverIds).toEqual(["c"]);
    expect(afterLoad.changed).toBe(false);
  });

  it("演示模式预置状态同样在加载前保留，加载后保持稳定", () => {
    const demo = state({
      selectedIds: ["demo-weekly-materials", "demo-paper", "demo-review"],
      focusIds: ["demo-weekly-materials", "demo-paper"],
      leftoverIds: ["demo-profile"],
      leftoverFrom: "2026-12-30",
    });
    expect(reconcileLoadedMyDay(demo, [], false, now).state).toBe(demo);
    const loaded = reconcileLoadedMyDay(
      demo,
      [
        item("demo-weekly-materials"),
        item("demo-paper"),
        item("demo-review"),
        item("demo-profile"),
      ],
      true,
      now,
    );
    expect(loaded.changed).toBe(false);
    expect(loaded.state.selectedIds).toEqual(demo.selectedIds);
  });

  it("跨天启动在加载完成后把昨日选择转入待整理", () => {
    const saved = state({
      day: "2026-12-30",
      selectedIds: ["a"],
      focusIds: ["a"],
    });
    expect(reconcileLoadedMyDay(saved, [], false, now).state).toBe(saved);
    const loaded = reconcileLoadedMyDay(saved, [item("a")], true, now);
    expect(loaded.rolled).toBe(true);
    expect(loaded.state.day).toBe("2026-12-31");
    expect(loaded.state.selectedIds).toEqual([]);
    expect(loaded.state.leftoverIds).toEqual(["a"]);
    expect(loaded.state.leftoverFrom).toBe("2026-12-30");
    expect(loaded.state.history).toEqual({ "2026-12-30": ["a"] });
  });

  it("同一 items/myDay 引用在跨午夜重算时滚动 My Today", () => {
    const beforeMidnight = new Date(2026, 11, 31, 23, 59);
    const afterMidnight = new Date(2027, 0, 1, 0, 1);
    const items = [item("a"), item("b")];
    const saved = state({
      day: "2026-12-31",
      selectedIds: ["a"],
      focusIds: ["a"],
    });
    const before = reconcileLoadedMyDay(saved, items, true, beforeMidnight);
    expect(before.rolled).toBe(false);
    expect(before.state.selectedIds).toEqual(["a"]);
    const after = reconcileLoadedMyDay(saved, items, true, afterMidnight);
    expect(after.rolled).toBe(true);
    expect(after.state.selectedIds).toEqual([]);
    expect(after.state.leftoverIds).toEqual(["a"]);
    expect(after.state.leftoverFrom).toBe("2026-12-31");
    expect(after.state.history).toEqual({ "2026-12-31": ["a"] });
    expect(after.clockBack).toBe(false);
  });

  it("页面在首次加载成功前不 reconcile，异步加入今天用函数式更新", () => {
    expect(todoPageSource).toMatch(
      /reconcileLoadedMyDay\(\s*myDay,\s*items,\s*itemsLoaded,\s*now\s*\)/,
    );
    expect(todoPageSource).toContain("const todayKey = todayKeyOf(now);");
    expect(todoPageSource).toMatch(
      /\[itemsLoaded,\s*items,\s*myDay,\s*todayKey\]/,
    );
    expect(todoPageSource).toMatch(
      /\[searched,\s*smartView,\s*activeFilter,\s*myDaySelectedIds,\s*todayKey\]/,
    );
    expect(todoPageSource).toMatch(
      /if \(todoResult\.status === "fulfilled"\) \{\s*setItems\(todoResult\.value\);\s*setItemsLoaded\(true\);/,
    );
    expect(todoPageSource).toMatch(
      /storeMyDay\(\s*\(prev\)\s*=>\s*toggleMyDaySelection\(prev,\s*created\.id\)\s*\)/,
    );
  });
});
