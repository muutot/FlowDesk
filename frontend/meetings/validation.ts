import { dateKey, isValidDateKey } from "../lib";
import {
  leadToSeconds,
  validateLeadDraft,
  validateReminderLeadSeconds,
} from "../leadTime";
import type {
  MeetingInput,
  MeetingOccurrenceInput,
  MeetingRepeat,
} from "../types";
import { weekdayOfDate } from "./dates";
import { firstOccurrenceDate } from "./recurrence";
import {
  MEETING_DURATION_MAX,
  MEETING_DURATION_MIN,
  MEETING_INTERVAL_MAX,
  MEETING_INTERVAL_MIN,
  MEETING_LOCATION_MAX,
  MEETING_NOTES_MAX,
  MEETING_SUMMARY_MAX,
  MEETING_TITLE_MAX,
  MEETING_TODO_ID_MAX,
  MEETING_TODO_LINKS_MAX,
  type MeetingDraft,
  type MeetingDraftResult,
} from "./model";

const ERR_EMPTY_TITLE = "会议主题不能为空";
const ERR_TITLE_TOO_LONG = "会议主题最多 200 个字符";
const ERR_BAD_DATE = "会议日期格式应为 YYYY-MM-DD";
const ERR_BAD_TIME = "开始时间格式应为 HH:MM";
const ERR_BAD_DURATION = "会议时长必须是 1 到 1440 分钟的整数";
const ERR_LOCATION_TOO_LONG = "地点最多 200 个字符";
const ERR_NOTES_TOO_LONG = "备注最多 2000 个字符";
const ERR_SUMMARY_TOO_LONG = "会议总结最多 10000 个字符";
const ERR_BAD_OCCURRENCE_DATE = "会议周期日期格式应为 YYYY-MM-DD";
const ERR_BAD_REPEAT = "重复规则只能是每天/每周/每月/不重复";
const ERR_BAD_INTERVAL = "重复间隔必须是 1 到 99 的整数";
const ERR_WEEKLY_EMPTY = "每周重复至少选择一天";
const ERR_BAD_WEEKDAY = "每周重复日期必须是周一到周日";
const ERR_BAD_UNTIL = "结束日期格式应为 YYYY-MM-DD";
const ERR_UNTIL_BEFORE_START = "结束日期不能早于会议日期";
const ERR_EMPTY_SERIES = "结束日期前没有符合条件的会议日期";
export const ERR_TOO_MANY_TODO_LINKS = "单次会议最多关联 50 条待办";
const ERR_BAD_TODO_ID = "待办 ID 不能为空且最多 128 个字符";

const charCount = (value: string) => [...value].length;

// ---- Draft / validation ----------------------------------------------------

export function emptyMeetingDraft(now: Date = new Date()): MeetingDraft {
  const date = dateKey(now);
  return {
    title: "",
    date,
    occurrence_date: "",
    start_time: "10:00",
    duration_minutes: "60",
    lead: "",
    lead_unit: "second",
    location: "",
    notes: "",
    summary: "",
    repeat: "none",
    repeat_interval: "1",
    repeat_weekdays: [weekdayOfDate(date)],
    repeat_until: "",
    todo_ids: [],
  };
}

export type MeetingOccurrenceResult =
  | { ok: true; occurrence: MeetingOccurrenceInput }
  | { ok: false; error: string };

/** Validate and normalize a partial occurrence payload without merging it
 *  onto existing stored content. */
export function validateMeetingOccurrence(
  input: MeetingOccurrenceInput,
): MeetingOccurrenceResult {
  const occurrence: MeetingOccurrenceInput = {};
  if (input.location !== undefined) {
    const location = input.location.trim();
    if (charCount(location) > MEETING_LOCATION_MAX)
      return { ok: false, error: ERR_LOCATION_TOO_LONG };
    occurrence.location = location;
  }
  if (input.notes !== undefined) {
    const notes = input.notes.trim();
    if (charCount(notes) > MEETING_NOTES_MAX)
      return { ok: false, error: ERR_NOTES_TOO_LONG };
    occurrence.notes = notes;
  }
  if (input.summary !== undefined) {
    const summary = input.summary.trim();
    if (charCount(summary) > MEETING_SUMMARY_MAX)
      return { ok: false, error: ERR_SUMMARY_TOO_LONG };
    occurrence.summary = summary;
  }
  if (input.todo_ids !== undefined) {
    const todoIds: string[] = [];
    const seen = new Set<string>();
    for (const raw of input.todo_ids) {
      const id = raw.trim();
      if (!id || charCount(id) > MEETING_TODO_ID_MAX)
        return { ok: false, error: ERR_BAD_TODO_ID };
      if (seen.has(id)) continue;
      seen.add(id);
      todoIds.push(id);
    }
    if (todoIds.length > MEETING_TODO_LINKS_MAX)
      return { ok: false, error: ERR_TOO_MANY_TODO_LINKS };
    occurrence.todo_ids = todoIds;
  }
  return { ok: true, occurrence };
}

/**
 * Validate and normalize a create/update payload to the same wire contract as
 * `clean_series_input` + `clean_occurrence_date` + `apply_occurrence` in
 * `src/meeting.rs`. A repeating meeting also has to produce at least one date
 * on or before its end date; otherwise creating it would silently schedule
 * nothing.
 */
export function validateMeetingInput(input: MeetingInput): MeetingDraftResult {
  const title = input.title.trim();
  if (!title) return { ok: false, error: ERR_EMPTY_TITLE };
  if (charCount(title) > MEETING_TITLE_MAX)
    return { ok: false, error: ERR_TITLE_TOO_LONG };

  const date = input.date.trim();
  if (!isValidDateKey(date)) return { ok: false, error: ERR_BAD_DATE };

  const startTime = input.start_time.trim();
  if (!/^([01]\d|2[0-3]):[0-5]\d$/.test(startTime))
    return { ok: false, error: ERR_BAD_TIME };

  const duration = input.duration_minutes;
  if (
    !Number.isInteger(duration) ||
    duration < MEETING_DURATION_MIN ||
    duration > MEETING_DURATION_MAX
  )
    return { ok: false, error: ERR_BAD_DURATION };

  const reminderLead = input.reminder_lead_seconds ?? null;
  const reminderLeadError = validateReminderLeadSeconds(reminderLead);
  if (reminderLeadError) return { ok: false, error: reminderLeadError };

  const rawRepeat = (input.repeat ?? "none").trim();
  let repeat: MeetingRepeat;
  if (rawRepeat === "" || rawRepeat === "none") repeat = "none";
  else if (
    rawRepeat === "daily" ||
    rawRepeat === "weekly" ||
    rawRepeat === "monthly"
  )
    repeat = rawRepeat;
  else return { ok: false, error: ERR_BAD_REPEAT };

  let repeatInterval = 1;
  let repeatWeekdays: number[] = [];
  let repeatUntil: string | null = null;
  let firstOccurrence: string | null = null;

  if (repeat !== "none") {
    const interval = input.repeat_interval ?? 1;
    if (
      !Number.isInteger(interval) ||
      interval < MEETING_INTERVAL_MIN ||
      interval > MEETING_INTERVAL_MAX
    )
      return { ok: false, error: ERR_BAD_INTERVAL };
    repeatInterval = interval;

    if (repeat === "weekly") {
      const rawWeekdays = input.repeat_weekdays ?? [];
      if (rawWeekdays.length === 0)
        return { ok: false, error: ERR_WEEKLY_EMPTY };
      if (
        rawWeekdays.some((day) => !Number.isInteger(day) || day < 1 || day > 7)
      )
        return { ok: false, error: ERR_BAD_WEEKDAY };
      repeatWeekdays = Array.from(new Set(rawWeekdays)).sort((a, b) => a - b);
    }

    const until = (input.repeat_until ?? "").trim();
    if (until) {
      if (!isValidDateKey(until)) return { ok: false, error: ERR_BAD_UNTIL };
      if (until < date) return { ok: false, error: ERR_UNTIL_BEFORE_START };
      firstOccurrence = firstOccurrenceDate(
        date,
        repeat,
        repeatInterval,
        repeatWeekdays,
      );
      if (!firstOccurrence || firstOccurrence > until)
        return { ok: false, error: ERR_EMPTY_SERIES };
      repeatUntil = until;
    }
    if (!firstOccurrence) {
      firstOccurrence = firstOccurrenceDate(
        date,
        repeat,
        repeatInterval,
        repeatWeekdays,
      );
      if (!firstOccurrence) return { ok: false, error: ERR_EMPTY_SERIES };
    }
  }

  const explicitOccurrence = (input.occurrence_date ?? "").trim();
  if (explicitOccurrence && !isValidDateKey(explicitOccurrence))
    return { ok: false, error: ERR_BAD_OCCURRENCE_DATE };

  let occurrence: MeetingOccurrenceInput | undefined;
  if (input.occurrence !== undefined) {
    const result = validateMeetingOccurrence(input.occurrence);
    if (!result.ok) return result;
    occurrence = result.occurrence;
  }

  let occurrenceDate: string;
  if (repeat === "none") {
    occurrenceDate = date;
  } else if (explicitOccurrence) {
    occurrenceDate = explicitOccurrence;
  } else {
    if (!firstOccurrence) return { ok: false, error: ERR_EMPTY_SERIES };
    occurrenceDate = firstOccurrence;
  }

  return {
    ok: true,
    input: {
      title,
      date,
      start_time: startTime,
      duration_minutes: duration,
      reminder_lead_seconds: reminderLead,
      repeat,
      repeat_interval: repeatInterval,
      repeat_weekdays: repeatWeekdays,
      repeat_until: repeatUntil,
      occurrence_date: occurrenceDate,
      ...(occurrence !== undefined ? { occurrence } : {}),
    },
  };
}

function parseDraftInteger(raw: string): number {
  const trimmed = raw.trim();
  return /^\d+$/.test(trimmed) ? Number(trimmed) : Number.NaN;
}

/** Validate the editor draft and normalize it to the same wire contract as
 *  `src/meeting.rs`. */
export function draftToMeetingInput(draft: MeetingDraft): MeetingDraftResult {
  const leadError = validateLeadDraft(draft.lead, draft.lead_unit);
  if (leadError) return { ok: false, error: leadError };
  return validateMeetingInput({
    title: draft.title,
    date: draft.date,
    start_time: draft.start_time,
    duration_minutes: parseDraftInteger(draft.duration_minutes),
    reminder_lead_seconds: leadToSeconds(draft.lead, draft.lead_unit),
    repeat: draft.repeat,
    repeat_interval: parseDraftInteger(draft.repeat_interval),
    repeat_weekdays: draft.repeat_weekdays,
    repeat_until: draft.repeat_until,
    occurrence_date: draft.occurrence_date,
    occurrence: {
      location: draft.location,
      notes: draft.notes,
      summary: draft.summary,
      todo_ids: draft.todo_ids,
    },
  });
}
