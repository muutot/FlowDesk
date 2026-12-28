import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { PointerEvent as ReactPointerEvent } from "react";
import { GripVertical, Star } from "lucide-react";
import {
  myDayEstimatedMinutes,
  reorderTargetForKey,
  sameIdOrder,
} from "./myDay";
import { refreshTip } from "./tip";
import type { TodoChildStat, TodoItem } from "./types";
import { Panel, Note } from "./components";
import {
  buildTodoTree,
  canJoinMyDay,
  dueState,
  formatDueLabel,
  reorderByTargetIndex,
  todoStats,
} from "./todos";

const MY_DAY_HINT =
  "这是本地当天选择；加入和移出都不会修改截止日期，未做完的选择次日进入待整理。拖动条目左侧的手柄调整执行顺序，也可聚焦手柄后按 ↑ / ↓。";
const DUE_HINT = "截止日期算到当天结束；填了截止时间的条目过了那一刻即算逾期。";

type WorkbenchProps = {
  items: TodoItem[];
  /** Finished-today count from the backend summary; archived rows are not
   *  loaded in normal views, so `todoStats(items)` alone would read zero. */
  doneToday?: number;
  /** Direct-child counts including archived children. */
  childStats?: Record<string, TodoChildStat>;
  onOpen: (item: TodoItem) => void;
  busy?: boolean;
  selectedIds?: string[];
  onToggleJoin?: (id: string) => void;
  onComplete?: (id: string) => void;
  selectedItems?: TodoItem[];
  leftoverItems?: TodoItem[];
  focusIds?: string[];
  leftoverFrom?: string | null;
  clockBack?: boolean;
  onToggleSelect?: (id: string) => void;
  onToggleFocus?: (id: string) => void;
  onReorder?: (id: string, targetIndex: number) => void;
  onPromote?: (id: string) => void;
  onDismiss?: (id: string) => void;
};

/**
 * The to-do tab's landing view: today's chosen work first, then what is due.
 * Input statistics deliberately stay out of here — the same numbers are the
 * whole point of the 总览 page, and duplicating them pushed the actual todos
 * below the fold.
 */
export default function TodoWorkbench({
  items,
  doneToday,
  childStats,
  onOpen,
  busy = false,
  selectedIds = [],
  onToggleJoin,
  onComplete,
  selectedItems = [],
  leftoverItems = [],
  focusIds = [],
  leftoverFrom = null,
  clockBack = false,
  onToggleSelect,
  onToggleFocus,
  onReorder,
  onPromote,
  onDismiss,
}: WorkbenchProps) {
  const stats = todoStats(items);
  const tree = buildTodoTree(items);
  // Cards and due panels share one row set: both only count top-level rows so
  // a child due date cannot appear in a card without a row in the panel below.
  // Active and done-today totals stay item-wide (children included).
  const rootStats = todoStats(tree.map(({ parent }) => parent));
  const now = new Date();
  const dueToday = tree.filter(({ parent }) => {
    if (parent.done) return false;
    const state = dueState(parent, now);
    return state === "overdue" || state === "today";
  });
  const upcoming = tree
    .filter(({ parent }) => {
      if (parent.done) return false;
      const state = dueState(parent, now);
      return state === "soon" || state === "later";
    })
    .slice(0, 5);

  const selectedMinutes = myDayEstimatedMinutes(selectedItems);
  const selectedLabel = `我的今天 ${selectedItems.length} 条，预估 ${selectedMinutes} 分钟`;
  // The webview's window-drag layer listens on window-level pointer events, so
  // My Today reordering uses the same stream as the detail panel's sub-item
  // drag: capture on the persistent list node, preview with a small threshold,
  // and commit one target index on release.
  const [dragOrder, setDragOrder] = useState<string[] | null>(null);
  const [dropTargetId, setDropTargetId] = useState<string | null>(null);
  const [draggingHandleId, setDraggingHandleId] = useState<string | null>(null);
  const [reorderStatus, setReorderStatus] = useState("");
  const draggingId = useRef<string | null>(null);
  const dragOrderRef = useRef<string[] | null>(null);
  const dragPointerId = useRef<number | null>(null);
  const dragStartY = useRef(0);
  const dragActive = useRef(false);
  const savedOrderRef = useRef<string[]>([]);
  const listRef = useRef<HTMLUListElement | null>(null);
  const tipSyncRef = useRef(false);
  const currentIds = selectedItems.map((entry) => entry.id);
  const currentIdsRef = useRef<string[]>(currentIds);
  currentIdsRef.current = currentIds;

  const announceReorder = (title: string, index: number, total: number) => {
    setReorderStatus(`已将「${title}」移到第 ${index + 1} 项，共 ${total} 项`);
  };

  const finishDrag = (cancel = false) => {
    const dragged = draggingId.current;
    const next = dragOrderRef.current;
    const list = listRef.current;
    const pointerId = dragPointerId.current;
    if (dragged === null && pointerId === null) return;
    draggingId.current = null;
    dragOrderRef.current = null;
    dragPointerId.current = null;
    dragActive.current = false;
    setDraggingHandleId(null);
    setDropTargetId(null);
    setDragOrder(null);
    if (list && pointerId !== null) {
      try {
        if (list.hasPointerCapture(pointerId))
          list.releasePointerCapture(pointerId);
      } catch {
        // Capture may already be released by the browser.
      }
    }
    if (cancel || !dragged || !next) return;
    // A mid-drag selection change (for example a second touch removing a row)
    // invalidates the pointer-down baseline; its target index would land
    // somewhere else, so drop the gesture instead of committing it.
    if (!sameIdOrder(currentIdsRef.current, savedOrderRef.current)) return;
    const before = savedOrderRef.current;
    if (sameIdOrder(next, before)) return;
    const targetIndex = next.indexOf(dragged);
    if (targetIndex < 0 || targetIndex >= currentIdsRef.current.length) return;
    const title =
      selectedItems.find((entry) => entry.id === dragged)?.title ?? dragged;
    announceReorder(title, targetIndex, currentIdsRef.current.length);
    onReorder?.(dragged, targetIndex);
  };

  const dragRowIndexAt = (clientY: number, rows: HTMLElement[]): number => {
    for (let index = 0; index < rows.length; index++) {
      const rect = rows[index].getBoundingClientRect();
      if (clientY >= rect.top && clientY <= rect.bottom) return index;
    }
    return -1;
  };

  const onDragHandlePointerDown = (
    event: ReactPointerEvent<HTMLButtonElement>,
    item: TodoItem,
  ) => {
    if (
      event.button !== 0 ||
      busy ||
      selectedItems.length < 2 ||
      draggingId.current
    )
      return;
    event.preventDefault();
    event.stopPropagation();
    const list = listRef.current;
    if (!list) return;
    list.setPointerCapture(event.pointerId);
    dragPointerId.current = event.pointerId;
    dragStartY.current = event.clientY;
    dragActive.current = false;
    draggingId.current = item.id;
    savedOrderRef.current = currentIdsRef.current;
    dragOrderRef.current = null;
    setDraggingHandleId(item.id);
    setDragOrder(null);
    setDropTargetId(null);
  };

  // Window listeners see the whole gesture even if the preview reorders rows
  // or the WebView retargets pointer events.
  useEffect(() => {
    const onMove = (event: PointerEvent) => {
      const dragged = draggingId.current;
      const list = listRef.current;
      if (!dragged || !list || dragPointerId.current !== event.pointerId)
        return;
      if (!sameIdOrder(currentIdsRef.current, savedOrderRef.current)) {
        finishDrag(true);
        return;
      }
      if (
        !dragActive.current &&
        Math.abs(event.clientY - dragStartY.current) < 4
      )
        return;
      dragActive.current = true;
      const rows = Array.from(
        list.querySelectorAll<HTMLElement>("li.todo-my-day-row[data-todo-id]"),
      );
      const targetIndex = dragRowIndexAt(event.clientY, rows);
      if (targetIndex < 0) return;
      const next = reorderByTargetIndex(
        savedOrderRef.current,
        dragged,
        targetIndex,
      );
      // Highlight the row at the new slot (the dragged row after the preview
      // re-renders) instead of the pre-reorder row under the pointer, which
      // would flip the highlight on the next move.
      setDropTargetId(next[targetIndex] ?? null);
      if (next.some((id, index) => id !== dragOrderRef.current?.[index])) {
        dragOrderRef.current = next;
        setDragOrder(next);
      }
    };
    const onUp = (event: PointerEvent) => {
      if (dragPointerId.current !== event.pointerId) return;
      event.preventDefault();
      finishDrag();
    };
    // In WebView2 a native gesture can emit pointercancel before pointerup;
    // treat it as a release, not an abort, so slight movement never drops a drag.
    const onCancel = (event: PointerEvent) => {
      if (dragPointerId.current !== event.pointerId) return;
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
  }, [selectedItems, busy, onReorder]);

  // A keyboard reorder moves the focused handle; once the new row order is in
  // the DOM, re-anchor the focus tooltip to the handle's new position.
  useLayoutEffect(() => {
    if (!tipSyncRef.current) return;
    tipSyncRef.current = false;
    refreshTip();
  }, [selectedItems]);

  const dragRank = dragOrder
    ? new Map(dragOrder.map((id, index) => [id, index]))
    : null;
  const orderedSelected = dragRank
    ? [...selectedItems].sort(
        (a, b) =>
          (dragRank.get(a.id) ?? Number.MAX_SAFE_INTEGER) -
          (dragRank.get(b.id) ?? Number.MAX_SAFE_INTEGER),
      )
    : selectedItems;

  const row = (
    { parent, children }: (typeof tree)[number],
    dueActions = false,
  ) => {
    const state = dueState(parent);
    const childStat = childStats?.[parent.id];
    const childTotal = childStat ? childStat.total : children.length;
    const childDone = childStat
      ? childStat.done
      : children.filter((c) => c.done).length;
    const ratio = childTotal > 0 ? childDone / childTotal : 0;
    return (
      <li key={parent.id} className="todo-row">
        <div
          className="todo-body"
          role="button"
          tabIndex={0}
          onClick={() => onOpen(parent)}
          onKeyDown={(e) => {
            if (e.key === "Enter" || e.key === " ") {
              e.preventDefault();
              onOpen(parent);
            }
          }}
        >
          <b>{parent.title}</b>
          <small>
            {parent.due_date && (
              <span className={"todo-due " + state}>
                {formatDueLabel(parent)}
              </span>
            )}
            {childTotal > 0 && (
              <span className="todo-child-count">
                {childDone}/{childTotal} 子项
              </span>
            )}
            {parent.tags.map((tag) => (
              <span key={tag} className="todo-tag">
                {tag}
              </span>
            ))}
          </small>
        </div>
        {childTotal > 0 && (
          <span className="todo-mini-bar" aria-hidden="true">
            <i style={{ width: `${ratio * 100}%` }} />
          </span>
        )}
        {parent.priority > 0 && (
          <span
            className={"todo-priority-dot p" + parent.priority}
            aria-label={`优先级 ${parent.priority}`}
          />
        )}
        {dueActions && (
          <span className="todo-workbench-actions">
            <button
              type="button"
              aria-pressed={selectedIds.includes(parent.id)}
              aria-label={`${selectedIds.includes(parent.id) ? "移出今天" : "加入今天"}：${parent.title}`}
              data-tip="只改本地今天选择，不改截止日期"
              disabled={busy || !canJoinMyDay(parent)}
              onClick={() => onToggleJoin?.(parent.id)}
            >
              {selectedIds.includes(parent.id) ? "移出今天" : "加入今天"}
            </button>
            <button
              type="button"
              aria-label={`标记为已完成：${parent.title}`}
              data-tip="完成会保留截止记录；重复任务按现有规则生成下一实例"
              disabled={busy}
              onClick={() => onComplete?.(parent.id)}
            >
              完成
            </button>
          </span>
        )}
      </li>
    );
  };

  const choiceRow = (
    item: TodoItem,
    mode: "selected" | "leftover",
    index = 0,
    total = 0,
  ) => (
    <li
      key={item.id}
      data-todo-id={mode === "selected" ? item.id : undefined}
      className={
        "todo-row todo-my-day-row" +
        (mode === "selected" && dropTargetId === item.id ? " drop-target" : "")
      }
    >
      {mode === "selected" && (
        <button
          type="button"
          className="todo-drag-handle"
          aria-label={`拖动排序：${item.title}，第 ${index + 1} 项，共 ${total} 项`}
          aria-keyshortcuts="ArrowUp ArrowDown"
          data-tip="按住拖动排序，或聚焦后按 ↑ / ↓ 调整"
          data-window-drag-block
          data-todo-drag-pointer={
            draggingHandleId === item.id ? "true" : undefined
          }
          draggable={false}
          disabled={busy || total < 2}
          onPointerDown={(e) => onDragHandlePointerDown(e, item)}
          onKeyDown={(e) => {
            if (e.key !== "ArrowUp" && e.key !== "ArrowDown") return;
            e.preventDefault();
            if (draggingId.current || busy || total < 2 || !onReorder) return;
            const targetIndex = reorderTargetForKey(index, e.key, total);
            if (targetIndex === null) {
              setReorderStatus(
                `「${item.title}」已在${e.key === "ArrowUp" ? "最前" : "最后"}`,
              );
              return;
            }
            tipSyncRef.current = true;
            announceReorder(item.title, targetIndex, total);
            onReorder(item.id, targetIndex);
          }}
        >
          <GripVertical size={13} aria-hidden="true" />
        </button>
      )}
      <button
        type="button"
        className="todo-body todo-my-day-body"
        aria-label={`打开待办：${item.title}${mode === "selected" && focusIds.includes(item.id) ? "，今日重点" : ""}`}
        onClick={() => onOpen(item)}
      >
        {mode === "selected" && focusIds.includes(item.id) && (
          <Star
            size={11}
            className="todo-my-day-focus"
            aria-hidden="true"
            fill="currentColor"
          />
        )}
        <b>{item.title}</b>
        {item.due_date && (
          <small>
            <span className={"todo-due " + dueState(item)}>
              {formatDueLabel(item)}
            </span>
          </small>
        )}
      </button>
      <span className="todo-my-day-actions">
        {mode === "selected" ? (
          <>
            <button
              type="button"
              aria-pressed={focusIds.includes(item.id)}
              aria-label={`${focusIds.includes(item.id) ? "取消今日重点" : "设为今日重点"}：${item.title}`}
              data-tip="最多选三项重点"
              onClick={() => onToggleFocus?.(item.id)}
            >
              重点
            </button>
            <button
              type="button"
              aria-label={`移出今天：${item.title}`}
              data-tip="只移除当天选择，不改截止日期"
              onClick={() => onToggleSelect?.(item.id)}
            >
              移出
            </button>
          </>
        ) : (
          <>
            <button
              type="button"
              aria-label={`加入今天：${item.title}`}
              data-tip="加入今天，不改截止日期"
              onClick={() => onPromote?.(item.id)}
            >
              加入今天
            </button>
            <button
              type="button"
              aria-label={`不再提醒：${item.title}`}
              onClick={() => onDismiss?.(item.id)}
            >
              忽略
            </button>
          </>
        )}
      </span>
    </li>
  );

  return (
    <>
      <div className="todo-overview session-overview">
        <div>
          <span>待完成</span>
          <strong>
            {stats.active}
            <small>条</small>
          </strong>
        </div>
        <div>
          <span>今天到期</span>
          <strong>
            {rootStats.dueToday}
            <small>条</small>
          </strong>
        </div>
        <div>
          <span>已过期</span>
          <strong>
            {rootStats.overdue}
            <small>条</small>
          </strong>
        </div>
        <div>
          <span>今天完成</span>
          <strong>
            {doneToday ?? stats.doneToday}
            <small>条</small>
          </strong>
        </div>
      </div>

      <div className="todo-my-day-grid">
        <Panel
          title="我的今天"
          eyebrow="MY TODAY"
          hint={MY_DAY_HINT}
          action={
            <span className="panel-tag" aria-label={selectedLabel}>
              {selectedItems.length} 条 · 预估 {selectedMinutes} 分钟
            </span>
          }
        >
          {selectedItems.length === 0 ? (
            <p className="todo-hint">从清单或下方到期条目挑选今天要做的事。</p>
          ) : (
            <ul
              className={
                "todo-list" + (draggingHandleId ? " todo-list-dragging" : "")
              }
              ref={listRef}
            >
              {orderedSelected.map((item, index) =>
                choiceRow(item, "selected", index, orderedSelected.length),
              )}
            </ul>
          )}
          <p className="todo-reorder-status" role="status" aria-live="polite">
            {reorderStatus}
          </p>
          {clockBack && (
            <Note>
              系统日期早于上次选择日期，已保留原选择；请检查日期设置。
            </Note>
          )}
        </Panel>
        {leftoverItems.length > 0 && (
          <Panel
            title="昨日待整理"
            eyebrow="CARRY OVER"
            action={
              <span className="panel-tag">{leftoverItems.length} 条</span>
            }
          >
            {leftoverFrom && (
              <p className="todo-hint">来自 {leftoverFrom}，需要你重新决定。</p>
            )}
            <ul className="todo-list">
              {leftoverItems.map((item) => choiceRow(item, "leftover"))}
            </ul>
          </Panel>
        )}
      </div>

      <div className="todo-due-grid">
        <Panel
          title="今天与逾期"
          eyebrow="DUE & OVERDUE"
          hint={DUE_HINT}
          action={<span className="panel-tag">{dueToday.length} 条</span>}
        >
          {dueToday.length === 0 ? (
            <p className="todo-hint">今天没有到期或逾期条目。</p>
          ) : (
            <ul className="todo-list">
              {dueToday.map((entry) => row(entry, true))}
            </ul>
          )}
        </Panel>
      </div>

      <Panel
        title="接下来"
        eyebrow="UP NEXT"
        action={<span className="panel-tag">{upcoming.length} 条</span>}
      >
        {upcoming.length === 0 ? (
          <p className="todo-hint">没有设置未来截止日期的待办。</p>
        ) : (
          <ul className="todo-list">{upcoming.map((entry) => row(entry))}</ul>
        )}
      </Panel>
    </>
  );
}
