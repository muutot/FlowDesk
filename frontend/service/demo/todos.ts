import type {
  TodoDoneResult,
  TodoInput,
  TodoItem,
  TodoPatch,
  TodoSummary,
} from "../../types";
import {
  cleanTodoRecurrenceItem,
  reparentTodoError,
  todoStats,
  validateTodoDuration,
  validateTodoNotes,
  validateTodoProgress,
  validateTodoRecurrenceOptions,
  validateTodoRepeat,
  validateTodoTitle,
} from "../../todos";
import {
  cleanDemoDue,
  cleanDemoPlanned,
  cleanDemoRepeat,
  cleanDemoTags,
  demoActiveOrder,
  demoDescendantIds,
  demoFixtures,
  demoItem,
  localStamp,
} from "./todoFixtures";
import {
  applyDemoRecurrenceUpdate,
  demoRecurrenceScope,
  demoRulePatchPresent,
  generateDemoNextOccurrence,
} from "./todoRecurrence";

export function demoListTodos(): TodoItem[] {
  return demoActiveOrder(
    demoFixtures().filter((item) => !item.done && !item.archived),
  );
}

export function demoListCompletedTodos(): TodoItem[] {
  return demoFixtures().filter((item) => item.done && !item.archived);
}

export function demoListArchivedTodos(): TodoItem[] {
  return demoFixtures().filter((item) => item.archived);
}

export function demoListPlannedTodos(): TodoItem[] {
  return demoActiveOrder(
    demoFixtures().filter((item) => !item.archived && item.planned_date),
  );
}

export function demoListAllTodos(): TodoItem[] {
  return [...demoFixtures()];
}

function demoTodoSummary(items: TodoItem[]): TodoSummary {
  const stats = todoStats(items);
  let completed = 0;
  let archived = 0;
  let topLevel = 0;
  const children: TodoSummary["children"] = {};
  for (const item of items) {
    if (item.archived) {
      archived += 1;
    } else {
      if (!item.parent_id) topLevel += 1;
      if (item.done) completed += 1;
    }
    if (!item.parent_id) continue;
    const stat = (children[item.parent_id] ??= { total: 0, done: 0 });
    stat.total += 1;
    if (item.done) stat.done += 1;
  }
  return {
    active: stats.active,
    completed,
    archived,
    done_today: stats.doneToday,
    top_level: topLevel,
    children,
  };
}

export function demoGetTodoSummary(): TodoSummary {
  return demoTodoSummary(demoFixtures());
}

function demoSubtrees(ids: string[]): TodoItem[] {
  const items = demoFixtures();
  const wanted = new Set<string>();
  for (const id of ids) {
    const item = items.find((entry) => entry.id === id);
    if (!item) continue;
    wanted.add(item.id);
    let parentId = item.parent_id;
    const seen = new Set<string>();
    while (parentId && !seen.has(parentId)) {
      seen.add(parentId);
      const parent = items.find((entry) => entry.id === parentId);
      if (!parent) break;
      wanted.add(parent.id);
      parentId = parent.parent_id;
    }
  }
  let grew = true;
  while (grew) {
    grew = false;
    for (const item of items) {
      if (
        item.parent_id &&
        wanted.has(item.parent_id) &&
        !wanted.has(item.id)
      ) {
        wanted.add(item.id);
        grew = true;
      }
    }
  }
  return items.filter((item) => wanted.has(item.id));
}

export function demoGetTodoSubtrees(ids: string[]): TodoItem[] {
  return demoSubtrees(ids);
}

export function demoCreateTodo(input: TodoInput): TodoItem {
  const title = input.title.trim();
  const titleError = validateTodoTitle(title);
  if (titleError) throw new Error(titleError);
  const notes = (input.notes ?? "").trim();
  const notesError = validateTodoNotes(notes);
  if (notesError) throw new Error(notesError);
  const due = cleanDemoDue(input.due_date, input.due_time);
  const parentId = input.parent_id?.trim() || null;
  const repeatRule = cleanDemoRepeat(
    input.repeat_rule,
    due.due_date,
    parentId !== null,
  );
  const recurrenceError = validateTodoRecurrenceOptions(
    { ...input, repeat_rule: repeatRule },
    due.due_date,
  );
  if (recurrenceError) throw new Error(recurrenceError);
  const tags = cleanDemoTags(input.tags ?? []);
  const store = demoFixtures();
  // Several in-memory creates can land in the same millisecond; keep their
  // ids unique so cascades and deletes only touch their own subtree.
  const idBase = "demo-" + Date.now();
  let id = idBase;
  let suffix = 0;
  while (store.some((entry) => entry.id === id)) {
    suffix += 1;
    id = `${idBase}-${suffix}`;
  }
  const item = demoItem(id, title, {
    notes,
    due_date: due.due_date,
    due_time: due.due_time,
    planned_date: cleanDemoPlanned(input.planned_date),
    repeat_rule: repeatRule,
    repeat_interval: input.repeat_interval ?? 1,
    repeat_weekdays: input.repeat_weekdays ?? [],
    repeat_month_mode: input.repeat_month_mode ?? null,
    repeat_month_nth: input.repeat_month_nth ?? null,
    repeat_month_weekday: input.repeat_month_weekday ?? null,
    repeat_basis: input.repeat_basis ?? null,
    repeat_catch_up: input.repeat_catch_up ?? null,
    repeat_until: input.repeat_until ?? null,
    repeat_count: input.repeat_count ?? null,
    repeat_paused: input.repeat_paused ?? false,
    duration_minutes: input.duration_minutes ?? null,
    reminder_lead_seconds: input.reminder_lead_seconds ?? null,
    priority: input.priority ?? 0,
    tags,
    parent_id: parentId,
    // New items require manual completion by default, matching the Rust store.
    manual_complete: input.manual_complete ?? true,
  });
  cleanTodoRecurrenceItem(item);
  if (item.parent_id) {
    // New sub-items go to the top of their sibling group, mirroring the
    // Rust store: existing siblings shift down one slot.
    for (let index = 0; index < store.length; index++) {
      const sibling = store[index];
      if (sibling.parent_id === item.parent_id) {
        store[index] = {
          ...sibling,
          sort_order: (sibling.sort_order ?? 0) + 1,
        };
      }
    }
    item.sort_order = 0;
  }
  store.push(item);
  return item;
}

export function demoUpdateTodo(id: string, patch: TodoPatch): TodoItem {
  const store = demoFixtures();
  const item = store.find((i) => i.id === id);
  if (!item) throw new Error("待办不存在");
  const scope = demoRecurrenceScope(patch.recurrence_scope);
  if (scope === "this" && demoRulePatchPresent(patch)) {
    throw new Error("仅本次编辑不能修改重复规则，请选择本次及以后");
  }
  const current: TodoItem = {
    ...item,
    tags: [...item.tags],
    repeat_weekdays: [...(item.repeat_weekdays ?? [])],
    recurrence_template: item.recurrence_template
      ? {
          ...item.recurrence_template,
          tags: [...item.recurrence_template.tags],
          repeat_weekdays: [...item.recurrence_template.repeat_weekdays],
        }
      : null,
  };
  const parentPatch = patch.parent_id;
  const nextParent =
    typeof parentPatch === "string" && parentPatch.trim()
      ? parentPatch.trim()
      : parentPatch === undefined
        ? current.parent_id
        : null;
  const title = patch.title === undefined ? current.title : patch.title.trim();
  if (patch.title !== undefined) {
    const error = validateTodoTitle(title);
    if (error) throw new Error(error);
  }
  const notes = patch.notes === undefined ? current.notes : patch.notes.trim();
  if (patch.notes !== undefined) {
    const error = validateTodoNotes(notes);
    if (error) throw new Error(error);
  }
  const tags =
    patch.tags === undefined ? current.tags : cleanDemoTags(patch.tags);
  const due = cleanDemoDue(
    patch.due_date,
    patch.due_time,
    current.due_date,
    current.due_time,
  );
  const nextRepeat =
    patch.repeat_rule === undefined
      ? current.repeat_rule
      : cleanDemoRepeat(patch.repeat_rule, due.due_date, nextParent !== null);
  const repeatError = validateTodoRepeat(
    nextRepeat,
    due.due_date,
    nextParent !== null,
  );
  if (repeatError) throw new Error(repeatError);
  if (nextParent !== current.parent_id) {
    const bad = reparentTodoError(store, id, nextParent, nextRepeat);
    if (bad) throw new Error(bad);
  }
  const updated: TodoItem = {
    ...current,
    tags: [...current.tags],
    repeat_weekdays: [...(current.repeat_weekdays ?? [])],
    recurrence_template: current.recurrence_template
      ? {
          ...current.recurrence_template,
          tags: [...current.recurrence_template.tags],
          repeat_weekdays: [...current.recurrence_template.repeat_weekdays],
        }
      : null,
  };
  updated.title = title;
  updated.notes = notes;
  updated.tags = tags;
  updated.due_date = due.due_date;
  updated.due_time = due.due_time;
  if (patch.priority !== undefined) updated.priority = patch.priority;
  if (patch.duration_minutes !== undefined) {
    if (patch.duration_minutes !== null) {
      const error = validateTodoDuration(String(patch.duration_minutes));
      if (error) throw new Error(error);
    }
    updated.duration_minutes = patch.duration_minutes;
  }
  if (patch.reminder_lead_seconds !== undefined)
    updated.reminder_lead_seconds = patch.reminder_lead_seconds;
  if (patch.manual_complete !== undefined)
    updated.manual_complete = patch.manual_complete;
  if (patch.planned_date !== undefined)
    updated.planned_date = cleanDemoPlanned(patch.planned_date);

  const removed = applyDemoRecurrenceUpdate({
    items: store,
    current,
    updated,
    patch,
    dueDate: due.due_date,
    isChild: nextParent !== null,
    scope,
  });

  if (nextParent !== current.parent_id) {
    if (nextParent) {
      // Same rule as the Rust store and createTodo: the moved row takes slot
      // 0 and existing siblings shift down one slot.
      for (let index = 0; index < store.length; index++) {
        const sibling = store[index];
        if (sibling.parent_id === nextParent) {
          store[index] = {
            ...sibling,
            sort_order: (sibling.sort_order ?? 0) + 1,
          };
        }
      }
      updated.parent_id = nextParent;
      updated.sort_order = 0;
    } else {
      updated.parent_id = null;
      updated.sort_order = null;
    }
  }
  const position = store.indexOf(item);
  if (position >= 0) store[position] = updated;
  if (removed.size > 0) {
    const next = store.filter((entry) => !removed.has(entry.id));
    store.splice(0, store.length, ...next);
  }
  return updated;
}

export function demoSetTodoDone(id: string, done: boolean): TodoDoneResult {
  const items = demoFixtures();
  const item = items.find((i) => i.id === id);
  if (!item) throw new Error("待办不存在");
  // Mirror the backend cascade: the whole subtree follows the toggle, then
  // ancestors complete/reopen so parent and children never disagree. A parent
  // with manual_complete set is never completed by its children; it has to be
  // toggled itself (reopening any child still reopens it).
  const now = new Date();
  const stamp = localStamp(now);
  const apply = (target: TodoItem, value: boolean): boolean => {
    if (target.done === value) return false;
    target.done = value;
    target.done_at = value ? stamp : null;
    if (!value) target.archived = false;
    // Mirror apply_done in src/todo.rs: a finished root leaves the manual
    // top-level order so reopening it falls back to the view order.
    if (value && !target.parent_id) target.sort_order = null;
    return true;
  };
  const rootWasDone = new Map<string, boolean>();
  for (const entry of items) {
    if (!entry.parent_id) rootWasDone.set(entry.id, entry.done);
  }
  const cascaded: TodoItem[] = [];
  apply(item, done);
  for (const childId of demoDescendantIds(items, id)) {
    const child = items.find((i) => i.id === childId);
    if (!child) continue;
    if (apply(child, done)) cascaded.push({ ...child });
  }
  const seen = new Set([id]);
  let parentId = item.parent_id;
  while (parentId && !seen.has(parentId)) {
    seen.add(parentId);
    const parent = items.find((i) => i.id === parentId);
    if (!parent) break;
    if (done) {
      if (parent.manual_complete) break;
      const allDone = items
        .filter((child) => child.parent_id === parentId)
        .every((child) => child.done);
      if (!allDone || parent.done) break;
      apply(parent, true);
      cascaded.push({ ...parent });
    } else {
      if (!parent.done) break;
      apply(parent, false);
      cascaded.push({ ...parent });
    }
    parentId = parent.parent_id;
  }
  if (done) {
    const completedRoots = items.filter(
      (entry) =>
        !entry.parent_id && entry.done && rootWasDone.get(entry.id) === false,
    );
    for (const root of completedRoots) {
      generateDemoNextOccurrence(items, root, now);
    }
  }
  return { item, cascaded };
}

export function demoArchiveCompletedTodos(): number {
  const items = demoFixtures();
  let count = 0;
  for (const item of items) {
    if (item.done && !item.archived) {
      item.archived = true;
      count += 1;
    }
  }
  return count;
}

export function demoSetTodoArchived(id: string, archived: boolean): TodoItem {
  const items = demoFixtures();
  const item = items.find((entry) => entry.id === id);
  if (!item) throw new Error("待办不存在");
  if (archived && !item.done) throw new Error("只有已完成的待办才能归档");
  item.archived = archived;
  return item;
}

export function demoDeleteTodo(id: string): number {
  const items = demoFixtures();
  const ids = new Set([id, ...demoDescendantIds(items, id)]);
  const before = items.length;
  const next = items.filter((item) => !ids.has(item.id));
  items.splice(0, items.length, ...next);
  return before - next.length;
}

/** Browser demo clears completed, unarchived rows from the in-memory fixture. */
export function demoClearDoneTodos(): number {
  const items = demoFixtures();
  const before = items.length;
  const next = items.filter((item) => !(item.done && !item.archived));
  items.splice(0, items.length, ...next);
  return before - next.length;
}

/** Browser demo clears archived rows from the in-memory fixture. */
export function demoClearArchivedTodos(): number {
  const items = demoFixtures();
  const before = items.length;
  const next = items.filter((item) => !item.archived);
  items.splice(0, items.length, ...next);
  return before - next.length;
}

export function demoReorderTodoChildren(
  parentId: string,
  orderedIds: string[],
): TodoItem[] {
  const items = demoFixtures();
  if (!items.some((item) => item.id === parentId))
    throw new Error("父待办不存在");
  const siblings = items.filter((item) => item.parent_id === parentId);
  const siblingIds = new Set(siblings.map((item) => item.id));
  if (
    new Set(orderedIds).size !== orderedIds.length ||
    orderedIds.length !== siblings.length ||
    orderedIds.some((id) => !siblingIds.has(id))
  ) {
    throw new Error("子项顺序必须包含该父项下的全部子项，且不重复");
  }
  const position = new Map(orderedIds.map((id, index) => [id, index]));
  for (const item of siblings) item.sort_order = position.get(item.id) ?? null;
  return siblings.sort((a, b) => (a.sort_order ?? 0) - (b.sort_order ?? 0));
}

export function demoReorderTopLevelTodos(orderedIds: string[]): TodoItem[] {
  const items = demoFixtures();
  const roots = items.filter(
    (item) => !item.parent_id && !item.done && !item.archived,
  );
  const rootIds = new Set(roots.map((item) => item.id));
  if (
    new Set(orderedIds).size !== orderedIds.length ||
    orderedIds.length !== roots.length ||
    orderedIds.some((id) => !rootIds.has(id))
  ) {
    throw new Error("顶层顺序必须包含全部未完成顶层待办，且不重复");
  }
  const position = new Map(orderedIds.map((id, index) => [id, index]));
  for (const item of roots) item.sort_order = position.get(item.id) ?? null;
  return roots.sort((a, b) => (a.sort_order ?? 0) - (b.sort_order ?? 0));
}

export function demoAddTodoProgress(id: string, text: string): TodoItem {
  const item = demoFixtures().find((i) => i.id === id);
  if (!item) throw new Error("待办不存在");
  const trimmed = text.trim();
  const error = validateTodoProgress(trimmed);
  if (error) throw new Error(error);
  item.progress.push({ at: localStamp(), text: trimmed });
  return item;
}

export function demoUpdateTodoProgress(
  id: string,
  index: number,
  text: string,
): TodoItem {
  const item = demoFixtures().find((i) => i.id === id);
  if (!item?.progress[index]) throw new Error("进展不存在");
  const trimmed = text.trim();
  const error = validateTodoProgress(trimmed);
  if (error) throw new Error(error);
  item.progress[index] = { ...item.progress[index], text: trimmed };
  return item;
}

export function demoDeleteTodoProgress(id: string, index: number): TodoItem {
  const item = demoFixtures().find((i) => i.id === id);
  if (!item?.progress[index]) throw new Error("进展不存在");
  item.progress.splice(index, 1);
  return item;
}
