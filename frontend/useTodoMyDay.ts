import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import * as service from "./service";
import type { TodoItem } from "./types";
import {
  TODO_MY_DAY_KEY,
  emptyMyDayState,
  formatMyDayState,
  myDaySelectedItems,
  parseMyDayState,
  reconcileLoadedMyDay,
  type MyDayState,
} from "./myDay";
import { todayKeyOf } from "./todos";

export function useTodoMyDay({
  items,
  itemsLoaded,
}: {
  items: TodoItem[];
  itemsLoaded: boolean;
}) {
  const [myDay, setMyDay] = useState<MyDayState>(() =>
    service.todosDemo
      ? service.demoMyDayState()
      : (parseMyDayState(localStorage.getItem(TODO_MY_DAY_KEY)) ??
        emptyMyDayState()),
  );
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
  // App re-renders at local midnight; recomputing now/todayKey on render lets
  // memoized views keyed by todayKey roll My Today into yesterday's leftovers
  // without waiting for a todo write.
  const now = new Date();
  const todayKey = todayKeyOf(now);
  const myDayView = useMemo(
    () => reconcileLoadedMyDay(myDay, items, itemsLoaded, now),
    [itemsLoaded, items, myDay, todayKey],
  );
  useEffect(() => {
    if (itemsLoaded && myDayView.changed) storeMyDay(myDayView.state);
  }, [itemsLoaded, myDayView, storeMyDay]);
  const myDayItems = useMemo(
    () => ({
      selected: myDaySelectedItems(items, myDayView.state.selectedIds),
      leftovers: myDaySelectedItems(items, myDayView.state.leftoverIds),
    }),
    [items, myDayView.state],
  );
  const myDaySelectedIds = useMemo(
    () => new Set(myDayView.state.selectedIds),
    [myDayView.state.selectedIds],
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
