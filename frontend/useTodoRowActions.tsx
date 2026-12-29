import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type Dispatch,
  type SetStateAction,
} from "react";
import {
  CalendarCheck,
  CalendarPlus,
  PanelRightOpen,
  Pencil,
  Trash2,
} from "lucide-react";
import * as service from "./service";
import type { TodoItem, TodoSummary } from "./types";
import { canJoinMyDay, validateTodoTitle } from "./todos";
import type { TodoDetailTab, TodoDialog } from "./TodoPage";

/**
 * Row-level editing and write actions for the list tab: inline title edits,
 * completion toggles, the shared delete guard (confirm when children exist)
 * and the per-row action buttons.
 */
export function useTodoRowActions({
  items,
  itemsLoaded,
  completedItems,
  archivedItems,
  summary,
  byId,
  dialog,
  setDialog,
  run,
  detailId,
  setDetailId,
  myDaySelectedIds,
  todayKey,
  onToast,
  setError,
  busy,
  openDetail,
}: {
  items: TodoItem[];
  itemsLoaded: boolean;
  completedItems: TodoItem[] | null;
  archivedItems: TodoItem[] | null;
  summary: TodoSummary | null;
  byId: Map<string, TodoItem>;
  dialog: TodoDialog | null;
  setDialog: Dispatch<SetStateAction<TodoDialog | null>>;
  run: (fn: () => Promise<unknown>) => Promise<boolean>;
  detailId: string | null;
  setDetailId: Dispatch<SetStateAction<string | null>>;
  myDaySelectedIds: Set<string>;
  todayKey: string;
  onToast?: (message: string) => void;
  setError: (message: string) => void;
  busy: boolean;
  openDetail: (id: string, tab?: TodoDetailTab, seed?: TodoItem) => void;
}) {
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editDraft, setEditDraft] = useState("");
  // Read the draft from a ref so the row prop stays stable while the edit input
  // changes on every keystroke and memoized rows do not all re-render.
  const editDraftRef = useRef(editDraft);
  editDraftRef.current = editDraft;
  const saveEdit = useCallback(
    (item: TodoItem) => {
      const invalid = validateTodoTitle(editDraftRef.current);
      if (invalid) {
        setError(invalid);
        return;
      }
      const title = editDraftRef.current.trim();
      if (title === item.title) {
        setEditingId(null);
        return;
      }
      void run(() => service.updateTodo(item.id, { title })).then((ok) => {
        if (ok) setEditingId(null);
      });
    },
    [run],
  );
  const pendingDelete =
    dialog?.kind === "delete" ? (byId.get(dialog.id) ?? null) : null;
  useEffect(() => {
    if (itemsLoaded && dialog?.kind === "delete" && !byId.has(dialog.id)) {
      setDialog(null);
    }
  }, [byId, dialog, itemsLoaded]);
  const deleteItem = useCallback(
    (item: TodoItem) => {
      const hasChildren =
        items.some((candidate) => candidate.parent_id === item.id) ||
        (completedItems ?? []).some(
          (candidate) => candidate.parent_id === item.id,
        ) ||
        (archivedItems ?? []).some(
          (candidate) => candidate.parent_id === item.id,
        ) ||
        (summary?.children[item.id]?.total ?? 0) > 0;
      if (hasChildren && !(dialog?.kind === "delete" && dialog.id === item.id)) {
        setDialog({ kind: "delete", id: item.id });
        return;
      }
      setDialog(null);
      void run(async () => {
        await service.deleteTodo(item.id);
        if (detailId === item.id) setDetailId(null);
      });
    },
    [items, completedItems, archivedItems, summary, dialog, run, detailId],
  );

  const toggle = useCallback(
    (item: TodoItem) =>
      void run(() => service.setTodoDone(item.id, !item.done)),
    [run],
  );

  const toggleMyDayItem = useCallback(
    (item: TodoItem) => {
      const inMyDay = myDaySelectedIds.has(item.id);
      // 加入今天 writes today's date into the todo's planned_date (移出 clears
      // it); neither touches the deadline.
      void run(() =>
        service.updateTodo(item.id, {
          planned_date: inMyDay ? null : todayKey,
        }),
      ).then((ok) => {
        if (!ok) return;
        onToast?.(
          inMyDay
            ? `已移出我的今天：${item.title}`
            : `已加入我的今天，可在「日历」查看：${item.title}`,
        );
      });
    },
    [myDaySelectedIds, todayKey, run, onToast],
  );

  const rowActions = useCallback(
    (item: TodoItem, inMyDay: boolean) => (
      <div className="todo-actions">
        {canJoinMyDay(item) && (
          <button
            type="button"
            className="todo-my-day-toggle"
            aria-pressed={inMyDay}
            aria-label={
              inMyDay ? `移出今天：${item.title}` : `加入今天：${item.title}`
            }
            data-tip={
              inMyDay
                ? "移出今天只清除计划日期，不改截止日期"
                : "把计划日期设为今天，不改截止日期"
            }
            disabled={busy}
            onClick={() => toggleMyDayItem(item)}
          >
            {inMyDay ? <CalendarCheck size={13} /> : <CalendarPlus size={13} />}
          </button>
        )}
        <button
          type="button"
          aria-label="打开详情"
          disabled={busy}
          onClick={() => openDetail(item.id)}
        >
          <PanelRightOpen size={13} />
        </button>
        <button
          type="button"
          aria-label="编辑标题"
          disabled={busy}
          onClick={() => {
            setEditingId(item.id);
            setEditDraft(item.title);
            setError("");
          }}
        >
          <Pencil size={13} />
        </button>
        <button
          type="button"
          aria-label="删除待办"
          disabled={busy}
          onClick={() => deleteItem(item)}
        >
          <Trash2 size={13} />
        </button>
      </div>
    ),
    [busy, toggleMyDayItem, openDetail, deleteItem],
  );

  return {
    editingId,
    setEditingId,
    editDraft,
    setEditDraft,
    saveEdit,
    pendingDelete,
    deleteItem,
    toggle,
    toggleMyDayItem,
    rowActions,
  };
}

export type TodoRowActions = ReturnType<typeof useTodoRowActions>;
