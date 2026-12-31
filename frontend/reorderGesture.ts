import { reorderTargetForKey, sameIdOrder } from "./myDay";
import { reorderByTargetIndex } from "./todos";

/** Pointer movement (px) before a press becomes a drag preview. */
export const DRAG_THRESHOLD_PX = 4;

export type DragSession = {
  draggedId: string | null;
  pointerId: number | null;
  startY: number;
  active: boolean;
  /** Ids at pointerdown; previews always derive from this baseline. */
  baseOrder: string[];
  /** Last preview order, or null when the pointer never left the baseline. */
  previewOrder: string[] | null;
  /** For sub-item drags: the sibling group (parent id) being reordered. */
  parentId: string | null;
};

/** Begin a drag without previewing anything until the pointer crosses the
 *  threshold. */
export function startDragSession(options: {
  draggedId: string;
  pointerId: number;
  startY: number;
  order: readonly string[];
  parentId?: string | null;
}): DragSession {
  return {
    draggedId: options.draggedId,
    pointerId: options.pointerId,
    startY: options.startY,
    active: false,
    baseOrder: [...options.order],
    previewOrder: null,
    parentId: options.parentId ?? null,
  };
}

export type DragRowRect = { top: number; bottom: number };

function rowRect(row: HTMLElement | DragRowRect): DragRowRect {
  if ("getBoundingClientRect" in row) {
    const rect = row.getBoundingClientRect();
    return { top: rect.top, bottom: rect.bottom };
  }
  return row;
}

/** Measure drag rows once so pointermove never queries layout again. */
export function cacheDragRowRects(rows: ArrayLike<HTMLElement>): DragRowRect[] {
  const rects: DragRowRect[] = [];
  for (let index = 0; index < rows.length; index++) {
    const rect = rows[index].getBoundingClientRect();
    rects.push({ top: rect.top, bottom: rect.bottom });
  }
  return rects;
}

/** Row index under the pointer, or -1 for gaps and outside the list. */
export function dragRowIndexAt(
  clientY: number,
  rows: readonly (HTMLElement | DragRowRect)[],
): number {
  for (let index = 0; index < rows.length; index++) {
    const rect = rowRect(rows[index]);
    if (clientY >= rect.top && clientY <= rect.bottom) return index;
  }
  return -1;
}

export type DragMoveOutcome =
  | { status: "ignore" }
  | { status: "abort" }
  | { status: "pending"; session: DragSession }
  | {
      status: "preview";
      session: DragSession;
      targetIndex: number;
      targetId: string | null;
      order: string[];
      orderChanged: boolean;
    };

/**
 * Fold one pointermove into a drag session. A changed selection/order (the id
 * list no longer matches the pointerdown baseline) aborts the gesture; small
 * movement stays pending; otherwise the preview derives from the baseline so
 * rows cannot oscillate while the pointer crosses moved rows.
 */
export function moveDragSession(
  session: DragSession,
  input: {
    pointerId: number;
    clientY: number;
    rows: readonly (HTMLElement | DragRowRect)[];
    currentIds?: readonly string[];
  },
): DragMoveOutcome {
  if (!session.draggedId || session.pointerId !== input.pointerId)
    return { status: "ignore" };
  if (input.currentIds && !sameIdOrder(input.currentIds, session.baseOrder))
    return { status: "abort" };
  if (
    !session.active &&
    Math.abs(input.clientY - session.startY) < DRAG_THRESHOLD_PX
  )
    return { status: "pending", session };
  const targetIndex = dragRowIndexAt(input.clientY, input.rows);
  if (targetIndex < 0) return { status: "ignore" };
  const next = reorderByTargetIndex(
    session.baseOrder,
    session.draggedId,
    targetIndex,
  );
  const before = session.previewOrder ?? session.baseOrder;
  const orderChanged = !sameIdOrder(next, before);
  const activeSession: DragSession = {
    ...session,
    active: true,
    previewOrder: orderChanged ? next : session.previewOrder,
  };
  return {
    status: "preview",
    session: activeSession,
    targetIndex,
    targetId: next[targetIndex] ?? null,
    order: next,
    orderChanged,
  };
}

export type DragCommit =
  | { kind: "none" }
  | { kind: "cancelled" }
  | { kind: "invalid" }
  | {
      kind: "commit";
      draggedId: string;
      order: string[];
      targetIndex: number;
      parentId: string | null;
    };

/** Finalize a drag on release. An explicit cancel never commits; pointercancel
 *  and window blur intentionally pass `cancelled: false` (WebView2 can emit
 *  them during a normal gesture, so they release instead of aborting). */
export function commitDragSession(
  session: DragSession | null,
  options: {
    cancelled?: boolean;
    currentIds?: readonly string[];
    requireSameLength?: boolean;
  } = {},
): DragCommit {
  if (!session) return { kind: "none" };
  if (options.cancelled) return { kind: "cancelled" };
  const draggedId = session.draggedId;
  const next = session.previewOrder;
  const base = session.baseOrder;
  if (!draggedId || !next) return { kind: "none" };
  if (options.requireSameLength && next.length !== base.length)
    return { kind: "invalid" };
  if (options.currentIds && !sameIdOrder(options.currentIds, base))
    return { kind: "invalid" };
  if (sameIdOrder(next, base)) return { kind: "none" };
  const targetIndex = next.indexOf(draggedId);
  if (
    targetIndex < 0 ||
    targetIndex >= next.length ||
    (options.currentIds && targetIndex >= options.currentIds.length)
  )
    return { kind: "invalid" };
  return {
    kind: "commit",
    draggedId,
    order: [...next],
    targetIndex,
    parentId: session.parentId,
  };
}

export type ReorderKeyAction =
  | { status: "ignore" }
  | { status: "blocked" }
  | { status: "boundary"; message: string }
  | { status: "move"; targetIndex: number };

/** ArrowUp/ArrowDown handling for a focused reorder handle. */
export function reorderKeyAction(input: {
  key: string;
  index: number;
  total: number;
  title: string;
  busy: boolean;
  dragging: boolean;
  canReorder: boolean;
}): ReorderKeyAction {
  if (input.key !== "ArrowUp" && input.key !== "ArrowDown")
    return { status: "ignore" };
  if (input.dragging || input.busy || input.total < 2 || !input.canReorder)
    return { status: "blocked" };
  const targetIndex = reorderTargetForKey(input.index, input.key, input.total);
  if (targetIndex === null)
    return {
      status: "boundary",
      message: `「${input.title}」已在${input.key === "ArrowUp" ? "最前" : "最后"}`,
    };
  return { status: "move", targetIndex };
}
