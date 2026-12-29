import type { TodoItem } from "../types";

export const padStamp = (value: number) => String(value).padStart(2, "0");

export const pad = (n: number) => String(n).padStart(2, "0");

/** Local-time `YYYY-MM-DD`, the one date format the whole todo feature uses. */
export const todayKeyOf = (d: Date) =>
  `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
export const todayKey = todayKeyOf;

/**
 * Due-state of one todo. `overdue` is what the workbench counts: an unfinished
 * item whose due moment has already passed — a due date counts as passed only
 * after its day ends, a due time as passed at that minute.
 */
export type DueState = "none" | "overdue" | "today" | "soon" | "later";

export function dueState(item: TodoItem, now: Date = new Date()): DueState {
  if (!item.due_date) return "none";
  const today = todayKey(now);
  if (item.due_date < today) return "overdue";
  if (item.due_date === today) {
    if (item.due_time) {
      const [h, m] = item.due_time.split(":").map(Number);
      const at = new Date(
        now.getFullYear(),
        now.getMonth(),
        now.getDate(),
        h,
        m,
      );
      return now.getTime() > at.getTime() ? "overdue" : "today";
    }
    return "today";
  }
  const tomorrow = new Date(now);
  tomorrow.setDate(tomorrow.getDate() + 1);
  return item.due_date === todayKey(tomorrow) ? "soon" : "later";
}

// ---- Calendar bucketing ----------------------------------------------------

export type CalendarScale = "day" | "week" | "month";

export const CALENDAR_SCALES: { value: CalendarScale; label: string }[] = [
  { value: "day", label: "日" },
  { value: "week", label: "周" },
  { value: "month", label: "月" },
];

/** Monday-based week start, matching the app's other date math. */
export function weekStart(date: string): string {
  const d = new Date(date + "T12:00:00");
  const weekday = (d.getDay() + 6) % 7;
  d.setDate(d.getDate() - weekday);
  return todayKey(d);
}

export function shiftDay(date: string, days: number): string {
  const d = new Date(date + "T12:00:00");
  d.setDate(d.getDate() + days);
  return todayKey(d);
}

/** Week view column groups: Monday alone, then Tue/Wed, Thu/Fri and Sat/Sun.
 *  `start` is the Monday from `weekStart`; each inner array is one column. */
export const CALENDAR_WEEK_GROUPS = [
  [0],
  [1, 2],
  [3, 4],
  [5, 6],
] as const;

export function calendarWeekColumns(start: string): string[][] {
  return CALENDAR_WEEK_GROUPS.map((offsets) =>
    offsets.map((offset) => shiftDay(start, offset)),
  );
}

/** Inclusive [start, end] window the calendar shows for a scale + anchor. */
export function calendarWindow(
  scale: CalendarScale,
  anchor: string,
): { start: string; end: string } {
  if (scale === "day") return { start: anchor, end: anchor };
  if (scale === "week") {
    const start = weekStart(anchor);
    return { start, end: shiftDay(start, 6) };
  }
  const start = anchor.slice(0, 7) + "-01";
  const d = new Date(start + "T12:00:00");
  d.setMonth(d.getMonth() + 1);
  d.setDate(0);
  return { start, end: todayKey(d) };
}

/** Move the anchor one window forward/backward. */
export function shiftAnchor(
  scale: CalendarScale,
  anchor: string,
  step: number,
): string {
  if (scale === "day") return shiftDay(anchor, step);
  if (scale === "week") return shiftDay(anchor, step * 7);
  // Keep the day-of-month so paging months does not silently reset the
  // anchor to the 1st; a day the target month lacks clamps to its last day.
  const [y, m, day] = anchor.split("-").map(Number);
  const d = new Date(y, m - 1 + step, 1, 12);
  const lastDay = new Date(d.getFullYear(), d.getMonth() + 1, 0).getDate();
  d.setDate(Math.min(day, lastDay));
  return todayKey(d);
}

export function calendarTitle(
  scale: CalendarScale,
  anchor: string,
  now: Date = new Date(),
): string {
  if (scale === "day") {
    const { start } = calendarWindow(scale, anchor);
    return start === todayKey(now)
      ? `今天 · ${start.replaceAll("-", ".")}`
      : start.replaceAll("-", ".");
  }
  const { start, end } = calendarWindow(scale, anchor);
  return `${start.replaceAll("-", ".")} — ${end.replaceAll("-", ".")}`;
}

/**
 * Bucket todos by the day they belong on: the due date when set, otherwise
 * creation day. Items outside the window are dropped, so the caller can render
 * exactly what the range holds. Undated-but-created-inside items stay in, which
 * is what makes "what did I add that week" answerable.
 */
export function bucketByDay(
  items: TodoItem[],
  start: string,
  end: string,
): Map<string, TodoItem[]> {
  const buckets = new Map<string, TodoItem[]>();
  for (const item of items) {
    const day = item.due_date ?? item.created_at.slice(0, 10);
    if (day < start || day > end) continue;
    const bucket = buckets.get(day);
    if (bucket) bucket.push(item);
    else buckets.set(day, [item]);
  }
  return buckets;
}

/** Every cell of a month grid, Monday-first, padded to whole weeks. */
export function monthGrid(anchor: string): string[] {
  const { start, end } = calendarWindow("month", anchor);
  const gridStart = weekStart(start);
  const cells: string[] = [];
  for (
    let day = gridStart;
    day <= end || cells.length % 7 !== 0;
    day = shiftDay(day, 1)
  ) {
    cells.push(day);
    if (cells.length > 42) break;
  }
  return cells;
}
