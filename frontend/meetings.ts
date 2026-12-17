import { dateKey, isValidDateKey, shiftDate } from "./lib";
import type { MeetingInput, MeetingItem, MeetingRepeat } from "./types";

export const MEETING_TITLE_MAX = 200;
export const MEETING_LOCATION_MAX = 200;
export const MEETING_NOTES_MAX = 2000;
export const MEETING_DURATION_MIN = 1;
export const MEETING_DURATION_MAX = 1440;
export const MEETING_INTERVAL_MIN = 1;
export const MEETING_INTERVAL_MAX = 99;
export const MEETING_TODO_LINKS_MAX = 50;
export const MEETING_TODO_ID_MAX = 128;

export const MEETING_REPEAT_OPTIONS: { value: MeetingRepeat; label: string }[] = [
  { value: "none", label: "不重复" },
  { value: "daily", label: "每天" },
  { value: "weekly", label: "每周" },
  { value: "monthly", label: "每月" },
];

/** Monday=1 … Sunday=7, matching the Rust wire format. */
export const MEETING_WEEKDAYS: { value: number; label: string }[] = [
  { value: 1, label: "周一" },
  { value: 2, label: "周二" },
  { value: 3, label: "周三" },
  { value: 4, label: "周四" },
  { value: 5, label: "周五" },
  { value: 6, label: "周六" },
  { value: 7, label: "周日" },
];

export const MEETING_REPEAT_UNITS: Record<Exclude<MeetingRepeat, "none">, string> =
  {
    daily: "天",
    weekly: "周",
    monthly: "个月",
  };

const ERR_EMPTY_TITLE = "会议主题不能为空";
const ERR_TITLE_TOO_LONG = "会议主题最多 200 个字符";
const ERR_BAD_DATE = "会议日期格式应为 YYYY-MM-DD";
const ERR_BAD_TIME = "开始时间格式应为 HH:MM";
const ERR_BAD_DURATION = "会议时长必须是 1 到 1440 分钟的整数";
const ERR_LOCATION_TOO_LONG = "地点最多 200 个字符";
const ERR_NOTES_TOO_LONG = "备注最多 2000 个字符";
const ERR_BAD_REPEAT = "重复规则只能是每天/每周/每月/不重复";
const ERR_BAD_INTERVAL = "重复间隔必须是 1 到 99 的整数";
const ERR_WEEKLY_EMPTY = "每周重复至少选择一天";
const ERR_BAD_WEEKDAY = "每周重复日期必须是周一到周日";
const ERR_BAD_UNTIL = "结束日期格式应为 YYYY-MM-DD";
const ERR_UNTIL_BEFORE_START = "结束日期不能早于会议日期";
const ERR_EMPTY_SERIES = "结束日期前没有符合条件的会议日期";
const ERR_TOO_MANY_TODO_LINKS = "单个会议最多关联 50 条待办";
const ERR_BAD_TODO_ID = "待办 ID 不能为空且最多 128 个字符";

const pad = (value: number) => String(value).padStart(2, "0");
const charCount = (value: string) => [...value].length;

/** Editor strings; numeric inputs stay as text until validation so partial
 *  typing never gets silently rewritten. */
export type MeetingDraft = {
  title: string;
  date: string;
  start_time: string;
  duration_minutes: string;
  location: string;
  notes: string;
  repeat: MeetingRepeat;
  repeat_interval: string;
  repeat_weekdays: number[];
  repeat_until: string;
  todo_ids: string[];
};

export type MeetingDraftResult =
  | { ok: true; input: MeetingInput }
  | { ok: false; error: string };

export type MeetingRepeatSpec = Pick<
  MeetingItem,
  | "date"
  | "repeat"
  | "repeat_interval"
  | "repeat_weekdays"
  | "repeat_until"
>;

export type MeetingOccurrence = {
  date: string;
  start: Date;
  end: Date;
  /** The meeting has started and its planned duration has not ended yet. */
  active: boolean;
};

export type MeetingScheduleState = "active" | "upcoming" | "ended";

export type MeetingSchedule = {
  meeting: MeetingItem;
  state: MeetingScheduleState;
  next: MeetingOccurrence | null;
  /** Next occurrences (including an active one), capped by the caller. */
  upcoming: MeetingOccurrence[];
};

// ---- Date helpers ----------------------------------------------------------
// Calendar dates are computed in UTC to make day/week/month arithmetic exact
// and independent of the local daylight-saving offset. Display and "today"
// comparisons still use local wall-clock dates.

const DAY_MS = 86_400_000;

function dateToUtcDay(date: string): number {
  const [y, m, d] = date.split("-").map(Number);
  return Date.UTC(y, m - 1, d) / DAY_MS;
}

function utcDayToDate(day: number): string {
  const d = new Date(day * DAY_MS);
  return `${String(d.getUTCFullYear()).padStart(4, "0")}-${pad(d.getUTCMonth() + 1)}-${pad(d.getUTCDate())}`;
}

function addDays(date: string, days: number): string {
  return utcDayToDate(dateToUtcDay(date) + days);
}

function daysBetween(from: string, to: string): number {
  return Math.round(dateToUtcDay(to) - dateToUtcDay(from));
}

/** Monday=1 … Sunday=7 for a `YYYY-MM-DD` calendar date. */
export function weekdayOfDate(date: string): number {
  const jsDay = new Date(dateToUtcDay(date) * DAY_MS).getUTCDay();
  return jsDay === 0 ? 7 : jsDay;
}

function mondayOfWeek(date: string): string {
  return addDays(date, -(weekdayOfDate(date) - 1));
}

function daysInMonth(year: number, month: number): number {
  if (month === 2) {
    const leap = (year % 4 === 0 && year % 100 !== 0) || year % 400 === 0;
    return leap ? 29 : 28;
  }
  return [31, 0, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][month - 1];
}

export function meetingWeekdayLabel(date: string): string {
  return MEETING_WEEKDAYS[weekdayOfDate(date) - 1]?.label ?? "";
}

// ---- Draft / validation ----------------------------------------------------

export function emptyMeetingDraft(now: Date = new Date()): MeetingDraft {
  const date = dateKey(now);
  return {
    title: "",
    date,
    start_time: "10:00",
    duration_minutes: "60",
    location: "",
    notes: "",
    repeat: "none",
    repeat_interval: "1",
    repeat_weekdays: [weekdayOfDate(date)],
    repeat_until: "",
    todo_ids: [],
  };
}

export function meetingToDraft(item: MeetingItem): MeetingDraft {
  return {
    title: item.title,
    date: item.date,
    start_time: item.start_time,
    duration_minutes: String(item.duration_minutes),
    location: item.location,
    notes: item.notes,
    repeat: item.repeat,
    repeat_interval: String(item.repeat_interval),
    repeat_weekdays: [...item.repeat_weekdays],
    repeat_until: item.repeat_until ?? "",
    todo_ids: [...(item.todo_ids ?? [])],
  };
}

function parseBoundedInteger(
  raw: string,
  min: number,
  max: number,
): number | null {
  const trimmed = raw.trim();
  if (!/^\d+$/.test(trimmed)) return null;
  const value = Number(trimmed);
  if (!Number.isSafeInteger(value) || value < min || value > max) return null;
  return value;
}

/**
 * Validate the editor draft and normalize it to the same wire contract as
 * `src/meeting.rs`. A repeating meeting also has to produce at least one date
 * on or before its end date; otherwise creating it would silently schedule
 * nothing.
 */
export function draftToMeetingInput(draft: MeetingDraft): MeetingDraftResult {
  const title = draft.title.trim();
  if (!title) return { ok: false, error: ERR_EMPTY_TITLE };
  if (charCount(title) > MEETING_TITLE_MAX)
    return { ok: false, error: ERR_TITLE_TOO_LONG };

  const date = draft.date.trim();
  if (!isValidDateKey(date)) return { ok: false, error: ERR_BAD_DATE };

  const startTime = draft.start_time.trim();
  if (!/^([01]\d|2[0-3]):[0-5]\d$/.test(startTime))
    return { ok: false, error: ERR_BAD_TIME };

  const duration = parseBoundedInteger(
    draft.duration_minutes,
    MEETING_DURATION_MIN,
    MEETING_DURATION_MAX,
  );
  if (duration === null) return { ok: false, error: ERR_BAD_DURATION };

  const location = draft.location.trim();
  if (charCount(location) > MEETING_LOCATION_MAX)
    return { ok: false, error: ERR_LOCATION_TOO_LONG };
  const notes = draft.notes.trim();
  if (charCount(notes) > MEETING_NOTES_MAX)
    return { ok: false, error: ERR_NOTES_TOO_LONG };

  if (!MEETING_REPEAT_OPTIONS.some((option) => option.value === draft.repeat))
    return { ok: false, error: ERR_BAD_REPEAT };

  let repeatInterval = 1;
  let repeatWeekdays: number[] = [];
  let repeatUntil: string | null = null;

  if (draft.repeat !== "none") {
    const interval = parseBoundedInteger(
      draft.repeat_interval,
      MEETING_INTERVAL_MIN,
      MEETING_INTERVAL_MAX,
    );
    if (interval === null) return { ok: false, error: ERR_BAD_INTERVAL };
    repeatInterval = interval;

    if (draft.repeat === "weekly") {
      if (
        draft.repeat_weekdays.some(
          (day) => !Number.isInteger(day) || day < 1 || day > 7,
        )
      )
        return { ok: false, error: ERR_BAD_WEEKDAY };
      repeatWeekdays = Array.from(new Set(draft.repeat_weekdays)).sort(
        (a, b) => a - b,
      );
      if (repeatWeekdays.length === 0)
        return { ok: false, error: ERR_WEEKLY_EMPTY };
    }

    const until = draft.repeat_until.trim();
    if (until) {
      if (!isValidDateKey(until)) return { ok: false, error: ERR_BAD_UNTIL };
      if (until < date)
        return { ok: false, error: ERR_UNTIL_BEFORE_START };
      const first = firstOccurrenceDate(
        date,
        draft.repeat,
        repeatInterval,
        repeatWeekdays,
      );
      if (!first || first > until)
        return { ok: false, error: ERR_EMPTY_SERIES };
      repeatUntil = until;
    }
  }

  const todoIds: string[] = [];
  const seenTodoIds = new Set<string>();
  for (const raw of draft.todo_ids) {
    const id = raw.trim();
    if (!id || charCount(id) > MEETING_TODO_ID_MAX)
      return { ok: false, error: ERR_BAD_TODO_ID };
    if (seenTodoIds.has(id)) continue;
    seenTodoIds.add(id);
    todoIds.push(id);
  }
  if (todoIds.length > MEETING_TODO_LINKS_MAX)
    return { ok: false, error: ERR_TOO_MANY_TODO_LINKS };

  return {
    ok: true,
    input: {
      title,
      date,
      start_time: startTime,
      duration_minutes: duration,
      location,
      notes,
      repeat: draft.repeat,
      repeat_interval: repeatInterval,
      repeat_weekdays: repeatWeekdays,
      repeat_until: repeatUntil,
      todo_ids: todoIds,
    },
  };
}

/** Complete wire input for an existing meeting, used when another surface
 *  (the todo detail) changes only the linked todo ids. */
export function meetingToInput(item: MeetingItem): MeetingInput {
  return {
    title: item.title,
    date: item.date,
    start_time: item.start_time,
    duration_minutes: item.duration_minutes,
    location: item.location,
    notes: item.notes,
    repeat: item.repeat,
    repeat_interval: item.repeat_interval,
    repeat_weekdays: [...item.repeat_weekdays],
    repeat_until: item.repeat_until,
    todo_ids: [...(item.todo_ids ?? [])],
  };
}

/** Return the linked todo ids with one id added or removed. */
export function setTodoLink(
  todoIds: string[],
  todoId: string,
  linked: boolean,
): string[] {
  const without = todoIds.filter((id) => id !== todoId);
  return linked ? [...without, todoId] : without;
}

/** Build the complete update payload that links or unlinks one todo on a
 *  meeting while preserving every other field. */
export function setMeetingTodoLink(
  meeting: MeetingItem,
  todoId: string,
  linked: boolean,
): MeetingInput {
  return {
    ...meetingToInput(meeting),
    todo_ids: setTodoLink(meeting.todo_ids ?? [], todoId, linked),
  };
}

/** Meetings currently linked to one todo, preserving the list order. */
export function linkedMeetingsForTodo(
  meetings: MeetingItem[],
  todoId: string,
): MeetingItem[] {
  return meetings.filter((meeting) => (meeting.todo_ids ?? []).includes(todoId));
}

/** Earliest date the configured series can produce, used to reject an end
 *  date that falls before the first selected weekday. */
export function firstOccurrenceDate(
  anchor: string,
  repeat: MeetingRepeat,
  interval: number,
  weekdays: number[],
): string | null {
  if (!isValidDateKey(anchor)) return null;
  if (repeat === "none" || repeat === "daily" || repeat === "monthly")
    return anchor;
  const days = Array.from(
    new Set(weekdays.filter((day) => Number.isInteger(day) && day >= 1 && day <= 7)),
  ).sort((a, b) => a - b);
  if (days.length === 0) return null;
  const monday = mondayOfWeek(anchor);
  for (const day of days) {
    const candidate = addDays(monday, day - 1);
    if (candidate >= anchor) return candidate;
  }
  const safeInterval = Math.max(
    MEETING_INTERVAL_MIN,
    Math.min(MEETING_INTERVAL_MAX, Math.trunc(interval) || 1),
  );
  return addDays(monday, safeInterval * 7 + days[0] - 1);
}

// ---- Recurrence expansion --------------------------------------------------

function* occurrenceDateGenerator(
  spec: MeetingRepeatSpec,
  fromDate: string,
  toDate: string,
): Generator<string> {
  const anchor = spec.date;
  if (!isValidDateKey(anchor) || !isValidDateKey(fromDate) || !isValidDateKey(toDate))
    return;
  const until =
    spec.repeat !== "none" &&
    spec.repeat_until &&
    isValidDateKey(spec.repeat_until)
      ? spec.repeat_until
      : null;
  const startLimit = fromDate > anchor ? fromDate : anchor;
  const endLimit = until && until < toDate ? until : toDate;
  if (startLimit > endLimit) return;

  const interval = Math.max(
    MEETING_INTERVAL_MIN,
    Math.min(
      MEETING_INTERVAL_MAX,
      Number.isFinite(spec.repeat_interval)
        ? Math.trunc(spec.repeat_interval)
        : 1,
    ),
  );

  switch (spec.repeat) {
    case "none":
      if (anchor >= startLimit && anchor <= endLimit) yield anchor;
      return;

    case "daily": {
      const delta = daysBetween(anchor, startLimit);
      let k = delta <= 0 ? 0 : Math.ceil(delta / interval);
      let date = addDays(anchor, k * interval);
      while (date <= endLimit) {
        if (date >= startLimit) yield date;
        k += 1;
        date = addDays(anchor, k * interval);
      }
      return;
    }

    case "weekly": {
      const days = Array.from(
        new Set(
          spec.repeat_weekdays.filter(
            (day) => Number.isInteger(day) && day >= 1 && day <= 7,
          ),
        ),
      ).sort((a, b) => a - b);
      if (days.length === 0) return;
      const anchorMonday = mondayOfWeek(anchor);
      const firstMonday = mondayOfWeek(startLimit);
      const weekDiff = daysBetween(anchorMonday, firstMonday) / 7;
      let k = Math.max(0, Math.ceil(weekDiff / interval));
      for (;;) {
        const monday = addDays(anchorMonday, k * interval * 7);
        if (monday > endLimit) break;
        for (const weekday of days) {
          const date = addDays(monday, weekday - 1);
          if (date < startLimit) continue;
          if (date > endLimit) return;
          yield date;
        }
        k += 1;
      }
      return;
    }

    case "monthly": {
      const [anchorYear, anchorMonth] = anchor.split("-").map(Number);
      const anchorDay = Number(anchor.slice(8, 10));
      const anchorMonthIndex = anchorYear * 12 + (anchorMonth - 1);
      const [startYear, startMonth] = startLimit.split("-").map(Number);
      const startMonthIndex = startYear * 12 + (startMonth - 1);
      const diff = startMonthIndex - anchorMonthIndex;
      let k = diff <= 0 ? 0 : Math.ceil(diff / interval);
      for (;;) {
        const index = anchorMonthIndex + k * interval;
        const year = Math.floor(index / 12);
        const month = (index % 12) + 1;
        const day = Math.min(anchorDay, daysInMonth(year, month));
        const date = `${String(year).padStart(4, "0")}-${pad(month)}-${pad(day)}`;
        if (date > endLimit) break;
        if (date >= startLimit) yield date;
        k += 1;
      }
      return;
    }
  }
}

/** Occurrence dates in [fromDate, toDate], ignoring past start times. */
export function meetingOccurrenceDates(
  spec: MeetingRepeatSpec,
  fromDate: string,
  toDate: string,
  limit = 1000,
): string[] {
  const out: string[] = [];
  for (const date of occurrenceDateGenerator(spec, fromDate, toDate)) {
    out.push(date);
    if (out.length >= limit) break;
  }
  return out;
}

function makeOccurrence(
  meeting: Pick<MeetingItem, "start_time" | "duration_minutes">,
  date: string,
  now: Date,
): MeetingOccurrence {
  const [year, month, day] = date.split("-").map(Number);
  const [hour, minute] = meeting.start_time.split(":").map(Number);
  const start = new Date(year, month - 1, day, hour, minute, 0, 0);
  // Duration is calendar/wall-clock minutes, the same arithmetic used by
  // meetingEndTimeLabel. Constructing the local end fields (rather than adding
  // fixed milliseconds) keeps "次日 HH:MM" truthful across DST transitions.
  const total =
    hour * 60 + minute + Math.max(0, Math.trunc(meeting.duration_minutes));
  const dayOffset = Math.floor(total / 1440);
  const minuteOfDay = ((total % 1440) + 1440) % 1440;
  const end = new Date(
    year,
    month - 1,
    day + dayOffset,
    Math.floor(minuteOfDay / 60),
    minuteOfDay % 60,
    0,
    0,
  );
  return {
    date,
    start,
    end,
    active: start.getTime() <= now.getTime() && end.getTime() > now.getTime(),
  };
}

function seriesEndDate(spec: MeetingRepeatSpec): string {
  return spec.repeat !== "none" &&
    spec.repeat_until &&
    isValidDateKey(spec.repeat_until)
    ? spec.repeat_until
    : "9999-12-31";
}

/** First occurrences of the series from its anchor date. Used for the editor
 *  preview, which should show the pattern even while creating a future series. */
export function firstMeetingOccurrences(
  meeting: MeetingRepeatSpec &
    Pick<MeetingItem, "start_time" | "duration_minutes">,
  limit = 3,
  now: Date = new Date(),
): MeetingOccurrence[] {
  const out: MeetingOccurrence[] = [];
  for (const date of occurrenceDateGenerator(
    meeting,
    meeting.date,
    seriesEndDate(meeting),
  )) {
    out.push(makeOccurrence(meeting, date, now));
    if (out.length >= limit) break;
  }
  return out;
}

/**
 * Occurrences that have not ended yet, including one that started yesterday
 * and runs past midnight. Because durations are wall-clock minutes capped at
 * 1440, an occurrence can only spill into the next calendar day, so scanning
 * from yesterday covers every active or upcoming instance.
 */
export function upcomingMeetingOccurrences(
  meeting: MeetingRepeatSpec &
    Pick<MeetingItem, "start_time" | "duration_minutes">,
  now: Date = new Date(),
  limit = 3,
): MeetingOccurrence[] {
  const today = dateKey(now);
  const out: MeetingOccurrence[] = [];
  for (const date of occurrenceDateGenerator(
    meeting,
    shiftDate(today, -1),
    seriesEndDate(meeting),
  )) {
    const occurrence = makeOccurrence(meeting, date, now);
    if (occurrence.end.getTime() <= now.getTime()) continue;
    out.push(occurrence);
    if (out.length >= limit) break;
  }
  return out;
}

export function scheduleMeeting(
  meeting: MeetingItem,
  now: Date = new Date(),
  limit = 3,
): MeetingSchedule {
  const occurrences = upcomingMeetingOccurrences(meeting, now, limit);
  if (occurrences.length === 0)
    return { meeting, state: "ended", next: null, upcoming: [] };
  return {
    meeting,
    state: occurrences[0].active ? "active" : "upcoming",
    next: occurrences[0],
    upcoming: occurrences,
  };
}

/** Split meetings into active/upcoming (soonest first) and ended (newest
 *  first). Active meetings sort ahead of upcoming ones regardless of start. */
export function organizeMeetings(
  meetings: MeetingItem[],
  now: Date = new Date(),
  limit = 3,
): { upcoming: MeetingSchedule[]; past: MeetingSchedule[] } {
  const scheduled = meetings.map((meeting) =>
    scheduleMeeting(meeting, now, limit),
  );
  const upcoming = scheduled
    .filter((entry) => entry.state !== "ended")
    .sort((a, b) => {
      if (a.state !== b.state) return a.state === "active" ? -1 : 1;
      const diff = a.next!.start.getTime() - b.next!.start.getTime();
      if (diff !== 0) return diff;
      const titleDiff = a.meeting.title.localeCompare(
        b.meeting.title,
        "zh-CN",
      );
      return titleDiff !== 0
        ? titleDiff
        : a.meeting.id.localeCompare(b.meeting.id);
    });
  const past = scheduled
    .filter((entry) => entry.state === "ended")
    .sort((a, b) => {
      const diff =
        b.meeting.date.localeCompare(a.meeting.date) ||
        b.meeting.start_time.localeCompare(a.meeting.start_time);
      if (diff !== 0) return diff;
      const titleDiff = a.meeting.title.localeCompare(
        b.meeting.title,
        "zh-CN",
      );
      return titleDiff !== 0
        ? titleDiff
        : a.meeting.id.localeCompare(b.meeting.id);
    });
  return { upcoming, past };
}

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
    const start = mondayOfWeek(anchor);
    return { start, end: addDays(start, 6) };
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
  if (scale === "day") return addDays(anchor, step);
  if (scale === "week") return addDays(anchor, step * 7);
  const [year, month, day] = anchor.split("-").map(Number);
  const total = year * 12 + (month - 1) + step;
  const nextYear = Math.floor(total / 12);
  const nextMonth = ((total % 12) + 12) % 12 + 1;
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
  const gridStart = mondayOfWeek(start);
  const cells: string[] = [];
  for (let day = gridStart; day <= end || cells.length % 7 !== 0; ) {
    cells.push(day);
    if (cells.length >= 42) break;
    day = addDays(day, 1);
  }
  return cells;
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

function weekdayListLabel(weekdays: number[]): string {
  const labels = Array.from(new Set(weekdays))
    .filter((day) => Number.isInteger(day) && day >= 1 && day <= 7)
    .sort((a, b) => a - b)
    .map((day) => MEETING_WEEKDAYS[day - 1].label);
  return labels.length ? labels.join("、") : "未选择日期";
}

/** Human summary of the repeat rule, including its end date when set. */
export function meetingRepeatLabel(spec: MeetingRepeatSpec): string {
  let text: string;
  switch (spec.repeat) {
    case "daily":
      text =
        spec.repeat_interval === 1
          ? "每天"
          : `每 ${spec.repeat_interval} 天`;
      break;
    case "weekly":
      text =
        spec.repeat_interval === 1
          ? `每${weekdayListLabel(spec.repeat_weekdays)}`
          : `每 ${spec.repeat_interval} 周 · ${weekdayListLabel(spec.repeat_weekdays)}`;
      break;
    case "monthly": {
      const day = isValidDateKey(spec.date) ? Number(spec.date.slice(8, 10)) : 1;
      text =
        spec.repeat_interval === 1
          ? `每月 ${day} 日`
          : `每 ${spec.repeat_interval} 个月 · 每月 ${day} 日`;
      break;
    }
    default:
      return "单次会议";
  }
  if (spec.repeat_until)
    return `${text} · 至 ${spec.repeat_until.replaceAll("-", ".")}`;
  return text;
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
