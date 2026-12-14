import { describe, expect, it } from "vitest";
import type { TodoItem } from "./types";
import {
  TODO_FILTER_MAX,
  formatFilterView,
  formatSavedFilters,
  matchesSavedFilter,
  parseFilterView,
  parseSavedFilters,
  type TodoSavedFilter,
} from "./savedFilters";

const now = new Date(2026, 11, 9, 10, 30); // Wednesday

const item = (patch: Partial<TodoItem> = {}): TodoItem => ({
  id: patch.id ?? "t",
  title: patch.title ?? "写周报",
  notes: patch.notes ?? "给团队",
  done: patch.done ?? false,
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
});
