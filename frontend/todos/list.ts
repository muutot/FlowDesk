import type { TodoItem } from "../types";

/** Narrows the list by view; the sort dropdown is applied separately. */
export function filterTodos(items: TodoItem[], query: string): TodoItem[] {
  const needle = query.trim().toLowerCase();
  if (!needle) return items;
  return items.filter((item) => {
    if (item.title.toLowerCase().includes(needle)) return true;
    if (item.notes.toLowerCase().includes(needle)) return true;
    return item.tags.some((tag) => tag.toLowerCase().includes(needle));
  });
}

/**
 * How the list tab shows children of a parent. Stored as a view preference in
 * localStorage, never in todos.json: hiding a sub-item from one view must not
 * change the saved to-do itself.
 * - collapsed: children are reachable through the parent's expander
 * - first: show at most `limit` children (the rest stay in the detail panel)
 * - hidden: never inline; the count remains on the parent row
 * - all: the existing behaviour, show every child
 */
export type TodoChildView =
  | { mode: "collapsed" }
  | { mode: "first"; limit: number }
  | { mode: "hidden" }
  | { mode: "all" };

export const TODO_CHILD_PREVIEW_LIMITS = [3, 5, 10, 20] as const;
export const DEFAULT_CHILD_PREVIEW_LIMIT = 5;

export const TODO_CHILD_VIEW_KEY = "flowdesk-todo-child-view";

/** Preview order during a drag: derive from the saved baseline every time so
 *  the list cannot oscillate as the pointer crosses already-moved rows. */
export function reorderByTargetIndex(
  savedIds: string[],
  draggedId: string,
  targetIndex: number,
): string[] {
  const from = savedIds.indexOf(draggedId);
  if (from < 0 || targetIndex < 0 || targetIndex >= savedIds.length)
    return savedIds;
  const next = savedIds.filter((id) => id !== draggedId);
  next.splice(targetIndex, 0, draggedId);
  return next;
}

export function compareTodoBySavedOrder(a: TodoItem, b: TodoItem): number {
  const aOrder = a.sort_order ?? Number.MAX_SAFE_INTEGER;
  const bOrder = b.sort_order ?? Number.MAX_SAFE_INTEGER;
  return aOrder - bOrder;
}

export type TodoInsertPosition = "before" | "after";

/**
 * Move `draggedId` directly before or after `targetId` in one sibling order.
 * Moving across hidden siblings keeps them in place: the dragged row is placed
 * next to the target and every other row keeps its relative slot. Returns the
 * input unchanged when either id is missing, they match, or the order is the
 * same (the caller can compare references).
 */
export function reorderIdsByPosition(
  ids: string[],
  draggedId: string,
  targetId: string,
  position: TodoInsertPosition,
): string[] {
  if (draggedId === targetId) return ids;
  if (!ids.includes(draggedId) || !ids.includes(targetId)) return ids;
  const next = ids.filter((id) => id !== draggedId);
  const targetIndex = next.indexOf(targetId);
  next.splice(
    position === "after" ? targetIndex + 1 : targetIndex,
    0,
    draggedId,
  );
  return next.every((id, index) => id === ids[index]) ? ids : next;
}

export type TodoRowDropZone = "before" | "child" | "after";

/** Fraction of a row's height at the top and bottom that reorders siblings
 *  instead of nesting under the row. */
export const TODO_REORDER_EDGE_RATIO = 0.3;

/**
 * Where a pointer at `clientY` sits inside a row. The top and bottom edges
 * insert the dragged row before/after this sibling; the middle nests it under
 * this row. A degenerate rect falls back to the nest zone.
 */
export function todoRowDropZone(
  clientY: number,
  top: number,
  height: number,
): TodoRowDropZone {
  if (!(height > 0)) return "child";
  const ratio = (clientY - top) / height;
  if (ratio < TODO_REORDER_EDGE_RATIO) return "before";
  if (ratio > 1 - TODO_REORDER_EDGE_RATIO) return "after";
  return "child";
}

/** Parse the stored view preference; anything unknown falls back to "collapsed". */
export function parseChildView(raw: string | null): TodoChildView {
  if (!raw) return { mode: "collapsed" };
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object") return { mode: "collapsed" };
    const mode = (parsed as { mode?: unknown }).mode;
    if (mode === "collapsed" || mode === "hidden" || mode === "all") {
      return { mode };
    }
    if (mode === "first") {
      const value = (parsed as { limit?: unknown }).limit;
      const limit =
        typeof value === "number" && Number.isFinite(value)
          ? Math.max(1, Math.floor(value))
          : DEFAULT_CHILD_PREVIEW_LIMIT;
      return { mode, limit };
    }
  } catch {
    // A malformed preference is a view bug, not a reason to fail startup.
  }
  return { mode: "collapsed" };
}

/** Serialize a view preference for localStorage. */
export function formatChildView(view: TodoChildView): string {
  return JSON.stringify(view);
}

/**
 * Children inline under a parent for a given view preference. This is purely a
 * display rule: the underlying todo tree and the detail panel always keep all
 * children.
 */
export function visibleTodoChildren<T>(
  children: T[],
  view: TodoChildView,
  expanded: boolean,
): T[] {
  switch (view.mode) {
    case "hidden":
      return [];
    case "collapsed":
      return expanded ? children : [];
    case "first":
      return expanded ? children : children.slice(0, view.limit);
    default:
      return children;
  }
}

/**
 * Whether a row has children whose inline visibility can be toggled. Hidden /
 * all modes never react to expansion; rows without children (including the
 * finished archive rows, which pass none) have nothing to toggle. A finished
 * nested row keeps its done subtree inspectable, and the global view is a
 * preference rather than per-row state — all cases stay in sync with the
 * chevron and double-click.
 */
export function canToggleTodoChildren(
  _item: TodoItem,
  children: TodoItem[],
  view: TodoChildView,
): boolean {
  return (
    children.length > 0 && (view.mode === "collapsed" || view.mode === "first")
  );
}

const TODO_ROW_CONTROL_SELECTOR =
  "button, input, select, textarea, a, form, [contenteditable], [role='button']";

/** Controls and action strips inside a list row own their presses; everything
 *  else is the row's blank area, which starts a drag. */
const TODO_ROW_DRAG_BLOCK_SELECTOR =
  "button, input, select, textarea, a, form, label, [contenteditable], [role='button'], .todo-actions, .todo-edit";

/**
 * Double-clicking a control inside a row belongs to that control (two clicks
 * on the checkbox, expander or edit field must not also expand the row).
 * Anything without `closest` (including non-Element targets) is treated as
 * row background.
 */
export function isTodoRowDoubleClickTarget(
  target: EventTarget | null,
): boolean {
  const element = target as Element | null;
  // Vitest runs in Node without a DOM global, so duck-type instead of
  // `instanceof Element`; real DOM elements all expose `closest`.
  return (
    typeof element?.closest !== "function" ||
    !element.closest(TODO_ROW_CONTROL_SELECTOR)
  );
}

/**
 * Dragging starts from the row's blank area: the title/body and padding, but
 * never a button, input, link or action strip. Mirrors the double-click rule
 * with the same duck-typed `closest` guard for DOM-less tests.
 */
export function isTodoRowDragTarget(target: EventTarget | null): boolean {
  const element = target as Element | null;
  return (
    typeof element?.closest !== "function" ||
    !element.closest(TODO_ROW_DRAG_BLOCK_SELECTOR)
  );
}
