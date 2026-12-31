import {
  useCallback,
  useEffect,
  useState,
  type Dispatch,
  type SetStateAction,
} from "react";
import * as service from "./service";
import type { MeetingItem, TodoItem, TodoSummary } from "./types";
import { storeHealthWarnings, type StoreHealthWarning } from "./storeHealth";
import type { TodoSmartView, TodoTab } from "./TodoPage";

export function useTodoData({
  tab,
  setTab,
  smartView,
  setDetailExtras,
  onToast,
}: {
  tab: TodoTab;
  setTab: Dispatch<SetStateAction<TodoTab>>;
  smartView: TodoSmartView;
  setDetailExtras: Dispatch<
    SetStateAction<{ forId: string; rows: TodoItem[] } | null>
  >;
  onToast?: (message: string) => void;
}) {
  const [items, setItems] = useState<TodoItem[]>([]);
  const [itemsLoaded, setItemsLoaded] = useState(false);
  // Non-archived rows carrying a planned calendar day (active + completed).
  // Loaded with the active list because 我的今天, 昨日待整理 and the calendar's
  // planned-day overlays need them on every view.
  const [plannedItems, setPlannedItems] = useState<TodoItem[]>([]);
  const [plannedLoaded, setPlannedLoaded] = useState(false);
  // Bumped on every successful planned-row load so consumers waiting for a
  // fresh planned list (the legacy My Today migration follow-up) can retry or
  // settle when a later reload succeeds.
  const [plannedLoadTick, setPlannedLoadTick] = useState(0);
  // Completed and archived rows stay null until their view is opened; normal
  // views never fetch them. `summary` carries the counts those views need.
  const [completedItems, setCompletedItems] = useState<TodoItem[] | null>(null);
  const [completedLoading, setCompletedLoading] = useState(false);
  // Load failures stay distinct from "loaded and empty" so the carved views can
  // show an error with a retry button instead of claiming there is nothing.
  const [completedError, setCompletedError] = useState("");
  const [archivedItems, setArchivedItems] = useState<TodoItem[] | null>(null);
  const [archiveLoading, setArchiveLoading] = useState(false);
  const [archiveError, setArchiveError] = useState("");
  const [summary, setSummary] = useState<TodoSummary | null>(null);
  const [meetings, setMeetings] = useState<MeetingItem[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
  // Load-time read-only / quarantine warnings for todos.json and
  // meetings.json: persistent and never dismissed by the user.
  const [storeWarnings, setStoreWarnings] = useState<StoreHealthWarning[]>([]);
  const [busy, setBusy] = useState(false);
  const reload = useCallback(async (clearError = true) => {
    // Browser preview calls listTodos too: it returns deterministic fixtures
    // under ?demo=1, ?todos-demo=1 (or the todos-demo localStorage flag),
    // otherwise [] — so the same render path is exercised for visual
    // verification without touching desktop data. Only open rows are fetched;
    // the summary carries the counts completed/archived rows would otherwise
    // provide. Meetings load separately so a todo write never waits on them.
    try {
      const [todoResult, plannedResult, summaryResult, healthResult] =
        await Promise.allSettled([
          service.listTodos(),
          service.listPlannedTodos(),
          service.getTodoSummary(),
          service.getStoreHealth(),
        ]);
      if (todoResult.status === "fulfilled") {
        setItems(todoResult.value);
        setItemsLoaded(true);
      }
      if (plannedResult.status === "fulfilled") {
        setPlannedItems(plannedResult.value);
        setPlannedLoaded(true);
        setPlannedLoadTick((value) => value + 1);
      }
      if (summaryResult.status === "fulfilled") setSummary(summaryResult.value);
      // Store health is diagnostic only: a failed probe must never turn the
      // list into an error or clear a previously reported warning.
      if (healthResult.status === "fulfilled")
        setStoreWarnings(storeHealthWarnings(healthResult.value));
      const failure =
        todoResult.status === "rejected"
          ? todoResult
          : plannedResult.status === "rejected"
            ? plannedResult
            : summaryResult.status === "rejected"
              ? summaryResult
              : null;
      if (failure) {
        setError(String(failure.reason));
        return false;
      }
      if (clearError) setError("");
      return true;
    } catch (e) {
      setError(String(e));
      return false;
    }
  }, []);

  const reloadMeetings = useCallback(async (clearError = true) => {
    try {
      setMeetings(await service.listMeetings());
      if (clearError) setError("");
      return true;
    } catch (e) {
      setError(String(e));
      return false;
    }
  }, []);

  useEffect(() => {
    // The list and meetings load independently on first paint so neither
    // blocks the other; any earlier error only clears when both succeeded.
    let cancelled = false;
    void Promise.all([reload(false), reloadMeetings(false)]).then(
      ([todosOk, meetingsOk]) => {
        if (cancelled) return;
        if (todosOk && meetingsOk) setError("");
        setLoading(false);
      },
    );
    return () => {
      cancelled = true;
    };
  }, [reload, reloadMeetings]);
  const loadCompleted = useCallback(async () => {
    setCompletedLoading(true);
    setCompletedError("");
    try {
      setCompletedItems(await service.listCompletedTodos());
      return true;
    } catch (e) {
      setCompletedError(String(e));
      setError(String(e));
      return false;
    } finally {
      setCompletedLoading(false);
    }
  }, []);

  const loadArchive = useCallback(async () => {
    setArchiveLoading(true);
    setArchiveError("");
    try {
      setArchivedItems(await service.listArchivedTodos());
      return true;
    } catch (e) {
      setArchiveError(String(e));
      setError(String(e));
      return false;
    } finally {
      setArchiveLoading(false);
    }
  }, []);

  // Completed rows load only while the completed smart view is active. The
  // archive list is fetched only from openArchive (clicking the archive tab or
  // archiving completed rows), never on mount or from the normal page load.
  useEffect(() => {
    if (tab === "list" && smartView === "completed") void loadCompleted();
  }, [tab, smartView, loadCompleted]);
  const openArchive = useCallback(() => {
    if (tab !== "archive") {
      setTab("archive");
      void loadArchive();
    }
  }, [tab, loadArchive]);

  // Child components (detail, meeting editor) call this after a write with the
  // data domain they changed: meeting operations only reload meetings, while
  // todo writes reload the visible todo caches and drop stale detail family
  // rows so the detail refetches the row it shows.
  const refreshCurrent = useCallback(
    async (scope: "todos" | "meetings" = "todos") => {
      if (scope === "meetings") {
        await reloadMeetings();
        return;
      }
      const reloaded = await reload();
      if (!reloaded) return;
      setDetailExtras((prev) => (prev === null ? prev : null));
      if (archivedItems !== null || tab === "archive") await loadArchive();
      if (
        completedItems !== null ||
        (tab === "list" && smartView === "completed")
      )
        await loadCompleted();
    },
    [
      reload,
      reloadMeetings,
      loadArchive,
      loadCompleted,
      tab,
      smartView,
      archivedItems,
      completedItems,
    ],
  );

  const run = useCallback(
    async (fn: () => Promise<unknown>): Promise<boolean> => {
      setBusy(true);
      setError("");
      try {
        await fn();
        await refreshCurrent();
        return true;
      } catch (e) {
        setError(String(e));
        return false;
      } finally {
        setBusy(false);
      }
    },
    [refreshCurrent],
  );
  const archiveCompleted = async () => {
    const completedCount =
      summary?.completed ??
      completedItems?.filter((item) => item.done && !item.archived).length ??
      0;
    if (busy || completedCount === 0) return;
    setBusy(true);
    setError("");
    try {
      const count = await service.archiveCompletedTodos();
      await reload();
      setCompletedItems(null);
      setArchivedItems(null);
      openArchive();
      if (count > 0) onToast?.(`已归档 ${count} 条已完成待办`);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };
  return {
    items,
    setItems,
    itemsLoaded,
    setItemsLoaded,
    plannedItems,
    setPlannedItems,
    plannedLoaded,
    setPlannedLoaded,
    plannedLoadTick,
    completedItems,
    setCompletedItems,
    completedLoading,
    completedError,
    archivedItems,
    setArchivedItems,
    archiveLoading,
    archiveError,
    summary,
    setSummary,
    meetings,
    setMeetings,
    loading,
    error,
    setError,
    storeWarnings,
    setStoreWarnings,
    busy,
    setBusy,
    reload,
    reloadMeetings,
    loadCompleted,
    loadArchive,
    openArchive,
    refreshCurrent,
    run,
    archiveCompleted,
  };
}
