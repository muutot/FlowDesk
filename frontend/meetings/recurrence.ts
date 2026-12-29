import { dateKey, isValidDateKey, shiftDate } from "../lib";
import type {
  MeetingItem,
  MeetingOccurrenceData,
  MeetingRepeat,
} from "../types";
import {
  clampUtcDay,
  dateToUtcDay,
  daysBetween,
  daysInMonth,
  MAX_SUPPORTED_DAY,
  pad,
  utcDay,
  utcDayToDate,
  weekdayOfDate,
} from "./dates";
import {
  MEETING_INTERVAL_MAX,
  MEETING_INTERVAL_MIN,
  type MeetingOccurrence,
  type MeetingRepeatSpec,
} from "./model";
import { meetingOccurrenceData } from "./occurrence";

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
    new Set(
      weekdays.filter((day) => Number.isInteger(day) && day >= 1 && day <= 7),
    ),
  ).sort((a, b) => a - b);
  if (days.length === 0) return null;
  const anchorDay = dateToUtcDay(anchor);
  const mondayDay = anchorDay - (weekdayOfDate(anchor) - 1);
  for (const day of days) {
    const candidateDay = mondayDay + day - 1;
    if (candidateDay > MAX_SUPPORTED_DAY) return null;
    if (candidateDay >= anchorDay) return utcDayToDate(candidateDay);
  }
  const safeInterval = Math.max(
    MEETING_INTERVAL_MIN,
    Math.min(MEETING_INTERVAL_MAX, Math.trunc(interval) || 1),
  );
  const nextDay = mondayDay + safeInterval * 7 + days[0] - 1;
  return nextDay <= MAX_SUPPORTED_DAY ? utcDayToDate(nextDay) : null;
}

// ---- Recurrence expansion --------------------------------------------------

export function* occurrenceDateGenerator(
  spec: MeetingRepeatSpec,
  fromDate: string,
  toDate: string,
): Generator<string> {
  const anchor = spec.date;
  if (
    !isValidDateKey(anchor) ||
    !isValidDateKey(fromDate) ||
    !isValidDateKey(toDate)
  )
    return;
  const until =
    spec.repeat !== "none" &&
    spec.repeat_until &&
    isValidDateKey(spec.repeat_until)
      ? spec.repeat_until
      : null;
  const anchorDay = dateToUtcDay(anchor);
  const fromDay = dateToUtcDay(fromDate);
  const toDay = dateToUtcDay(toDate);
  const untilDay = until ? dateToUtcDay(until) : MAX_SUPPORTED_DAY;
  const startLimitDay = Math.max(fromDay, anchorDay);
  const endLimitDay = Math.min(toDay, untilDay);
  if (startLimitDay > endLimitDay) return;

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
      if (anchorDay >= startLimitDay && anchorDay <= endLimitDay) yield anchor;
      return;

    case "daily": {
      const delta = startLimitDay - anchorDay;
      let k = delta <= 0 ? 0 : Math.ceil(delta / interval);
      for (;;) {
        const day = anchorDay + k * interval;
        if (day > endLimitDay) break;
        if (day >= startLimitDay) yield utcDayToDate(day);
        k += 1;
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
      const anchorMondayDay = anchorDay - (weekdayOfDate(anchor) - 1);
      const firstMondayDay =
        startLimitDay - (weekdayOfDate(utcDayToDate(startLimitDay)) - 1);
      const weekDiff = (firstMondayDay - anchorMondayDay) / 7;
      let k = Math.max(0, Math.ceil(weekDiff / interval));
      for (;;) {
        const mondayDay = anchorMondayDay + k * interval * 7;
        if (mondayDay > endLimitDay) break;
        for (const weekday of days) {
          const day = mondayDay + weekday - 1;
          if (day < startLimitDay) continue;
          if (day > endLimitDay) return;
          yield utcDayToDate(day);
        }
        k += 1;
      }
      return;
    }

    case "monthly": {
      const [anchorYear, anchorMonth] = anchor.split("-").map(Number);
      const anchorDayOfMonth = Number(anchor.slice(8, 10));
      const anchorMonthIndex = anchorYear * 12 + (anchorMonth - 1);
      const [startYear, startMonth] = utcDayToDate(startLimitDay)
        .split("-")
        .map(Number);
      const startMonthIndex = startYear * 12 + (startMonth - 1);
      const diff = startMonthIndex - anchorMonthIndex;
      let k = diff <= 0 ? 0 : Math.ceil(diff / interval);
      for (;;) {
        const index = anchorMonthIndex + k * interval;
        const year = Math.floor(index / 12);
        const month = (index % 12) + 1;
        const dayOfMonth = Math.min(anchorDayOfMonth, daysInMonth(year, month));
        const day = utcDay(year, month, dayOfMonth);
        if (day > endLimitDay) break;
        if (day >= startLimitDay)
          yield `${String(year).padStart(4, "0")}-${pad(month)}-${pad(dayOfMonth)}`;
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

/** Whether `date` is produced by the series (used to warn before an edit
 *  leaves the occurrence being edited outside the schedule). */
export function isMeetingOccurrenceDate(
  spec: MeetingRepeatSpec,
  date: string,
): boolean {
  if (!isValidDateKey(date)) return false;
  return meetingOccurrenceDates(spec, date, date, 1).length > 0;
}

export type MeetingOccurrenceOption = {
  meeting: MeetingItem;
  date: string;
  data: MeetingOccurrenceData;
};

const MEETING_OPTION_PAST = 2;
const MEETING_OPTION_UPCOMING = 3;
const MEETING_OPTION_ANNOTATED = 12;

/** Previous occurrence dates on or before `beforeDate`, newest last. Scans
 *  back by the largest gap the repeat rule allows so sparse series are found;
 *  an ended series is scanned back from its end date. */
function previousMeetingOccurrenceDates(
  meeting: MeetingRepeatSpec,
  beforeDate: string,
  limit: number,
): string[] {
  if (limit <= 0 || meeting.repeat === "none" || !isValidDateKey(beforeDate))
    return [];
  const interval = Math.max(
    MEETING_INTERVAL_MIN,
    Math.min(MEETING_INTERVAL_MAX, Math.trunc(meeting.repeat_interval) || 1),
  );
  const maxGapDays =
    meeting.repeat === "daily"
      ? interval
      : meeting.repeat === "weekly"
        ? interval * 7
        : interval * 31;
  const until =
    meeting.repeat_until && isValidDateKey(meeting.repeat_until)
      ? meeting.repeat_until
      : null;
  const end = until && until < beforeDate ? until : beforeDate;
  if (isValidDateKey(meeting.date) && end < meeting.date) return [];
  const from = utcDayToDate(
    clampUtcDay(dateToUtcDay(end) - (limit * maxGapDays + 1)),
  );
  return meetingOccurrenceDates(meeting, from, end, 1000).slice(-limit);
}

/** Stored occurrence dates that hold content but fall outside the recent
 *  past/upcoming window, nearest to today first. */
function annotatedMeetingOccurrenceDates(
  meeting: MeetingItem,
  today: string,
  exclude: Set<string>,
  limit: number,
): string[] {
  if (limit <= 0) return [];
  const candidates: { date: string; distance: number }[] = [];
  for (const date of Object.keys(meeting.occurrences ?? {})) {
    if (exclude.has(date) || !isValidDateKey(date)) continue;
    const data = meetingOccurrenceData(meeting, date);
    const hasContent =
      data.location !== "" ||
      data.notes !== "" ||
      data.summary !== "" ||
      data.todo_ids.length > 0;
    if (!hasContent) continue;
    if (!isMeetingOccurrenceDate(meeting, date)) continue;
    candidates.push({ date, distance: Math.abs(daysBetween(today, date)) });
  }
  candidates.sort(
    (a, b) => a.distance - b.distance || a.date.localeCompare(b.date),
  );
  return candidates.slice(0, limit).map((entry) => entry.date);
}

/** Occurrence candidates for the todo-side link picker: recent past and
 *  upcoming occurrences of every meeting, plus annotated stored occurrences
 *  outside that window, oldest first. One-off meetings contribute only their
 *  single date. */
export function meetingOccurrenceOptions(
  meetings: MeetingItem[],
  now: Date = new Date(),
  pastLimit = MEETING_OPTION_PAST,
  upcomingLimit = MEETING_OPTION_UPCOMING,
): MeetingOccurrenceOption[] {
  const today = dateKey(now);
  const options: MeetingOccurrenceOption[] = [];
  for (const meeting of meetings) {
    let dates: string[];
    if (meeting.repeat === "none") {
      dates = isValidDateKey(meeting.date) ? [meeting.date] : [];
    } else {
      const upcoming = upcomingMeetingOccurrences(
        meeting,
        now,
        upcomingLimit,
      ).map((entry) => entry.date);
      const upcomingSet = new Set(upcoming);
      // Occurrences that already ended, including earlier today; today's
      // still-running/upcoming occurrence belongs to `upcoming` only.
      const past =
        pastLimit > 0
          ? previousMeetingOccurrenceDates(meeting, today, pastLimit + 1)
              .filter((date) => !upcomingSet.has(date))
              .slice(-pastLimit)
          : [];
      const recent = new Set([...past, ...upcoming]);
      const annotated = annotatedMeetingOccurrenceDates(
        meeting,
        today,
        recent,
        MEETING_OPTION_ANNOTATED,
      );
      dates = Array.from(new Set([...past, ...upcoming, ...annotated])).sort();
    }
    for (const date of dates) {
      options.push({
        meeting,
        date,
        data: meetingOccurrenceData(meeting, date),
      });
    }
  }
  return options.sort(
    (a, b) =>
      a.date.localeCompare(b.date) ||
      a.meeting.start_time.localeCompare(b.meeting.start_time) ||
      a.meeting.title.localeCompare(b.meeting.title, "zh-CN") ||
      a.meeting.id.localeCompare(b.meeting.id),
  );
}

type OccurrenceLocalBuilder = (
  year: number,
  monthIndex: number,
  day: number,
  hour: number,
  minute: number,
) => Date;

const defaultOccurrenceLocalBuilder: OccurrenceLocalBuilder = (
  year,
  monthIndex,
  day,
  hour,
  minute,
) => {
  // `new Date(year, ...)` maps years 0-99 to 1900-1999; set the fields on a
  // neutral Date so the supported 0001..9999 range keeps its real year.
  const date = new Date(0);
  date.setFullYear(year, monthIndex, day);
  date.setHours(hour, minute, 0, 0);
  return date;
};

function occurrenceRange(
  date: string,
  startTime: string,
  durationMinutes: number,
  buildLocal: OccurrenceLocalBuilder,
): { start: Date; end: Date } {
  const [year, month, day] = date.split("-").map(Number);
  const [hour, minute] = startTime.split(":").map(Number);
  const start = buildLocal(year, month - 1, day, hour, minute);
  const duration = Math.max(0, Math.trunc(durationMinutes));
  // A nonexistent local wall time (spring-forward gap) is normalized forward
  // by Date, so building the end from the original wall clock would land
  // before the start. Keep the planned duration from the normalized start.
  const normalized =
    start.getFullYear() !== year ||
    start.getMonth() !== month - 1 ||
    start.getDate() !== day ||
    start.getHours() !== hour ||
    start.getMinutes() !== minute;
  let end: Date;
  if (normalized) {
    end = new Date(start.getTime() + duration * 60_000);
  } else {
    // Duration is calendar/wall-clock minutes, the same arithmetic used by
    // meetingEndTimeLabel. Constructing the local end fields (rather than
    // adding fixed milliseconds) keeps "次日 HH:MM" truthful across DST
    // transitions.
    const total = hour * 60 + minute + duration;
    const dayOffset = Math.floor(total / 1440);
    const minuteOfDay = ((total % 1440) + 1440) % 1440;
    end = buildLocal(
      year,
      month - 1,
      day + dayOffset,
      Math.floor(minuteOfDay / 60),
      minuteOfDay % 60,
    );
  }
  if (
    end.getTime() < start.getTime() ||
    (end.getTime() === start.getTime() && duration > 0)
  ) {
    end = new Date(start.getTime() + duration * 60_000);
  }
  return { start, end };
}

export function makeOccurrence(
  meeting: Pick<MeetingItem, "start_time" | "duration_minutes">,
  date: string,
  now: Date,
  buildLocal: OccurrenceLocalBuilder = defaultOccurrenceLocalBuilder,
): MeetingOccurrence {
  const { start, end } = occurrenceRange(
    date,
    meeting.start_time,
    meeting.duration_minutes,
    buildLocal,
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
  buildLocal: OccurrenceLocalBuilder = defaultOccurrenceLocalBuilder,
): MeetingOccurrence[] {
  const today = dateKey(now);
  const yesterday = today > "0001-01-01" ? shiftDate(today, -1) : today;
  const out: MeetingOccurrence[] = [];
  for (const date of occurrenceDateGenerator(
    meeting,
    yesterday,
    seriesEndDate(meeting),
  )) {
    const occurrence = makeOccurrence(meeting, date, now, buildLocal);
    if (occurrence.end.getTime() <= now.getTime()) continue;
    out.push(occurrence);
    if (out.length >= limit) break;
  }
  return out;
}
