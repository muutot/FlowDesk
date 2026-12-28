import { dateKey, isValidDateKey, shiftDate } from "./lib";
import type {
  MeetingInput,
  MeetingItem,
  MeetingOccurrenceData,
  MeetingOccurrenceInput,
  MeetingRepeat,
} from "./types";

export const MEETING_TITLE_MAX = 200;
export const MEETING_LOCATION_MAX = 200;
export const MEETING_NOTES_MAX = 2000;
export const MEETING_SUMMARY_MAX = 10000;
export const MEETING_DURATION_MIN = 1;
export const MEETING_DURATION_MAX = 1440;
export const MEETING_INTERVAL_MIN = 1;
export const MEETING_INTERVAL_MAX = 99;
export const MEETING_TODO_LINKS_MAX = 50;
export const MEETING_TODO_ID_MAX = 128;
export const MEETING_COUNT_MAX = 500;
export const MEETING_OCCURRENCE_RECORDS_MAX = 1000;

export const MEETING_FULL_ERROR = "会议数量已达上限 500 个";
export const MEETING_OCCURRENCE_RECORDS_ERROR =
  "单个会议最多保存 1000 个周期的内容";

export const MEETING_REPEAT_OPTIONS: { value: MeetingRepeat; label: string }[] =
  [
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

export const MEETING_REPEAT_UNITS: Record<
  Exclude<MeetingRepeat, "none">,
  string
> = {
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
const ERR_SUMMARY_TOO_LONG = "会议总结最多 10000 个字符";
const ERR_BAD_OCCURRENCE_DATE = "会议周期日期格式应为 YYYY-MM-DD";
const ERR_BAD_REPEAT = "重复规则只能是每天/每周/每月/不重复";
const ERR_BAD_INTERVAL = "重复间隔必须是 1 到 99 的整数";
const ERR_WEEKLY_EMPTY = "每周重复至少选择一天";
const ERR_BAD_WEEKDAY = "每周重复日期必须是周一到周日";
const ERR_BAD_UNTIL = "结束日期格式应为 YYYY-MM-DD";
const ERR_UNTIL_BEFORE_START = "结束日期不能早于会议日期";
const ERR_EMPTY_SERIES = "结束日期前没有符合条件的会议日期";
const ERR_TOO_MANY_TODO_LINKS = "单次会议最多关联 50 条待办";
const ERR_BAD_TODO_ID = "待办 ID 不能为空且最多 128 个字符";

const pad = (value: number) => String(value).padStart(2, "0");
const charCount = (value: string) => [...value].length;

/** Editor strings; numeric inputs stay as text until validation so partial
 *  typing never gets silently rewritten. */
export type MeetingDraft = {
  title: string;
  date: string;
  /** Explicit occurrence being edited; empty means "first occurrence" for a
   *  new or recurring draft and "date" for a one-off draft. */
  occurrence_date: string;
  start_time: string;
  duration_minutes: string;
  location: string;
  notes: string;
  summary: string;
  repeat: MeetingRepeat;
  repeat_interval: string;
  repeat_weekdays: number[];
  repeat_until: string;
  todo_ids: string[];
};

export type MeetingDraftResult =
  { ok: true; input: MeetingInput } | { ok: false; error: string };

export type MeetingRepeatSpec = Pick<
  MeetingItem,
  "date" | "repeat" | "repeat_interval" | "repeat_weekdays" | "repeat_until"
>;

export type MeetingOccurrence = {
  date: string;
  start: Date;
  end: Date;
  /** The meeting has started and its planned duration has not ended yet. */
  active: boolean;
};

// ---- Date helpers ----------------------------------------------------------
// Calendar dates are computed in UTC to make day/week/month arithmetic exact
// and independent of the local daylight-saving offset. Display and "today"
// comparisons still use local wall-clock dates.

const DAY_MS = 86_400_000;

function utcDay(year: number, month: number, day: number): number {
  const date = new Date(0);
  date.setUTCFullYear(year, month - 1, day);
  return date.getTime() / DAY_MS;
}

const MIN_SUPPORTED_DAY = utcDay(1, 1, 1);
const MAX_SUPPORTED_DAY = utcDay(9999, 12, 31);

function clampUtcDay(day: number): number {
  if (day < MIN_SUPPORTED_DAY) return MIN_SUPPORTED_DAY;
  if (day > MAX_SUPPORTED_DAY) return MAX_SUPPORTED_DAY;
  return day;
}

function dateToUtcDay(date: string): number {
  const [y, m, d] = date.split("-").map(Number);
  return utcDay(y, m, d);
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
    occurrence_date: "",
    start_time: "10:00",
    duration_minutes: "60",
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

/** Content stored for one occurrence date; missing records read as empty. */
export function meetingOccurrenceData(
  meeting: Pick<MeetingItem, "occurrences">,
  date: string,
): MeetingOccurrenceData {
  const data = meeting.occurrences?.[date];
  return {
    location: data?.location ?? "",
    notes: data?.notes ?? "",
    summary: data?.summary ?? "",
    todo_ids: [...(data?.todo_ids ?? [])],
  };
}

function occurrenceHasContent(
  meeting: Pick<MeetingItem, "occurrences">,
  date: string,
): boolean {
  const data = meetingOccurrenceData(meeting, date);
  return (
    data.location !== "" ||
    data.notes !== "" ||
    data.summary !== "" ||
    data.todo_ids.length > 0
  );
}

/** Whether the draft carries any per-occurrence content that will be saved. */
export function meetingDraftHasContent(
  draft: Pick<MeetingDraft, "location" | "notes" | "summary" | "todo_ids">,
): boolean {
  return (
    draft.location.trim() !== "" ||
    draft.notes.trim() !== "" ||
    draft.summary.trim() !== "" ||
    draft.todo_ids.some((id) => id.trim() !== "")
  );
}

export type MeetingCollapsePlan = {
  /** Date that receives the edited draft content when the series collapses. */
  targetDate: string;
  /** Occurrence date the editor opened on; empty when not editing one. */
  sourceDate: string;
  /** Whether the draft contains location/notes/summary/todo content. */
  hasContent: boolean;
  /** Whether the source occurrence date already has stored content. */
  sourceHadContent: boolean;
  /** Target date with stored content that the draft overwrites. */
  overwrittenDates: string[];
  /** Other stored content dates that are discarded by the collapse. */
  droppedDates: string[];
};

/**
 * Describe what collapsing a recurring meeting to a one-off will persist.
 * Draft content comes from the edited occurrence (`sourceDate`) but is written
 * to `draft.date`, so both dates stay distinct to match `src/meeting.rs`
 * (target date overwritten, other dates dropped, source content migrated).
 */
export function meetingCollapsePlan(
  editing: Pick<MeetingItem, "occurrences"> | null,
  draft: Pick<
    MeetingDraft,
    "date" | "location" | "notes" | "summary" | "todo_ids"
  >,
  sourceDate: string,
): MeetingCollapsePlan {
  const targetDate = draft.date.trim();
  const source = isValidDateKey(sourceDate) ? sourceDate : "";
  const hasContent = meetingDraftHasContent(draft);
  if (editing === null || !isValidDateKey(targetDate)) {
    return {
      targetDate,
      sourceDate: source,
      hasContent,
      sourceHadContent: false,
      overwrittenDates: [],
      droppedDates: [],
    };
  }
  const storedDates = Object.keys(editing.occurrences ?? {})
    .filter(
      (date) => isValidDateKey(date) && occurrenceHasContent(editing, date),
    )
    .sort();
  const overwrittenDates =
    targetDate !== source && storedDates.includes(targetDate)
      ? [targetDate]
      : [];
  const droppedDates = storedDates.filter(
    (date) => date !== targetDate && date !== source,
  );
  return {
    targetDate,
    sourceDate: source,
    hasContent,
    sourceHadContent: source !== "" && storedDates.includes(source),
    overwrittenDates,
    droppedDates,
  };
}

/** Warning shown when a recurring series collapses to a single meeting. */
export function meetingCollapseWarning(
  plan: MeetingCollapsePlan,
): string | null {
  if (!isValidDateKey(plan.targetDate)) return null;
  const moved = plan.sourceDate !== "" && plan.sourceDate !== plan.targetDate;
  if (!plan.hasContent) {
    if (
      !plan.sourceHadContent &&
      plan.overwrittenDates.length === 0 &&
      plan.droppedDates.length === 0
    )
      return null;
    const parts = [
      "改为单次会议后，当前编辑的内容为空，不会保留地点、备注、会议总结和关联待办。",
    ];
    if (plan.sourceHadContent) {
      const cleared = moved
        ? `原 ${plan.sourceDate} 的日程内容`
        : `${plan.targetDate} 原有的地点、备注、会议总结和关联待办`;
      parts.push(`${cleared}将被清除。`);
    }
    if (plan.overwrittenDates.length > 0)
      parts.push(
        `目标日期 ${plan.overwrittenDates.join("、")} 原有的地点、备注、会议总结和关联待办将被清除。`,
      );
    if (plan.droppedDates.length > 0)
      parts.push(
        `其余 ${plan.droppedDates.length} 个周期（${plan.droppedDates.join("、")}）的地点、备注、会议总结和关联待办将被删除。`,
      );
    return parts.join("");
  }
  const parts: string[] = [];
  if (moved) {
    parts.push(
      `改为单次会议后，原 ${plan.sourceDate} 编辑的内容将保存到 ${plan.targetDate}。`,
    );
  } else if (plan.overwrittenDates.length > 0 || plan.droppedDates.length > 0) {
    parts.push(`改为单次会议后，当前编辑的内容将保存到 ${plan.targetDate}。`);
  } else {
    return null;
  }
  if (plan.overwrittenDates.length > 0)
    parts.push(
      `目标日期 ${plan.overwrittenDates.join("、")} 已有的地点、备注、会议总结和关联待办将被覆盖。`,
    );
  if (plan.droppedDates.length > 0)
    parts.push(
      `其余 ${plan.droppedDates.length} 个周期（${plan.droppedDates.join("、")}）的地点、备注、会议总结和关联待办将被删除。`,
    );
  return parts.join("");
}

/** Warning for an edited recurring occurrence that falls outside its new
 *  repeat rule. Empty drafts remove the stored record instead of keeping one. */
export function meetingEditedOccurrenceWarning(
  date: string,
  hasContent: boolean,
): string {
  return hasContent
    ? `保存后 ${date} 不再是该周期内的会议日期：这次填写的内容仍会保留为该日期的独立记录，但不会显示在日历中。`
    : `保存后 ${date} 不再是该周期内的会议日期：当前没有填写内容，该日期的独立记录将被清除，不会显示在日历中。`;
}

/** Occurrence used when no explicit date is given: the meeting's own date for
 *  a one-off, or the first scheduled occurrence for a recurring series (the
 *  anchor date itself may not be an occurrence, e.g. a weekly rule without the
 *  anchor weekday). */
export function meetingDefaultOccurrenceDate(
  item: Pick<
    MeetingItem,
    "date" | "repeat" | "repeat_interval" | "repeat_weekdays"
  >,
): string {
  if (item.repeat === "none") return item.date;
  return (
    firstOccurrenceDate(
      item.date,
      item.repeat,
      item.repeat_interval,
      item.repeat_weekdays,
    ) ?? item.date
  );
}

/** Draft for editing one occurrence. Recurring meetings open the content of
 *  `occurrenceDate` (never shared with other dates); a one-off always uses its
 *  own date. */
export function meetingToDraft(
  item: MeetingItem,
  occurrenceDate: string = meetingDefaultOccurrenceDate(item),
): MeetingDraft {
  const fallback = meetingDefaultOccurrenceDate(item);
  const date =
    item.repeat === "none"
      ? item.date
      : isValidDateKey(occurrenceDate)
        ? occurrenceDate
        : fallback;
  const content = meetingOccurrenceData(item, date);
  return {
    title: item.title,
    date: item.date,
    occurrence_date: item.repeat === "none" ? "" : date,
    start_time: item.start_time,
    duration_minutes: String(item.duration_minutes),
    location: content.location,
    notes: content.notes,
    summary: content.summary,
    repeat: item.repeat,
    repeat_interval: String(item.repeat_interval),
    repeat_weekdays: [...item.repeat_weekdays],
    repeat_until: item.repeat_until ?? "",
    todo_ids: content.todo_ids,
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
  return validateMeetingInput({
    title: draft.title,
    date: draft.date,
    start_time: draft.start_time,
    duration_minutes: parseDraftInteger(draft.duration_minutes),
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

/** Complete wire input for an existing meeting occurrence, used when another
 *  surface (the todo detail) changes only the linked todo ids. */
export function meetingToInput(
  item: MeetingItem,
  occurrenceDate: string = meetingDefaultOccurrenceDate(item),
): MeetingInput {
  const date =
    item.repeat === "none"
      ? item.date
      : isValidDateKey(occurrenceDate)
        ? occurrenceDate
        : meetingDefaultOccurrenceDate(item);
  return {
    title: item.title,
    date: item.date,
    start_time: item.start_time,
    duration_minutes: item.duration_minutes,
    repeat: item.repeat,
    repeat_interval: item.repeat_interval,
    repeat_weekdays: [...item.repeat_weekdays],
    repeat_until: item.repeat_until,
    occurrence_date: item.repeat === "none" ? null : date,
    occurrence: meetingOccurrenceData(item, date),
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

/** Existing todo ids may be passed as a Set or an array. */
export type KnownTodoIds = ReadonlySet<string> | readonly string[];

function knownTodoIdSet(knownIds: KnownTodoIds): ReadonlySet<string> {
  return knownIds instanceof Set ? knownIds : new Set(knownIds);
}

/** Stored todo links that still resolve to an existing todo, in order and
 *  without duplicates. */
export function meetingValidTodoIds(
  todoIds: readonly string[],
  knownIds: KnownTodoIds,
): string[] {
  const known = knownTodoIdSet(knownIds);
  const seen = new Set<string>();
  const valid: string[] = [];
  for (const id of todoIds) {
    if (!known.has(id) || seen.has(id)) continue;
    seen.add(id);
    valid.push(id);
  }
  return valid;
}

/** Split stored links into valid and stale todo ids, and report whether the
 *  valid links already fill the per-occurrence quota. */
export function meetingTodoLinkState(
  todoIds: readonly string[],
  knownIds: KnownTodoIds,
): { valid: string[]; stale: string[]; atLimit: boolean } {
  const known = knownTodoIdSet(knownIds);
  const valid = meetingValidTodoIds(todoIds, known);
  const stale: string[] = [];
  for (const id of todoIds) {
    if (!known.has(id) && !stale.includes(id)) stale.push(id);
  }
  return {
    valid,
    stale,
    atLimit: valid.length >= MEETING_TODO_LINKS_MAX,
  };
}

function meetingLinkDate(meeting: MeetingItem, occurrenceDate: string): string {
  return meeting.repeat === "none"
    ? meeting.date
    : isValidDateKey(occurrenceDate)
      ? occurrenceDate
      : meetingDefaultOccurrenceDate(meeting);
}

/** Build the complete update payload that links or unlinks one todo on one
 *  occurrence while preserving every other field. When `knownIds` is given,
 *  stale links to deleted todos are dropped before applying the change. */
export function setMeetingTodoLink(
  meeting: MeetingItem,
  occurrenceDate: string,
  todoId: string,
  linked: boolean,
  knownIds?: KnownTodoIds,
): MeetingInput {
  const date = meetingLinkDate(meeting, occurrenceDate);
  const data = meetingOccurrenceData(meeting, date);
  const baseIds = knownIds
    ? meetingValidTodoIds(data.todo_ids, knownIds)
    : data.todo_ids;
  const nextIds = setTodoLink(baseIds, todoId, linked);
  if (nextIds.length > MEETING_TODO_LINKS_MAX)
    throw new Error(ERR_TOO_MANY_TODO_LINKS);
  return {
    ...meetingToInput(meeting, date),
    occurrence: {
      ...data,
      todo_ids: nextIds,
    },
  };
}

/** Build the complete update payload that drops stale todo links from one
 *  occurrence while preserving every other field. */
export function cleanMeetingTodoLinks(
  meeting: MeetingItem,
  occurrenceDate: string,
  knownIds: KnownTodoIds,
): MeetingInput {
  const date = meetingLinkDate(meeting, occurrenceDate);
  const data = meetingOccurrenceData(meeting, date);
  return {
    ...meetingToInput(meeting, date),
    occurrence: {
      ...data,
      todo_ids: meetingValidTodoIds(data.todo_ids, knownIds),
    },
  };
}

export type LinkedMeeting = {
  meeting: MeetingItem;
  occurrenceDate: string;
};

/** Meeting occurrences currently linked to one todo, preserving the meeting
 *  list order and sorting each meeting's dates. */
export function linkedMeetingsForTodo(
  meetings: MeetingItem[],
  todoId: string,
): LinkedMeeting[] {
  const linked: LinkedMeeting[] = [];
  for (const meeting of meetings) {
    const dates = Object.keys(meeting.occurrences ?? {})
      .filter((date) =>
        (meeting.occurrences[date]?.todo_ids ?? []).includes(todoId),
      )
      .sort();
    for (const occurrenceDate of dates) {
      linked.push({ meeting, occurrenceDate });
    }
  }
  return linked;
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

function* occurrenceDateGenerator(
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

/** Title of one occurrence: one-off meetings keep their plain title. */
export function meetingOccurrenceLabel(
  meeting: Pick<MeetingItem, "title" | "repeat">,
  date: string,
): string {
  return meeting.repeat === "none"
    ? meeting.title
    : `${meeting.title}（${date}）`;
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

function makeOccurrence(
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
        spec.repeat_interval === 1 ? "每天" : `每 ${spec.repeat_interval} 天`;
      break;
    case "weekly":
      text =
        spec.repeat_interval === 1
          ? `每${weekdayListLabel(spec.repeat_weekdays)}`
          : `每 ${spec.repeat_interval} 周 · ${weekdayListLabel(spec.repeat_weekdays)}`;
      break;
    case "monthly": {
      const day = isValidDateKey(spec.date)
        ? Number(spec.date.slice(8, 10))
        : 1;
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
