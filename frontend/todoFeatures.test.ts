import { describe, expect, it } from "vitest";
import type { TodoItem } from "./types";
import {
  buildTodoTree,
  compareTodoBySavedOrder,
  isImportantTodo,
  reorderByTargetIndex,
  splitTodos,
  todayKeyOf,
} from "./todos";

const day = (offset: number) => {
  const d = new Date();
  d.setDate(d.getDate() + offset);
  return todayKeyOf(d);
};
const item = (id: string, extra: Partial<TodoItem> = {}): TodoItem => ({
  id,
  title: id,
  notes: "",
  done: false,
  archived: false,
  created_at: "2026-12-10T09:00:00+08:00",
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

describe("子项保存顺序", () => {
  it("树构建按 sort_order 排列子项，未排序的旧项排在后面", () => {
    const children = [
      item("legacy", { parent_id: "p" }),
      item("second", { parent_id: "p", sort_order: 1 }),
      item("first", { parent_id: "p", sort_order: 0 }),
      item("third", { parent_id: "p", sort_order: 2 }),
    ];

    expect(
      children
        .slice()
        .sort(compareTodoBySavedOrder)
        .map((c) => c.id),
    ).toEqual(["first", "second", "third", "legacy"]);
    expect(
      buildTodoTree([item("p"), ...children])[0].children.map((c) => c.id),
    ).toEqual(["first", "second", "third", "legacy"]);
  });
});

describe("子项拖动重排", () => {
  it("按目标索引插入，跳过被拖项自身的位置", () => {
    const ids = ["a", "b", "c", "d"];
    expect(reorderByTargetIndex(ids, "a", 2)).toEqual(["b", "c", "a", "d"]);
    expect(reorderByTargetIndex(ids, "d", 1)).toEqual(["a", "d", "b", "c"]);
    expect(reorderByTargetIndex(ids, "a", 0)).toEqual(ids);
  });

  it("重复的指针事件基于保存顺序计算，不会来回摆动", () => {
    const ids = ["a", "b", "c", "d"];
    const next = reorderByTargetIndex(ids, "a", 3);
    expect(next).toEqual(["b", "c", "d", "a"]);
    expect(reorderByTargetIndex(ids, "a", 3)).toEqual(next);
  });

  it("未知 id 或越界索引不改变列表", () => {
    const ids = ["a", "b", "c"];
    expect(reorderByTargetIndex(ids, "missing", 1)).toBe(ids);
    expect(reorderByTargetIndex(ids, "a", -1)).toBe(ids);
    expect(reorderByTargetIndex(ids, "a", 3)).toBe(ids);
  });
});

describe("演示模式默认待办", () => {
  it("默认 fixture 使用研究阅读示例的父子项", () => {
    // Pure view model: four parents, each with the screenshot's children.
    const fixtures = [
      item("paper"),
      item("paper-1", { parent_id: "paper", title: "Pangu" }),
      item("paper-2", { parent_id: "paper", title: "Minimax M4" }),
      item("paper-3", { parent_id: "paper", title: "Attention" }),
      item("paper-4", { parent_id: "paper", title: "MegaMoe" }),
      item("paper-5", { parent_id: "paper", title: "KVU" }),
      item("torch", { title: "Torchtitan" }),
    ];
    const tree = buildTodoTree(fixtures);
    expect(
      tree.find((g) => g.parent.id === "paper")?.children.map((c) => c.title),
    ).toEqual(["Pangu", "Minimax M4", "Attention", "MegaMoe", "KVU"]);
    expect(tree.find((g) => g.parent.title === "Torchtitan")).toBeDefined();
  });
});

describe("清空已完成的确认计数", () => {
  it("已完成父项和已完成子项都计入删除数量", () => {
    // The confirmation message must use the full done-row count, not just the
    // top-level groups shown in the archive section.
    const rows = [
      item("done-parent", { done: true }),
      item("done-child", { parent_id: "done-parent", done: true }),
      item("open-child", { parent_id: "done-parent" }),
      item("open-parent"),
    ];
    const doneRowCount = rows.filter((row) => row.done).length;
    expect(doneRowCount).toBe(2);
    expect(
      buildTodoTree(rows).filter(({ parent }) => parent.done),
    ).toHaveLength(1);
  });
});

describe("重要口径统一为高优先级", () => {
  it("中优先级不算重要，高优先级才算重要", () => {
    expect(isImportantTodo(item("medium", { priority: 2 }))).toBe(false);
    expect(isImportantTodo(item("high", { priority: 3 }))).toBe(true);
  });
});

describe("竞品深挖增量 fixture 视图逻辑", () => {
  const fixtures = [
    item("修复登录超时", { due_date: day(-1), priority: 3, tags: ["线上"] }),
    item("季度规划", { due_date: day(5), priority: 2, tags: ["规划"] }),
    item("回复邮件", { due_date: day(0), priority: 1 }),
    item("读技术文章", { priority: 0 }),
    item("升级依赖", {
      due_date: day(2),
      priority: 2,
      duration_minutes: 90,
      reminder_lead_seconds: 30,
      repeat_rule: "weekly",
    }),
  ];

  it("四象限按紧急=今天及以前、重要=高优先级落四个桶", () => {
    const today = day(0);
    const buckets: Record<string, string[]> = {
      do: [],
      plan: [],
      delegate: [],
      eliminate: [],
    };
    for (const i of fixtures) {
      if (i.done) continue;
      const urgent = Boolean(i.due_date && i.due_date <= today);
      const important = isImportantTodo(i);
      const key =
        urgent && important
          ? "do"
          : important
            ? "plan"
            : urgent
              ? "delegate"
              : "eliminate";
      buckets[key].push(i.title);
    }
    expect(buckets.do).toEqual(["修复登录超时"]);
    expect(buckets.plan).toEqual([]);
    expect(buckets.delegate).toEqual(["回复邮件"]);
    expect(buckets.eliminate).toEqual(["季度规划", "读技术文章", "升级依赖"]);
  });

  it("智能视图：重要与计划筛出预期集合", () => {
    expect(fixtures.filter(isImportantTodo).map((i) => i.title)).toEqual([
      "修复登录超时",
    ]);
    expect(fixtures.filter((i) => Boolean(i.due_date)).length).toBe(4);
  });

  it("排序：日期/优先级/标题都产生不同首项", () => {
    const byDate = [...fixtures].sort((a, b) =>
      (a.due_date ?? "9999").localeCompare(b.due_date ?? "9999"),
    );
    const byPriority = [...fixtures].sort((a, b) => b.priority - a.priority);
    const byTitle = [...fixtures].sort((a, b) =>
      a.title.localeCompare(b.title, "zh-CN"),
    );
    expect(byDate[0].title).toBe("修复登录超时");
    expect(byPriority[0].title).toBe("修复登录超时");
    expect(byTitle.map((i) => i.title)).toContain("读技术文章");
    expect(
      new Set(
        [byDate, byPriority, byTitle].map((a) =>
          a.map((i) => i.title).join("|"),
        ),
      ).size,
    ).toBe(3);
  });

  it("父子树与统计在 fixture 上稳定", () => {
    const tree = buildTodoTree(fixtures);
    expect(tree.length).toBe(5);
    const groups = splitTodos(fixtures);
    expect(groups.active.length).toBe(5);
    expect(groups.done.length).toBe(0);
  });
});
