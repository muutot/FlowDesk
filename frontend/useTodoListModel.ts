import { useMemo } from "react";
import type { TodoItem, TodoSummary } from "./types";
import { resolveListLoadState } from "./todoLoadState";
import { detailNavState } from "./todoDetailNav";
import {
  buildTodoTree,
  buildTodoTreeNested,
  filterTodos,
  isImportantTodo,
  type TodoNode,
  todoStats,
} from "./todos";
import {
  matchesSavedFilter,
  type TodoSavedFilter,
  type TodoSavedFilterView,
} from "./savedFilters";
import { matchesTodaySmartView } from "./myDay";
import type { TodoSmartView, TodoSortBy } from "./TodoPage";

export function useTodoListModel({
  items,
  completedItems,
  completedLoading,
  completedError,
  archivedItems,
  summary,
  query,
  smartView,
  filterView,
  savedFilters,
  myDaySelectedIds,
  now,
  todayKey,
  sortBy,
  detail,
}: {
  items: TodoItem[];
  completedItems: TodoItem[] | null;
  completedLoading: boolean;
  completedError: string;
  archivedItems: TodoItem[] | null;
  summary: TodoSummary | null;
  query: string;
  smartView: TodoSmartView;
  filterView: TodoSavedFilterView;
  savedFilters: TodoSavedFilter[];
  myDaySelectedIds: Set<string>;
  now: Date;
  todayKey: string;
  sortBy: TodoSortBy;
  detail: TodoItem | null;
}) {
  const completedView = smartView === "completed";
  // dueState resolves to the minute, so bucket `now` to keep stats memoized
  // across query keystrokes and other renders within the same minute.
  const nowMinute = Math.floor(now.getTime() / 60_000);
  const stats = useMemo(() => todoStats(items, now), [items, nowMinute]);
  // Normal views render active rows; the completed view swaps in its on-demand
  // rows without touching the active list state.
  const listSource = completedView ? (completedItems ?? []) : items;
  const completedViewState = resolveListLoadState({
    loading: completedLoading,
    loaded: completedItems !== null,
    error: completedError,
    count: listSource.length,
  });
  const searched = useMemo(
    () => filterTodos(listSource, query),
    [listSource, query],
  );
  const activeFilter =
    filterView.type === "saved"
      ? (savedFilters.find((entry) => entry.id === filterView.id) ?? null)
      : null;
  const visible = useMemo(() => {
    const today = todayKey;
    const base = activeFilter
      ? searched.filter((item) => matchesSavedFilter(activeFilter, item, now))
      : searched;
    switch (smartView) {
      case "today":
        return base.filter((i) =>
          matchesTodaySmartView(i, today, myDaySelectedIds),
        );
      case "important":
        return base.filter(isImportantTodo);
      case "planned":
        return base.filter((i) => Boolean(i.due_date));
      default:
        return base;
    }
  }, [searched, smartView, activeFilter, myDaySelectedIds, todayKey]);
  const ordered = useMemo(() => {
    const copy = [...visible];
    if (sortBy === "date") {
      copy.sort(
        (a, b) =>
          (a.due_date ?? "9999").localeCompare(b.due_date ?? "9999") ||
          (a.due_time ?? "").localeCompare(b.due_time ?? ""),
      );
    } else if (sortBy === "priority") {
      copy.sort((a, b) => b.priority - a.priority);
    } else if (sortBy === "title") {
      copy.sort((a, b) => a.title.localeCompare(b.title, "zh-CN"));
    }
    return copy;
  }, [visible, sortBy]);
  // Normal views only ever receive open rows; completed rows come from the
  // completed view and archived rows from the archive tab. Finished children of
  // an open parent stay out of this tree and are reflected through `summary`
  // counts instead.
  const { tree, nestedRoots } = useMemo(() => {
    const forest = buildTodoTreeNested(ordered);
    const nestedRoots = new Map(
      forest.map((node): [string, TodoNode] => [node.item.id, node]),
    );
    // Mirror the flat grouping from the same forest instead of rebuilding it
    // through `const tree = buildTodoTree(ordered)` a second time.
    const tree = forest.map(({ item, children }) => ({
      parent: item,
      children: children.map((child) => child.item),
    }));
    return { tree, nestedRoots };
  }, [ordered]);
  const completedRoots = useMemo(
    () =>
      buildTodoTree(
        [...(completedItems ?? [])].sort((a, b) =>
          (b.done_at ?? "").localeCompare(a.done_at ?? ""),
        ),
      ).map(({ parent }) => parent),
    [completedItems],
  );
  const archiveRoots = useMemo(
    () =>
      buildTodoTree(
        [...(archivedItems ?? [])].sort((a, b) =>
          (b.done_at ?? "").localeCompare(a.done_at ?? ""),
        ),
      ).map(({ parent }) => parent),
    [archivedItems],
  );
  const activeRootIds = useMemo(
    () => ordered.filter((i) => !i.parent_id).map((i) => i.id),
    [ordered],
  );
  const completedRootIds = useMemo(
    () => completedRoots.map((item) => item.id),
    [completedRoots],
  );
  const archiveRootIds = useMemo(
    () => archiveRoots.map((item) => item.id),
    [archiveRoots],
  );
  const detailNav = useMemo(() => {
    const detailNav = detailNavState(
      detail,
      activeRootIds,
      completedRootIds,
      archiveRootIds,
    );
    return detailNav;
  }, [detail, activeRootIds, completedRootIds, archiveRootIds]);
  const completedCount =
    summary?.completed ??
    completedItems?.filter((item) => item.done && !item.archived).length ??
    0;
  const archivedCount = summary?.archived ?? archivedItems?.length ?? 0;
  const hiddenSummary = [
    completedCount > 0 ? `已完成的 ${completedCount} 条待办在「已完成」里` : "",
    archivedCount > 0 ? `已归档的 ${archivedCount} 条待办在「归档」里` : "",
  ]
    .filter(Boolean)
    .join("，");
  return {
    stats,
    completedView,
    listSource,
    completedViewState,
    searched,
    activeFilter,
    visible,
    ordered,
    tree,
    nestedRoots,
    completedRoots,
    archiveRoots,
    activeRootIds,
    completedRootIds,
    archiveRootIds,
    detailNav,
    completedCount,
    archivedCount,
    hiddenSummary,
  };
}

export type TodoListModel = ReturnType<typeof useTodoListModel>;
