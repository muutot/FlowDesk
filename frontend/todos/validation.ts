import {
  TODO_NOTES_MAX,
  TODO_PROGRESS_MAX,
  TODO_REPEAT_CHILD_ERROR,
  TODO_TAG_MAX,
  TODO_TAGS_MAX,
  TODO_TITLE_MAX,
} from "./model";

const charCount = (value: string) => [...value].length;

/** Same rules as the Rust validator, so the input can reject before the IPC
 * round-trip. Counting is by char, not by byte or UTF-16 unit. */
export function validateTodoTitle(title: string): string | null {
  const trimmed = title.trim();
  if (!trimmed) return "待办内容不能为空";
  if (charCount(trimmed) > TODO_TITLE_MAX)
    return `待办内容最多 ${TODO_TITLE_MAX} 个字符`;
  return null;
}

export function validateTodoNotes(notes: string): string | null {
  return charCount(notes.trim()) > TODO_NOTES_MAX
    ? `备注最多 ${TODO_NOTES_MAX} 个字符`
    : null;
}

export function validateTodoProgress(text: string): string | null {
  const trimmed = text.trim();
  if (!trimmed) return "进展内容不能为空";
  return charCount(trimmed) > TODO_PROGRESS_MAX
    ? `进展内容最多 ${TODO_PROGRESS_MAX} 个字符`
    : null;
}

/** `HH:MM` in 24h form, zero padded, 00:00–23:59. Mirrors the Rust parser. */
export function validateDueTime(time: string): string | null {
  if (!time) return null;
  if (!/^([01]\d|2[0-3]):[0-5]\d(:[0-5]\d)?$/.test(time))
    return "截止时间格式应为 HH:MM 或 HH:MM:SS";
  return null;
}

/** A time without a date cannot be stored: clear it whenever the date is empty. */
export function normalizeDueDraft(
  date: string,
  time: string,
): { date: string; time: string } {
  return { date, time: date ? time : "" };
}

/** Duration is a whole number of minutes, 0..1440; empty means unset. */
export function validateTodoDuration(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  const value = Number(trimmed);
  if (!Number.isInteger(value)) return "时长需为整数分钟";
  if (value < 0 || value > 1440) return "时长需在 0 到 1440 分钟之间";
  return null;
}

/** Only top-level tasks with a due date can open a recurring series. */
export function validateTodoRepeat(
  repeatRule: string | null | undefined,
  dueDate: string | null | undefined,
  isChild: boolean,
): string | null {
  if (!repeatRule) return null;
  if (!["daily", "weekly", "monthly"].includes(repeatRule))
    return "重复规则只能是每天/每周/每月";
  if (isChild) return TODO_REPEAT_CHILD_ERROR;
  if (!dueDate) return "重复任务必须有截止日期";
  return null;
}

/** `YYYY-MM-DD` that is also a real calendar day (rejects 2026-02-30). */
export function validateDueDate(date: string): string | null {
  if (!date) return null;
  return isCalendarDay(date) ? null : "截止日期格式应为 YYYY-MM-DD";
}

/** Planned calendar day set by 加入今天; same shape as a due date. */
export function validatePlannedDate(date: string): string | null {
  if (!date) return null;
  return isCalendarDay(date) ? null : "计划日期格式应为 YYYY-MM-DD";
}

function isCalendarDay(date: string): boolean {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(date)) return false;
  const [y, m, d] = date.split("-").map(Number);
  const probe = new Date(y, m - 1, d);
  return (
    probe.getFullYear() === y &&
    probe.getMonth() === m - 1 &&
    probe.getDate() === d
  );
}

/** Split a raw tag input on comma / full-width comma / whitespace. */
export function parseTags(raw: string): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const piece of raw.split(/[,，\s]+/)) {
    const tag = piece.trim();
    if (!tag || seen.has(tag)) continue;
    seen.add(tag);
    out.push(tag);
  }
  return out;
}

export function validateTags(tags: string[]): string | null {
  if (tags.length > TODO_TAGS_MAX) return `标签最多 ${TODO_TAGS_MAX} 个`;
  for (const tag of tags)
    if (charCount(tag) > TODO_TAG_MAX)
      return `单个标签最多 ${TODO_TAG_MAX} 个字符`;
  return null;
}
