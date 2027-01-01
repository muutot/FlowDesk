import { describe, expect, it } from "vitest";
import type { TaskSession, TodoItem } from "./types";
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

describe("周回顾负荷：已确认实际优先、无会话回退估时", () => {
  const session = (
    patch: Partial<TaskSession> & { id: string; todoId: string },
  ): TaskSession => ({
    status: "completed",
    source: "timer",
    startedAtMs: new Date(2026, 11, 15, 10, 0).getTime(),
    endedAtMs: new Date(2026, 11, 15, 10, 30).getTime(),
    updatedAtMs: new Date(2026, 11, 15, 10, 30).getTime(),
    note: "",
    rawSeconds: 1800,
    confirmedSeconds: 1800,
    pendingIdleSeconds: 0,
    inputActiveSeconds: 9999,
    idleThresholdSeconds: 300,
    segmentStartedAtMs: null,
    computedAtMs: new Date(2026, 11, 15, 10, 30).getTime(),
    idleSegments: [],
    ...patch,
  });

  it("有会话任务用已确认实际，无会话任务回退估时，输入活跃不参与", () => {
    const items = [
      item({ id: "actual", due_date: "2026-12-15", duration_minutes: 120 }),
      item({ id: "estimate", due_date: "2026-12-16", duration_minutes: 60 }),
    ];
    const sessions = [
      session({
        id: "s1",
        todoId: "actual",
        confirmedSeconds: 1800,
        inputActiveSeconds: 86400,
      }),
      session({
        id: "s2",
        todoId: "extra",
        confirmedSeconds: 5400,
        startedAtMs: new Date(2026, 11, 16, 9, 0).getTime(),
      }),
    ];
    const load = weeklyLoad(items, now("2026-12-14"), sessions);
    expect(load.totalMinutes).toBe(180);
    expect(load.taskCount).toBe(3);
    expect(load.actualTodoIds).toEqual(["actual", "extra"]);
    expect(load.byDay).toEqual([
      {
        date: "2026-12-14",
        minutes: 0,
        count: 0,
        actualMinutes: 0,
        estimateMinutes: 0,
      },
      {
        date: "2026-12-15",
        minutes: 30,
        count: 1,
        actualMinutes: 30,
        estimateMinutes: 0,
      },
      {
        date: "2026-12-16",
        minutes: 150,
        count: 2,
        actualMinutes: 90,
        estimateMinutes: 60,
      },
      {
        date: "2026-12-17",
        minutes: 0,
        count: 0,
        actualMinutes: 0,
        estimateMinutes: 0,
      },
      {
        date: "2026-12-18",
        minutes: 0,
        count: 0,
        actualMinutes: 0,
        estimateMinutes: 0,
      },
      {
        date: "2026-12-19",
        minutes: 0,
        count: 0,
        actualMinutes: 0,
        estimateMinutes: 0,
      },
      {
        date: "2026-12-20",
        minutes: 0,
        count: 0,
        actualMinutes: 0,
        estimateMinutes: 0,
      },
    ]);
    const review = weeklyReview(items, now("2026-12-14"), sessions);
    expect(review.load).toEqual(load);
  });

  it("未提供会话时保持纯估时口径和原有结构", () => {
    const items = [
      item({ id: "actual", due_date: "2026-12-15", duration_minutes: 120 }),
    ];
    const load = weeklyLoad(items, now("2026-12-14"), []);
    expect(load.totalMinutes).toBe(120);
    expect(load.actualTodoIds).toBeUndefined();
    expect(load.byDay[1]).toEqual({
      date: "2026-12-15",
      minutes: 120,
      count: 1,
    });
  });
});
