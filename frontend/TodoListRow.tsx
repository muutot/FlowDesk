import {
  memo,
  type ReactNode,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { Check, ChevronDown, ChevronRight, X } from "lucide-react";
import type { TodoItem } from "./types";
import { TODO_TITLE_MAX, isTodoRowDoubleClickTarget, type DueState } from "./todos";

export type TodoListRowProps = {
  item: TodoItem;
  childTotal: number;
  childDone: number;
  ratio: number;
  due: DueState;
  dueLabel: string;
  inMyDay: boolean;
  canExpand: boolean;
  canDoubleExpand: boolean;
  expanded: boolean;
  expandLabel: string;
  editing: boolean;
  editDraft: string;
  busy: boolean;
  childViewHidden: boolean;
  draggable: boolean;
  dragDrop: "child" | "before" | "after" | undefined;
  dragging: boolean;
  dropLabel: boolean;
  onRowPointerDown: (
    event: ReactPointerEvent<HTMLLIElement>,
    item: TodoItem,
  ) => void;
  toggleParent: (id: string) => void;
  toggle: (item: TodoItem) => void;
  saveEdit: (item: TodoItem) => void;
  setEditDraft: (value: string) => void;
  setEditingId: (id: string | null) => void;
  openDetail: (
    id: string,
    tab?: "detail" | "subs" | "progress" | "meetings",
  ) => void;
  rowActions: (item: TodoItem, inMyDay: boolean) => ReactNode;
};

/**
 * One list row isolated behind React.memo: unrelated TodoPage state (search
 * box text, dialogs, drag hover on other rows) re-renders only the rows whose
 * copied props actually changed.
 */
export const TodoListRow = memo(function TodoListRow({
  item,
  childTotal,
  childDone,
  ratio,
  due,
  dueLabel,
  inMyDay,
  canExpand,
  canDoubleExpand,
  expanded,
  expandLabel,
  editing,
  editDraft,
  busy,
  childViewHidden,
  draggable,
  dragDrop,
  dragging,
  dropLabel,
  onRowPointerDown,
  toggleParent,
  toggle,
  saveEdit,
  setEditDraft,
  setEditingId,
  openDetail,
  rowActions,
}: TodoListRowProps) {
  return (
    <li
      key={item.id}
      data-todo-id={item.id}
      data-todo-parent={item.parent_id ?? ""}
      data-todo-draggable={draggable ? "true" : undefined}
      data-todo-drop={dragDrop}
      data-todo-dragging={dragging ? "true" : undefined}
      data-window-drag-block
      className={"todo-row" + (item.done ? " done" : "")}
      onPointerDown={(e) => onRowPointerDown(e, item)}
      onMouseDown={
        canDoubleExpand
          ? (e) => {
              // Chromium starts word selection on the second mousedown,
              // before dblclick fires; cancel only that second press.
              if (e.detail > 1 && isTodoRowDoubleClickTarget(e.target))
                e.preventDefault();
            }
          : undefined
      }
      onDoubleClick={
        canDoubleExpand
          ? (e) => {
              if (!isTodoRowDoubleClickTarget(e.target)) return;
              e.preventDefault();
              toggleParent(item.id);
            }
          : undefined
      }
    >
      {canExpand && (
        <button
          type="button"
          className="todo-expand"
          aria-label={expandLabel}
          data-tip={expandLabel}
          aria-expanded={expanded}
          disabled={busy}
          onClick={() => toggleParent(item.id)}
        >
          {expanded ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
        </button>
      )}
      <button
        type="button"
        className="todo-check"
        aria-pressed={item.done}
        aria-label={item.done ? "标记为未完成" : "标记为已完成"}
        disabled={busy}
        onClick={() => toggle(item)}
      >
        {item.done && <Check size={13} />}
      </button>
      {editing ? (
        <form
          className="todo-edit"
          onSubmit={(e) => {
            e.preventDefault();
            saveEdit(item);
          }}
        >
          <input
            autoFocus
            aria-label="编辑待办内容"
            maxLength={TODO_TITLE_MAX}
            value={editDraft}
            onChange={(e) => setEditDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape") setEditingId(null);
            }}
          />
          <button type="submit" aria-label="保存标题" disabled={busy}>
            <Check size={13} />
          </button>
          <button
            type="button"
            aria-label="取消修改"
            onClick={() => setEditingId(null)}
          >
            <X size={13} />
          </button>
        </form>
      ) : (
        <div className="todo-body">
          <b>{item.title}</b>
          <small>
            {item.due_date && (
              <span className={"todo-due " + due}>
                {dueLabel}
              </span>
            )}
            {childTotal > 0 && (
              <span className="todo-child-count">
                {childDone}/{childTotal}
                {childViewHidden && " · 已隐藏"}
              </span>
            )}
            {item.tags.map((tag) => (
              <span key={tag} className="todo-tag">
                {tag}
              </span>
            ))}
          </small>
        </div>
      )}
      {childTotal > 0 && !editing && (
        <span className="todo-mini-bar" aria-hidden="true">
          <i style={{ width: `${ratio * 100}%` }} />
        </span>
      )}
      {dropLabel && <span className="todo-drop-label">松开设为子项</span>}
      {item.priority > 0 && (
        <span className={"todo-priority-dot p" + item.priority} />
      )}
      {!editing && (
        <>
          {/* With progress notes this button is the shortcut to the 进展
              tab, so its label says what it carries instead of "详情". */}
          {item.progress.length > 0 && (
            <button
              type="button"
              className="todo-open"
              aria-label={`查看 ${item.progress.length} 条进展`}
              onClick={() => openDetail(item.id, "progress")}
            >
              {item.progress.length} 条进展
            </button>
          )}
          {rowActions(item, inMyDay)}
        </>
      )}
    </li>
  );
});
