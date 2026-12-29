import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type PointerEvent as ReactPointerEvent,
} from "react";
import * as service from "./service";
import type { TodoItem, TodoSummary } from "./types";
import {
  compareTodoBySavedOrder,
  isTodoRowDragTarget,
  reorderIdsByPosition,
  resolveTodoParentDrop,
  todoRowDropZone,
  type TodoParentCounts,
} from "./todos";
import type { TodoSortBy } from "./TodoPage";

export type TodoListDrag = {
  draggedId: string;
  active: boolean;
  /** Row highlighted as the new parent (dropped on its middle). */
  targetId: string | null;
  root: boolean;
  /** Sibling row the dragged row would be inserted before/after. */
  insertId: string | null;
  insertAfter: boolean;
};

export function useTodoListDrag({
  items,
  summary,
  sortBy,
  parentCounts,
  busy,
  completedView,
  editingId,
  run,
  onToast,
  onExpandParent,
}: {
  items: TodoItem[];
  summary: TodoSummary | null;
  sortBy: TodoSortBy;
  parentCounts: TodoParentCounts | null;
  busy: boolean;
  completedView: boolean;
  editingId: string | null;
  run: (fn: () => Promise<unknown>) => Promise<boolean>;
  onToast?: (message: string) => void;
  onExpandParent: (id: string) => void;
}) {
  // Drag from a row's blank area: capture the pointer on the list once the
  // gesture passes a small threshold, show an insertion line between siblings
  // or highlight a new parent, and commit one write on release.
  const [todoDragUi, setTodoDragUi] = useState<TodoListDrag | null>(null);
  const [reorderStatus, setReorderStatus] = useState("");
  const todoDragRef = useRef<{
    id: string;
    pointerId: number;
    startX: number;
    startY: number;
    active: boolean;
    targetKey: string | null;
  } | null>(null);
  const todoDragUiRef = useRef<TodoListDrag | null>(null);
  const listRef = useRef<HTMLUListElement | null>(null);
  const rootDropRef = useRef<HTMLDivElement | null>(null);
  const itemsRef = useRef(items);
  useEffect(() => {
    itemsRef.current = items;
  }, [items]);
  const summaryRef = useRef(summary);
  useEffect(() => {
    summaryRef.current = summary;
  }, [summary]);
  const sortByRef = useRef(sortBy);
  sortByRef.current = sortBy;
  const setTodoDragUiIfChanged = useCallback((next: TodoListDrag | null) => {
    const prev = todoDragUiRef.current;
    if (
      prev === next ||
      (prev &&
        next &&
        prev.draggedId === next.draggedId &&
        prev.active === next.active &&
        prev.targetId === next.targetId &&
        prev.root === next.root &&
        prev.insertId === next.insertId &&
        prev.insertAfter === next.insertAfter)
    )
      return;
    todoDragUiRef.current = next;
    setTodoDragUi(next);
  }, []);
  const moveTodoToParent = useCallback(
    async (id: string, parentId: string | null): Promise<boolean> => {
      const moved = itemsRef.current.find((entry) => entry.id === id);
      const target = parentId
        ? itemsRef.current.find((entry) => entry.id === parentId)
        : null;
      const ok = await run(() =>
        service.updateTodo(id, { parent_id: parentId }),
      );
      if (ok) {
        if (parentId) {
          onExpandParent(parentId);
          onToast?.(
            target
              ? `已移动到「${target.title}」下：${moved?.title ?? "待办"}`
              : `已修改父项：${moved?.title ?? "待办"}`,
          );
        } else {
          onToast?.(`已设为顶层待办：${moved?.title ?? "待办"}`);
        }
      }
      return ok;
    },
    [run, onToast, onExpandParent],
  );
  // Move a row before/after a sibling and persist the sibling group's order.
  // The normal list loads active rows only, so a child group with finished
  // siblings fetches its family first: the store rejects a partial order.
  const commitSiblingReorder = useCallback(
    async (
      draggedId: string,
      targetId: string,
      position: "before" | "after",
    ) => {
      const dragged = itemsRef.current.find((entry) => entry.id === draggedId);
      const target = itemsRef.current.find((entry) => entry.id === targetId);
      if (!dragged || !target || dragged.parent_id !== target.parent_id) return;
      const parentId = dragged.parent_id;
      void run(async () => {
        let siblings: string[];
        if (parentId === null) {
          siblings = itemsRef.current
            .filter((entry) => !entry.parent_id)
            .sort(compareTodoBySavedOrder)
            .map((entry) => entry.id);
        } else {
          const active = itemsRef.current
            .filter((entry) => entry.parent_id === parentId)
            .sort(compareTodoBySavedOrder);
          const total = summaryRef.current?.children[parentId]?.total;
          if (total === active.length) {
            siblings = active.map((entry) => entry.id);
          } else {
            const family = await service.getTodoSubtrees([parentId]);
            siblings = family
              .filter((entry) => entry.parent_id === parentId)
              .sort(compareTodoBySavedOrder)
              .map((entry) => entry.id);
          }
        }
        const next = reorderIdsByPosition(
          siblings,
          draggedId,
          targetId,
          position,
        );
        if (next.every((id, index) => id === siblings[index])) return;
        if (parentId === null) await service.reorderTopLevelTodos(next);
        else await service.reorderTodoChildren(parentId, next);
        const at = next.indexOf(draggedId);
        setReorderStatus(
          `已将「${dragged.title}」移到第 ${at + 1} 项，共 ${next.length} 项`,
        );
      });
    },
    [run],
  );
  const finishTodoDrag = useCallback(
    (commit: boolean) => {
      const drag = todoDragRef.current;
      const ui = todoDragUiRef.current;
      const list = listRef.current;
      todoDragRef.current = null;
      setTodoDragUiIfChanged(null);
      if (list && drag) {
        try {
          if (list.hasPointerCapture(drag.pointerId))
            list.releasePointerCapture(drag.pointerId);
        } catch {
          // Capture may already be released by the browser.
        }
      }
      if (!commit || !drag || !ui?.active) return;
      if (ui.insertId) {
        void commitSiblingReorder(
          drag.id,
          ui.insertId,
          ui.insertAfter ? "after" : "before",
        );
        return;
      }
      // Releasing over empty space is a cancel; only the root drop zone means
      // "move to top level".
      if (!ui.root && ui.targetId === null) return;
      const drop = resolveTodoParentDrop(
        itemsRef.current,
        drag.id,
        ui.root ? null : ui.targetId,
        parentCounts,
      );
      if (!drop) return;
      void moveTodoToParent(drop.itemId, drop.parentId);
    },
    [
      commitSiblingReorder,
      moveTodoToParent,
      parentCounts,
      setTodoDragUiIfChanged,
    ],
  );
  // Window listeners see the whole gesture even when pointer capture retargets
  // events to the list or the WebView retargets them.
  useEffect(() => {
    const onMove = (event: PointerEvent) => {
      const drag = todoDragRef.current;
      const list = listRef.current;
      if (!drag || !list || drag.pointerId !== event.pointerId) return;
      if (
        !drag.active &&
        Math.hypot(event.clientX - drag.startX, event.clientY - drag.startY) < 4
      )
        return;
      if (!drag.active) {
        drag.active = true;
        // Capture only once the gesture is a real drag: capturing on
        // pointerdown would retarget the click/double-click on the row.
        try {
          if (!list.hasPointerCapture(event.pointerId))
            list.setPointerCapture(event.pointerId);
        } catch {
          // Capture can be refused once the pointer is gone; the window
          // listeners still see the gesture.
        }
      }
      event.preventDefault();
      const hit = document.elementFromPoint(event.clientX, event.clientY);
      let root = false;
      let targetId: string | null = null;
      let insertId: string | null = null;
      let insertAfter = false;
      if (hit && rootDropRef.current?.contains(hit)) {
        root = true;
      } else {
        const row = hit?.closest?.("li.todo-row[data-todo-id]") as
          | HTMLElement
          | null;
        const rowId =
          row && list.contains(row) ? (row.dataset.todoId ?? null) : null;
        if (row && rowId && rowId !== drag.id) {
          const dragged = itemsRef.current.find(
            (entry) => entry.id === drag.id,
          );
          const sameParent =
            (row.dataset.todoParent ?? "") === (dragged?.parent_id ?? "");
          const rect = row.getBoundingClientRect();
          const zone =
            sameParent && sortByRef.current === "smart"
              ? todoRowDropZone(event.clientY, rect.top, rect.height)
              : "child";
          if (zone === "before" || zone === "after") {
            insertId = rowId;
            insertAfter = zone === "after";
          } else {
            targetId = rowId;
          }
        }
      }
      // Only re-validate when the hovered row or zone changes; pointermove
      // fires often and the parent checks walk the whole list.
      const targetKey = `${root ? "root" : ""}|${insertId ?? ""}|${
        insertId && insertAfter ? "after" : "before"
      }|${targetId ?? ""}`;
      if (drag.targetKey === targetKey) return;
      drag.targetKey = targetKey;
      const drop = root
        ? resolveTodoParentDrop(itemsRef.current, drag.id, null, parentCounts)
        : targetId !== null
          ? resolveTodoParentDrop(
              itemsRef.current,
              drag.id,
              targetId,
              parentCounts,
            )
          : null;
      setTodoDragUiIfChanged({
        draggedId: drag.id,
        active: true,
        targetId: !root && drop !== null ? targetId : null,
        root: root && drop !== null,
        insertId,
        insertAfter: insertId !== null && insertAfter,
      });
    };
    const onUp = (event: PointerEvent) => {
      const drag = todoDragRef.current;
      if (!drag || drag.pointerId !== event.pointerId) return;
      // A plain click on the row must still reach its expand/double-click
      // handler; only a real drag swallows the release.
      if (drag.active) event.preventDefault();
      finishTodoDrag(true);
    };
    // In WebView2 a native gesture can emit pointercancel before pointerup;
    // treat it as a release so slight movement never drops a drag.
    const onCancel = (event: PointerEvent) => {
      const drag = todoDragRef.current;
      if (!drag || drag.pointerId !== event.pointerId) return;
      finishTodoDrag(true);
    };
    const onBlur = () => finishTodoDrag(true);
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
  }, [finishTodoDrag, parentCounts, setTodoDragUiIfChanged]);
  const onRowPointerDown = (
    event: ReactPointerEvent<HTMLLIElement>,
    item: TodoItem,
  ) => {
    if (
      event.button !== 0 ||
      busy ||
      completedView ||
      editingId === item.id ||
      todoDragRef.current ||
      !isTodoRowDragTarget(event.target)
    )
      return;
    const list = listRef.current;
    if (!list) return;
    todoDragRef.current = {
      id: item.id,
      pointerId: event.pointerId,
      startX: event.clientX,
      startY: event.clientY,
      active: false,
      targetKey: null,
    };
    setTodoDragUiIfChanged({
      draggedId: item.id,
      active: false,
      targetId: null,
      root: false,
      insertId: null,
      insertAfter: false,
    });
  };

  // The handler declaration stays inline (drag tests anchor on it); this memo
  // wrapper gives the rows a stable prop reference across unrelated renders.
  const onRowPointerDownRef = useRef(onRowPointerDown);
  onRowPointerDownRef.current = onRowPointerDown;
  const rowPointerDown = useCallback(
    (event: ReactPointerEvent<HTMLLIElement>, item: TodoItem) =>
      onRowPointerDownRef.current(event, item),
    [],
  );
  return {
    todoDragUi,
    reorderStatus,
    listRef,
    rootDropRef,
    rowPointerDown,
  };
}

export type TodoListDragControls = ReturnType<typeof useTodoListDrag>;
