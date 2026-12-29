import {
  useEffect,
  useRef,
  useState,
  type PointerEvent as ReactPointerEvent,
} from "react";
import * as service from "./service";
import type { TodoItem } from "./types";
import type { TodoNode } from "./todos";
import {
  commitDragSession,
  moveDragSession,
  startDragSession,
  type DragSession,
} from "./reorderGesture";

export function useTodoChildReorder({
  items,
  itemId,
  childrenByParent,
  parentById,
  childrenComplete,
  busy,
  run,
  setError,
}: {
  items: TodoItem[];
  itemId: string;
  childrenByParent: Map<string, string[]>;
  parentById: Map<string, string>;
  childrenComplete: boolean;
  busy: boolean;
  run: (
    fn: () => Promise<unknown>,
    scope?: "todos" | "meetings",
  ) => Promise<boolean>;
  setError: (message: string) => void;
}) {
  // The webview's window-drag layer listens on window-level pointer events, so
  // child reordering uses the same stream: capture on the persistent list node,
  // track movement with a small threshold, and finish on release.
  const [dragOrder, setDragOrder] = useState<string[] | null>(null);
  const [dropTargetId, setDropTargetId] = useState<string | null>(null);
  // Which sibling group (any parent id, at any level) the current drag moves.
  const [dragParentId, setDragParentId] = useState<string | null>(null);
  const dragSessionRef = useRef<DragSession | null>(null);
  const listRef = useRef<HTMLUListElement | null>(null);

  const orderedNodes = (nodes: TodoNode[], parentId: string): TodoNode[] => {
    if (dragParentId !== parentId || !dragOrder) return nodes;
    const rank = new Map(dragOrder.map((id, index) => [id, index]));
    return [...nodes].sort(
      (a, b) => (rank.get(a.item.id) ?? 0) - (rank.get(b.item.id) ?? 0),
    );
  };

  const dragDisabledFor = (siblingCount: number) => {
    const dragDisabled = busy || siblingCount < 2 || !childrenComplete;
    return dragDisabled;
  };

  const finishDrag = (cancelled = false) => {
    const session = dragSessionRef.current;
    if (!session) return;
    dragSessionRef.current = null;
    setDropTargetId(null);
    setDragOrder(null);
    setDragParentId(null);
    const list = listRef.current;
    const pointerId = session.pointerId;
    if (list && pointerId !== null) {
      try {
        if (list.hasPointerCapture(pointerId))
          list.releasePointerCapture(pointerId);
      } catch {
        // Capture may already be released by the browser.
      }
    }
    const parentId = session.parentId;
    if (!parentId) return;
    const commit = commitDragSession(session, {
      cancelled,
      currentIds: childrenByParent.get(parentId) ?? [],
      requireSameLength: true,
    });
    if (commit.kind !== "commit") return;
    const next = commit.order;
    void run(() => service.reorderTodoChildren(parentId, next));
  };

  const onDragHandlePointerDown = (
    event: ReactPointerEvent<HTMLButtonElement>,
    childId: string,
  ) => {
    const parentId = parentById.get(childId);
    const siblings = parentId ? (childrenByParent.get(parentId) ?? []) : [];
    if (
      event.button !== 0 ||
      busy ||
      !parentId ||
      siblings.length < 2 ||
      !childrenComplete ||
      dragSessionRef.current
    )
      return;
    event.preventDefault();
    event.stopPropagation();
    const list = listRef.current;
    if (!list) return;
    list.setPointerCapture(event.pointerId);
    dragSessionRef.current = startDragSession({
      draggedId: childId,
      pointerId: event.pointerId,
      startY: event.clientY,
      order: siblings,
      parentId,
    });
    setDragParentId(parentId);
    setDropTargetId(null);
    setDragOrder(null);
  };

  // Window listeners see the whole gesture even if the preview reorders rows
  // or the WebView retargets pointer events.
  useEffect(() => {
    const onMove = (event: PointerEvent) => {
      const session = dragSessionRef.current;
      const list = listRef.current;
      if (!session || !list || session.pointerId !== event.pointerId) return;
      const parentId = session.parentId;
      if (!parentId) return;
      // Only rows in the dragged sibling group take part; rows of other
      // groups (ancestors, uncles, nested children) are ignored.
      const rows = Array.from(
        list.querySelectorAll<HTMLElement>("li.todo-row"),
      ).filter((row) => row.dataset.todoParent === parentId);
      const outcome = moveDragSession(session, {
        pointerId: event.pointerId,
        clientY: event.clientY,
        currentIds: childrenByParent.get(parentId) ?? [],
        rows,
      });
      if (outcome.status === "ignore") return;
      if (outcome.status === "abort") {
        finishDrag(true);
        return;
      }
      if (outcome.status === "pending") {
        dragSessionRef.current = outcome.session;
        return;
      }
      dragSessionRef.current = outcome.session;
      setDropTargetId(outcome.targetId);
      if (outcome.orderChanged) setDragOrder(outcome.order);
    };
    const onUp = (event: PointerEvent) => {
      const session = dragSessionRef.current;
      if (!session || session.pointerId !== event.pointerId) return;
      event.preventDefault();
      finishDrag();
    };
    // In WebView2 a native gesture can emit pointercancel before pointerup;
    // treat it as a release, not an abort, so slight movement never drops a drag.
    const onCancel = (event: PointerEvent) => {
      const session = dragSessionRef.current;
      if (!session || session.pointerId !== event.pointerId) return;
      finishDrag();
    };
    const onBlur = () => finishDrag();
    window.addEventListener("pointermove", onMove, { passive: false });
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onCancel);
    window.addEventListener("blur", onBlur);
    return () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onCancel);
      window.removeEventListener("blur", onBlur);
    };
  }, [items, itemId, childrenByParent]);

  return {
    listRef,
    orderedNodes,
    dropTargetId,
    onDragHandlePointerDown,
    dragDisabledFor,
  };
}
