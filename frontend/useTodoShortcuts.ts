import { useCallback, useEffect, type RefObject } from "react";
import type { TodoItem } from "./types";
import type { TodoSavedFilterView } from "./savedFilters";
import type { TodoDetailTab, TodoDialog, TodoSmartView, TodoTab } from "./TodoPage";

export function useTodoShortcuts({
  detail,
  dialog,
  ordered,
  detailId,
  openDetail,
  openCreate,
  selectFilterView,
  setTab,
  setSmartView,
  setQuery,
  searchRef,
  setDialog,
}: {
  detail: TodoItem | null;
  dialog: TodoDialog | null;
  ordered: TodoItem[];
  detailId: string | null;
  openDetail: (id: string, tab?: TodoDetailTab, seed?: TodoItem) => void;
  openCreate: () => void;
  selectFilterView: (next: TodoSavedFilterView) => void;
  setTab: (tab: TodoTab) => void;
  setSmartView: (view: TodoSmartView) => void;
  setQuery: (query: string) => void;
  searchRef: RefObject<HTMLInputElement | null>;
  setDialog: (dialog: TodoDialog | null) => void;
}) {
  const listTabShortcut = useCallback(
    (action: "add" | "search" | "previous" | "next" | "clear") => {
      setTab("list");
      if (action === "add") {
        openCreate();
        return;
      }
      if (action === "search") {
        window.requestAnimationFrame(() => searchRef.current?.focus());
        return;
      }
      if (action === "clear") {
        selectFilterView({ type: "all" });
        setSmartView("all");
        setQuery("");
        return;
      }
      const index = ordered.findIndex((i) => i.id === detailId);
      if (index < 0) return;
      const target =
        action === "previous" ? ordered[index - 1] : ordered[index + 1];
      if (target) openDetail(target.id);
    },
    [ordered, detailId, selectFilterView, openCreate, openDetail],
  );

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey) return;
      const target = e.target as HTMLElement | null;
      if (
        target &&
        (target.isContentEditable ||
          target.closest(
            "input, textarea, select, dialog, [role='dialog'], [contenteditable]",
          ))
      )
        return;
      // A portaled dropdown menu owns the keys while open: the trigger button
      // receives focus outside the menu DOM, so closest() alone misses it.
      if (
        document.querySelector(".app-sort-menu.portal, [role='listbox']")
      )
        return;
      if (detail || dialog) return;
      if (e.key === "a" || e.key === "A") {
        e.preventDefault();
        listTabShortcut("add");
      } else if (e.key === "/") {
        e.preventDefault();
        listTabShortcut("search");
      } else if (e.key === "j" || e.key === "J") {
        e.preventDefault();
        listTabShortcut("next");
      } else if (e.key === "k" || e.key === "K") {
        e.preventDefault();
        listTabShortcut("previous");
      } else if (e.key === "0") {
        e.preventDefault();
        listTabShortcut("clear");
      } else if (e.key === "r" || e.key === "R") {
        e.preventDefault();
        setTab("list");
        setDialog({ kind: "review" });
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [detail, dialog, listTabShortcut]);
}
