import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import * as service from "./service";
import type { TodoItem } from "./types";
import {
  TODO_MY_DAY_KEY,
  emptyMyDayState,
  formatMyDayState,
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
  reload,
}: {
  plannedItems: TodoItem[];
  plannedLoaded: boolean;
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
  useEffect(() => {
    if (service.todosDemo || !plannedLoaded || !legacyPending || !legacy)
      return;
    let cancelled = false;
    void migrateLegacyMyDay(legacy, {
      listExisting: (ids) => service.getTodoSubtrees(ids),
      plan: (id, day) => service.updateTodo(id, { planned_date: day }),
    }).then(async (ok) => {
      if (cancelled || !ok) return;
      storeMyDay(legacyToMyDayState(legacy));
      const reloaded = reload ? await reload() : true;
      // A failed migration returns before storing prefs, so the legacy
      // localStorage value survives for a retry; a failed follow-up reload
      // also keeps legacyPending so reconcile does not prune the saved order
      // and focus marks against the stale planned list.
      if (!cancelled && reloaded) setLegacyPending(false);
    });
    return () => {
      cancelled = true;
    };
  }, [plannedLoaded, legacyPending, legacy, reload, storeMyDay]);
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
