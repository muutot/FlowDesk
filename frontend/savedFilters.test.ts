import { describe, expect, it } from "vitest";
import type { TodoItem } from "./types";
import {
  SAVED_FILTER_OPERATORS,
  TODO_FILTER_MAX,
  createSavedFilterDraft,
  createSavedFilterId,
  formatFilterView,
  formatSavedFilters,
  matchesSavedFilter,
  parseFilterView,
  parseSavedFilters,
  saveSavedFilter,
  type TodoSavedFilter,
} from "./savedFilters";

const now = new Date(2026, 11, 9, 10, 30); // Wednesday

const item = (patch: Partial<TodoItem> = {}): TodoItem => ({
  id: patch.id ?? "t",
  title: patch.title ?? "写周报",
  notes: patch.notes ?? "给团队",
  done: patch.done ?? false,
  archived: patch.archived ?? false,
  created_at: "2026-12-09T10:00:00+08:00",
  done_at: patch.done_at ?? null,
  due_date: patch.due_date ?? "2026-12-11",
  due_time: patch.due_time ?? null,
  repeat_rule: patch.repeat_rule ?? null,
  duration_minutes: patch.duration_minutes ?? null,
  reminder_lead_seconds: patch.reminder_lead_seconds ?? null,
  priority: patch.priority ?? 2,
  tags: patch.tags ?? ["工作"],
  parent_id: patch.parent_id ?? null,
  progress: patch.progress ?? [],
  sort_order: patch.sort_order ?? null,
});

const filter = (
  conditions: TodoSavedFilter["conditions"],
  match: "all" | "any" = "all",
): TodoSavedFilter => ({ id: "f", name: "测试", match, conditions });

describe("本地保存筛选", () => {
  it("本地存储往返保留有效条件与空值条件", () => {
    const saved: TodoSavedFilter[] = [
      filter([
        { field: "title", operator: "contains", value: "周报" },
        { field: "due_date", operator: "is_empty" },
      ]),
    ];
    expect(parseSavedFilters(formatSavedFilters(saved))).toEqual(saved);
  });

  it("损坏与超限条目安全降级", () => {
    expect(parseSavedFilters(null)).toEqual([]);
    expect(parseSavedFilters("{")).toEqual([]);
    const unknown = JSON.stringify([
      {
        id: "bad",
        name: "坏条件",
        conditions: [{ field: "x", operator: "y" }],
      },
      {
        id: "",
        name: "无 ID",
        conditions: [{ field: "title", operator: "contains", value: "a" }],
      },
    ]);
    expect(parseSavedFilters(unknown)).toEqual([]);
    const tooMany = JSON.stringify(
      Array.from({ length: TODO_FILTER_MAX + 2 }, (_, i) => ({
        id: `f${i}`,
        name: `筛选 ${i}`,
        conditions: [{ field: "title", operator: "contains", value: "a" }],
      })),
    );
    expect(parseSavedFilters(tooMany)).toHaveLength(TODO_FILTER_MAX);
  });

  it("当前视图偏好只接受有效 ID", () => {
    expect(parseFilterView(null)).toEqual({ type: "all" });
    expect(parseFilterView("{")).toEqual({ type: "all" });
    expect(parseFilterView('{"type":"saved","id":""}')).toEqual({
      type: "all",
    });
    expect(parseFilterView('{"type":"saved","id":"   "}')).toEqual({
      type: "all",
    });
    expect(parseFilterView('{"type":"saved","id":" f "}')).toEqual({
      type: "saved",
      id: "f",
    });
    expect(
      parseFilterView(formatFilterView({ type: "saved", id: "f" })),
    ).toEqual({
      type: "saved",
      id: "f",
    });
  });

  it("文本、标签与优先级条件", () => {
    const target = item();
    expect(
      matchesSavedFilter(
        filter([{ field: "title", operator: "contains", value: "周" }]),
        target,
        now,
      ),
    ).toBe(true);
    expect(
      matchesSavedFilter(
        filter([{ field: "title", operator: "not_contains", value: "周" }]),
        target,
        now,
      ),
    ).toBe(false);
    expect(
      matchesSavedFilter(
        filter([{ field: "tags", operator: "contains", value: "工作" }]),
        target,
        now,
      ),
    ).toBe(true);
    expect(
      matchesSavedFilter(
        filter([{ field: "priority", operator: "gte", value: 3 }]),
        target,
        now,
      ),
    ).toBe(false);
    expect(
      matchesSavedFilter(
        filter([{ field: "priority", operator: "lte", value: 2 }]),
        target,
        now,
      ),
    ).toBe(true);
    expect(
      matchesSavedFilter(
        filter([{ field: "notes", operator: "is_empty" }]),
        target,
        now,
      ),
    ).toBe(false);
  });

  it("相对日期以今天为锚点，不依赖字符串时区", () => {
    expect(
      matchesSavedFilter(
        filter([{ field: "due_date", operator: "relative", value: "today" }]),
        item({ due_date: "2026-12-09" }),
        now,
      ),
    ).toBe(true);
    expect(
      matchesSavedFilter(
        filter([
          { field: "due_date", operator: "relative", value: "tomorrow" },
        ]),
        item({ due_date: "2026-12-10" }),
        now,
      ),
    ).toBe(true);
    expect(
      matchesSavedFilter(
        filter([
          { field: "due_date", operator: "relative", value: "this_week" },
        ]),
        item({ due_date: "2026-12-13" }),
        now,
      ),
    ).toBe(true);
    expect(
      matchesSavedFilter(
        filter([{ field: "due_date", operator: "relative", value: "overdue" }]),
        item({ due_date: "2026-12-08" }),
        now,
      ),
    ).toBe(true);
    expect(
      matchesSavedFilter(
        filter([{ field: "due_date", operator: "relative", value: "soon" }]),
        item({ due_date: "2026-12-16" }),
        now,
      ),
    ).toBe(true);
    expect(
      matchesSavedFilter(
        filter([{ field: "due_date", operator: "relative", value: "soon" }]),
        item({ due_date: "2026-12-17" }),
        now,
      ),
    ).toBe(false);
    expect(
      matchesSavedFilter(
        filter([
          { field: "due_date", operator: "before", value: "2026-12-10" },
        ]),
        item(),
        now,
      ),
    ).toBe(false);
  });

  it("all 与 any 组合按用户选择解释", () => {
    const conditions: TodoSavedFilter["conditions"] = [
      { field: "title", operator: "contains", value: "周报" },
      { field: "priority", operator: "gte", value: 3 },
    ];
    expect(matchesSavedFilter(filter(conditions, "all"), item(), now)).toBe(
      false,
    );
    expect(matchesSavedFilter(filter(conditions, "any"), item(), now)).toBe(
      true,
    );
  });

  it("新建筛选草稿带唯一非空 ID，即使时间与随机数相同", () => {
    const originalNow = Date.now;
    const originalRandom = Math.random;
    Date.now = () => 1;
    Math.random = () => 0.5;
    try {
      const ids = new Set([
        createSavedFilterId(),
        createSavedFilterId(),
        createSavedFilterId(),
      ]);
      expect(ids.size).toBe(3);
      for (const id of ids) expect(id.trim()).not.toBe("");
    } finally {
      Date.now = originalNow;
      Math.random = originalRandom;
    }
    const a = createSavedFilterDraft();
    const b = createSavedFilterDraft([a.id]);
    expect(a.id).not.toBe("");
    expect(b.id).not.toBe("");
    expect(a.id).not.toBe(b.id);
  });

  it("连续保存新筛选 A/B 并存且不覆盖，刷新往返后仍有效", () => {
    const baseA = createSavedFilterDraft();
    const baseB = createSavedFilterDraft([baseA.id]);
    const resultA = saveSavedFilter([], {
      ...baseA,
      name: "筛选 A",
      conditions: [{ field: "title", operator: "contains", value: "周报" }],
    });
    if (!resultA.ok) throw new Error(resultA.error);
    const resultB = saveSavedFilter(resultA.filters, {
      ...baseB,
      name: "筛选 B",
      conditions: [{ field: "priority", operator: "gte", value: 3 }],
    });
    if (!resultB.ok) throw new Error(resultB.error);
    expect(resultB.filters).toHaveLength(2);
    expect(resultB.saved.id).not.toBe(resultA.saved.id);
    const reloaded = parseSavedFilters(formatSavedFilters(resultB.filters));
    expect(reloaded.map((entry) => entry.name)).toEqual(["筛选 A", "筛选 B"]);
    expect(new Set(reloaded.map((entry) => entry.id)).size).toBe(2);
    expect(
      parseFilterView(
        formatFilterView({ type: "saved", id: resultB.saved.id }),
      ),
    ).toEqual({ type: "saved", id: resultB.saved.id });

    const updated = saveSavedFilter(resultB.filters, {
      ...resultA.saved,
      name: "筛选 A2",
    });
    if (!updated.ok) throw new Error(updated.error);
    expect(updated.created).toBe(false);
    expect(updated.filters).toHaveLength(2);
    expect(
      updated.filters.find((entry) => entry.id === resultA.saved.id)?.name,
    ).toBe("筛选 A2");
  });

  it("保存时拒绝空 ID、空名称与空条件", () => {
    const draft = createSavedFilterDraft();
    const validName = "有效筛选";
    const validCondition = {
      field: "title" as const,
      operator: "contains" as const,
      value: "a",
    };
    expect(
      saveSavedFilter([], {
        ...draft,
        id: "  ",
        name: validName,
        conditions: [validCondition],
      }),
    ).toEqual({ ok: false, error: "筛选标识无效，请重新新建" });
    expect(
      saveSavedFilter([], {
        ...draft,
        name: "  ",
        conditions: [validCondition],
      }),
    ).toEqual({ ok: false, error: "请填写筛选名称" });
    expect(
      saveSavedFilter([], {
        ...draft,
        name: validName,
        conditions: [{ field: "title", operator: "contains", value: "" }],
      }),
    ).toEqual({ ok: false, error: "至少填写一个有效条件" });
  });

  it("解析时丢弃重复 ID 的条目，避免更新时互相覆盖", () => {
    const raw = JSON.stringify([
      {
        id: "dup",
        name: "第一条",
        conditions: [{ field: "title", operator: "contains", value: "a" }],
      },
      {
        id: "dup",
        name: "第二条",
        conditions: [{ field: "title", operator: "contains", value: "b" }],
      },
    ]);
    expect(parseSavedFilters(raw).map((entry) => entry.name)).toEqual([
      "第一条",
    ]);
  });
});

describe("已保存筛选的类型与遗留兼容", () => {
  it("priority equals 支持数字值并兼容旧的字符串值", () => {
    for (const priority of [0, 1, 2, 3]) {
      const target = item({ priority });
      for (const value of [priority, String(priority)]) {
        expect(
          matchesSavedFilter(
            filter([{ field: "priority", operator: "equals", value }]),
            target,
            now,
          ),
        ).toBe(true);
      }
      const other = (priority + 1) % 4;
      expect(
        matchesSavedFilter(
          filter([{ field: "priority", operator: "equals", value: other }]),
          target,
          now,
        ),
      ).toBe(false);
      expect(
        matchesSavedFilter(
          filter([{ field: "priority", operator: "not_equals", value: other }]),
          target,
          now,
        ),
      ).toBe(true);
    }
  });

  it("due_date 编辑器只提供可匹配的相对与空值运算符", () => {
    expect(SAVED_FILTER_OPERATORS.due_date.map((entry) => entry.value)).toEqual(
      ["relative", "is_empty", "not_empty"],
    );
  });

  it("解析与保存只接受绝对日期作为遗留 due_date before/after/equals 值", () => {
    const raw = JSON.stringify([
      {
        id: "relative-words",
        name: "相对词组合",
        conditions: [
          { field: "due_date", operator: "before", value: "today" },
          { field: "due_date", operator: "after", value: "tomorrow" },
          { field: "due_date", operator: "equals", value: "today" },
        ],
      },
      {
        id: "mixed",
        name: "混合条件",
        conditions: [
          { field: "due_date", operator: "before", value: "today" },
          { field: "due_date", operator: "before", value: "2026-12-10" },
        ],
      },
      {
        id: "absolute",
        name: "绝对日期",
        conditions: [
          { field: "due_date", operator: "after", value: "2026-12-10" },
        ],
      },
    ]);
    expect(parseSavedFilters(raw)).toEqual([
      {
        id: "mixed",
        name: "混合条件",
        match: "all",
        conditions: [
          { field: "due_date", operator: "before", value: "2026-12-10" },
        ],
      },
      {
        id: "absolute",
        name: "绝对日期",
        match: "all",
        conditions: [
          { field: "due_date", operator: "after", value: "2026-12-10" },
        ],
      },
    ]);

    const draft = createSavedFilterDraft();
    const saved = saveSavedFilter([], {
      ...draft,
      name: "相对词被丢弃",
      conditions: [
        { field: "due_date", operator: "before", value: "today" },
        { field: "title", operator: "contains", value: "周报" },
      ],
    });
    if (!saved.ok) throw new Error(saved.error);
    expect(saved.saved.conditions).toEqual([
      { field: "title", operator: "contains", value: "周报" },
    ]);
    expect(
      saveSavedFilter([], {
        ...draft,
        name: "只有无效条件",
        conditions: [{ field: "due_date", operator: "before", value: "today" }],
      }),
    ).toEqual({ ok: false, error: "至少填写一个有效条件" });
  });

  it("匹配器拒绝相对词与遗留 before/after/equals 组合", () => {
    for (const operator of ["before", "after", "equals"] as const) {
      expect(
        matchesSavedFilter(
          filter([{ field: "due_date", operator, value: "today" }]),
          item({ due_date: "2099-01-01" }),
          now,
        ),
      ).toBe(false);
    }
    expect(
      matchesSavedFilter(
        filter([
          { field: "due_date", operator: "before", value: "2026-12-10" },
        ]),
        item({ due_date: "2026-12-09" }),
        now,
      ),
    ).toBe(true);
    expect(
      matchesSavedFilter(
        filter([{ field: "due_date", operator: "after", value: "2026-12-10" }]),
        item({ due_date: "2026-12-11" }),
        now,
      ),
    ).toBe(true);
  });
});
