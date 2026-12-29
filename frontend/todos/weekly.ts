import type { TodoItem } from "../types";
import { padStamp, shiftDay, todayKey, todayKeyOf, weekStart } from "./dates";
import { buildTodoTreeNested, type TodoNode } from "./tree";

/** Weekly text export: nested sub-items (one indent level each), then each
 *  item's progress notes on the level below it. */
export type WeeklyListKind = "done" | "active";
export const TODO_INDENT_MIN = 0;
export const TODO_INDENT_MAX = 8;
export const TODO_INDENT_DEFAULT = 2;
const WEEKLY_STATUS: Record<WeeklyListKind, string> = {
  done: "本周已完成清单",
  active: "本周正在进行清单",
};

// ---- Weekly text export ----------------------------------------------------

/** Clamp a persisted indent preference to the supported 0–8 spaces. */
export function weeklyIndentWidth(value: number): number {
  if (!Number.isFinite(value)) return TODO_INDENT_DEFAULT;
  return Math.max(
    TODO_INDENT_MIN,
    Math.min(TODO_INDENT_MAX, Math.floor(value)),
  );
}

/** `(MM-DD HH:MM)` from either an RFC 3339 stamp or a local date-time string. */
function weeklyStamp(value: string): string {
  const match = value.match(/^(\d{4})-(\d{2})-(\d{2})[T ](\d{2}):(\d{2})/);
  return match ? `(${match[2]}-${match[3]} ${match[4]}:${match[5]})` : "";
}

export function localDay(iso: string | null | undefined): string {
  if (!iso) return "";
  const match = iso.match(/^(\d{4})-(\d{1,2})-(\d{1,2})/);
  if (match) {
    return `${match[1]}-${padStamp(Number(match[2]))}-${padStamp(Number(match[3]))}`;
  }
  const at = new Date(iso);
  return Number.isNaN(at.getTime()) ? "" : todayKey(at);
}

/**
 * Done items are selected by completion day; active items have no completion
 * stamp or a due date at/after this week's Monday. When any row in a subtree
 * matches, the whole subtree follows so a parent/child pair is never torn
 * apart. Only notes from the matching week are exported, keeping a long-running
 * item's weekly report focused on that week.
 */
export function selectWeeklyTodos(
  items: TodoItem[],
  kind: WeeklyListKind,
  now: Date,
): TodoItem[] {
  const start = weekStart(todayKey(now));
  const end = shiftDay(start, 6);
  const selfMatches = (item: TodoItem): boolean => {
    if (kind === "done") {
      const stamp = localDay(item.done_at);
      return !!stamp && stamp >= start && stamp <= end;
    }
    return (
      !item.done && !item.done_at && (!item.due_date || item.due_date >= start)
    );
  };
  const subtreeMatches = (node: TodoNode): boolean =>
    selfMatches(node.item) || node.children.some(subtreeMatches);
  const included = new Set<string>();
  const includeSubtree = (node: TodoNode) => {
    included.add(node.item.id);
    for (const child of node.children) includeSubtree(child);
  };
  for (const root of buildTodoTreeNested(items)) {
    if (subtreeMatches(root)) includeSubtree(root);
  }
  return items.filter((item) => included.has(item.id));
}

/** Render the nested forest and this week's notes with one indent step per level. */
export function formatWeeklyList(
  items: TodoItem[],
  kind: WeeklyListKind,
  now: Date = new Date(),
  indent: number = TODO_INDENT_DEFAULT,
): string {
  const width = weeklyIndentWidth(indent);
  const step = " ".repeat(width);
  const start = weekStart(todayKey(now));
  const end = shiftDay(start, 6);
  const lines = [
    `${WEEKLY_STATUS[kind]}（${start} ~ ${end}）`,
    `缩进：主项 0 空格 / 每层子项 ${width} 空格 / 进展在所属项下一层`,
    "",
  ];
  const appendProgress = (item: TodoItem, depth: number) => {
    for (const note of item.progress) {
      const day = localDay(note.at);
      if (day < start || day > end) continue;
      const stamp = weeklyStamp(note.at);
      lines.push(
        `${step.repeat(depth)}${stamp ? stamp + " " : ""}${note.text}`,
      );
    }
  };
  const appendNode = (node: TodoNode) => {
    lines.push(`${step.repeat(node.depth - 1)}- ${node.item.title}`);
    for (const child of node.children) appendNode(child);
    // Progress sits one level below the item it belongs to.
    appendProgress(node.item, node.depth);
  };
  for (const root of buildTodoTreeNested(items)) {
    appendNode(root);
    lines.push("");
  }
  return lines.join("\n").trimEnd() + "\n";
}
