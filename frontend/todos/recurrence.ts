import { isValidDateKey } from "../lib";
import {
  defaultRecurrenceRule,
  describeRecurrence,
  nextRecurrenceDate,
  previewRecurrenceDates,
  type CatchUpPolicy,
  type MonthlyMode,
  type RecurrenceBasis,
  type RecurrenceFrequency,
  type RecurrenceRule,
} from "../recurrence";
import type { TodoItem, TodoPatch, TodoRecurrenceTemplate } from "../types";

/** Draft/item-shaped recurrence fields accepted by the shared rule mapper. */
export type TodoRecurrenceInput = {
  repeat_rule?: string | null;
  due_date?: string | null;
  repeat_interval?: string | number | null;
  repeat_weekdays?: number[] | null;
  repeat_month_mode?: string | null;
  repeat_month_nth?: string | number | null;
  repeat_month_weekday?: string | number | null;
  repeat_basis?: string | null;
  repeat_catch_up?: string | null;
  repeat_until?: string | null;
  repeat_count?: string | number | null;
  repeat_paused?: boolean | null;
  recurrence_anchor_day?: number | null;
};

/** Detail form fields that describe one recurrence. */
export type TodoRecurrenceDraft = {
  due_date: string;
  repeat_rule: string;
  repeat_interval: string;
  repeat_weekdays: number[];
  repeat_month_mode: string;
  repeat_month_nth: string;
  repeat_month_weekday: string;
  repeat_basis: string;
  repeat_catch_up: string;
  repeat_until: string;
  repeat_count: string;
  repeat_paused: boolean;
  recurrence_scope: "this" | "future";
};

function numberOrNull(raw: string | number | null | undefined): number | null {
  if (raw === null || raw === undefined) return null;
  if (typeof raw === "number")
    return Number.isFinite(raw) ? Math.trunc(raw) : null;
  const trimmed = raw.trim();
  if (!trimmed || !/^-?\d+$/.test(trimmed)) return null;
  const value = Number(trimmed);
  return Number.isFinite(value) ? value : null;
}

export function normalizeWeekdays(raw: number[] | null | undefined): number[] {
  return Array.from(
    new Set(
      (raw ?? []).filter(
        (day) => Number.isInteger(day) && day >= 1 && day <= 7,
      ),
    ),
  ).sort((a, b) => a - b);
}

export function normalizeMonthMode(
  raw: string | null | undefined,
  rule: string | null | undefined,
): MonthlyMode {
  if (rule !== "monthly") return "day";
  const value = (raw ?? "").trim();
  if (value === "nth_weekday" || value === "last_day") return value;
  return "day";
}

export function normalizeBasis(
  raw: string | null | undefined,
): RecurrenceBasis {
  return (raw ?? "").trim() === "completion" ? "completion" : "due";
}

export function normalizeCatchUp(
  raw: string | null | undefined,
): CatchUpPolicy {
  const value = (raw ?? "").trim();
  if (value === "latest_only" || value === "wait_done") return value;
  return "keep_all";
}

/** Shared rule model for todo recurrence, used by previews and the demo store. */
export function todoRecurrenceRule(
  input: TodoRecurrenceInput,
): RecurrenceRule | null {
  const frequency = (input.repeat_rule ?? "").trim() as RecurrenceFrequency;
  if (!["daily", "weekly", "monthly"].includes(frequency)) return null;
  const rule = defaultRecurrenceRule(frequency);
  const interval = numberOrNull(input.repeat_interval ?? 1);
  rule.interval = Math.min(99, Math.max(1, interval ?? 1));
  rule.weekdays =
    frequency === "weekly" ? normalizeWeekdays(input.repeat_weekdays) : [];
  rule.monthMode = normalizeMonthMode(input.repeat_month_mode, frequency);
  rule.anchorDay = null;
  if (frequency === "monthly" && rule.monthMode === "day") {
    const explicit = numberOrNull(input.recurrence_anchor_day);
    const dueDay =
      input.due_date && isValidDateKey(input.due_date)
        ? Number(input.due_date.slice(8, 10))
        : null;
    const day = explicit !== null ? explicit : dueDay;
    if (day !== null && day >= 1 && day <= 31) rule.anchorDay = day;
  }
  if (rule.monthMode === "nth_weekday") {
    const nth = numberOrNull(input.repeat_month_nth);
    const weekday = numberOrNull(input.repeat_month_weekday);
    if (nth !== null && nth >= 1 && nth <= 5) rule.monthNth = nth;
    if (weekday !== null && weekday >= 1 && weekday <= 7)
      rule.monthWeekday = weekday;
  }
  rule.basis = normalizeBasis(input.repeat_basis);
  rule.catchUp = normalizeCatchUp(input.repeat_catch_up);
  const until = (input.repeat_until ?? "").trim();
  rule.until = until && isValidDateKey(until) ? until : null;
  const count = numberOrNull(input.repeat_count);
  rule.count = count !== null && count >= 1 && count <= 999 ? count : null;
  rule.paused = input.repeat_paused === true;
  return rule;
}

export function todoRecurrenceRuleFromItem(
  item: TodoItem,
): RecurrenceRule | null {
  return todoRecurrenceRule({
    ...item,
    repeat_interval: item.repeat_interval ?? 1,
    repeat_weekdays: item.repeat_weekdays ?? [],
    repeat_paused: item.repeat_paused === true,
  });
}

export function isRecurringTodo(item: TodoItem): boolean {
  return Boolean(item.repeat_rule || item.recurrence_series_id);
}

function rawDraftRule(draft: TodoRecurrenceDraft): RecurrenceRule | null {
  if (!draft.repeat_rule) return null;
  return todoRecurrenceRule({
    repeat_rule: draft.repeat_rule,
    due_date: draft.due_date || null,
    repeat_interval: draft.repeat_interval,
    repeat_weekdays: draft.repeat_weekdays,
    repeat_month_mode: draft.repeat_month_mode,
    repeat_month_nth: draft.repeat_month_nth,
    repeat_month_weekday: draft.repeat_month_weekday,
    repeat_basis: draft.repeat_basis,
    repeat_catch_up: draft.repeat_catch_up,
    repeat_until: draft.repeat_until,
    repeat_count: draft.repeat_count,
    repeat_paused: draft.repeat_paused,
    recurrence_anchor_day: null,
  });
}

function sameDraftSchedule(
  stored: RecurrenceRule,
  draft: RecurrenceRule,
): boolean {
  if (
    stored.frequency !== draft.frequency ||
    stored.interval !== draft.interval ||
    stored.weekdays.join(",") !== draft.weekdays.join(",") ||
    stored.monthMode !== draft.monthMode ||
    stored.basis !== draft.basis ||
    stored.catchUp !== draft.catchUp
  ) {
    return false;
  }
  if (stored.frequency === "monthly" && stored.monthMode === "nth_weekday") {
    return (
      stored.monthNth === draft.monthNth &&
      stored.monthWeekday === draft.monthWeekday
    );
  }
  return true;
}

/** True when a future-scope draft still describes the stored series schedule;
 *  only then do the stored month anchor and schedule cursor stay in effect. */
export function draftScheduleUnchanged(
  item: TodoItem,
  draft: TodoRecurrenceDraft,
): boolean {
  if (!isRecurringTodo(item)) return false;
  const stored = todoRecurrenceRuleFromItem(item);
  const draftRule = rawDraftRule(draft);
  if (!stored || !draftRule) return false;
  return (
    (draft.due_date || null) === (item.due_date ?? null) &&
    sameDraftSchedule(stored, draftRule)
  );
}

/** Rule for the current draft, keeping the stored month anchor for a
 *  "this only" edit or an unchanged series schedule and deriving it from the
 *  edited due date otherwise (mirroring Rust `schedule_changed`). */
export function draftRecurrenceRule(
  item: TodoItem | null,
  draft: TodoRecurrenceDraft,
): RecurrenceRule | null {
  if (!draft.repeat_rule) return null;
  const scope =
    draft.recurrence_scope === "this" && item && isRecurringTodo(item)
      ? "this"
      : "future";
  const keepSeriesSchedule = Boolean(
    item &&
    isRecurringTodo(item) &&
    (scope === "this" || draftScheduleUnchanged(item, draft)),
  );
  return todoRecurrenceRule({
    repeat_rule: draft.repeat_rule,
    due_date: draft.due_date || null,
    repeat_interval: draft.repeat_interval,
    repeat_weekdays: draft.repeat_weekdays,
    repeat_month_mode: draft.repeat_month_mode,
    repeat_month_nth: draft.repeat_month_nth,
    repeat_month_weekday: draft.repeat_month_weekday,
    repeat_basis: draft.repeat_basis,
    repeat_catch_up: draft.repeat_catch_up,
    repeat_until: draft.repeat_until,
    repeat_count: draft.repeat_count,
    repeat_paused: draft.repeat_paused,
    recurrence_anchor_day:
      keepSeriesSchedule && item?.recurrence_anchor_day != null
        ? item.recurrence_anchor_day
        : null,
  });
}

export type TodoRecurrencePreview = {
  rule: RecurrenceRule;
  label: string;
  dates: string[];
};

/** Up to `limit` upcoming dates for the detail preview. Mirrors the backend
 *  `item_preview_dates` / shared engine semantics. */
export function todoRecurrencePreview(
  item: TodoItem | null,
  draft: TodoRecurrenceDraft,
  today: string,
  limit = 3,
): TodoRecurrencePreview | null {
  const rule = draftRecurrenceRule(item, draft);
  if (!rule) return null;
  const label = describeRecurrence(rule);
  const dates: string[] = [];
  if (rule.paused || limit <= 0) return { rule, label, dates };
  const scope =
    draft.recurrence_scope === "this" && item && isRecurringTodo(item)
      ? "this"
      : "future";
  const cursor =
    item?.recurrence_cursor_date && isValidDateKey(item.recurrence_cursor_date)
      ? item.recurrence_cursor_date
      : item?.due_date && isValidDateKey(item.due_date)
        ? item.due_date
        : null;
  const draftDue =
    draft.due_date && isValidDateKey(draft.due_date) ? draft.due_date : null;
  const index = Math.max(1, Math.trunc(item?.recurrence_index ?? 1));
  if (rule.basis === "completion") {
    dates.push(
      ...previewRecurrenceDates(
        rule,
        cursor ?? draftDue ?? today,
        draftDue,
        index,
        today,
        limit,
      ),
    );
    return { rule, label, dates };
  }
  const keepSeriesSchedule = Boolean(
    item &&
    isRecurringTodo(item) &&
    (scope === "this" || draftScheduleUnchanged(item, draft)),
  );
  if (keepSeriesSchedule && cursor) {
    if (draftDue) dates.push(draftDue);
    let previous = cursor;
    let currentIndex = index;
    while (dates.length < limit) {
      const next = nextRecurrenceDate(
        rule,
        cursor,
        previous,
        currentIndex,
        today,
      );
      if (!next) break;
      dates.push(next);
      previous = next;
      currentIndex += 1;
    }
    // A this-only due override can land after the next series date; keep the
    // preview chronological instead of listing the edited day first.
    dates.sort();
    return { rule, label, dates };
  }
  if (!draftDue) return { rule, label, dates };
  const anchor = draftDue ?? cursor;
  if (!anchor) return { rule, label, dates };
  dates.push(
    ...previewRecurrenceDates(rule, anchor, draftDue, index, today, limit),
  );
  return { rule, label, dates };
}

export const RECURRENCE_RULE_PATCH_KEYS: (keyof TodoPatch)[] = [
  "repeat_rule",
  "repeat_interval",
  "repeat_weekdays",
  "repeat_month_mode",
  "repeat_month_nth",
  "repeat_month_weekday",
  "repeat_basis",
  "repeat_catch_up",
  "repeat_until",
  "repeat_count",
  "repeat_paused",
];

/** Whether a patch changes any series-level rule field (not just content). */
export function patchTouchesRecurrenceRule(patch: TodoPatch): boolean {
  return RECURRENCE_RULE_PATCH_KEYS.some((key) => key in patch);
}

/** Snapshot of every series-level field, mirroring Rust `from_item`. */
export function todoRecurrenceTemplateFromItem(
  item: TodoItem,
): TodoRecurrenceTemplate {
  const mode = normalizeMonthMode(item.repeat_month_mode, item.repeat_rule);
  const basis = normalizeBasis(item.repeat_basis);
  const catchUp = normalizeCatchUp(item.repeat_catch_up);
  const isMonthly = item.repeat_rule === "monthly";
  return {
    title: item.title,
    notes: item.notes,
    due_time: item.due_time,
    duration_minutes: item.duration_minutes,
    reminder_lead_seconds: item.reminder_lead_seconds,
    priority: item.priority,
    tags: [...item.tags],
    manual_complete: item.manual_complete === true,
    repeat_rule: item.repeat_rule,
    repeat_interval: item.repeat_interval ?? 1,
    repeat_weekdays:
      item.repeat_rule === "weekly"
        ? normalizeWeekdays(item.repeat_weekdays)
        : [],
    recurrence_anchor_day:
      isMonthly && mode === "day" ? (item.recurrence_anchor_day ?? null) : null,
    repeat_month_mode: isMonthly && mode !== "day" ? mode : null,
    repeat_month_nth:
      isMonthly && mode === "nth_weekday"
        ? (item.repeat_month_nth ?? null)
        : null,
    repeat_month_weekday:
      isMonthly && mode === "nth_weekday"
        ? (item.repeat_month_weekday ?? null)
        : null,
    repeat_basis: basis === "due" ? null : basis,
    repeat_catch_up: catchUp === "keep_all" ? null : catchUp,
    repeat_until: item.repeat_until ?? null,
    repeat_count: item.repeat_count ?? null,
    repeat_paused: item.repeat_paused === true,
  };
}

/** Copy the series rule from the owning item while preserving template
 *  content (which may differ after a this-only edit), like Rust sync_rule. */
export function syncTodoRecurrenceTemplateRule(
  template: TodoRecurrenceTemplate,
  item: TodoItem,
): void {
  const from = todoRecurrenceTemplateFromItem(item);
  template.repeat_rule = from.repeat_rule;
  template.repeat_interval = from.repeat_interval;
  template.repeat_weekdays = from.repeat_weekdays;
  template.recurrence_anchor_day = from.recurrence_anchor_day;
  template.repeat_month_mode = from.repeat_month_mode;
  template.repeat_month_nth = from.repeat_month_nth;
  template.repeat_month_weekday = from.repeat_month_weekday;
  template.repeat_basis = from.repeat_basis;
  template.repeat_catch_up = from.repeat_catch_up;
  template.repeat_until = from.repeat_until;
  template.repeat_count = from.repeat_count;
  template.repeat_paused = from.repeat_paused;
}

/** Normalize derived v11 recurrence fields in place after validation. Used by
 *  the browser demo store so it mirrors Rust `clean_recurrence_fields`. */
export function cleanTodoRecurrenceItem(item: TodoItem): void {
  if (!item.repeat_rule) {
    item.repeat_interval = 1;
    item.repeat_weekdays = [];
    item.repeat_month_mode = null;
    item.repeat_month_nth = null;
    item.repeat_month_weekday = null;
    item.repeat_basis = null;
    item.repeat_catch_up = null;
    item.repeat_until = null;
    item.repeat_count = null;
    item.repeat_paused = false;
    item.recurrence_anchor_day = null;
    item.recurrence_series_id = null;
    item.recurrence_index = null;
    item.recurrence_cursor_date = null;
    item.recurrence_template = null;
    return;
  }
  item.repeat_rule = item.repeat_rule.trim();
  const interval = numberOrNull(item.repeat_interval);
  item.repeat_interval = Math.min(99, Math.max(1, interval ?? 1));
  item.repeat_weekdays =
    item.repeat_rule === "weekly"
      ? normalizeWeekdays(item.repeat_weekdays)
      : [];
  const mode = normalizeMonthMode(item.repeat_month_mode, item.repeat_rule);
  if (item.repeat_rule === "monthly") {
    item.repeat_month_mode = mode === "day" ? null : mode;
    if (mode === "day") {
      const stored = numberOrNull(item.recurrence_anchor_day);
      const derived =
        stored !== null && stored >= 1 && stored <= 31
          ? stored
          : item.due_date && isValidDateKey(item.due_date)
            ? Number(item.due_date.slice(8, 10))
            : null;
      item.recurrence_anchor_day = derived;
      item.repeat_month_nth = null;
      item.repeat_month_weekday = null;
    } else if (mode === "last_day") {
      item.recurrence_anchor_day = null;
      item.repeat_month_nth = null;
      item.repeat_month_weekday = null;
    } else {
      item.recurrence_anchor_day = null;
      const nth = numberOrNull(item.repeat_month_nth);
      const weekday = numberOrNull(item.repeat_month_weekday);
      item.repeat_month_nth = nth !== null && nth >= 1 && nth <= 5 ? nth : null;
      item.repeat_month_weekday =
        weekday !== null && weekday >= 1 && weekday <= 7 ? weekday : null;
    }
  } else {
    item.repeat_month_mode = null;
    item.repeat_month_nth = null;
    item.repeat_month_weekday = null;
    item.recurrence_anchor_day = null;
  }
  const basis = normalizeBasis(item.repeat_basis);
  item.repeat_basis = basis === "due" ? null : basis;
  const catchUp = normalizeCatchUp(item.repeat_catch_up);
  item.repeat_catch_up = catchUp === "keep_all" ? null : catchUp;
  const until = (item.repeat_until ?? "").trim();
  item.repeat_until = until || null;
  const count = numberOrNull(item.repeat_count);
  item.repeat_count = count ?? null;
  item.repeat_paused = item.repeat_paused === true;
  const seriesId = (item.recurrence_series_id ?? "").trim();
  item.recurrence_series_id = seriesId || item.id;
  const index = numberOrNull(item.recurrence_index);
  item.recurrence_index = index !== null && index >= 1 ? index : 1;
  const rawCursor = (item.recurrence_cursor_date ?? "").trim();
  item.recurrence_cursor_date =
    rawCursor && isValidDateKey(rawCursor)
      ? rawCursor
      : (item.due_date ?? null);
  const existing = item.recurrence_template;
  if (existing) {
    syncTodoRecurrenceTemplateRule(existing, item);
    item.recurrence_template = existing;
  } else {
    item.recurrence_template = todoRecurrenceTemplateFromItem(item);
  }
}
