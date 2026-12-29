import { dateKey, isValidDateKey } from "../lib";
import type { MeetingItem } from "../types";
import {
  clampUtcDay,
  dateToUtcDay,
  daysInMonth,
  MAX_SUPPORTED_DAY,
  meetingWeekdayLabel,
  mondayOfWeek,
  pad,
  utcDayToDate,
} from "./dates";
import type { MeetingOccurrence } from "./model";
import { makeOccurrence, occurrenceDateGenerator } from "./recurrence";

// ---- Calendar helpers ------------------------------------------------------

export type MeetingCalendarScale = "day" | "week" | "month";

export const MEETING_CALENDAR_SCALES: {
  value: MeetingCalendarScale;
  label: string;
}[] = [
  { value: "day", label: "日" },
  { value: "week", label: "周" },
  { value: "month", label: "月" },
];

export type MeetingKind = "recurring" | "once";

/** Recurring series are blue, one-off meetings are gold throughout the UI. */
export function meetingKind(meeting: Pick<MeetingItem, "repeat">): MeetingKind {
  return meeting.repeat === "none" ? "once" : "recurring";
}

export function meetingKindLabel(kind: MeetingKind): string {
  return kind === "recurring" ? "周期会议" : "一次性会议";
}

export type MeetingCalendarEntry = {
  meeting: MeetingItem;
  occurrence: MeetingOccurrence;
};

/** Inclusive [start, end] date window shown for a scale + anchor. */
export function meetingCalendarWindow(
  scale: MeetingCalendarScale,
  anchor: string,
): { start: string; end: string } {
  if (!isValidDateKey(anchor)) return { start: anchor, end: anchor };
  if (scale === "day") return { start: anchor, end: anchor };
  if (scale === "week") {
    const startDay = clampUtcDay(dateToUtcDay(mondayOfWeek(anchor)));
    return {
      start: utcDayToDate(startDay),
      end: utcDayToDate(clampUtcDay(startDay + 6)),
    };
  }
  const start = `${anchor.slice(0, 7)}-01`;
  const [year, month] = anchor.split("-").map(Number);
  const last = daysInMonth(year, month);
  return { start, end: `${anchor.slice(0, 7)}-${pad(last)}` };
}

/** Move the visible window one step forward/backward. Month paging keeps the
 *  day-of-month when the target month has it and clamps otherwise. */
export function shiftMeetingAnchor(
  scale: MeetingCalendarScale,
  anchor: string,
  step: number,
): string {
  if (!isValidDateKey(anchor)) return anchor;
  if (scale === "day" || scale === "week") {
    const days = scale === "week" ? step * 7 : step;
    return utcDayToDate(clampUtcDay(dateToUtcDay(anchor) + days));
  }
  const [year, month, day] = anchor.split("-").map(Number);
  const total = year * 12 + (month - 1) + step;
  const minTotal = 12;
  const maxTotal = 9999 * 12 + 11;
  if (total < minTotal) return "0001-01-01";
  if (total > maxTotal) return "9999-12-31";
  const nextYear = Math.floor(total / 12);
  const nextMonth = (((total % 12) + 12) % 12) + 1;
  const clamped = Math.min(day, daysInMonth(nextYear, nextMonth));
  return `${String(nextYear).padStart(4, "0")}-${pad(nextMonth)}-${pad(clamped)}`;
}

export function meetingCalendarTitle(
  scale: MeetingCalendarScale,
  anchor: string,
  now: Date = new Date(),
): string {
  if (!isValidDateKey(anchor)) return anchor;
  if (scale === "day") {
    const body = `${anchor.replaceAll("-", ".")} ${meetingWeekdayLabel(anchor)}`;
    return anchor === dateKey(now) ? `今天 · ${body}` : body;
  }
  if (scale === "week") {
    const { start, end } = meetingCalendarWindow("week", anchor);
    return `${start.replaceAll("-", ".")} — ${end.replaceAll("-", ".")}`;
  }
  const [year, month] = anchor.split("-").map(Number);
  return `${year} 年 ${month} 月`;
}

/** Month grid cells, Monday first, padded to whole weeks (max 6 rows). */
export function meetingMonthGrid(anchor: string): string[] {
  if (!isValidDateKey(anchor)) return [];
  const { start, end } = meetingCalendarWindow("month", anchor);
  const endDay = dateToUtcDay(end);
  let day = clampUtcDay(dateToUtcDay(mondayOfWeek(start)));
  const cells: string[] = [];
  while (day <= endDay || cells.length % 7 !== 0) {
    if (day > MAX_SUPPORTED_DAY) break;
    cells.push(utcDayToDate(day));
    if (cells.length >= 42) break;
    day += 1;
  }
  return cells;
}

/** Inclusive [start, end] date window actually rendered for a scale + anchor.
 *  Month view draws a padded Monday-first grid, so its visible range covers
 *  the whole grid instead of only the month's own days. */
export function meetingVisibleRange(
  scale: MeetingCalendarScale,
  anchor: string,
): { start: string; end: string } {
  if (scale === "month") {
    const cells = meetingMonthGrid(anchor);
    if (cells.length > 0)
      return { start: cells[0], end: cells[cells.length - 1] };
  }
  return meetingCalendarWindow(scale, anchor);
}

/**
 * Expand every series into dated instances inside [start, end], including
 * instances that already ended. Each day's list is ordered by start time.
 */
export function meetingEventsForRange(
  meetings: MeetingItem[],
  start: string,
  end: string,
  now: Date = new Date(),
): Map<string, MeetingCalendarEntry[]> {
  const buckets = new Map<string, MeetingCalendarEntry[]>();
  if (!isValidDateKey(start) || !isValidDateKey(end) || start > end) {
    return buckets;
  }
  for (const meeting of meetings) {
    for (const date of occurrenceDateGenerator(meeting, start, end)) {
      const occurrence = makeOccurrence(meeting, date, now);
      const entry: MeetingCalendarEntry = { meeting, occurrence };
      const list = buckets.get(date);
      if (list) list.push(entry);
      else buckets.set(date, [entry]);
    }
  }
  for (const list of buckets.values()) {
    list.sort(
      (a, b) =>
        a.meeting.start_time.localeCompare(b.meeting.start_time) ||
        a.meeting.duration_minutes - b.meeting.duration_minutes ||
        a.meeting.title.localeCompare(b.meeting.title, "zh-CN") ||
        a.meeting.id.localeCompare(b.meeting.id),
    );
  }
  return buckets;
}
