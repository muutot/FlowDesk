import type { TodoItem } from "./types";
import { canJoinMyDay, reorderByTargetIndex, todayKeyOf } from "./todos";

export const TODO_MY_DAY_KEY = "flowdesk-todo-my-day";
export const MY_DAY_IDS_MAX = 500;
export const MY_DAY_FOCUS_MAX = 3;

/**
 * Per-day UI preferences only: the 重点 marks and the manual order of today's
 * planned rows. Membership itself lives on the todo item's `planned_date`, so
 * 加入今天/移出今天 are ordinary todo writes and past days keep their plans
 * without any local snapshot.
 */
export type MyDayState = {
  version: 3;
  day: string;
  focusIds: string[];
  /** Full ordered id list of today's planned rows (manual order). */
  order: string[];
};

export type MyDayReconcile = {
  state: MyDayState;
  changed: boolean;
  rolled: boolean;
  clockBack: boolean;
};

/**
 * Legacy localStorage shape (v1/v2) where My Today membership lived in
 * localStorage. Read once to write those choices onto the items as
 * `planned_date`; never written by this build.
 */
export type LegacyMyDayState = {
  version: 1 | 2;
  day: string;
  selectedIds: string[];
  focusIds: string[];
  leftoverIds: string[];
  leftoverFrom: string | null;
  history: Record<string, string[]>;
};

export const emptyMyDayState = (now: Date = new Date()): MyDayState => ({
  version: 3,
  day: todayKeyOf(now),
  focusIds: [],
  order: [],
});

const isDay = (value: unknown): value is string =>
  typeof value === "string" && /^\d{4}-\d{2}-\d{2}$/.test(value);

const isPlainObject = (value: unknown): value is Record<string, unknown> =>
  Boolean(value) && typeof value === "object" && !Array.isArray(value);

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
    if (!isPlainObject(value)) return null;
    if (value.version !== 3) return null;
    if (!isDay(value.day)) return null;
    if (!Array.isArray(value.focusIds) || !Array.isArray(value.order))
      return null;
    const order = readIds(value.order);
    const allowed = new Set(order);
    return {
      version: 3,
      day: value.day,
      focusIds: readIds(value.focusIds)
        .filter((id) => allowed.has(id))
        .slice(0, MY_DAY_FOCUS_MAX),
      order,
    };
  } catch {
    return null;
  }
}

/** Parse a v1/v2 state written by an older build, or null when absent or bad. */
export function parseLegacyMyDayState(
  raw: string | null,
): LegacyMyDayState | null {
  if (!raw) return null;
  try {
    const value: unknown = JSON.parse(raw);
    if (!isPlainObject(value)) return null;
    const state = value;
    if (state.version !== 1 && state.version !== 2) return null;
    if (!isDay(state.day)) return null;
    if (
      !Array.isArray(state.selectedIds) ||
      !Array.isArray(state.focusIds) ||
      !Array.isArray(state.leftoverIds)
    )
      return null;
    if (state.leftoverFrom !== null && !isDay(state.leftoverFrom)) return null;
    const selectedIds = readIds(state.selectedIds);
    const allowed = new Set(selectedIds);
    const leftoverIds = readIds(state.leftoverIds);
    const leftoverFrom = state.leftoverFrom as string | null;
    let history: Record<string, string[]> = {};
    if (state.version === 2) {
      if (!isPlainObject(state.history)) return null;
      for (const [day, ids] of Object.entries(state.history)) {
        if (!isDay(day) || !Array.isArray(ids)) continue;
        const cleaned = readIds(ids);
        if (cleaned.length > 0) history[day] = cleaned;
      }
    } else if (leftoverFrom && leftoverIds.length > 0) {
      // v1 had no per-day history: leftoverIds accumulate until dismissed and
      // leftoverFrom only names the latest rollover day.
      history = { [leftoverFrom]: [...leftoverIds] };
    }
    return {
      version: state.version,
      day: state.day,
      selectedIds,
      focusIds: readIds(state.focusIds)
        .filter((id) => allowed.has(id))
        .slice(0, MY_DAY_FOCUS_MAX),
      leftoverIds,
      leftoverFrom,
      history,
    };
  } catch {
    return null;
  }
}

export function formatMyDayState(state: MyDayState): string {
  return JSON.stringify({
    version: 3,
    day: state.day,
    focusIds: state.focusIds,
    order: state.order,
  });
}

const sameIds = (a: string[], b: string[]) =>
  a.length === b.length && a.every((id, i) => id === b[i]);

const sameState = (a: MyDayState, b: MyDayState) =>
  a.day === b.day &&
  sameIds(a.focusIds, b.focusIds) &&
  sameIds(a.order, b.order);

/** Non-archived rows planned for `day` (completed rows included). */
export function plannedTodayItems(
  plannedItems: TodoItem[],
  today: string,
): TodoItem[] {
  return plannedItems.filter(
    (item) => !item.archived && item.planned_date === today,
  );
}

/**
 * Resolve today's planned rows in the saved manual order. Rows the saved
 * order does not mention yet keep their backend order after the known ones.
 */
export function orderedMyDayItems(
  items: TodoItem[],
  order: readonly string[],
): TodoItem[] {
  if (order.length === 0) return items;
  const rank = new Map(order.map((id, index) => [id, index]));
  return [...items].sort(
    (a, b) =>
      (rank.get(a.id) ?? Number.MAX_SAFE_INTEGER) -
      (rank.get(b.id) ?? Number.MAX_SAFE_INTEGER),
  );
}

/**
 * Unfinished rows planned for an earlier day, newest planned day first. They
 * wait in 昨日待整理 until the user re-plans or clears them; nothing is rolled
 * into today automatically.
 */
export function myDayLeftovers(
  plannedItems: TodoItem[],
  today: string,
): { items: TodoItem[]; from: string | null } {
  const items = plannedItems
    .filter(
      (item) =>
        !item.archived &&
        canJoinMyDay(item) &&
        Boolean(item.planned_date) &&
        (item.planned_date as string) < today,
    )
    .sort((a, b) => (b.planned_date ?? "").localeCompare(a.planned_date ?? ""));
  const from = items.reduce<string | null>(
    (latest, item) =>
      item.planned_date && (!latest || item.planned_date > latest)
        ? item.planned_date
        : latest,
    null,
  );
  return { items, from };
}

export function reconcileMyDay(
  state: MyDayState,
  plannedToday: TodoItem[],
  now: Date = new Date(),
): MyDayReconcile {
  const today = todayKeyOf(now);
  const rolled = state.day < today;
  const clockBack = state.day > today;
  if (clockBack) {
    // The clock moved before the day these prefs belong to. Planned dates on
    // the items still hold that day's selection, so leave the prefs untouched
    // until the date is corrected instead of pruning them against today.
    return { state, changed: false, rolled: false, clockBack: true };
  }
  const ids = plannedToday.map((item) => item.id);
  const planned = new Set(ids);
  const active = new Set(
    plannedToday.filter((item) => canJoinMyDay(item)).map((item) => item.id),
  );
  const keptOrder = rolled
    ? []
    : state.order.filter((id) => planned.has(id)).slice(0, MY_DAY_IDS_MAX);
  // Append rows the saved order does not know yet (for example a row just
  // added to today) in backend order, so `order` always mirrors the list.
  const order = [
    ...keptOrder,
    ...ids.filter((id) => !keptOrder.includes(id)),
  ].slice(0, MY_DAY_IDS_MAX);
  const focusIds = rolled
    ? []
    : state.focusIds.filter((id) => active.has(id)).slice(0, MY_DAY_FOCUS_MAX);
  const next: MyDayState = {
    version: 3,
    day: rolled ? today : state.day,
    focusIds,
    order,
  };
  return {
    state: next,
    changed: !sameState(state, next),
    rolled,
    clockBack: false,
  };
}

/**
 * First paint has `plannedItems = []` while listPlannedTodos is still in
 * flight. Reconciling against that placeholder would prune the saved order and
 * focus marks, so only reconcile once the first planned-row load succeeded.
 */
export function reconcileLoadedMyDay(
  state: MyDayState,
  plannedToday: TodoItem[],
  loaded: boolean,
  now: Date = new Date(),
): MyDayReconcile {
  if (!loaded) {
    return { state, changed: false, rolled: false, clockBack: false };
  }
  return reconcileMyDay(state, plannedToday, now);
}

/**
 * Map legacy localStorage choices onto planned dates: past-day snapshots
 * first, then carry-over rows, then the live selection (later entries win when
 * an id appears more than once).
 */
export function legacyMyDayPlan(legacy: LegacyMyDayState): Map<string, string> {
  const plan = new Map<string, string>();
  for (const day of Object.keys(legacy.history).sort()) {
    if (!isDay(day)) continue;
    for (const id of legacy.history[day]) plan.set(id, day);
  }
  const leftoverDay = legacy.leftoverFrom ?? legacy.day;
  if (isDay(leftoverDay)) {
    for (const id of legacy.leftoverIds) plan.set(id, leftoverDay);
  }
  for (const id of legacy.selectedIds) plan.set(id, legacy.day);
  return plan;
}

/**
 * Write a legacy localStorage selection onto the items as `planned_date`.
 * Unknown ids are skipped, archived rows are left alone, and any write failure
 * returns false so the legacy state stays in place for a later retry.
 */
export async function migrateLegacyMyDay(
  legacy: LegacyMyDayState,
  todos: {
    listExisting: (ids: string[]) => Promise<TodoItem[]>;
    plan: (id: string, day: string) => Promise<unknown>;
  },
): Promise<boolean> {
  const plan = legacyMyDayPlan(legacy);
  if (plan.size === 0) return true;
  try {
    const existing = new Set(
      (await todos.listExisting([...plan.keys()]))
        .filter((item) => !item.archived)
        .map((item) => item.id),
    );
    for (const [id, day] of plan) {
      if (!existing.has(id)) continue;
      await todos.plan(id, day);
    }
    return true;
  } catch {
    return false;
  }
}

/**
 * Whether a planned-row load succeeded strictly after the migration stored
 * its working data. Keeping reconcile gated until this is true avoids pruning
 * the legacy order/focus against a stale planned list; a failed follow-up
 * reload simply waits for the next successful planned load.
 */
export function legacyMigrationReloaded(
  migratedAtTick: number | null,
  plannedLoadTick: number,
): boolean {
  return migratedAtTick !== null && plannedLoadTick > migratedAtTick;
}

/** v3 prefs carried over from a legacy state: its day, focus and order. */
export function legacyToMyDayState(legacy: LegacyMyDayState): MyDayState {
  const order = readIds([...legacy.selectedIds, ...legacy.leftoverIds]);
  const allowed = new Set(legacy.selectedIds);
  return {
    version: 3,
    day: legacy.day,
    focusIds: readIds(legacy.focusIds)
      .filter((id) => allowed.has(id))
      .slice(0, MY_DAY_FOCUS_MAX),
    order,
  };
}

/**
 * Whether a todo belongs in the list tab's 今天 smart view: it is due today or
 * planned for today, whatever its due date or nesting level.
 */
export function matchesTodaySmartView(
  item: TodoItem,
  today: string,
  myDayIds: ReadonlySet<string>,
): boolean {
  return item.due_date === today || myDayIds.has(item.id);
}

/**
 * Place explicitly planned items ahead of a day's regular due/created bucket
 * in manual order, skipping duplicates. Shared by today's live My Today
 * overlay and the planned-day overlay kept on past calendar days.
 */
export function mergePlannedIntoDay(
  dayItems: TodoItem[],
  plannedItems: TodoItem[],
): TodoItem[] {
  if (plannedItems.length === 0) return dayItems;
  const planned = new Set(plannedItems.map((item) => item.id));
  return [...plannedItems, ...dayItems.filter((item) => !planned.has(item.id))];
}

/**
 * Place today's planned rows on today's calendar cell ahead of the day's
 * regular bucket, in manual order. Sub-items are included because planning a
 * row for today is an explicit choice; items already bucketed there are not
 * repeated.
 */
export function mergeMyDayIntoDay(
  day: string,
  today: string,
  dayItems: TodoItem[],
  myDayItems: TodoItem[],
): TodoItem[] {
  if (day !== today || myDayItems.length === 0) return dayItems;
  return mergePlannedIntoDay(dayItems, myDayItems);
}

/**
 * Dragging a planned item out of today's calendar cell also clears its
 * planned date, so the chip moves instead of staying pinned to today as well.
 */
export function shouldUnplanOnDrop(
  sourceDay: string,
  targetDay: string,
  today: string,
  planned: boolean,
): boolean {
  return planned && sourceDay === today && targetDay !== today;
}

/** What dropping a calendar chip does. Top-level active items own the date
 *  buckets; sub-items only appear through planned-day overlays, and completed
 *  rows are read-only history, so dragging either to another day would lose
 *  its placement. Drops on the same cell and unknown ids are ignored. */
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
  if (!item || item.parent_id || item.done) return null;
  if (sourceDay === targetDay) return null;
  return {
    item,
    day: targetDay,
    unplan: shouldUnplanOnDrop(sourceDay, targetDay, today, planned),
  };
}

/** Apply a drop: only clear the planned date after the reschedule actually
 *  succeeded, so a failed write keeps the previous plan. */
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

/** Remaining estimate for today's plan: completed rows no longer count. */
export function myDayEstimatedMinutes(selectedItems: TodoItem[]): number {
  return selectedItems.reduce((total, item) => {
    if (item.done) return total;
    const minutes = item.duration_minutes;
    return typeof minutes === "number" &&
      Number.isFinite(minutes) &&
      minutes > 0
      ? total + minutes
      : total;
  }, 0);
}

export function toggleMyDayFocus(state: MyDayState, id: string): MyDayState {
  if (!state.order.includes(id)) return state;
  const focused = state.focusIds.includes(id);
  return {
    ...state,
    focusIds: focused
      ? state.focusIds.filter((item) => item !== id)
      : [...state.focusIds, id].slice(-MY_DAY_FOCUS_MAX),
  };
}

export function reorderMyDaySelection(
  state: MyDayState,
  targetIndex: number,
  id: string,
): MyDayState {
  const next = reorderByTargetIndex(state.order, id, targetIndex);
  return next === state.order ? state : { ...state, order: next };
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
