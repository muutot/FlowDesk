import { describe, expect, it } from "vitest";
import type { TodoItem } from "./types";
import {
  MY_DAY_FOCUS_MAX,
  MY_DAY_IDS_MAX,
  TODO_MY_DAY_KEY,
  dismissMyDayLeftover,
  emptyMyDayState,
  formatMyDayState,
  myDayEstimatedMinutes,
  parseMyDayState,
  promoteMyDayLeftover,
  reconcileMyDay,
  reorderMyDaySelection,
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
    });
    expect(parseMyDayState(formatMyDayState(saved))).toEqual(saved);
    for (const raw of [
      null,
      "",
      "not json",
      "[]",
      '{"version":2,"day":"2026-12-31","selectedIds":[],"focusIds":[],"leftoverIds":[],"leftoverFrom":null}',
      '{"version":1,"day":"bad","selectedIds":[],"focusIds":[],"leftoverIds":[],"leftoverFrom":null}',
      '{"version":1,"day":"2026-12-31","selectedIds":[],"focusIds":[],"leftoverIds":[],"leftoverFrom":"bad"}',
      '{"version":1,"day":"2026-12-31","selectedIds":"a","focusIds":[],"leftoverIds":[],"leftoverFrom":null}',
    ])
      expect(parseMyDayState(raw)).toBeNull();
  });

  it("解析时清理空白、重复与超限 ID，焦点只保留已选任务", () => {
    const ids = Array.from({ length: MY_DAY_IDS_MAX - 1 }, (_, i) => `t${i}`);
    const parsed = parseMyDayState(
      JSON.stringify({
        version: 1,
        day: "2026-12-31",
        selectedIds: [...ids, " a ", "a", ""],
        focusIds: [" a ", "missing", "t0", "t1", "t2", "t3"],
        leftoverIds: ["x", "x", " "],
        leftoverFrom: null,
      }),
    );
    expect(parsed?.selectedIds).toHaveLength(MY_DAY_IDS_MAX);
    expect(parsed?.selectedIds).toContain("a");
    expect(parsed?.focusIds).toEqual(["a", "t0", "t1"]);
    expect(parsed?.leftoverIds).toEqual(["x"]);
  });

  it("同日剔除已删除/已完成/子项，保持保存顺序", () => {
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
    expect(result.state.selectedIds).toEqual(["a"]);
    expect(result.state.focusIds).toEqual(["a"]);
    expect(result.state.leftoverIds).toEqual(["b"]);
    expect(result.changed).toBe(true);
    expect(result.rolled).toBe(false);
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
    expect(result.rolled).toBe(true);
    expect(
      reconcileMyDay(result.state, [item("a"), item("b"), item("c")], now)
        .changed,
    ).toBe(false);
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
});
