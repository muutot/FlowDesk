import { MEETING_WEEKDAYS } from "./model";

export const pad = (value: number) => String(value).padStart(2, "0");

// ---- Date helpers ----------------------------------------------------------
// Calendar dates are computed in UTC to make day/week/month arithmetic exact
// and independent of the local daylight-saving offset. Display and "today"
// comparisons still use local wall-clock dates.

const DAY_MS = 86_400_000;

export function utcDay(year: number, month: number, day: number): number {
  const date = new Date(0);
  date.setUTCFullYear(year, month - 1, day);
  return date.getTime() / DAY_MS;
}

const MIN_SUPPORTED_DAY = utcDay(1, 1, 1);
export const MAX_SUPPORTED_DAY = utcDay(9999, 12, 31);

export function clampUtcDay(day: number): number {
  if (day < MIN_SUPPORTED_DAY) return MIN_SUPPORTED_DAY;
  if (day > MAX_SUPPORTED_DAY) return MAX_SUPPORTED_DAY;
  return day;
}

export function dateToUtcDay(date: string): number {
  const [y, m, d] = date.split("-").map(Number);
  return utcDay(y, m, d);
}

export function utcDayToDate(day: number): string {
  const d = new Date(day * DAY_MS);
  return `${String(d.getUTCFullYear()).padStart(4, "0")}-${pad(d.getUTCMonth() + 1)}-${pad(d.getUTCDate())}`;
}

function addDays(date: string, days: number): string {
  return utcDayToDate(dateToUtcDay(date) + days);
}

export function daysBetween(from: string, to: string): number {
  return Math.round(dateToUtcDay(to) - dateToUtcDay(from));
}

/** Monday=1 … Sunday=7 for a `YYYY-MM-DD` calendar date. */
export function weekdayOfDate(date: string): number {
  const jsDay = new Date(dateToUtcDay(date) * DAY_MS).getUTCDay();
  return jsDay === 0 ? 7 : jsDay;
}

export function mondayOfWeek(date: string): string {
  return addDays(date, -(weekdayOfDate(date) - 1));
}

export function daysInMonth(year: number, month: number): number {
  if (month === 2) {
    const leap = (year % 4 === 0 && year % 100 !== 0) || year % 400 === 0;
    return leap ? 29 : 28;
  }
  return [31, 0, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][month - 1];
}

export function meetingWeekdayLabel(date: string): string {
  return MEETING_WEEKDAYS[weekdayOfDate(date) - 1]?.label ?? "";
}
