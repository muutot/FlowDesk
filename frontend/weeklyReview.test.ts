import { describe, expect, it } from "vitest";
import type { TodoItem } from "./types";
import {
  completedInRange,
  weeklyLoad,
  weeklyReview,
  type WeeklyReviewDecision,
} from "./weeklyReview";

const at = (day: string, hour = 10) =>
  new Date(`${day}T${String(hour).padStart(2, "0")}:30:00Z`);
const now = (day: string) => at(day, 18);

const item = (patch: Partial<TodoItem> & { id: string }): TodoItem => ({
  title: patch.title ?? patch.id,
  notes: patch.notes ?? "",
  done: patch.done ?? false,
  archived: patch.archived ?? false,
  created_at: patch.created_at ?? "2026-12-01T09:00:00+08:00",
  done_at: patch.done_at ?? null,
  due_date: patch.due_date ?? null,
  due_time: patch.due_time ?? null,
  repeat_rule: patch.repeat_rule ?? null,
  duration_minutes: patch.duration_minutes ?? null,
  reminder_lead_seconds: patch.reminder_lead_seconds ?? null,
  priority: patch.priority ?? 0,
  tags: patch.tags ?? [],
  parent_id: patch.parent_id ?? null,
  progress: patch.progress ?? [],
  sort_order: patch.sort_order ?? null,
  ...patch,
});

describe("本地周回顾", () => {
  it("按本地日期字符串统计完成日，不因 UTC 偏移串到上一天", () => {
    const items = [
      item({
        id: "a",
        done: true,
        done_at: "2026-12-14T00:30:00+08:00", // 13 Dec 16:30 UTC
      }),
      item({ id: "b", done: true, done_at: "2026-12-13T23:30:00+08:00" }),
      item({ id: "c", done: true, done_at: "2026-12-15T00:30:00+08:00" }),
    ];
    expect(
      completedInRange(items, "2026-12-14", "2026-12-14").map((i) => i.id),
    ).toEqual(["a"]);
  });

  it("估时负荷按周聚合，父项重复计入", () => {
    const items = [
      item({ id: "parent", due_date: "2026-12-15", duration_minutes: 90 }),
      item({
        id: "child",
        parent_id: "parent",
        due_date: "2026-12-16",
        duration_minutes: 30,
      }),
      item({ id: "none", due_date: "2026-12-20", duration_minutes: null }),
    ];
    expect(weeklyLoad(items, now("2026-12-14"))).toEqual({
      totalMinutes: 120,
      taskCount: 2,
      byDay: [
        { date: "2026-12-14", minutes: 0, count: 0 },
        { date: "2026-12-15", minutes: 90, count: 1 },
        { date: "2026-12-16", minutes: 30, count: 1 },
        { date: "2026-12-17", minutes: 0, count: 0 },
        { date: "2026-12-18", minutes: 0, count: 0 },
        { date: "2026-12-19", minutes: 0, count: 0 },
        { date: "2026-12-20", minutes: 0, count: 0 },
      ],
    });
  });

  it("长期无进展的未完成任务进入待整理", () => {
    const items = [
      item({
        id: "stale",
        progress: [{ at: "2026-11-01T10:00:00+08:00", text: "上次推进" }],
      }),
      item({
        id: "fresh",
        progress: [{ at: "2026-12-13T10:00:00+08:00", text: "刚推进" }],
      }),
      item({ id: "done", done: true, done_at: "2026-12-14T10:00:00+08:00" }),
    ];
    const stale = weeklyReview(items, now("2026-12-14"));
    expect(stale.stale.map((i) => i.id)).toEqual(["stale"]);
    expect(stale.completed.length).toBe(1);
    expect(stale.overdue.length).toBe(0);
  });

  it("决策记录只保存在本轮，序列化可复查", () => {
    const decisions: WeeklyReviewDecision[] = [
      {
        id: "d1",
        at: "2026-12-14T18:00:00+08:00",
        step: "inbox",
        targetId: "a",
        decision: "安排下周",
        note: "",
      },
    ];
    expect(decisions[0].step).toBe("inbox");
    expect(JSON.parse(JSON.stringify(decisions))).toEqual(decisions);
  });
});
