import type {
  TodoDoneResult,
  TodoInput,
  TodoItem,
  TodoPatch,
  TodoSummary,
} from "../../types";
import {
  reparentTodoError,
  todoStats,
  validateTodoDuration,
  validateTodoNotes,
  validateTodoProgress,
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
  nextDemoOccurrenceDate,
} from "./todoFixtures";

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
    recurrence_anchor_day:
      repeatRule === "monthly" && due.due_date
        ? Number(due.due_date.slice(8, 10))
        : null,
    duration_minutes: input.duration_minutes ?? null,
    reminder_lead_seconds: input.reminder_lead_seconds ?? null,
    priority: input.priority ?? 0,
    tags,
    parent_id: parentId,
    // New items require manual completion by default, matching the Rust store.
    manual_complete: input.manual_complete ?? true,
  });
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
  const parentPatch = patch.parent_id;
  const nextParent =
    typeof parentPatch === "string" && parentPatch.trim()
      ? parentPatch.trim()
      : parentPatch === undefined
        ? item.parent_id
        : null;
  const title = patch.title === undefined ? item.title : patch.title.trim();
  if (patch.title !== undefined) {
    const error = validateTodoTitle(title);
    if (error) throw new Error(error);
  }
  const notes = patch.notes === undefined ? item.notes : patch.notes.trim();
  if (patch.notes !== undefined) {
    const error = validateTodoNotes(notes);
    if (error) throw new Error(error);
  }
  const tags = patch.tags === undefined ? item.tags : cleanDemoTags(patch.tags);
  const due = cleanDemoDue(
    patch.due_date,
    patch.due_time,
    item.due_date,
    item.due_time,
  );
  const nextRepeat =
    patch.repeat_rule === undefined
      ? item.repeat_rule
      : cleanDemoRepeat(patch.repeat_rule, due.due_date, nextParent !== null);
  const repeatError = validateTodoRepeat(
    nextRepeat,
    due.due_date,
    nextParent !== null,
  );
  if (repeatError) throw new Error(repeatError);
  if (nextParent !== item.parent_id) {
    const bad = reparentTodoError(store, id, nextParent, nextRepeat);
    if (bad) throw new Error(bad);
  }
  const scheduleChanged =
    due.due_date !== item.due_date || nextRepeat !== item.repeat_rule;
  if (nextParent !== item.parent_id) {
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
      item.parent_id = nextParent;
      item.sort_order = 0;
    } else {
      item.parent_id = null;
      item.sort_order = null;
    }
  }
  item.title = title;
  item.notes = notes;
  item.tags = tags;
  item.due_date = due.due_date;
  item.due_time = due.due_time;
  item.repeat_rule = nextRepeat;
  if (
    scheduleChanged ||
    item.recurrence_anchor_day == null ||
    nextRepeat !== "monthly"
  )
    item.recurrence_anchor_day =
      nextRepeat === "monthly" && due.due_date
        ? Number(due.due_date.slice(8, 10))
        : null;
  if (patch.priority !== undefined) item.priority = patch.priority;
  if (patch.duration_minutes !== undefined) {
    if (patch.duration_minutes !== null) {
      const error = validateTodoDuration(String(patch.duration_minutes));
      if (error) throw new Error(error);
    }
    item.duration_minutes = patch.duration_minutes;
  }
  if (patch.reminder_lead_seconds !== undefined)
    item.reminder_lead_seconds = patch.reminder_lead_seconds;
  if (patch.manual_complete !== undefined)
    item.manual_complete = patch.manual_complete;
  if (patch.planned_date !== undefined)
    item.planned_date = cleanDemoPlanned(patch.planned_date);
  return item;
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
      if (!root.repeat_rule || !root.due_date) continue;
      const anchorDay =
        root.repeat_rule === "monthly"
          ? (root.recurrence_anchor_day ?? Number(root.due_date.slice(8, 10)))
          : null;
      const nextDate = nextDemoOccurrenceDate(
        root.due_date,
        root.repeat_rule,
        anchorDay,
      );
      if (!nextDate) continue;
      const idBase = "demo-" + now.getTime();
      let nextId = idBase;
      let suffix = 0;
      while (items.some((entry) => entry.id === nextId)) {
        suffix += 1;
        nextId = `${idBase}-${suffix}`;
      }
      items.push({
        ...root,
        id: nextId,
        done: false,
        archived: false,
        done_at: null,
        created_at: localStamp(now),
        due_date: nextDate,
        // The finished occurrence keeps its planned day; the next cycle
        // starts unplanned like the Rust store.
        planned_date: null,
        recurrence_anchor_day: anchorDay,
        progress: [],
        tags: [...root.tags],
      });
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
