import type { TodoItem } from "../types";
import { dueState, todayKey } from "./dates";

export function splitTodos(items: TodoItem[]): {
  active: TodoItem[];
  done: TodoItem[];
} {
  const active: TodoItem[] = [];
  const done: TodoItem[] = [];
  for (const item of items) (item.done ? done : active).push(item);
  return { active, done };
}

export type TodoStats = {
  active: number;
  done: number;
  doneToday: number;
  overdue: number;
  dueToday: number;
  progressToday: number;
};

export function todoStats(
  items: TodoItem[],
  now: Date = new Date(),
): TodoStats {
  const today = todayKey(now);
  let active = 0;
  let doneToday = 0;
  let overdue = 0;
  let dueToday = 0;
  let progressToday = 0;
  for (const item of items) {
    for (const entry of item.progress) {
      const at = new Date(entry.at);
      if (!Number.isNaN(at.getTime()) && todayKey(at) === today)
        progressToday++;
    }
    if (item.done) {
      const at = item.done_at ? new Date(item.done_at) : null;
      if (at && !Number.isNaN(at.getTime()) && todayKey(at) === today)
        doneToday++;
      continue;
    }
    active++;
    const state = dueState(item, now);
    if (state === "overdue") overdue++;
    if (state === "today") dueToday++;
  }
  return {
    active,
    done: items.length - active,
    doneToday,
    overdue,
    dueToday,
    progressToday,
  };
}

/** Completion ratio of a parent, 0 when it has no children. */
export function childProgress(children: TodoItem[]): number {
  if (children.length === 0) return 0;
  return children.filter((child) => child.done).length / children.length;
}
