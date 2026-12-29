import { useCallback, useState } from "react";
import * as service from "./service";
import {
  TODO_CHILD_PREVIEW_LIMITS,
  TODO_CHILD_VIEW_KEY,
  formatChildView,
  parseChildView,
  type TodoChildView,
} from "./todos";

/**
 * List-tab child visibility preference (localStorage only, never written to
 * todos.json) plus the per-session set of parents expanded past the preview
 * limit.
 */
export function useTodoChildView({ busy }: { busy: boolean }) {
  const [childView, setChildView] = useState<TodoChildView>(() =>
    service.todosDemo
      ? { mode: "all" as const }
      : parseChildView(localStorage.getItem(TODO_CHILD_VIEW_KEY)),
  );
  const [expandedParents, setExpandedParents] = useState<string[]>([]);
  const expandParent = useCallback((id: string) => {
    setExpandedParents((prev) =>
      prev.includes(id) ? prev : [...prev, id],
    );
  }, []);
  const childViewOptions = [
    { value: "collapsed", label: "折叠子项" },
    ...TODO_CHILD_PREVIEW_LIMITS.map((limit) => ({
      value: `first:${limit}`,
      label: `显示前 ${limit} 个`,
    })),
    { value: "hidden", label: "隐藏子项" },
    { value: "all", label: "显示全部" },
  ];
  const childViewValue =
    childView.mode === "first" ? `first:${childView.limit}` : childView.mode;
  const changeChildView = (value: string) => {
    const next = value.startsWith("first:")
      ? { mode: "first" as const, limit: Number(value.slice(6)) }
      : {
          mode: value as "collapsed" | "hidden" | "all",
        };
    setChildView(next);
    setExpandedParents([]);
    if (!service.todosDemo) {
      try {
        localStorage.setItem(TODO_CHILD_VIEW_KEY, formatChildView(next));
      } catch {
        // Private-mode storage can throw; the view still works for this session.
      }
    }
  };
  const toggleParent = useCallback(
    (id: string) => {
      if (busy) return;
      setExpandedParents((prev) =>
        prev.includes(id) ? prev.filter((entry) => entry !== id) : [...prev, id],
      );
    },
    [busy],
  );
  return {
    childView,
    childViewOptions,
    childViewValue,
    changeChildView,
    expandedParents,
    setExpandedParents,
    expandParent,
    toggleParent,
  };
}

export type TodoChildViewControls = ReturnType<typeof useTodoChildView>;
