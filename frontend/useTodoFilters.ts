import { useState, type Dispatch, type SetStateAction } from "react";
import * as service from "./service";
import {
  TODO_FILTER_KEY,
  TODO_FILTER_VIEW_KEY,
  createSavedFilterDraft,
  formatFilterView,
  formatSavedFilters,
  parseFilterView,
  parseSavedFilters,
  saveSavedFilter,
  type TodoSavedFilter,
} from "./savedFilters";
import type { TodoDialog } from "./TodoPage";

export function useTodoFilters({
  setDialog,
}: {
  setDialog: Dispatch<SetStateAction<TodoDialog | null>>;
}) {
  const [savedFilters, setSavedFilters] = useState<TodoSavedFilter[]>(() =>
    service.todosDemo
      ? service.demoSavedFilters()
      : parseSavedFilters(localStorage.getItem(TODO_FILTER_KEY)),
  );
  const [filterView, setFilterView] = useState(() =>
    parseFilterView(localStorage.getItem(TODO_FILTER_VIEW_KEY)),
  );
  const [filterEditorError, setFilterEditorError] = useState("");
  const [filterDraft, setFilterDraft] = useState<TodoSavedFilter>(() =>
    createSavedFilterDraft(),
  );
  const storeFilters = (next: TodoSavedFilter[]) => {
    setSavedFilters(next);
    if (service.todosDemo) return;
    try {
      localStorage.setItem(TODO_FILTER_KEY, formatSavedFilters(next));
    } catch {
      // View preferences are optional; storage denial must not block the list.
    }
  };
  const selectFilterView = (next: typeof filterView) => {
    setFilterView(next);
    if (service.todosDemo) return;
    try {
      localStorage.setItem(TODO_FILTER_VIEW_KEY, formatFilterView(next));
    } catch {
      // Ignore private-mode storage errors.
    }
  };
  const openFilterEditor = (saved?: TodoSavedFilter) => {
    setFilterEditorError("");
    setFilterDraft(
      saved
        ? (JSON.parse(JSON.stringify(saved)) as TodoSavedFilter)
        : createSavedFilterDraft(savedFilters.map((entry) => entry.id)),
    );
    setDialog({ kind: "filter-editor" });
  };
  const saveFilter = () => {
    const result = saveSavedFilter(savedFilters, filterDraft);
    if (!result.ok) {
      setFilterEditorError(result.error);
      return;
    }
    storeFilters(result.filters);
    selectFilterView({ type: "saved", id: result.saved.id });
    setDialog(null);
  };
  return {
    savedFilters,
    setSavedFilters,
    filterView,
    setFilterView,
    filterEditorError,
    setFilterEditorError,
    filterDraft,
    setFilterDraft,
    storeFilters,
    selectFilterView,
    openFilterEditor,
    saveFilter,
  };
}

export type TodoFilters = ReturnType<typeof useTodoFilters>;
