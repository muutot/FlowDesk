import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import * as service from "./service";
import type { TodoItem } from "./types";
import {
  TODO_MY_DAY_KEY,
  emptyMyDayState,
  formatMyDayState,
  legacyMigrationReloaded,
  legacyToMyDayState,
  migrateLegacyMyDay,
  myDayLeftovers,
  orderedMyDayItems,
  parseLegacyMyDayState,
  parseMyDayState,
  plannedTodayItems,
  reconcileLoadedMyDay,
  type LegacyMyDayState,
  type MyDayState,
} from "./myDay";
import { todayKeyOf } from "./todos";

function readStoredMyDay(): string | null {
  try {
    return localStorage.getItem(TODO_MY_DAY_KEY);
  } catch {
    return null;
  }
}

export function useTodoMyDay({
  plannedItems,
  plannedLoaded,
  plannedLoadTick = 0,
  reload,
}: {
  plannedItems: TodoItem[];
  plannedLoaded: boolean;
  /** Increments whenever listPlannedTodos succeeds, including explicit reloads. */
  plannedLoadTick?: number;
  reload?: () => Promise<boolean>;
}) {
  const [myDay, setMyDay] = useState<MyDayState>(() => {
    if (service.todosDemo) return service.demoMyDayState();
    return parseMyDayState(readStoredMyDay()) ?? emptyMyDayState();
  });
  const myDayRef = useRef(myDay);
  const storeMyDay = useCallback(
    (update: MyDayState | ((prev: MyDayState) => MyDayState)) => {
      const next =
        typeof update === "function" ? update(myDayRef.current) : update;
      myDayRef.current = next;
      setMyDay(next);
      if (service.todosDemo) return;
      try {
        localStorage.setItem(TODO_MY_DAY_KEY, formatMyDayState(next));
      } catch {
        // View preferences are optional; storage denial must not block the list.
      }
    },
    [],
  );
  // Older builds kept My Today membership in localStorage (v1/v2). Carry that
  // choice over once by writing planned_date onto the items, then store the v3
  // prefs. Until the migration settles, treat the planned list as not loaded
  // so reconcile does not prune the legacy order/focus against an empty list.
  const [legacy] = useState<LegacyMyDayState | null>(() =>
    service.todosDemo ? null : parseLegacyMyDayState(readStoredMyDay()),
  );
  const [legacyPending, setLegacyPending] = useState(Boolean(legacy));
  const [legacyMigrated, setLegacyMigrated] = useState(false);
  // The planned list is only fresh after a successful listPlannedTodos call
  // made after migration wrote planned_date onto the rows. Reloads and later
  // user-triggered reloads bump plannedLoadTick; retrying the migration also
  // waits for that tick so a failed write is not retried in a hot loop.
  const legacyReloadTickRef = useRef<number | null>(null);
  useEffect(() => {
    if (
      service.todosDemo ||
      !plannedLoaded ||
      !legacyPending ||
      !legacy ||
      legacyMigrated
    )
      return;
    let cancelled = false;
    void migrateLegacyMyDay(legacy, {
      listExisting: (ids) => service.getTodoSubtrees(ids),
      plan: (id, day) => service.updateTodo(id, { planned_date: day }),
    }).then((ok) => {
      if (cancelled || !ok) return;
      storeMyDay(legacyToMyDayState(legacy));
      setLegacyMigrated(true);
    });
    return () => {
      cancelled = true;
    };
  }, [
    plannedLoaded,
    plannedLoadTick,
    legacyPending,
    legacy,
    legacyMigrated,
    storeMyDay,
  ]);
  useEffect(() => {
    if (
      service.todosDemo ||
      !plannedLoaded ||
      !legacyPending ||
      !legacy ||
      !legacyMigrated
    )
      return;
    if (legacyMigrationReloaded(legacyReloadTickRef.current, plannedLoadTick)) {
      legacyReloadTickRef.current = null;
      setLegacyPending(false);
      return;
    }
    if (legacyReloadTickRef.current !== null) return;
    legacyReloadTickRef.current = plannedLoadTick;
    if (!reload) {
      setLegacyPending(false);
      return;
    }
    let cancelled = false;
    // A failed migration keeps legacyPending (the legacy localStorage value
    // survives for a retry on the next planned load); a failed follow-up
    // reload also keeps reconcile gated so it never prunes the saved order and
    // focus marks against the stale planned list. The next successful planned
    // load (possibly from the failed reload itself) advances the tick and
    // settles the migration.
    void reload().then((reloaded) => {
      if (!cancelled && reloaded) setLegacyPending(false);
    });
    return () => {
      cancelled = true;
    };
  }, [
    plannedLoaded,
    plannedLoadTick,
    legacyPending,
    legacy,
    legacyMigrated,
    reload,
  ]);
  // App re-renders at local midnight; recomputing now/todayKey on render lets
  // memoized views keyed by todayKey move today's planned rows into yesterday's
  // leftovers without waiting for a todo write.
  const now = new Date();
  const todayKey = todayKeyOf(now);
  const plannedToday = useMemo(
    () => plannedTodayItems(plannedItems, todayKey),
    [plannedItems, todayKey],
  );
  const myDayView = useMemo(
    () =>
      reconcileLoadedMyDay(
        myDay,
        plannedToday,
        plannedLoaded && !legacyPending,
        now,
      ),
    [plannedLoaded, legacyPending, plannedToday, myDay, todayKey],
  );
  useEffect(() => {
    if (plannedLoaded && !legacyPending && myDayView.changed)
      storeMyDay(myDayView.state);
  }, [plannedLoaded, legacyPending, myDayView, storeMyDay]);
  const myDayItems = useMemo(() => {
    const leftovers = myDayLeftovers(plannedItems, todayKey);
    return {
      selected: orderedMyDayItems(plannedToday, myDayView.state.order),
      leftovers: leftovers.items,
      leftoverFrom: leftovers.from,
    };
  }, [plannedToday, plannedItems, myDayView.state.order, todayKey]);
  const myDaySelectedIds = useMemo(
    () => new Set(myDayItems.selected.map((item) => item.id)),
    [myDayItems.selected],
  );
  return {
    now,
    todayKey,
    myDayView,
    myDayItems,
    myDaySelectedIds,
    storeMyDay,
  };
}
