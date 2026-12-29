import { useCallback, useEffect, useMemo, useRef, useState, type Dispatch, type SetStateAction } from "react";
import * as service from "./service";
import type { MeetingItem, TodoItem, TodoSummary } from "./types";
import { mergeTodoDetailRows, todoDetailNeedsFamily } from "./todoDetailFamily";
import { decideDetailAfterReload } from "./todoDetailSync";
import type { TodoDetailTab, TodoTab } from "./TodoPage";

/** Stable empty row list so derived detail memos keep their identity. */
const NO_TODO_ROWS: TodoItem[] = [];

export function useTodoDetailController({
  items,
  summary,
  completedItems,
  archivedItems,
  setError,
  setTab,
  detailExtras,
  setDetailExtras,
}: {
  items: TodoItem[];
  summary: TodoSummary | null;
  completedItems: TodoItem[] | null;
  archivedItems: TodoItem[] | null;
  setError: (message: string) => void;
  setTab: (tab: TodoTab) => void;
  detailExtras: { forId: string; rows: TodoItem[] } | null;
  setDetailExtras: Dispatch<SetStateAction<{ forId: string; rows: TodoItem[] } | null>>;
}) {
  // While the open detail's family rows are being fetched, convergence must not
  // treat a row that is missing from the loaded lists as deleted (for example
  // a finished todo opened from a meeting link).
  const detailFamilyPendingRef = useRef(false);
  // True while the open detail's finished children are being fetched; the
  // detail shows a loading hint instead of the "not loaded here" fallback.
  const [detailFamilyLoading, setDetailFamilyLoading] = useState(false);
  // Last resolved row of the open detail, kept while its fresh family loads so
  // completing the root (or its last child, which auto-completes it) does not
  // unmount the panel and drop its tab and unsaved drafts mid-refresh.
  const [detailSnapshot, setDetailSnapshot] = useState<TodoItem | null>(null);
  const [detailId, setDetailId] = useState<string | null>(null);
  const [detailBusy, setDetailBusy] = useState(false);
  // Set when the todo detail jumps to a linked meeting occurrence: the
  // meetings tab opens that occurrence's editor once and then clears it.
  const [openMeetingTarget, setOpenMeetingTarget] = useState<{
    id: string;
    date: string;
  } | null>(null);
  const [detailTab, setDetailTab] = useState<TodoDetailTab>("detail");
  const openDetail = useCallback(
    (
      id: string,
      tab: "detail" | "subs" | "progress" | "meetings" = "detail",
      seed?: TodoItem,
    ) => {
      setDetailTab(tab);
      setDetailId(id);
      setDetailBusy(false);
      // Keep the row already on hand as the snapshot so the panel does not close
      // while the new detail's family loads (for example a finished child opened
      // from its parent's 子项 tab, which only lived in the previous family rows).
      setDetailSnapshot(
        seed ??
          items.find((row) => row.id === id) ??
          detailExtras?.rows.find((row) => row.id === id) ??
          null,
      );
      // A resolved row handed over by a caller (a meeting-linked finished todo)
      // seeds the family copy immediately so the panel never flashes empty while
      // the authoritative subtree loads.
      setDetailExtras((prev) => {
        if (seed) {
          const rows = prev && prev.forId === id ? prev.rows : [];
          const nextRows = rows.some((row) => row.id === id)
            ? rows.map((row) => (row.id === id ? seed : row))
            : [...rows, seed];
          return { forId: id, rows: nextRows };
        }
        return prev && prev.forId === id ? prev : null;
      });
      // The family effect below decides whether this detail needs finished rows
      // (its own completed/archived children, or a linked completed/archived row
      // outside the active list); start in the loading state so the subs tab
      // never flashes the "not loaded here" fallback first.
      setDetailFamilyLoading(true);
    },
    [items, detailExtras],
  );
  // Jumping from a todo's linked meeting closes the todo detail, switches to
  // the meetings tab and hands that meeting occurrence to TodoMeetings
  // (one-shot).
  const openMeeting = (meeting: MeetingItem, occurrenceDate: string) => {
    setDetailId(null);
    setOpenMeetingTarget({ id: meeting.id, date: occurrenceDate });
    setTab("meetings");
  };
  const clearOpenMeeting = useCallback(() => setOpenMeetingTarget(null), []);
  // Family rows belong to the detail they were fetched for: navigating to
  // another detail (for example a child row) must not reuse the previous
  // detail's snapshot.
  const familyExtras =
    detailExtras && detailExtras.forId === detailId
      ? detailExtras.rows
      : NO_TODO_ROWS;
  // The main list only carries open rows, but the detail's 子项 tab shows
  // completed and archived children too (and drag-reorder needs every sibling
  // id). Resolve the open detail's family on demand whenever the summary says
  // finished children exist, a count drifted after a write, or the detail row
  // is no longer active (e.g. a completed todo linked from a meeting).
  // Closing the detail drops the family copy so a later detail can never read
  // stale rows from an earlier one. `detailExtras` is intentionally not a
  // dependency: loading the family must not loop.
  useEffect(() => {
    if (!detailId) {
      detailFamilyPendingRef.current = false;
      setDetailExtras((prev) => (prev === null ? prev : null));
      setDetailSnapshot((prev) => (prev === null ? prev : null));
      setDetailFamilyLoading(false);
      return;
    }
    const missingFromActive = !items.some((row) => row.id === detailId);
    if (
      !missingFromActive &&
      !todoDetailNeedsFamily(detailId, items, familyExtras, summary)
    ) {
      detailFamilyPendingRef.current = false;
      setDetailFamilyLoading(false);
      return;
    }
    let cancelled = false;
    detailFamilyPendingRef.current = true;
    setDetailFamilyLoading(true);
    void service
      .getTodoSubtrees([detailId])
      .then((fetched) => {
        if (cancelled) return;
        if (!fetched.some((row) => row.id === detailId)) {
          // The row disappeared before the family could load: surface the
          // failure and drop the stale panel instead of leaving a blank one.
          setError("待办详情加载失败：未找到该待办");
          setDetailId(null);
          setDetailExtras((prev) => (prev === null ? prev : null));
          return;
        }
        setDetailExtras((prev) =>
          prev &&
          prev.forId === detailId &&
          JSON.stringify(prev.rows) === JSON.stringify(fetched)
            ? prev
            : { forId: detailId, rows: fetched },
        );
      })
      .catch((e) => {
        if (!cancelled) {
          setError(String(e));
          setDetailId(null);
          setDetailExtras((prev) => (prev === null ? prev : null));
        }
      })
      .finally(() => {
        if (!cancelled) {
          detailFamilyPendingRef.current = false;
          setDetailFamilyLoading(false);
        }
      });
    return () => {
      cancelled = true;
      detailFamilyPendingRef.current = false;
    };
  }, [detailId, items, summary]);

  // A detail only stays open while a refreshed source still holds it: an id
  // that left the active, completed and archived lists must not be resurrected
  // later by a stale cache. A freshly loaded family copy is authoritative for
  // finished or archived rows the loaded lists do not carry yet (for example a
  // completed todo opened from a meeting link), while a family fetch in flight
  // is skipped until it settles.
  useEffect(() => {
    if (!detailId || detailFamilyLoading || detailFamilyPendingRef.current)
      return;
    const kept = decideDetailAfterReload(
      detailId,
      items,
      completedItems,
      archivedItems,
      familyExtras,
    );
    if (kept === detailId) return;
    if (
      detailExtras &&
      detailExtras.forId === detailId &&
      detailExtras.rows.some((row) => row.id === detailId)
    )
      return;
    setDetailId(null);
    setDetailExtras((prev) => (prev === null ? prev : null));
  }, [
    detailId,
    items,
    completedItems,
    archivedItems,
    detailExtras,
    familyExtras,
    detailFamilyLoading,
  ]);
  // Active rows first, then the open detail's freshly fetched family rows, then
  // the completed/archived view caches, so detail/delete can find them.
  const byId = useMemo(() => {
    const map = new Map(items.map((i) => [i.id, i]));
    for (const list of [
      familyExtras,
      archivedItems ?? [],
      completedItems ?? [],
    ])
      for (const item of list) if (!map.has(item.id)) map.set(item.id, item);
    return map;
  }, [items, familyExtras, completedItems, archivedItems]);
  const liveDetail = detailId ? (byId.get(detailId) ?? null) : null;
  const detail =
    liveDetail ??
    (detailSnapshot && detailSnapshot.id === detailId ? detailSnapshot : null);
  useEffect(() => {
    if (liveDetail) setDetailSnapshot(liveDetail);
  }, [liveDetail]);
  // The open detail sees every row of its family: active rows plus the family
  // rows resolved for the detail (its ancestors and subtree). Whole-table
  // completed/archived caches stay out so a stale cache cannot resurrect a
  // deleted child or revert a fresh row. The main list keeps reading `items`
  // only, so finished children stay hidden there.
  const detailItems = useMemo(
    () =>
      detail
        ? mergeTodoDetailRows(items, familyExtras, detail)
        : items,
    [detail, items, familyExtras],
  );
  return {
    detailId,
    setDetailId,
    detailBusy,
    setDetailBusy,
    detailTab,
    openDetail,
    openMeeting,
    clearOpenMeeting,
    openMeetingTarget,
    detailFamilyLoading,
    setDetailSnapshot,
    detail,
    detailItems,
    familyExtras,
    byId,
  };
}
