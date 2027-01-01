import type { TodoItem, TodoPatch, TodoRecurrenceTemplate } from "../../types";
import { dateKey, isValidDateKey } from "../../lib";
import { localStamp } from "./todoFixtures";
import { nextRecurrenceDate } from "../../recurrence";
import {
  cleanTodoRecurrenceItem,
  normalizeBasis,
  normalizeCatchUp,
  normalizeMonthMode,
  normalizeWeekdays,
  todoRecurrenceRuleFromItem,
  todoRecurrenceTemplateFromItem,
  validateTodoRecurrenceOptions,
  validateTodoRepeat,
} from "../../todos";

export type DemoRecurrenceScope = "this" | "future";

export function demoRecurrenceScope(
  raw: string | null | undefined,
): DemoRecurrenceScope {
  const value = (raw ?? "").trim();
  if (!value || value === "future") return "future";
  if (value === "this") return "this";
  throw new Error("编辑范围只能是仅本次或本次及以后");
}

function cleanDemoRepeatRule(
  raw: string | null | undefined,
  dueDate: string | null,
  isChild: boolean,
): string | null {
  const trimmed = (raw ?? "").trim();
  const rule = trimmed || null;
  const error = validateTodoRepeat(rule, dueDate, isChild);
  if (error) throw new Error(error);
  return rule;
}

export function demoRulePatchPresent(patch: TodoPatch): boolean {
  return (
    patch.repeat_rule !== undefined ||
    patch.repeat_interval !== undefined ||
    patch.repeat_weekdays !== undefined ||
    patch.repeat_month_mode !== undefined ||
    patch.repeat_month_nth !== undefined ||
    patch.repeat_month_weekday !== undefined ||
    patch.repeat_basis !== undefined ||
    patch.repeat_catch_up !== undefined ||
    patch.repeat_until !== undefined ||
    patch.repeat_count !== undefined ||
    patch.repeat_paused !== undefined
  );
}

function cloneTemplate(
  template: TodoRecurrenceTemplate,
): TodoRecurrenceTemplate {
  return {
    ...template,
    tags: [...template.tags],
    repeat_weekdays: [...template.repeat_weekdays],
  };
}

/** Apply recurrence fields from a sparse patch, mirroring Rust `crud::update`
 *  including series idempotency metadata and "this / this and future" scope. */
export function applyDemoRecurrenceUpdate({
  items,
  current,
  updated,
  patch,
  dueDate,
  isChild,
  scope,
}: {
  items: TodoItem[];
  current: TodoItem;
  updated: TodoItem;
  patch: TodoPatch;
  dueDate: string | null;
  isChild: boolean;
  scope: DemoRecurrenceScope;
}): Set<string> {
  if (scope === "this" && demoRulePatchPresent(patch)) {
    throw new Error("仅本次编辑不能修改重复规则，请选择本次及以后");
  }
  const nextRepeat =
    patch.repeat_rule === undefined
      ? current.repeat_rule
      : cleanDemoRepeatRule(patch.repeat_rule, dueDate, isChild);
  const repeatError = validateTodoRepeat(nextRepeat, dueDate, isChild);
  if (repeatError) throw new Error(repeatError);

  const nextInterval = patch.repeat_interval ?? current.repeat_interval ?? 1;
  const nextWeekdays = normalizeWeekdays(
    patch.repeat_weekdays ?? current.repeat_weekdays,
  );
  const nextMonthMode =
    patch.repeat_month_mode !== undefined
      ? patch.repeat_month_mode
      : current.repeat_month_mode;
  const nextMonthNth =
    patch.repeat_month_nth !== undefined
      ? patch.repeat_month_nth
      : current.repeat_month_nth;
  const nextMonthWeekday =
    patch.repeat_month_weekday !== undefined
      ? patch.repeat_month_weekday
      : current.repeat_month_weekday;
  const nextBasis =
    patch.repeat_basis !== undefined
      ? patch.repeat_basis
      : current.repeat_basis;
  const nextCatchUp =
    patch.repeat_catch_up !== undefined
      ? patch.repeat_catch_up
      : current.repeat_catch_up;
  const nextUntil =
    patch.repeat_until !== undefined
      ? patch.repeat_until
      : current.repeat_until;
  const nextCount =
    patch.repeat_count !== undefined
      ? patch.repeat_count
      : current.repeat_count;
  const nextPaused =
    patch.repeat_paused !== undefined
      ? patch.repeat_paused
      : current.repeat_paused === true;

  if (nextRepeat) {
    const error = validateTodoRecurrenceOptions(
      {
        repeat_rule: nextRepeat,
        repeat_interval: nextInterval,
        repeat_weekdays: nextWeekdays,
        repeat_month_mode: nextMonthMode,
        repeat_month_nth: nextMonthNth,
        repeat_month_weekday: nextMonthWeekday,
        repeat_basis: nextBasis,
        repeat_catch_up: nextCatchUp,
        repeat_until: nextUntil,
        repeat_count: nextCount,
      },
      dueDate,
    );
    if (error) throw new Error(error);
  }

  updated.repeat_rule = nextRepeat;
  updated.repeat_interval = nextInterval;
  updated.repeat_weekdays = nextWeekdays;
  updated.repeat_month_mode = nextMonthMode ?? null;
  updated.repeat_month_nth = nextMonthNth ?? null;
  updated.repeat_month_weekday = nextMonthWeekday ?? null;
  updated.repeat_basis = nextBasis ?? null;
  updated.repeat_catch_up = nextCatchUp ?? null;
  updated.repeat_until = nextUntil ?? null;
  updated.repeat_count = nextCount ?? null;
  updated.repeat_paused = nextPaused;

  if (scope === "this") {
    updated.recurrence_anchor_day = current.recurrence_anchor_day ?? null;
    updated.recurrence_series_id = current.recurrence_series_id ?? null;
    updated.recurrence_index = current.recurrence_index ?? null;
    updated.recurrence_cursor_date = current.recurrence_cursor_date ?? null;
    updated.recurrence_template = current.recurrence_template
      ? cloneTemplate(current.recurrence_template)
      : null;
    cleanTodoRecurrenceItem(updated);
    return new Set();
  }

  const currentInterval = current.repeat_interval ?? 1;
  const sameWeekdays =
    nextWeekdays.join(",") ===
    normalizeWeekdays(current.repeat_weekdays).join(",");
  const nextMode = normalizeMonthMode(nextMonthMode, nextRepeat);
  const currentMode = normalizeMonthMode(
    current.repeat_month_mode,
    current.repeat_rule,
  );
  const scheduleChanged =
    dueDate !== current.due_date ||
    nextRepeat !== current.repeat_rule ||
    nextInterval !== currentInterval ||
    !sameWeekdays ||
    (nextRepeat === "monthly" &&
      (nextMode !== currentMode ||
        (nextMode === "nth_weekday" &&
          (nextMonthNth !== (current.repeat_month_nth ?? null) ||
            nextMonthWeekday !== (current.repeat_month_weekday ?? null))))) ||
    normalizeBasis(nextBasis) !== normalizeBasis(current.repeat_basis) ||
    normalizeCatchUp(nextCatchUp) !== normalizeCatchUp(current.repeat_catch_up);

  if (nextRepeat) {
    if (scheduleChanged || nextRepeat !== current.repeat_rule) {
      updated.recurrence_cursor_date = dueDate;
    }
    if (nextRepeat === "monthly" && nextMode === "day") {
      if (
        scheduleChanged ||
        updated.recurrence_anchor_day == null ||
        nextRepeat !== current.repeat_rule
      ) {
        updated.recurrence_anchor_day =
          dueDate && isValidDateKey(dueDate)
            ? Number(dueDate.slice(8, 10))
            : null;
      }
    } else {
      updated.recurrence_anchor_day = null;
    }
    updated.recurrence_series_id = current.recurrence_series_id ?? null;
    updated.recurrence_index = current.recurrence_index ?? null;
    updated.recurrence_template = null;
    cleanTodoRecurrenceItem(updated);
  } else {
    cleanTodoRecurrenceItem(updated);
  }

  const removed = new Set<string>();
  const seriesId =
    current.recurrence_series_id ?? (current.repeat_rule ? current.id : null);
  if (!seriesId) return removed;
  const previousIndex = Math.max(1, current.recurrence_index ?? 1);
  const siblings = items
    .filter(
      (entry) =>
        entry.id !== current.id &&
        entry.recurrence_series_id === seriesId &&
        Math.max(1, entry.recurrence_index ?? 1) > previousIndex &&
        !entry.done &&
        !entry.archived,
    )
    .sort(
      (a, b) =>
        Math.max(1, a.recurrence_index ?? 1) -
        Math.max(1, b.recurrence_index ?? 1),
    );
  if (nextRepeat === null) {
    for (const sibling of siblings) {
      sibling.repeat_rule = null;
      cleanTodoRecurrenceItem(sibling);
    }
    return removed;
  }
  const rule = todoRecurrenceRuleFromItem(updated);
  const rescheduleDue = scheduleChanged && rule?.basis === "due";
  let cursorDate =
    updated.recurrence_cursor_date &&
    isValidDateKey(updated.recurrence_cursor_date)
      ? updated.recurrence_cursor_date
      : null;
  let prevIndex = previousIndex;
  const today = dateKey(new Date());
  const template =
    updated.recurrence_template ?? todoRecurrenceTemplateFromItem(updated);
  for (const sibling of siblings) {
    const siblingSeq = Math.max(1, sibling.recurrence_index ?? 1);
    sibling.title = template.title;
    sibling.notes = template.notes;
    sibling.due_time = template.due_time;
    sibling.duration_minutes = template.duration_minutes;
    sibling.reminder_lead_seconds = template.reminder_lead_seconds;
    sibling.priority = template.priority;
    sibling.tags = [...template.tags];
    sibling.manual_complete = template.manual_complete;
    sibling.repeat_rule = updated.repeat_rule;
    sibling.recurrence_anchor_day = updated.recurrence_anchor_day ?? null;
    sibling.repeat_interval = updated.repeat_interval ?? 1;
    sibling.repeat_weekdays = [...(updated.repeat_weekdays ?? [])];
    sibling.repeat_month_mode = updated.repeat_month_mode ?? null;
    sibling.repeat_month_nth = updated.repeat_month_nth ?? null;
    sibling.repeat_month_weekday = updated.repeat_month_weekday ?? null;
    sibling.repeat_basis = updated.repeat_basis ?? null;
    sibling.repeat_catch_up = updated.repeat_catch_up ?? null;
    sibling.repeat_until = updated.repeat_until ?? null;
    sibling.repeat_count = updated.repeat_count ?? null;
    sibling.repeat_paused = updated.repeat_paused === true;
    sibling.recurrence_template = cloneTemplate(template);
    if (rescheduleDue && rule && cursorDate) {
      let currentDate = cursorDate;
      while (prevIndex < siblingSeq) {
        const nextDate = nextRecurrenceDate(
          rule,
          currentDate,
          currentDate,
          prevIndex,
          today,
        );
        if (!nextDate) break;
        currentDate = nextDate;
        prevIndex += 1;
      }
      cursorDate = currentDate;
      if (prevIndex >= siblingSeq) {
        sibling.due_date = currentDate;
        sibling.recurrence_cursor_date = currentDate;
      }
    }
    if (updated.repeat_count != null && siblingSeq > updated.repeat_count) {
      removed.add(sibling.id);
    } else if (
      updated.repeat_until &&
      sibling.due_date &&
      sibling.due_date > updated.repeat_until
    ) {
      removed.add(sibling.id);
    }
  }
  return removed;
}

/** Generate the single next occurrence for a completed repeating root.
 *  Idempotent per `(series_id, next_index)` and capped at one occurrence per
 *  completion, mirroring Rust `completion.rs`. Returns the new item or null. */
export function generateDemoNextOccurrence(
  items: TodoItem[],
  root: TodoItem,
  now: Date,
): TodoItem | null {
  if (!root.repeat_rule || !root.due_date) return null;
  root.recurrence_series_id = root.recurrence_series_id ?? root.id;
  const index = Math.max(1, Math.trunc(root.recurrence_index ?? 1));
  root.recurrence_index = index;
  root.recurrence_cursor_date =
    root.recurrence_cursor_date && isValidDateKey(root.recurrence_cursor_date)
      ? root.recurrence_cursor_date
      : root.due_date;
  if (
    root.repeat_rule === "monthly" &&
    normalizeMonthMode(root.repeat_month_mode, root.repeat_rule) === "day" &&
    root.recurrence_anchor_day == null
  ) {
    root.recurrence_anchor_day = Number(root.due_date.slice(8, 10));
  }
  if (!root.recurrence_template) {
    root.recurrence_template = todoRecurrenceTemplateFromItem(root);
  }
  const rule = todoRecurrenceRuleFromItem(root);
  if (!rule) return null;
  const seriesId = root.recurrence_series_id;
  const nextIndex = index + 1;
  if (
    items.some(
      (entry) =>
        entry.recurrence_series_id === seriesId &&
        entry.recurrence_index === nextIndex,
    )
  ) {
    return null;
  }
  const cursor = root.recurrence_cursor_date;
  const today = dateKey(now);
  const nextDate = nextRecurrenceDate(rule, cursor, cursor, index, today);
  if (!nextDate) return null;
  const template = root.recurrence_template;
  const idBase = "demo-" + now.getTime();
  let nextId = idBase;
  let suffix = 0;
  while (items.some((entry) => entry.id === nextId)) {
    suffix += 1;
    nextId = `${idBase}-${suffix}`;
  }
  const next: TodoItem = {
    id: nextId,
    title: template.title,
    notes: template.notes,
    done: false,
    archived: false,
    created_at: localStamp(now),
    done_at: null,
    due_date: nextDate,
    due_time: template.due_time,
    planned_date: null,
    repeat_rule: template.repeat_rule,
    repeat_interval: template.repeat_interval,
    repeat_weekdays: [...template.repeat_weekdays],
    repeat_month_mode: template.repeat_month_mode,
    repeat_month_nth: template.repeat_month_nth,
    repeat_month_weekday: template.repeat_month_weekday,
    repeat_basis: template.repeat_basis,
    repeat_catch_up: template.repeat_catch_up,
    repeat_until: template.repeat_until,
    repeat_count: template.repeat_count,
    repeat_paused: template.repeat_paused,
    recurrence_anchor_day: template.recurrence_anchor_day,
    recurrence_series_id: seriesId,
    recurrence_index: nextIndex,
    recurrence_cursor_date: nextDate,
    recurrence_template: cloneTemplate(template),
    duration_minutes: template.duration_minutes,
    reminder_lead_seconds: template.reminder_lead_seconds,
    priority: template.priority,
    tags: [...template.tags],
    parent_id: null,
    sort_order: null,
    manual_complete: template.manual_complete,
    progress: [],
  };
  items.push(next);
  return next;
}
