import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { PointerEvent as ReactPointerEvent } from "react";
import { Check, GripVertical, Star } from "lucide-react";
import { myDayEstimatedMinutes } from "./myDay";
import {
  cacheDragRowRects,
  commitDragSession,
  moveDragSession,
  reorderKeyAction,
  startDragSession,
  type DragRowRect,
  type DragSession,
} from "./reorderGesture";
import { refreshTip } from "./tip";
import type { TodoChildStat, TodoItem } from "./types";
import { MyDaySessionBar } from "./MyDaySessionBar";
import type { TaskSessionsController } from "./useTaskSessions";
import { Panel, Note } from "./components";
import {
  buildTodoTree,
  canJoinMyDay,
  dueState,
  formatDueLabel,
  todoStats,
} from "./todos";

const MY_DAY_HINT =
  "加入今天会把条目的计划日期设为当天并随条目保存，移出只清除计划日期，都不会修改截止日期；已完成的条目保留在「我的今天」并显示删除线；未做完的次日进入「昨日待整理」。拖动条目左侧的手柄调整执行顺序，也可聚焦手柄后按 ↑ / ↓。";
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
  /** Optional task timing controller for inline My Day row controls. */
  taskSessions?: TaskSessionsController;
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
  taskSessions,
}: WorkbenchProps) {
  // dueState has minute resolution, so a minute bucket keeps memoization
  // effective during drag crossings and other local state updates while still
  // rolling deadlines over without waiting for an items reload.
  const nowMinute = Math.floor(Date.now() / 60_000);
  const { stats, tree, rootStats, dueToday, upcoming } = useMemo(() => {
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
    return { stats, tree, rootStats, dueToday, upcoming };
  }, [items, nowMinute]);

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
  const dragSessionRef = useRef<DragSession | null>(null);
  const dragRectsRef = useRef<DragRowRect[]>([]);
  const listRef = useRef<HTMLUListElement | null>(null);
  const tipSyncRef = useRef(false);
  const currentIds = selectedItems.map((entry) => entry.id);
  const currentIdsRef = useRef<string[]>(currentIds);
  currentIdsRef.current = currentIds;

  const announceReorder = (title: string, index: number, total: number) => {
    setReorderStatus(`已将「${title}」移到第 ${index + 1} 项，共 ${total} 项`);
  };

  const finishDrag = (cancel = false) => {
    const session = dragSessionRef.current;
    if (!session) return;
    dragSessionRef.current = null;
    dragRectsRef.current = [];
    setDraggingHandleId(null);
    setDropTargetId(null);
    setDragOrder(null);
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
    // A mid-drag selection change (for example a second touch removing a row)
    // invalidates the pointer-down baseline; its target index would land
    // somewhere else, so drop the gesture instead of committing it.
    const commit = commitDragSession(session, {
      cancelled: cancel,
      currentIds: currentIdsRef.current,
    });
    if (commit.kind !== "commit") return;
    const title =
      selectedItems.find((entry) => entry.id === commit.draggedId)?.title ??
      commit.draggedId;
    announceReorder(title, commit.targetIndex, currentIdsRef.current.length);
    onReorder?.(commit.draggedId, commit.targetIndex);
  };

  const onDragHandlePointerDown = (
    event: ReactPointerEvent<HTMLButtonElement>,
    item: TodoItem,
  ) => {
    if (
      event.button !== 0 ||
      busy ||
      selectedItems.length < 2 ||
      dragSessionRef.current
    )
      return;
    event.preventDefault();
    event.stopPropagation();
    const list = listRef.current;
    if (!list) return;
    list.setPointerCapture(event.pointerId);
    // The preview reorders rows, so measure the pointer-down layout once and
    // map every pointermove against those stable slot rectangles.
    dragRectsRef.current = cacheDragRowRects(
      list.querySelectorAll<HTMLElement>("li.todo-my-day-row[data-todo-id]"),
    );
    dragSessionRef.current = startDragSession({
      draggedId: item.id,
      pointerId: event.pointerId,
      startY: event.clientY,
      order: currentIdsRef.current,
    });
    setDraggingHandleId(item.id);
    setDragOrder(null);
    setDropTargetId(null);
  };

  // Window listeners see the whole gesture even if the preview reorders rows
  // or the WebView retargets pointer events.
  useEffect(() => {
    let frame: number | null = null;
    let pending: { pointerId: number; clientY: number } | null = null;
    const applyMove = (move: { pointerId: number; clientY: number }) => {
      const session = dragSessionRef.current;
      if (!session) return;
      const outcome = moveDragSession(session, {
        pointerId: move.pointerId,
        clientY: move.clientY,
        currentIds: currentIdsRef.current,
        rows: dragRectsRef.current,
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
      // Highlight the row at the new slot (the dragged row after the preview
      // re-renders) instead of the pre-reorder row under the pointer, which
      // would flip the highlight on the next move.
      setDropTargetId(outcome.targetId);
      if (outcome.orderChanged) setDragOrder(outcome.order);
    };
    const onMove = (event: PointerEvent) => {
      if (!dragSessionRef.current) return;
      pending = { pointerId: event.pointerId, clientY: event.clientY };
      if (frame !== null) return;
      frame = requestAnimationFrame(() => {
        frame = null;
        const move = pending;
        pending = null;
        if (move) applyMove(move);
      });
    };
    const flushPending = () => {
      if (frame !== null) {
        cancelAnimationFrame(frame);
        frame = null;
      }
      const move = pending;
      pending = null;
      if (move) applyMove(move);
    };
    const onUp = (event: PointerEvent) => {
      const session = dragSessionRef.current;
      if (!session || session.pointerId !== event.pointerId) return;
      event.preventDefault();
      flushPending();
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
      if (frame !== null) cancelAnimationFrame(frame);
      pending = null;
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
              data-tip="把计划日期设为今天，不改截止日期"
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
        (item.done ? " done" : "") +
        (mode === "selected" && dropTargetId === item.id ? " drop-target" : "")
      }
    >
      {mode === "selected" &&
        (item.done ? (
          // Completed rows stay in 我的今天 with the shared `.done` strike
          // styling; a static check replaces the drag handle because only
          // unfinished rows can be reordered.
          <span className="todo-check todo-my-day-done" aria-hidden="true">
            <Check size={12} />
          </span>
        ) : (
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
              const action = reorderKeyAction({
                key: e.key,
                index,
                total,
                title: item.title,
                busy,
                dragging: dragSessionRef.current !== null,
                canReorder: onReorder !== undefined,
              });
              if (action.status === "ignore" || action.status === "blocked")
                return;
              if (action.status === "boundary") {
                setReorderStatus(action.message);
                return;
              }
              if (!onReorder) return;
              tipSyncRef.current = true;
              announceReorder(item.title, action.targetIndex, total);
              onReorder(item.id, action.targetIndex);
            }}
          >
            <GripVertical size={13} aria-hidden="true" />
          </button>
        ))}
      <button
        type="button"
        className="todo-body todo-my-day-body"
        aria-label={`打开待办：${item.title}${item.done ? "，已完成" : mode === "selected" && focusIds.includes(item.id) ? "，今日重点" : ""}`}
        onClick={() => onOpen(item)}
      >
        {mode === "selected" && !item.done && focusIds.includes(item.id) && (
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
            {!item.done && (
              <button
                type="button"
                aria-pressed={focusIds.includes(item.id)}
                aria-label={`${focusIds.includes(item.id) ? "取消今日重点" : "设为今日重点"}：${item.title}`}
                data-tip="最多选三项重点"
                onClick={() => onToggleFocus?.(item.id)}
              >
                重点
              </button>
            )}
            <button
              type="button"
              aria-label={`移出今天：${item.title}`}
              data-tip="清除计划日期，不改截止日期"
              disabled={busy}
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
              data-tip="把计划日期设为今天，不改截止日期"
              disabled={busy}
              onClick={() => onPromote?.(item.id)}
            >
              加入今天
            </button>
            <button
              type="button"
              aria-label={`不再提醒：${item.title}`}
              data-tip="清除计划日期，不再进入待整理"
              disabled={busy}
              onClick={() => onDismiss?.(item.id)}
            >
              忽略
            </button>
          </>
        )}
      </span>
      <MyDaySessionBar item={item} controller={taskSessions} />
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
