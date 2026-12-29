import type { TodoChildStat, TodoItem, TodoSummary } from "../types";

export const TODO_TITLE_MAX = 200;
export const TODO_NOTES_MAX = 2000;
export const TODO_TAG_MAX = 24;
export const TODO_TAGS_MAX = 8;
export const TODO_PROGRESS_MAX = 500;
/** Deepest a single todo tree may go, counting the top-level item as level 1. */
export const TODO_MAX_DEPTH = 5;
/** Mirrors the Rust store: at most this many direct children per parent. */
export const TODO_MAX_CHILDREN = 100;
/** Mirrors the Rust store: at most this many top-level rows. */
export const TODO_MAX_ITEMS = 500;
export const TODO_DEPTH_ERROR = "待办层级最多 5 层（含顶层）";
export const TODO_PARENT_LOOP_ERROR = "不能把待办移到它自己或它的子项下";
export const TODO_PARENT_MISSING_ERROR = "父待办不存在";
export const TODO_TOO_MANY_CHILDREN_ERROR = "同一父待办下最多 100 个子项";
export const TODO_REPEAT_CHILD_ERROR = "子项不支持独立重复规则";
export const TODO_CYCLE_ERROR = "待办文件存在循环引用";
export const TODO_FULL_ERROR = "待办数量已达上限 500 条";

/** Store-wide counts the partial detail row list cannot see. */
export type TodoParentCounts = {
  /** Direct children per parent, including completed and archived rows. */
  childTotals?: Record<string, Pick<TodoChildStat, "total">> | null;
  /** Top-level rows across all states, when known from the summary. */
  topLevelCount?: number | null;
};

/** Derive the parent picker's store-wide counts from the todo summary. */
export function todoParentCounts(
  summary: TodoSummary | null | undefined,
): TodoParentCounts | null {
  if (!summary) return null;
  let childRows = 0;
  for (const stat of Object.values(summary.children)) childRows += stat.total;
  const total = summary.active + summary.completed + summary.archived;
  return {
    childTotals: summary.children,
    topLevelCount: Math.max(0, total - childRows),
  };
}

/** Why the top-level option cannot take this todo, or null when it can. */
export function todoParentTopBlockedReason(
  item: TodoItem | null | undefined,
  counts?: TodoParentCounts | null,
): string | null {
  if (!item || item.parent_id == null) return null;
  const top = counts?.topLevelCount;
  if (top == null) return null;
  return top >= TODO_MAX_ITEMS ? TODO_FULL_ERROR : null;
}

/** Priorities the backend accepts; 0 renders as "无优先级". */
export const PRIORITIES: { value: number; label: string; tone: string }[] = [
  { value: 0, label: "无", tone: "none" },
  { value: 1, label: "低", tone: "low" },
  { value: 2, label: "中", tone: "mid" },
  { value: 3, label: "高", tone: "high" },
];

/** "重要" has one user-facing meaning across the list and quadrants: high
 *  priority only. Medium priority is intentionally not important. */
export const isImportantTodo = (item: TodoItem): boolean => item.priority >= 3;

/** Any unfinished row — a top-level task or a sub-item at any depth — can be
 *  picked into a personal day. Finished and blank legacy rows stay out. */
export const canJoinMyDay = (item: TodoItem): boolean =>
  !item.done && Boolean(item.title.trim());
