import type { TodoItem, TodoPatch } from "../types";
import { parseTags } from "./validation";

/** Lead-time units for the detail editor; stored value is always seconds. */
export type LeadUnit = "second" | "minute" | "hour" | "day";
export const LEAD_UNIT_SECONDS: Record<LeadUnit, number> = {
  second: 1,
  minute: 60,
  hour: 3600,
  day: 86400,
};
/** Pick the largest whole unit so 7200 -> "2 小时", 90 -> "90 秒". */
export function leadUnitFor(seconds: number): {
  value: string;
  unit: LeadUnit;
} {
  if (seconds > 0 && seconds % 86400 === 0)
    return { value: String(seconds / 86400), unit: "day" };
  if (seconds > 0 && seconds % 3600 === 0)
    return { value: String(seconds / 3600), unit: "hour" };
  if (seconds > 0 && seconds % 60 === 0)
    return { value: String(seconds / 60), unit: "minute" };
  return { value: String(seconds), unit: "second" };
}
/** Three-state editor draft: null/undefined = follow global, 0 = at due time. */
export function leadDraftFor(seconds: number | null | undefined): {
  lead: string;
  lead_unit: LeadUnit;
} {
  if (seconds === null || seconds === undefined)
    return { lead: "", lead_unit: leadUnitFor(0).unit };
  const { value, unit } = leadUnitFor(seconds);
  return { lead: value, lead_unit: unit };
}
/** Convert an editor value+unit to the stored second count. */
export function leadToSeconds(value: string, unit: LeadUnit): number | null {
  if (!value) return null;
  const n = Number(value);
  if (!Number.isFinite(n)) return null;
  return Math.round(n * LEAD_UNIT_SECONDS[unit]);
}

/** Local form state of the todo detail editor (strings as typed). */
export type TodoDetailDraft = {
  title: string;
  /** Parent id, or an empty string for a top-level todo. */
  parent_id: string;
  notes: string;
  due_date: string;
  due_time: string;
  repeat_rule: string;
  duration_minutes: string;
  lead: string;
  lead_unit: LeadUnit;
  priority: number;
  tags: string;
  manual_complete: boolean;
};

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
  const duration = draft.duration_minutes
    ? Number(draft.duration_minutes)
    : null;
  if (duration !== item.duration_minutes) next.duration_minutes = duration;
  const lead = leadToSeconds(draft.lead, draft.lead_unit);
  if (lead !== item.reminder_lead_seconds) next.reminder_lead_seconds = lead;
  if (draft.priority !== item.priority) next.priority = draft.priority;
  const tags = parseTags(draft.tags);
  if (tags.join("\u0000") !== item.tags.join("\u0000")) next.tags = tags;
  if (draft.manual_complete !== (item.manual_complete === true)) {
    next.manual_complete = draft.manual_complete;
  }
  return next;
}
