import type { TodoItem, TodoPatch } from "../types";
import { leadDraftFor, leadToSeconds, type LeadUnit } from "../leadTime";
import {
  isRecurringTodo,
  normalizeBasis,
  normalizeCatchUp,
  normalizeMonthMode,
  normalizeWeekdays,
  patchTouchesRecurrenceRule,
} from "./recurrence";
import { parseTags } from "./validation";

export {
  LEAD_UNIT_SECONDS,
  leadUnitFor,
  leadDraftFor,
  leadToSeconds,
  validateLeadDraft,
} from "../leadTime";
export type { LeadUnit } from "../leadTime";

/** Local form state of the todo detail editor (strings as typed). */
export type TodoDetailDraft = {
  title: string;
  /** Parent id, or an empty string for a top-level todo. */
  parent_id: string;
  notes: string;
  due_date: string;
  due_time: string;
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
  duration_minutes: string;
  lead: string;
  lead_unit: LeadUnit;
  priority: number;
  tags: string;
  manual_complete: boolean;
};

/** Initialize the detail form from one stored row, normalizing legacy rows
 *  (no interval/weekdays/basis yet) to the same defaults the backend uses. */
export function draftFromTodo(item: TodoItem): TodoDetailDraft {
  const leadDraft = leadDraftFor(item.reminder_lead_seconds);
  return {
    title: item.title,
    parent_id: item.parent_id ?? "",
    notes: item.notes,
    due_date: item.due_date ?? "",
    due_time: item.due_time ?? "",
    repeat_rule: item.repeat_rule ?? "",
    repeat_interval: item.repeat_interval?.toString() ?? "1",
    repeat_weekdays: normalizeWeekdays(item.repeat_weekdays),
    repeat_month_mode: normalizeMonthMode(
      item.repeat_month_mode,
      item.repeat_rule,
    ),
    repeat_month_nth: item.repeat_month_nth?.toString() ?? "",
    repeat_month_weekday: item.repeat_month_weekday?.toString() ?? "",
    repeat_basis: normalizeBasis(item.repeat_basis),
    repeat_catch_up: normalizeCatchUp(item.repeat_catch_up),
    repeat_until: item.repeat_until ?? "",
    repeat_count: item.repeat_count?.toString() ?? "",
    repeat_paused: item.repeat_paused === true,
    recurrence_scope: "future",
    duration_minutes: item.duration_minutes?.toString() ?? "",
    lead: leadDraft.lead,
    lead_unit: leadDraft.lead_unit,
    priority: item.priority,
    tags: item.tags.join(", "),
    manual_complete: item.manual_complete === true,
  };
}

/**
 * Sparse patch for one edited todo: only fields whose draft value differs from
 * the stored item are included, so an untouched field (and its done_at /
 * created_at semantics on the Rust side) is never rewritten.
 */
export function buildTodoPatch(
  item: TodoItem,
  draft: TodoDetailDraft,
): TodoPatch {
  const next: TodoPatch = {};
  if (draft.title !== item.title) next.title = draft.title;
  const parent = draft.parent_id || null;
  if (parent !== item.parent_id) next.parent_id = parent;
  if (draft.notes !== item.notes) next.notes = draft.notes;
  const due = draft.due_date || null;
  if (due !== item.due_date) next.due_date = due;
  const time = due ? draft.due_time || null : null;
  if (time !== item.due_time) next.due_time = time;
  const repeat = draft.repeat_rule || null;
  if (repeat !== item.repeat_rule) next.repeat_rule = repeat;
  if (repeat !== null) {
    const rawInterval = draft.repeat_interval.trim();
    const interval =
      rawInterval === "" || !/^-?\d+$/.test(rawInterval)
        ? NaN
        : Number(rawInterval);
    const currentInterval = item.repeat_interval ?? 1;
    if (Number.isNaN(interval) || interval !== currentInterval) {
      next.repeat_interval = interval;
    }
    const weekdays =
      repeat === "weekly" ? normalizeWeekdays(draft.repeat_weekdays) : [];
    const currentWeekdays = normalizeWeekdays(item.repeat_weekdays);
    if (weekdays.join(",") !== currentWeekdays.join(",")) {
      next.repeat_weekdays = weekdays;
    }
    const isMonthly = repeat === "monthly";
    const mode = normalizeMonthMode(draft.repeat_month_mode, repeat);
    const desiredMode = mode === "day" ? null : mode;
    const currentMode = normalizeMonthMode(
      item.repeat_month_mode,
      item.repeat_rule,
    );
    const currentDesiredMode = currentMode === "day" ? null : currentMode;
    if (desiredMode !== currentDesiredMode) {
      next.repeat_month_mode = desiredMode;
    }
    const parseDraftInt = (raw: string): number | null => {
      const trimmed = raw.trim();
      if (!trimmed) return null;
      return /^-?\d+$/.test(trimmed) ? Number(trimmed) : NaN;
    };
    const desiredNth =
      isMonthly && mode === "nth_weekday"
        ? parseDraftInt(draft.repeat_month_nth)
        : null;
    const currentNth =
      currentMode === "nth_weekday" ? (item.repeat_month_nth ?? null) : null;
    if (
      (Number.isNaN(desiredNth) || desiredNth !== currentNth) &&
      !(desiredNth === null && currentNth === null)
    ) {
      next.repeat_month_nth = desiredNth;
    }
    const desiredWeekday =
      isMonthly && mode === "nth_weekday"
        ? parseDraftInt(draft.repeat_month_weekday)
        : null;
    const currentWeekday =
      currentMode === "nth_weekday"
        ? (item.repeat_month_weekday ?? null)
        : null;
    if (
      (Number.isNaN(desiredWeekday) || desiredWeekday !== currentWeekday) &&
      !(desiredWeekday === null && currentWeekday === null)
    ) {
      next.repeat_month_weekday = desiredWeekday;
    }
    const basis = normalizeBasis(draft.repeat_basis);
    if (basis !== normalizeBasis(item.repeat_basis)) {
      next.repeat_basis = basis === "due" ? null : basis;
    }
    const catchUp = normalizeCatchUp(draft.repeat_catch_up);
    if (catchUp !== normalizeCatchUp(item.repeat_catch_up)) {
      next.repeat_catch_up = catchUp === "keep_all" ? null : catchUp;
    }
    const until = draft.repeat_until.trim() || null;
    if (until !== (item.repeat_until ?? null)) {
      next.repeat_until = until;
    }
    const rawCount = draft.repeat_count.trim();
    const count =
      rawCount === "" || !/^-?\d+$/.test(rawCount)
        ? rawCount === ""
          ? null
          : NaN
        : Number(rawCount);
    const currentCount = item.repeat_count ?? null;
    if (
      Number.isNaN(count) ||
      (!(count === null && currentCount === null) && count !== currentCount)
    ) {
      next.repeat_count = count;
    }
    if (draft.repeat_paused !== (item.repeat_paused === true)) {
      next.repeat_paused = draft.repeat_paused;
    }
  }
  const durationText = draft.duration_minutes.trim();
  const duration = durationText ? Number(durationText) : null;
  if (duration !== item.duration_minutes) next.duration_minutes = duration;
  const lead = leadToSeconds(draft.lead, draft.lead_unit);
  if (lead !== item.reminder_lead_seconds) next.reminder_lead_seconds = lead;
  if (draft.priority !== item.priority) next.priority = draft.priority;
  const tags = parseTags(draft.tags);
  if (tags.join("\u0000") !== item.tags.join("\u0000")) next.tags = tags;
  if (draft.manual_complete !== (item.manual_complete === true)) {
    next.manual_complete = draft.manual_complete;
  }
  if (
    draft.recurrence_scope === "this" &&
    isRecurringTodo(item) &&
    Object.keys(next).length > 0
  ) {
    next.recurrence_scope = "this";
  }
  return next;
}

/** True when a draft change alters a rule field under a this-only edit; the
 *  editor rejects it and asks for "this and future" instead. */
export function draftTouchesRecurrenceRule(
  item: TodoItem,
  draft: TodoDetailDraft,
): boolean {
  return (
    draft.recurrence_scope === "this" &&
    isRecurringTodo(item) &&
    patchTouchesRecurrenceRule(buildTodoPatch(item, draft))
  );
}
