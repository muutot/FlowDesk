import type { TodoItem } from "./types";
import { canJoinMyDay, reorderByTargetIndex, todayKeyOf } from "./todos";

export const TODO_MY_DAY_KEY = "flowdesk-todo-my-day";
export const MY_DAY_IDS_MAX = 500;
export const MY_DAY_FOCUS_MAX = 3;

export type MyDayState = {
  version: 1;
  day: string;
  selectedIds: string[];
  focusIds: string[];
  leftoverIds: string[];
  leftoverFrom: string | null;
};

export type MyDayReconcile = {
  state: MyDayState;
  changed: boolean;
  rolled: boolean;
  clockBack: boolean;
};

const emptyState = (day: string): MyDayState => ({
  version: 1,
  day,
  selectedIds: [],
  focusIds: [],
  leftoverIds: [],
  leftoverFrom: null,
});

export const emptyMyDayState = (now: Date = new Date()): MyDayState =>
  emptyState(todayKeyOf(now));

const isDay = (value: unknown): value is string =>
  typeof value === "string" && /^\d{4}-\d{2}-\d{2}$/.test(value);

const readIds = (value: unknown): string[] =>
  Array.isArray(value)
    ? [
        ...new Set(
          value
            .filter((id): id is string => typeof id === "string")
            .map((id) => id.trim())
            .filter(Boolean),
        ),
      ].slice(0, MY_DAY_IDS_MAX)
    : [];

export function parseMyDayState(raw: string | null): MyDayState | null {
  if (!raw) return null;
  try {
    const value: unknown = JSON.parse(raw);
    if (!value || typeof value !== "object" || Array.isArray(value))
      return null;
    const state = value as Record<string, unknown>;
    if (state.version !== 1 || !isDay(state.day)) return null;
    if (
      !Array.isArray(state.selectedIds) ||
      !Array.isArray(state.focusIds) ||
      !Array.isArray(state.leftoverIds)
    )
      return null;
    if (state.leftoverFrom !== null && !isDay(state.leftoverFrom)) return null;
    const selectedIds = readIds(state.selectedIds);
    const allowed = new Set(selectedIds);
    return {
      version: 1,
      day: state.day,
      selectedIds,
      focusIds: readIds(state.focusIds)
        .filter((id) => allowed.has(id))
        .slice(0, MY_DAY_FOCUS_MAX),
      leftoverIds: readIds(state.leftoverIds),
      leftoverFrom: state.leftoverFrom as string | null,
    };
  } catch {
    return null;
  }
}

export function formatMyDayState(state: MyDayState): string {
  return JSON.stringify({
    version: 1,
    day: state.day,
    selectedIds: state.selectedIds,
    focusIds: state.focusIds,
    leftoverIds: state.leftoverIds,
    leftoverFrom: state.leftoverFrom,
  });
}

const sameIds = (a: string[], b: string[]) =>
  a.length === b.length && a.every((id, i) => id === b[i]);

const sameState = (a: MyDayState, b: MyDayState) =>
  a.day === b.day &&
  a.leftoverFrom === b.leftoverFrom &&
  sameIds(a.selectedIds, b.selectedIds) &&
  sameIds(a.focusIds, b.focusIds) &&
  sameIds(a.leftoverIds, b.leftoverIds);

export function reconcileMyDay(
  state: MyDayState,
  items: TodoItem[],
  now: Date = new Date(),
): MyDayReconcile {
  const byId = new Map(items.map((item) => [item.id, item]));
  const eligible = (id: string) => {
    const item = byId.get(id);
    return Boolean(item && canJoinMyDay(item));
  };
  const today = todayKeyOf(now);
  const rolled = state.day < today;
  const clockBack = state.day > today;
  const savedSelected = state.selectedIds.filter(eligible);
  const savedLeftovers = state.leftoverIds.filter(eligible);
  const keepSelected = rolled ? [] : savedSelected;
  const keepFocus = rolled
    ? []
    : state.focusIds
        .filter((id) => keepSelected.includes(id))
        .slice(0, MY_DAY_FOCUS_MAX);
  const leftover = [
    ...(rolled ? savedSelected : []),
    ...(rolled
      ? savedLeftovers
      : savedLeftovers.filter((id) => !keepSelected.includes(id))),
  ].filter((id) => !keepSelected.includes(id));
  const next: MyDayState = {
    version: 1,
    day: rolled ? today : state.day,
    selectedIds: keepSelected,
    focusIds: keepFocus,
    leftoverIds: [...new Set(leftover)].slice(0, MY_DAY_IDS_MAX),
    leftoverFrom: rolled ? state.day : state.leftoverFrom,
  };
  return {
    state: next,
    changed: !sameState(state, next),
    rolled,
    clockBack,
  };
}

/**
 * First paint has `items = []` while listTodos is still in flight. Reconciling
 * against that placeholder would treat every saved id as deleted and wipe My
 * Day (including the demo fixtures). Only reconcile once the first todo load
 * actually succeeded; before that, keep the hydrated state untouched.
 */
export function reconcileLoadedMyDay(
  state: MyDayState,
  items: TodoItem[],
  loaded: boolean,
  now: Date = new Date(),
): MyDayReconcile {
  if (!loaded) {
    return { state, changed: false, rolled: false, clockBack: false };
  }
  return reconcileMyDay(state, items, now);
}

/**
 * Resolve saved My Today ids to the current unfinished todos in the saved
 * order. Missing, completed and blank items are skipped so a stale local
 * selection can never render a ghost row.
 */
export function myDaySelectedItems(
  items: TodoItem[],
  ids: string[],
): TodoItem[] {
  const byId = new Map(
    items.filter(canJoinMyDay).map((item) => [item.id, item]),
  );
  return ids.flatMap((id) => {
    const item = byId.get(id);
    return item ? [item] : [];
  });
}

/**
 * Whether a todo belongs in the list tab's 今天 smart view: it is due today or
 * the user explicitly added it to My Today, whatever its due date or nesting
 * level. My Today ids are already reconciled to unfinished items.
 */
export function matchesTodaySmartView(
  item: TodoItem,
  today: string,
  myDayIds: ReadonlySet<string>,
): boolean {
  return item.due_date === today || myDayIds.has(item.id);
}

/**
 * Place My Today selections on today's calendar cell ahead of the day's
 * regular bucket, in manual order. Sub-items are included because joining
 * My Today is an explicit choice; items already bucketed there are not
 * repeated.
 */
export function mergeMyDayIntoDay(
  day: string,
  today: string,
  dayItems: TodoItem[],
  myDayItems: TodoItem[],
): TodoItem[] {
  if (day !== today || myDayItems.length === 0) return dayItems;
  const planned = new Set(myDayItems.map((item) => item.id));
  return [...myDayItems, ...dayItems.filter((item) => !planned.has(item.id))];
}

/**
 * Dragging a planned item out of today's calendar cell also removes it from
 * My Today, so the chip moves instead of staying pinned to today as well.
 */
export function shouldUnplanOnDrop(
  sourceDay: string,
  targetDay: string,
  today: string,
  planned: boolean,
): boolean {
  return planned && sourceDay === today && targetDay !== today;
}

/** What dropping a calendar chip does. Top-level items own the date buckets;
 *  sub-items only appear through today's My Today overlay, so dragging one to
 *  another day would make its only calendar placement vanish. Drops on the
 *  same cell and unknown ids are ignored. */
export type CalendarDropDecision = {
  item: TodoItem;
  day: string;
  unplan: boolean;
};

export function resolveCalendarDrop(
  item: TodoItem | undefined,
  sourceDay: string,
  targetDay: string,
  today: string,
  planned: boolean,
): CalendarDropDecision | null {
  if (!item || item.parent_id) return null;
  if (sourceDay === targetDay) return null;
  return {
    item,
    day: targetDay,
    unplan: shouldUnplanOnDrop(sourceDay, targetDay, today, planned),
  };
}

/** Apply a drop: only remove the item from My Today after the reschedule
 *  actually succeeded, so a failed write keeps the previous selection. */
export async function performCalendarDrop(
  decision: CalendarDropDecision | null,
  handlers: {
    onMove: (
      item: TodoItem,
      day: string,
    ) => void | boolean | Promise<void | boolean>;
    onRemoveFromMyDay?: (id: string) => void;
  },
): Promise<void> {
  if (!decision) return;
  let moved: void | boolean;
  try {
    moved = await handlers.onMove(decision.item, decision.day);
  } catch {
    return;
  }
  if (moved === false) return;
  if (decision.unplan) handlers.onRemoveFromMyDay?.(decision.item.id);
}

export function myDayEstimatedMinutes(selectedItems: TodoItem[]): number {
  return selectedItems.reduce((total, item) => {
    const minutes = item.duration_minutes;
    return typeof minutes === "number" &&
      Number.isFinite(minutes) &&
      minutes > 0
      ? total + minutes
      : total;
  }, 0);
}

export function toggleMyDaySelection(
  state: MyDayState,
  id: string,
): MyDayState {
  const selected = state.selectedIds.includes(id);
  return {
    ...state,
    selectedIds: selected
      ? state.selectedIds.filter((item) => item !== id)
      : [...state.selectedIds, id].slice(0, MY_DAY_IDS_MAX),
    focusIds: selected
      ? state.focusIds.filter((item) => item !== id)
      : state.focusIds,
  };
}

/** Idempotent removal used by calendar drops, so a stale callback cannot
 *  re-add an item the user already removed. */
export function removeMyDaySelection(
  state: MyDayState,
  id: string,
): MyDayState {
  return state.selectedIds.includes(id)
    ? toggleMyDaySelection(state, id)
    : state;
}

export function toggleMyDayFocus(state: MyDayState, id: string): MyDayState {
  if (!state.selectedIds.includes(id)) return state;
  const focused = state.focusIds.includes(id);
  return {
    ...state,
    focusIds: focused
      ? state.focusIds.filter((item) => item !== id)
      : [...state.focusIds, id].slice(-MY_DAY_FOCUS_MAX),
  };
}

export function promoteMyDayLeftover(
  state: MyDayState,
  id: string,
): MyDayState {
  if (!state.leftoverIds.includes(id) || state.selectedIds.includes(id))
    return state;
  return {
    ...state,
    selectedIds: [...state.selectedIds, id].slice(0, MY_DAY_IDS_MAX),
    leftoverIds: state.leftoverIds.filter((item) => item !== id),
    leftoverFrom: state.leftoverIds.length === 1 ? null : state.leftoverFrom,
  };
}

export function dismissMyDayLeftover(
  state: MyDayState,
  id: string,
): MyDayState {
  if (!state.leftoverIds.includes(id)) return state;
  return {
    ...state,
    leftoverIds: state.leftoverIds.filter((item) => item !== id),
    leftoverFrom: state.leftoverIds.length === 1 ? null : state.leftoverFrom,
  };
}

export function reorderMyDaySelection(
  state: MyDayState,
  targetIndex: number,
  id: string,
): MyDayState {
  const next = reorderByTargetIndex(state.selectedIds, id, targetIndex);
  return next === state.selectedIds ? state : { ...state, selectedIds: next };
}

/** Target index for an ArrowUp/ArrowDown reorder; null at the edges or for
 *  other keys so the caller can announce a boundary no-op. */
export function reorderTargetForKey(
  index: number,
  key: string,
  total: number,
): number | null {
  if (key !== "ArrowUp" && key !== "ArrowDown") return null;
  const target = index + (key === "ArrowUp" ? -1 : 1);
  return target < 0 || target >= total ? null : target;
}

/** True when two id lists match in length and order (drag baseline check). */
export function sameIdOrder(
  a: readonly string[],
  b: readonly string[],
): boolean {
  return a.length === b.length && a.every((id, index) => id === b[index]);
}
