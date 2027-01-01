import type { TodoInput } from "./types";
import {
  normalizeDueDraft,
  validateDueDate,
  validateDueTime,
  validatePlannedDate,
  validateTodoNotes,
  validateTodoTitle,
} from "./todos";

export type QuickCaptureDraft = {
  title: string;
  notes: string;
  plannedDate: string;
  dueDate: string;
  dueTime: string;
  priority: number;
  expanded: boolean;
};

export type QuickCaptureField =
  "title" | "notes" | "plannedDate" | "dueDate" | "dueTime";
export type QuickCaptureErrors = Partial<Record<QuickCaptureField, string>>;

export function createQuickCaptureDraft(): QuickCaptureDraft {
  return {
    title: "",
    notes: "",
    plannedDate: "",
    dueDate: "",
    dueTime: "",
    priority: 0,
    expanded: false,
  };
}

/** Same code-point count the todo validator uses (not UTF-16 length). */
export function quickCaptureCharCount(value: string): number {
  return [...value].length;
}

/** Validate the visible fields; hidden optional fields never block literal
 * title-only saving. */
export function validateQuickCaptureDraft(
  draft: QuickCaptureDraft,
): QuickCaptureErrors {
  const errors: QuickCaptureErrors = {};
  const title = validateTodoTitle(draft.title);
  if (title) errors.title = title;
  if (!draft.expanded) return errors;
  const notes = validateTodoNotes(draft.notes);
  if (notes) errors.notes = notes;
  const planned = validatePlannedDate(draft.plannedDate.trim());
  if (planned) errors.plannedDate = planned;
  const dueDateText = draft.dueDate.trim();
  const dueDate = validateDueDate(dueDateText);
  if (dueDate) errors.dueDate = dueDate;
  const dueTimeText = draft.dueTime.trim();
  if (!dueDateText && dueTimeText) {
    errors.dueTime = "填写截止时间前请先选择截止日期";
  } else {
    const dueTime = validateDueTime(dueTimeText);
    if (dueTime) errors.dueTime = dueTime;
  }
  return errors;
}

/** Build the create payload. Collapsed quick capture saves the trimmed title
 * literally (natural-language words are never parsed); expanded mode adds the
 * optional fields the user filled in. Returns null when validation fails. */
export function buildQuickCaptureInput(
  draft: QuickCaptureDraft,
): TodoInput | null {
  if (Object.keys(validateQuickCaptureDraft(draft)).length > 0) return null;
  const title = draft.title.trim();
  if (!draft.expanded) return { title };
  const input: TodoInput = { title };
  const notes = draft.notes.trim();
  if (notes) input.notes = notes;
  const planned = draft.plannedDate.trim();
  if (planned) input.planned_date = planned;
  const due = normalizeDueDraft(draft.dueDate.trim(), draft.dueTime.trim());
  if (due.date) {
    input.due_date = due.date;
    if (due.time) input.due_time = due.time;
  }
  if (draft.priority > 0) input.priority = draft.priority;
  return input;
}
