import { describe, expect, it } from "vitest";
import { mergeTodoDetailRows, todoDetailNeedsFamily } from "./todoDetailFamily";
import type { TodoItem, TodoSummary } from "./types";

const todo = (id: string, extra: Partial<TodoItem> = {}): TodoItem => ({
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

const summary = (
  children: Record<string, { total: number; done: number }> = {},
): TodoSummary => ({
  active: 0,
  completed: 0,
  archived: 0,
  done_today: 0,
  top_level: 0,
  children,
});

describe("mergeTodoDetailRows", () => {
  it("活跃行覆盖旧的按需副本，详情行本身始终是最新副本", () => {
    const staleDone = todo("a", { done: true, title: "旧标题" });
    const freshActive = todo("a", { title: "新标题" });
    const extraChild = todo("b", {
      parent_id: "a",
      done: true,
      title: "已完成子项",
    });
    const detailParent = todo("p", { title: "详情父项" });
    const rows = mergeTodoDetailRows(
      [freshActive],
      [staleDone, extraChild],
      detailParent,
    );
    const byId = new Map(rows.map((row) => [row.id, row]));
    expect(rows.map((row) => row.id)).toEqual(["a", "b", "p"]);
    // The active row wins over the stale finished copy from `extras`.
    expect(byId.get("a")?.title).toBe("新标题");
    expect(byId.get("a")?.done).toBe(false);
    // Family rows that are not in the active list are kept.
    expect(byId.get("b")?.done).toBe(true);
    expect(byId.get("p")?.title).toBe("详情父项");
    // The opened detail row wins even over a fresh active copy.
    const withDetail = mergeTodoDetailRows(
      [freshActive],
      [staleDone],
      todo("a", { title: "详情" }),
    );
    expect(withDetail.find((row) => row.id === "a")?.title).toBe("详情");
  });

  it("没有详情行时保留按需拉取的家族行与当前活跃行", () => {
    const parent = todo("p");
    const doneChild = todo("c", { parent_id: "p", done: true });
    const activeChild = todo("d", { parent_id: "p" });
    const rows = mergeTodoDetailRows([parent, activeChild], [doneChild]);
    expect(rows.map((row) => row.id).sort()).toEqual(["c", "d", "p"]);
  });
});

describe("todoDetailNeedsFamily", () => {
  it("没有子项且已加载的详情不需要拉取家族", () => {
    const parent = todo("p");
    expect(todoDetailNeedsFamily("p", [parent], [], summary())).toBe(false);
  });

  it("子项全部是活跃行且与摘要一致时不需要拉取", () => {
    const parent = todo("p");
    const a = todo("a", { parent_id: "p" });
    const b = todo("b", { parent_id: "p" });
    expect(
      todoDetailNeedsFamily(
        "p",
        [parent, a, b],
        [],
        summary({ p: { total: 2, done: 0 } }),
      ),
    ).toBe(false);
  });

  it("摘要显示有未加载的已完成子项时需要拉取", () => {
    const parent = todo("p");
    const active = todo("a", { parent_id: "p" });
    expect(
      todoDetailNeedsFamily(
        "p",
        [parent, active],
        [],
        summary({ p: { total: 3, done: 2 } }),
      ),
    ).toBe(true);
  });

  it("截图场景：3 个子项全部已完成且未加载时拉取，加载后仍提示刷新", () => {
    const parent = todo("p");
    const done = ["a", "b", "c"].map((id) =>
      todo(id, {
        parent_id: "p",
        done: true,
        done_at: "2026-12-10T10:00:00+08:00",
      }),
    );
    const stat = summary({ p: { total: 3, done: 3 } });
    expect(todoDetailNeedsFamily("p", [parent], [], stat)).toBe(true);
    // Loaded rows match the summary counts, but finished rows still need a
    // refresh after writes so their done state cannot stay stale.
    expect(todoDetailNeedsFamily("p", [parent], done, stat)).toBe(true);
  });

  it("更深层存在未加载的已完成子项时也需要拉取", () => {
    const parent = todo("p");
    const child = todo("c", { parent_id: "p" });
    const grandchild = todo("g", { parent_id: "c" });
    expect(
      todoDetailNeedsFamily(
        "p",
        [parent, child, grandchild],
        [],
        summary({ p: { total: 1, done: 0 }, c: { total: 2, done: 1 } }),
      ),
    ).toBe(true);
  });

  it("更深层的子项已全部加载但包含已完成行时也要刷新", () => {
    const parent = todo("p");
    const child = todo("c", { parent_id: "p" });
    const grandchildDone = todo("g", { parent_id: "c", done: true });
    expect(
      todoDetailNeedsFamily(
        "p",
        [parent, child],
        [grandchildDone],
        summary({ p: { total: 1, done: 0 }, c: { total: 1, done: 1 } }),
      ),
    ).toBe(true);
  });

  it("已加载子项数量多于摘要（删除后残留缓存）时需要刷新", () => {
    const parent = todo("p");
    const active = todo("a", { parent_id: "p" });
    const deleted = todo("gone", { parent_id: "p", done: true });
    expect(
      todoDetailNeedsFamily(
        "p",
        [parent, active],
        [deleted],
        summary({ p: { total: 1, done: 0 } }),
      ),
    ).toBe(true);
  });

  it("其他分支的已完成行不会触发当前详情拉取", () => {
    const parent = todo("p");
    const activeChild = todo("pc", { parent_id: "p" });
    const other = todo("other");
    const otherDone = todo("oc", { parent_id: "other", done: true });
    expect(
      todoDetailNeedsFamily(
        "p",
        [parent, activeChild, other],
        [otherDone],
        summary({ p: { total: 1, done: 0 }, other: { total: 1, done: 1 } }),
      ),
    ).toBe(false);
  });

  it("详情行或其祖先未加载时需要拉取（会议关联的已完成/归档行）", () => {
    const parent = todo("p");
    const child = todo("c", { parent_id: "p", done: true });
    const stat = summary({ p: { total: 1, done: 1 } });
    // The opened row itself is missing from the active list.
    expect(todoDetailNeedsFamily("c", [parent], [], stat)).toBe(true);
    // The row is only on hand as a finished family copy, never as an active row.
    expect(todoDetailNeedsFamily("c", [], [child], stat)).toBe(true);
    // An active child under a finished parent still needs its ancestor.
    const activeChild = todo("a", { parent_id: "p" });
    expect(
      todoDetailNeedsFamily(
        "a",
        [activeChild],
        [],
        summary({ p: { total: 1, done: 0 } }),
      ),
    ).toBe(true);
  });

  it("根行已离开活跃列表（已完成、已归档或只剩旧副本）时每次写入后都要重拉", () => {
    const parent = todo("p");
    const doneChild = todo("c", { parent_id: "p", done: true });
    const stat = summary({ p: { total: 1, done: 1 } });
    // Root loaded and childless: still refreshes because the row is finished
    // and therefore not part of the freshly reloaded active list.
    expect(todoDetailNeedsFamily("c", [parent], [doneChild], stat)).toBe(true);
    const archivedRoot = todo("ar", { done: true, archived: true });
    expect(todoDetailNeedsFamily("ar", [], [archivedRoot], summary())).toBe(
      true,
    );
    // A stale active-looking copy in `extras` must not hide that the root was
    // completed/removed from the active list.
    const staleActiveRoot = todo("s");
    expect(todoDetailNeedsFamily("s", [], [staleActiveRoot], summary())).toBe(
      true,
    );
    expect(
      todoDetailNeedsFamily(
        "s",
        [],
        [staleActiveRoot],
        summary({ s: { total: 0, done: 0 } }),
      ),
    ).toBe(true);
    // While the root is still active, the active row wins over a finished copy.
    const freshRoot = todo("s");
    const staleDoneRoot = todo("s", { done: true });
    expect(
      todoDetailNeedsFamily("s", [freshRoot], [staleDoneRoot], summary()),
    ).toBe(false);
  });

  it("摘要缺失时保守拉取一次", () => {
    const parent = todo("p");
    expect(todoDetailNeedsFamily("p", [parent], [], null)).toBe(true);
  });

  it("父项循环不会死循环", () => {
    const a = todo("a", { parent_id: "b" });
    const b = todo("b", { parent_id: "a" });
    expect(todoDetailNeedsFamily("a", [a, b], [], summary())).toBe(true);
    // Both loaded and matching: the ancestor walk repeats once and the
    // subtree walk visits each row once.
    expect(
      todoDetailNeedsFamily(
        "a",
        [a, b],
        [],
        summary({ a: { total: 1, done: 0 }, b: { total: 1, done: 0 } }),
      ),
    ).toBe(false);
  });
});
