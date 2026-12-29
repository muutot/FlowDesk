import type { TodoItem } from "../types";
import { pad, padStamp, todayKey } from "./dates";
import { buildTodoTreeNested, type TodoNode } from "./tree";
import { localDay } from "./weekly";

/** Accepts RFC 3339 stamps and the loose `YYYY-M-D H:m` form; always emits
 *  zero-padded `YYYY-MM-DD HH:MM` so one-digit inputs cannot leak through. */
function parseStamp(value: string | null | undefined): Date | null {
  if (!value) return null;
  const parsed = new Date(value);
  if (!Number.isNaN(parsed.getTime())) return parsed;
  const loose = value.match(
    /^(\d{4})-(\d{1,2})-(\d{1,2})[T ](\d{1,2}):(\d{1,2})/,
  );
  if (!loose) return null;
  const [, y, m, d, h, min] = loose;
  return new Date(Number(y), Number(m) - 1, Number(d), Number(h), Number(min));
}

function absoluteStamp(iso: string | null): string {
  const at = parseStamp(iso);
  if (!at) return "";
  return `${at.getFullYear()}-${padStamp(at.getMonth() + 1)}-${padStamp(at.getDate())} ${padStamp(at.getHours())}:${padStamp(at.getMinutes())}`;
}

/** Markdown export: one item per line, completion time as the only property.
 *  Todos use `-`, progress uses a timestamp-first `-` line at a deeper level;
 *  an inclusive YYYY-MM-DD range filters by creation/completion/progress. */
export function formatTodosMarkdown(
  items: TodoItem[],
  range: { start: string; end: string } | null = null,
): string {
  const inRange = (value: string | null | undefined): boolean => {
    const day = localDay(value);
    return !!day && (!range || (day >= range.start && day <= range.end));
  };
  const lines = [
    "# 待办清单",
    range ? `范围：${range.start} ~ ${range.end}` : "范围：全部",
    "",
  ];
  const appendProgress = (item: TodoItem, depth: number) => {
    for (const note of item.progress
      .filter((note) => inRange(note.at))
      .sort((a, b) => a.at.localeCompare(b.at))) {
      lines.push(
        `${"  ".repeat(depth)}- ${absoluteStamp(note.at)}：${note.text}`,
      );
    }
  };
  const appendItem = (item: TodoItem, depth: number) => {
    const doneAt = inRange(item.done_at) ? absoluteStamp(item.done_at) : "";
    const suffix = doneAt ? `（完成时间：${doneAt}）` : "";
    lines.push(`${"  ".repeat(depth)}- ${item.title}${suffix}`);
    appendProgress(item, depth + 1);
  };
  const hasActivity = (item: TodoItem): boolean =>
    inRange(item.created_at) ||
    inRange(item.done_at) ||
    item.progress.some((note) => inRange(note.at));
  const subtreeHasActivity = (node: TodoNode): boolean =>
    hasActivity(node.item) || node.children.some(subtreeHasActivity);
  const appendNode = (node: TodoNode, depth: number) => {
    appendItem(node.item, depth);
    for (const child of node.children) {
      // A matching child keeps its ancestors as context, at every level.
      if (subtreeHasActivity(child)) appendNode(child, depth + 1);
    }
  };
  for (const root of buildTodoTreeNested(items)) {
    if (subtreeHasActivity(root)) appendNode(root, 0);
  }
  return lines.join("\n").trimEnd() + "\n";
}

/** Local-time stamp for a row: today collapses to the clock, the current year
 * drops the year, older entries keep it. Empty string when the stamp is
 * missing or unparsable — rows never render "Invalid Date". */
export function formatTodoTime(
  iso: string | null,
  now: Date = new Date(),
): string {
  if (!iso) return "";
  const at = new Date(iso);
  if (Number.isNaN(at.getTime())) return "";
  const clock = `${pad(at.getHours())}:${pad(at.getMinutes())}`;
  if (todayKey(at) === todayKey(now)) return `今天 ${clock}`;
  const day = `${pad(at.getMonth() + 1)}-${pad(at.getDate())}`;
  return at.getFullYear() === now.getFullYear()
    ? `${day} ${clock}`
    : `${at.getFullYear()}-${day} ${clock}`;
}

/** `2026-12-10` → `12-10`; adds the year only when it is not the current one. */
export function formatDueLabel(item: TodoItem, now: Date = new Date()): string {
  if (!item.due_date) return "";
  const [, m, d] = item.due_date.split("-");
  const short = `${m}-${d}`;
  const time = item.due_time ? item.due_time.slice(0, 5) : "";
  const withTime = time ? `${short} ${time}` : short;
  const yearPrefix =
    item.due_date.slice(0, 4) === String(now.getFullYear())
      ? ""
      : `${item.due_date.slice(0, 4)}-`;
  const today = todayKey(now);
  if (item.due_date === today) return time ? `今天 ${time}` : "今天";
  const tomorrow = new Date(now);
  tomorrow.setDate(tomorrow.getDate() + 1);
  if (item.due_date === todayKey(tomorrow))
    return time ? `明天 ${time}` : "明天";
  return `${yearPrefix}${withTime}`;
}
