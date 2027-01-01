import type { TaskSession, TodoItem } from "./types";
import { shiftDay, weekStart } from "./todos";
import { taskSessionDayKey } from "./taskSessions";

export type WeeklyReviewStep =
  "inbox" | "overdue" | "stale" | "load" | "next_week";

export type WeeklyReviewDecision = {
  id: string;
  at: string;
  step: WeeklyReviewStep;
  targetId: string | null;
  /** Frozen title at decision time; keeps exports readable if the todo is removed. */
  targetTitle?: string | null;
  decision: string;
  note: string;
};

export type WeeklyReviewRecord = {
  weekStart: string;
  updatedAt: string;
  decisions: WeeklyReviewDecision[];
};

export type WeeklyLoadDay = {
  date: string;
  minutes: number;
  count: number;
  /** Present when sessions were supplied: confirmed actual minutes. */
  actualMinutes?: number;
  /** Present when sessions were supplied: fallback estimate minutes. */
  estimateMinutes?: number;
};
export type WeeklyLoad = {
  totalMinutes: number;
  taskCount: number;
  byDay: WeeklyLoadDay[];
  /** Todos with confirmed session time in this week (for review targets). */
  actualTodoIds?: string[];
};

const pad = (n: number) => String(n).padStart(2, "0");
const dayKey = (d: Date) =>
  `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;

/** Completion day in the user's local timezone, not UTC from `toISOString`.
 *  `done_at` is a local wall-clock stamp written by Rust, so its leading date
 *  is authoritative; ISO strings are only parsed as a fallback. */
export function completedInRange(
  items: TodoItem[],
  start: string,
  end: string,
): TodoItem[] {
  return items.filter((item) => {
    if (!item.done || !item.done_at) return false;
    const match = item.done_at.match(/^(\d{4})-(\d{2})-(\d{2})/);
    const day = match ? match[0] : dayKey(new Date(item.done_at));
    return day >= start && day <= end;
  });
}

/** Weekly load: confirmed session time first, estimate only for tasks with
 *  no sessions in the week. Input activity is never treated as task time. */
export function weeklyLoad(
  items: TodoItem[],
  now: Date,
  sessions: TaskSession[] = [],
): WeeklyLoad {
  const start = weekStart(dayKey(now));
  const byDay: WeeklyLoadDay[] = Array.from({ length: 7 }, (_, index) => ({
    date: shiftDay(start, index),
    minutes: 0,
    count: 0,
  }));
  let totalMinutes = 0;
  let taskCount = 0;
  const withSources = sessions.length > 0;
  const actualByTodo = new Map<string, Map<string, number>>();
  const actualTodoIds = new Set<string>();
  if (withSources) {
    for (const day of byDay) {
      day.actualMinutes = 0;
      day.estimateMinutes = 0;
    }
    for (const session of sessions) {
      if (session.confirmedSeconds <= 0) continue;
      const dayKeyOfSession = taskSessionDayKey(session.startedAtMs);
      if (!byDay.some((entry) => entry.date === dayKeyOfSession)) continue;
      let days = actualByTodo.get(session.todoId);
      if (!days) {
        days = new Map();
        actualByTodo.set(session.todoId, days);
      }
      days.set(
        dayKeyOfSession,
        (days.get(dayKeyOfSession) ?? 0) + session.confirmedSeconds,
      );
      actualTodoIds.add(session.todoId);
    }
    for (const [todoId, days] of actualByTodo) {
      for (const [date, seconds] of days) {
        const day = byDay.find((entry) => entry.date === date);
        if (!day) continue;
        const minutes = Math.round(seconds / 60);
        day.minutes += minutes;
        day.actualMinutes = (day.actualMinutes ?? 0) + minutes;
        day.count++;
      }
      taskCount++;
      void todoId;
    }
  }
  for (const item of items) {
    if (!item.due_date || !item.duration_minutes) continue;
    if (withSources && actualByTodo.has(item.id)) continue;
    const day = byDay.find((entry) => entry.date === item.due_date);
    if (!day) continue;
    day.minutes += item.duration_minutes;
    if (withSources)
      day.estimateMinutes = (day.estimateMinutes ?? 0) + item.duration_minutes;
    day.count++;
    totalMinutes += item.duration_minutes;
    taskCount++;
  }
  if (withSources) {
    totalMinutes = byDay.reduce((total, day) => total + day.minutes, 0);
  }
  return {
    totalMinutes,
    taskCount,
    byDay,
    ...(withSources ? { actualTodoIds: [...actualTodoIds].sort() } : {}),
  };
}

export type WeeklyReview = {
  start: string;
  end: string;
  completed: TodoItem[];
  overdue: TodoItem[];
  stale: TodoItem[];
  load: WeeklyLoad;
};

const STALE_DAYS = 14;

/** Five-step review data: inbox, overdue, stale, load and next week. Only
 *  decides what to show; the user records the actual decision separately. */
export function weeklyReview(
  items: TodoItem[],
  now: Date,
  sessions: TaskSession[] = [],
): WeeklyReview {
  const start = weekStart(dayKey(now));
  const end = shiftDay(start, 6);
  const active = items.filter((item) => !item.done);
  const today = dayKey(now);
  const staleCutoff = shiftDay(today, -STALE_DAYS);
  const parents = new Set(
    items.filter((i) => i.parent_id).map((i) => i.parent_id),
  );
  const stale = active.filter((item) => {
    if (!item.progress.length) return false;
    const last = item.progress.reduce(
      (latest, note) => (note.at > latest ? note.at : latest),
      "",
    );
    return last.slice(0, 10) < staleCutoff;
  });
  return {
    start,
    end,
    completed: completedInRange(items, start, end),
    overdue: active.filter((item) => item.due_date && item.due_date < today),
    stale: stale.filter((item) => !parents.has(item.id)),
    load: weeklyLoad(items, now, sessions),
  };
}
