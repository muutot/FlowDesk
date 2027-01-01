import { isValidDateKey } from "./lib";
import {
  dateToUtcDay,
  daysInMonth,
  pad,
  utcDay,
  utcDayToDate,
  weekdayOfDate,
} from "./meetings/dates";

/**
 * Shared calendar recurrence engine. Mirrors
 * `common/src/recurrence.rs` (the same test vectors live in both crates) and
 * works on calendar dates, so month ends, leap years and local-midnight/DST
 * boundaries never shift a chosen day.
 */
export type RecurrenceFrequency = "daily" | "weekly" | "monthly";
export type RecurrenceBasis = "due" | "completion";
export type CatchUpPolicy = "keep_all" | "latest_only" | "wait_done";
export type MonthlyMode = "day" | "nth_weekday" | "last_day";

export const RECURRENCE_INTERVAL_MAX = 99;
export const RECURRENCE_COUNT_MAX = 999;

export const WEEKDAY_OPTIONS: { value: number; label: string }[] = [
  { value: 1, label: "周一" },
  { value: 2, label: "周二" },
  { value: 3, label: "周三" },
  { value: 4, label: "周四" },
  { value: 5, label: "周五" },
  { value: 6, label: "周六" },
  { value: 7, label: "周日" },
];

export type RecurrenceRule = {
  frequency: RecurrenceFrequency;
  interval: number;
  /** Monday=1 … Sunday=7; empty weekly rules keep the anchor weekday. */
  weekdays: number[];
  monthMode: MonthlyMode;
  anchorDay: number | null;
  monthNth: number | null;
  monthWeekday: number | null;
  basis: RecurrenceBasis;
  catchUp: CatchUpPolicy;
  until: string | null;
  count: number | null;
  paused: boolean;
};

export function defaultRecurrenceRule(
  frequency: RecurrenceFrequency = "daily",
): RecurrenceRule {
  return {
    frequency,
    interval: 1,
    weekdays: [],
    monthMode: "day",
    anchorDay: null,
    monthNth: null,
    monthWeekday: null,
    basis: "due",
    catchUp: "keep_all",
    until: null,
    count: null,
    paused: false,
  };
}

function effectiveInterval(rule: RecurrenceRule): number {
  if (!Number.isFinite(rule.interval)) return 1;
  return Math.min(
    RECURRENCE_INTERVAL_MAX,
    Math.max(1, Math.trunc(rule.interval)),
  );
}

function sortedWeekdays(days: number[]): number[] {
  return Array.from(
    new Set(
      days.filter((day) => Number.isInteger(day) && day >= 1 && day <= 7),
    ),
  ).sort((a, b) => a - b);
}

function daysBetween(from: string, to: string): number {
  return Math.round(dateToUtcDay(to) - dateToUtcDay(from));
}

function addDays(date: string, days: number): string | null {
  const day = dateToUtcDay(date) + days;
  const min = utcDay(1, 1, 1);
  const max = utcDay(9999, 12, 31);
  if (day < min || day > max) return null;
  return utcDayToDate(day);
}

function mondayOf(date: string): string {
  return addDays(date, -(weekdayOfDate(date) - 1))!;
}

function monthIndex(date: string): number {
  const [year, month] = date.split("-").map(Number);
  return year * 12 + (month - 1);
}

function dayOfMonth(date: string): number {
  return Number(date.slice(8, 10));
}

function monthDate(
  index: number,
  rule: RecurrenceRule,
  defaultDay: number,
): string | null {
  const year = Math.floor(index / 12);
  const month = (((index % 12) + 12) % 12) + 1;
  if (year < 1 || year > 9999) return null;
  const dim = daysInMonth(year, month);
  let day: number;
  if (rule.monthMode === "last_day") {
    day = dim;
  } else if (rule.monthMode === "nth_weekday") {
    const weekday = Math.min(7, Math.max(1, rule.monthWeekday ?? 1));
    const nth = Math.min(5, Math.max(1, rule.monthNth ?? 1));
    const first = utcDayToDate(utcDay(year, month, 1));
    const offset = (weekday - weekdayOfDate(first) + 7) % 7;
    day = 1 + offset + (nth - 1) * 7;
    while (day > dim) day -= 7;
  } else {
    day = Math.min(dim, Math.max(1, defaultDay));
  }
  return `${String(year).padStart(4, "0")}-${pad(month)}-${pad(day)}`;
}

function nextFromPrevious(
  rule: RecurrenceRule,
  anchor: string,
  previous: string,
): string | null {
  const interval = effectiveInterval(rule);
  switch (rule.frequency) {
    case "daily":
      return addDays(previous, interval);
    case "weekly": {
      const days = sortedWeekdays(rule.weekdays);
      if (days.length === 0) return addDays(previous, 7 * interval);
      const anchorMonday = mondayOf(anchor);
      const blockDays = interval * 7;
      const offset = daysBetween(anchorMonday, previous);
      const block = Math.floor(offset / blockDays);
      const base = addDays(anchorMonday, block * blockDays);
      if (!base) return null;
      for (const day of days) {
        const candidate = addDays(base, day - 1);
        if (candidate && candidate > previous) return candidate;
      }
      return addDays(base, blockDays + days[0] - 1);
    }
    case "monthly": {
      const anchorIndex = monthIndex(anchor);
      const previousIndex = monthIndex(previous);
      const diff = previousIndex - anchorIndex;
      let k = diff <= 0 ? 0 : Math.ceil(diff / interval);
      const defaultDay = Math.min(
        31,
        Math.max(1, rule.anchorDay ?? dayOfMonth(anchor)),
      );
      for (let attempts = 0; attempts < 4; attempts += 1, k += 1) {
        const candidate = monthDate(
          anchorIndex + k * interval,
          rule,
          defaultDay,
        );
        if (candidate && candidate > previous) return candidate;
      }
      return null;
    }
  }
}

function nextAfterCompletion(
  rule: RecurrenceRule,
  completedOn: string,
): string | null {
  const interval = effectiveInterval(rule);
  switch (rule.frequency) {
    case "daily":
      return addDays(completedOn, interval);
    case "weekly": {
      const days = sortedWeekdays(rule.weekdays);
      if (days.length === 0) return addDays(completedOn, 7 * interval);
      const baseMonday = mondayOf(completedOn);
      for (const day of days) {
        const candidate = addDays(baseMonday, day - 1);
        if (candidate && candidate > completedOn) return candidate;
      }
      return addDays(baseMonday, 7 * interval + days[0] - 1);
    }
    case "monthly": {
      const targetIndex = monthIndex(completedOn) + interval;
      const defaultDay = Math.min(
        31,
        Math.max(1, rule.anchorDay ?? dayOfMonth(completedOn)),
      );
      return monthDate(targetIndex, rule, defaultDay);
    }
  }
}

function applyCatchUp(
  rule: RecurrenceRule,
  anchor: string,
  raw: string,
  completedOn: string,
): string | null {
  if (rule.catchUp === "keep_all") return raw;
  if (rule.catchUp === "latest_only") {
    if (raw >= completedOn) return raw;
    let current = raw;
    for (let guard = 0; guard < 100_000; guard += 1) {
      const next = nextFromPrevious(rule, anchor, current);
      if (!next || next > completedOn) break;
      current = next;
    }
    return current;
  }
  if (raw > completedOn) return raw;
  let current = raw;
  for (let guard = 0; guard < 100_000; guard += 1) {
    const next = nextFromPrevious(rule, anchor, current);
    if (!next) return null;
    if (next > completedOn) return next;
    current = next;
  }
  return null;
}

export function nextRecurrenceDate(
  rule: RecurrenceRule,
  anchor: string,
  previous: string,
  currentIndex: number,
  completedOn: string,
): string | null {
  if (
    !isValidDateKey(anchor) ||
    !isValidDateKey(previous) ||
    !isValidDateKey(completedOn)
  )
    return null;
  if (rule.paused) return null;
  if (rule.count != null && currentIndex >= rule.count) return null;
  let candidate: string | null;
  if (rule.basis === "completion") {
    candidate = nextAfterCompletion(rule, completedOn);
  } else {
    const raw = nextFromPrevious(rule, anchor, previous);
    candidate = raw ? applyCatchUp(rule, anchor, raw, completedOn) : null;
  }
  if (!candidate) return null;
  if (rule.until && isValidDateKey(rule.until) && candidate > rule.until)
    return null;
  return candidate;
}

/** Up to `limit` upcoming dates for an editor preview. Due-based series start
 *  with the current scheduled day; completion-based series assume the current
 *  occurrence is completed today. */
export function previewRecurrenceDates(
  rule: RecurrenceRule,
  anchor: string,
  currentDue: string | null,
  currentIndex: number,
  today: string,
  limit = 3,
): string[] {
  const out: string[] = [];
  if (rule.paused || limit <= 0 || !isValidDateKey(anchor)) return out;
  if (rule.basis === "due") {
    if (!currentDue || !isValidDateKey(currentDue)) return out;
    out.push(currentDue);
    let previous = currentDue;
    let index = currentIndex;
    while (out.length < limit) {
      const next = nextRecurrenceDate(rule, anchor, previous, index, today);
      if (!next) break;
      out.push(next);
      previous = next;
      index += 1;
    }
    return out;
  }
  let base = today;
  let index = currentIndex;
  while (out.length < limit) {
    const next = nextRecurrenceDate(rule, anchor, base, index, base);
    if (!next) break;
    out.push(next);
    base = next;
    index += 1;
  }
  return out;
}

export function recurrenceWeekdayLabel(day: number): string {
  return WEEKDAY_OPTIONS.find((option) => option.value === day)?.label ?? "";
}

/** Shared preview chip label (`YYYY-MM-DD 周一`) for todos and meetings. */
export function formatRecurrenceDateLabel(date: string): string {
  if (!isValidDateKey(date)) return date;
  return `${date} ${recurrenceWeekdayLabel(weekdayOfDate(date))}`;
}

export function describeRecurrence(
  rule: RecurrenceRule,
  options: { style?: "todo" | "meeting" } = {},
): string {
  const interval = effectiveInterval(rule);
  const days = sortedWeekdays(rule.weekdays);
  if (options.style === "meeting") {
    let text: string;
    switch (rule.frequency) {
      case "daily":
        text = interval === 1 ? "每天" : `每 ${interval} 天`;
        break;
      case "weekly": {
        const labels = days
          .map((day) => recurrenceWeekdayLabel(day))
          .filter(Boolean);
        const list = labels.length ? labels.join("、") : "未选择日期";
        text = interval === 1 ? `每${list}` : `每 ${interval} 周 · ${list}`;
        break;
      }
      case "monthly": {
        const day = rule.anchorDay ?? 1;
        text =
          interval === 1
            ? `每月 ${day} 日`
            : `每 ${interval} 个月 · 每月 ${day} 日`;
        break;
      }
    }
    if (rule.until) return `${text} · 至 ${rule.until.replaceAll("-", ".")}`;
    return text;
  }
  const unit =
    rule.frequency === "daily"
      ? "天"
      : rule.frequency === "weekly"
        ? "周"
        : "个月";
  const cadence = interval === 1 ? `每${unit}` : `每 ${interval} ${unit}`;
  const parts = [cadence];
  if (rule.frequency === "weekly") {
    if (days.length > 0) {
      parts.push(
        `（${days
          .map((day) => recurrenceWeekdayLabel(day) || String(day))
          .join("、")}）`,
      );
    } else {
      parts.push("（沿用截止日期的星期）");
    }
  } else if (rule.frequency === "monthly") {
    if (rule.monthMode === "last_day") {
      parts.push("（最后一天）");
    } else if (rule.monthMode === "nth_weekday") {
      const nth = rule.monthNth ?? 1;
      const weekday = recurrenceWeekdayLabel(rule.monthWeekday ?? 1) || "周一";
      parts.push(
        `（第 ${nth} 个${weekday}${nth === 5 ? "，不足时取最后一个" : ""}）`,
      );
    } else if (rule.anchorDay != null) {
      parts.push(`（每月 ${rule.anchorDay} 日，短月取月末）`);
    }
  }
  parts.push(rule.basis === "completion" ? " · 按完成日" : " · 按截止日期");
  if (rule.basis === "due") {
    parts.push(
      rule.catchUp === "latest_only"
        ? " · 落后只保留最新"
        : rule.catchUp === "wait_done"
          ? " · 落后等完成再做"
          : " · 落后保留全部",
    );
  }
  if (rule.until) parts.push(` · 到 ${rule.until} 结束`);
  if (rule.count != null) parts.push(` · 共 ${rule.count} 次`);
  if (rule.paused) parts.push(" · 已暂停");
  return parts.join("");
}
