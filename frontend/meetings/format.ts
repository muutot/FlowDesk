import { dateKey, isValidDateKey, shiftDate } from "../lib";
import type { MeetingItem } from "../types";
import { defaultRecurrenceRule, describeRecurrence } from "../recurrence";
import { meetingWeekdayLabel, pad } from "./dates";
import type { MeetingRepeatSpec } from "./model";

/** Title of one occurrence: one-off meetings keep their plain title. */
export function meetingOccurrenceLabel(
  meeting: Pick<MeetingItem, "title" | "repeat">,
  date: string,
): string {
  return meeting.repeat === "none"
    ? meeting.title
    : `${meeting.title}（${date}）`;
}

// ---- Formatting ------------------------------------------------------------

function parseTimeToMinutes(time: string): number | null {
  const match = /^([01]\d|2[0-3]):([0-5]\d)$/.exec(time);
  return match ? Number(match[1]) * 60 + Number(match[2]) : null;
}

/** `HH:MM` for the end of one occurrence, prefixed with `次日` when the
 *  duration crosses midnight. */
export function meetingEndTimeLabel(
  startTime: string,
  durationMinutes: number,
): string {
  const start = parseTimeToMinutes(startTime);
  if (start === null) return startTime;
  const total = start + Math.max(0, Math.trunc(durationMinutes));
  const days = Math.floor(total / 1440);
  const minuteOfDay = ((total % 1440) + 1440) % 1440;
  const end = `${pad(Math.floor(minuteOfDay / 60))}:${pad(minuteOfDay % 60)}`;
  return days > 0 ? `次日 ${end}` : end;
}

export function meetingTimeRange(
  meeting: Pick<MeetingItem, "start_time" | "duration_minutes">,
): string {
  return `${meeting.start_time}–${meetingEndTimeLabel(meeting.start_time, meeting.duration_minutes)}`;
}

export function meetingDurationLabel(minutes: number): string {
  if (minutes >= 60) {
    const hours = Math.floor(minutes / 60);
    const rest = minutes % 60;
    return rest ? `${hours} 小时 ${rest} 分钟` : `${hours} 小时`;
  }
  return `${minutes} 分钟`;
}

/** Human summary of the repeat rule via the shared recurrence copy helper. */
export function meetingRepeatLabel(spec: MeetingRepeatSpec): string {
  if (spec.repeat === "none") return "单次会议";
  const rule = defaultRecurrenceRule(spec.repeat);
  rule.interval = spec.repeat_interval;
  rule.weekdays = [...spec.repeat_weekdays];
  rule.anchorDay = isValidDateKey(spec.date)
    ? Number(spec.date.slice(8, 10))
    : 1;
  rule.until = spec.repeat_until || null;
  return describeRecurrence(rule, { style: "meeting" });
}

function localDateParts(date: string): { y: number; m: number; d: number } {
  const [y, m, d] = date.split("-").map(Number);
  return { y, m, d };
}

/** Date label used in cards: `今天`/`明天` when close, plus year only when it
 *  differs from the current local year. */
export function formatMeetingDateLabel(
  date: string,
  now: Date = new Date(),
): string {
  if (!isValidDateKey(date)) return date;
  const { y, m, d } = localDateParts(date);
  const today = dateKey(now);
  const tomorrow = shiftDate(today, 1);
  const weekday = meetingWeekdayLabel(date);
  const body = `${m}月${d}日 ${weekday}`;
  if (date === today) return `今天 · ${body}`;
  if (date === tomorrow) return `明天 · ${body}`;
  return y === now.getFullYear() ? body : `${y}年${body}`;
}

/** Compact date label for the next-occurrence chips. */
export function formatMeetingShortDate(
  date: string,
  now: Date = new Date(),
): string {
  if (!isValidDateKey(date)) return date;
  const { y, m, d } = localDateParts(date);
  const weekday = meetingWeekdayLabel(date);
  return y === now.getFullYear()
    ? `${m}.${d} ${weekday}`
    : `${y}.${m}.${d} ${weekday}`;
}
