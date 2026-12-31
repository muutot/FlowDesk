import type { TodoItem, TodoPatch } from "../types";
import { leadToSeconds, type LeadUnit } from "../leadTime";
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
  return next;
}
