import type { ReactPortal, RefObject } from "react";
import { createPortal } from "react-dom";
import { Check, X } from "lucide-react";
import { useModalFocus } from "./modalFocus";
import type { TodoItem } from "./types";
import { MEETING_TODO_LINKS_MAX } from "./meetings";

/** Mounts the shared modal focus contract for the meeting todo picker portal. */
export function MeetingTodoPickerFocus({
  panelRef,
  initialFocusRef,
}: {
  panelRef: RefObject<HTMLElement | null>;
  initialFocusRef: RefObject<HTMLElement | null>;
}) {
  useModalFocus(panelRef, initialFocusRef);
  return null;
}

export function MeetingTodoPicker({
  open,
  todos,
  linkableTodos,
  visibleTodos,
  todoSelected,
  remainingTodoLinks,
  todoQuery,
  setTodoQuery,
  todoPickerError,
  setTodoPickerError,
  busy,
  onToggleTodo,
  onConfirm,
  onClose,
  searchRef,
  panelRef,
}: {
  open: boolean;
  todos: TodoItem[];
  linkableTodos: TodoItem[];
  visibleTodos: TodoItem[];
  todoSelected: string[];
  remainingTodoLinks: number;
  todoQuery: string;
  setTodoQuery: (value: string) => void;
  todoPickerError: string;
  setTodoPickerError: (value: string) => void;
  busy: boolean;
  editable: boolean;
  onToggleTodo: (todoId: string, selected: boolean) => void;
  onConfirm: () => void;
  onClose: () => void;
  searchRef?: RefObject<HTMLInputElement | null>;
  panelRef?: RefObject<HTMLDivElement | null>;
}): ReactPortal | null {
  if (!open) return null;
  const todoNeedle = todoQuery.trim().toLowerCase();
  return createPortal(
    <div
      className="meeting-link-overlay"
      role="dialog"
      aria-modal="true"
      aria-label="添加关联待办"
      onClick={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div ref={panelRef} className="meeting-link-dialog" tabIndex={-1}>
        <div className="meeting-link-dialog-head">
          <div>
            <span className="eyebrow">LINK TODOS</span>
            <h2>添加关联待办</h2>
          </div>
          <button
            type="button"
            className="icon-button"
            aria-label="关闭添加关联待办"
            disabled={busy}
            onClick={onClose}
          >
            <X size={15} />
          </button>
        </div>

        {todoPickerError && (
          <div className="error-banner" role="alert">
            <span>{todoPickerError}</span>
            <button type="button" onClick={() => setTodoPickerError("")}>
              知道了
            </button>
          </div>
        )}

        {todos.length === 0 ? (
          <p className="meeting-link-empty">
            还没有待办事项，可先到「清单」页签创建后再回来关联。
          </p>
        ) : linkableTodos.length === 0 ? (
          <p className="meeting-link-empty">所有待办都已关联到这场会议。</p>
        ) : (
          <>
            <input
              ref={searchRef}
              type="search"
              className="meeting-link-search"
              aria-label="搜索关联待办"
              placeholder="搜索待办标题或标签"
              value={todoQuery}
              onChange={(event) => setTodoQuery(event.target.value)}
            />
            <div className="meeting-link-picker-meta">
              可关联 {linkableTodos.length} 条待办
              {todoNeedle ? ` · 匹配 ${visibleTodos.length} 条` : ""}
              {todoSelected.length > 0
                ? ` · 已选 ${todoSelected.length} 条`
                : ""}
              {` · 还可关联 ${remainingTodoLinks} 条 · 勾选后点击「关联所选」加入草稿`}
            </div>
            {visibleTodos.length === 0 ? (
              <p className="meeting-link-empty">没有匹配的待办。</p>
            ) : (
              <div
                className="meeting-link-list"
                role="group"
                aria-label="选择关联待办"
              >
                {visibleTodos.map((todo) => {
                  const selected = todoSelected.includes(todo.id);
                  const atLimit = !selected && remainingTodoLinks === 0;
                  return (
                    <label
                      key={todo.id}
                      className={
                        "meeting-link-row" +
                        (selected ? " selected" : "") +
                        (todo.done ? " done" : "") +
                        (atLimit ? " disabled" : "")
                      }
                    >
                      <input
                        type="checkbox"
                        checked={selected}
                        disabled={busy || atLimit}
                        aria-label={`${selected ? "取消选择待办" : "选择待办"}：${todo.title}`}
                        onChange={(event) =>
                          onToggleTodo(todo.id, event.target.checked)
                        }
                      />
                      <span className="meeting-link-row-main">
                        <span className="meeting-link-row-title">
                          {todo.title}
                        </span>
                        {(todo.done ||
                          todo.due_date ||
                          todo.parent_id ||
                          todo.tags.length > 0) && (
                          <span className="meeting-link-row-sub">
                            {todo.done && (
                              <span className="meeting-link-meta-tag">
                                已完成
                              </span>
                            )}
                            {todo.parent_id && (
                              <span className="meeting-link-meta-tag">
                                子项
                              </span>
                            )}
                            {todo.tags.map((tag) => (
                              <span key={tag} className="meeting-link-meta-tag">
                                #{tag}
                              </span>
                            ))}
                            {todo.due_date && (
                              <span className="meeting-link-meta-text">
                                截止 {todo.due_date}
                                {todo.due_time
                                  ? ` ${todo.due_time.slice(0, 5)}`
                                  : ""}
                              </span>
                            )}
                          </span>
                        )}
                        {atLimit && (
                          <span className="meeting-link-row-note">
                            已达 {MEETING_TODO_LINKS_MAX} 条待办关联上限
                          </span>
                        )}
                      </span>
                    </label>
                  );
                })}
              </div>
            )}
          </>
        )}

        <div className="meeting-link-dialog-actions">
          <button
            type="button"
            className="secondary-button"
            disabled={busy}
            onClick={onClose}
          >
            取消
          </button>
          <button
            type="button"
            className="primary-button"
            disabled={busy || todoSelected.length === 0}
            onClick={onConfirm}
          >
            <Check size={14} aria-hidden="true" />
            {todoSelected.length > 0
              ? `关联所选 (${todoSelected.length})`
              : "关联所选"}
          </button>
        </div>
      </div>
    </div>,
    document.body,
  );
}
