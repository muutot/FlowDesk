import { ChevronRight, Plus, X } from "lucide-react";
import type { TodoItem } from "./types";
import {
  MEETING_TODO_LINKS_MAX,
  type MeetingDraft,
} from "./meetings";

export function MeetingEditorLinksTab({
  tabBaseId,
  draft,
  linkedTodos,
  staleTodoCount,
  todos,
  occurrenceScoped,
  busy,
  onOpenTodo,
  onUnlinkLink,
  onOpenPicker,
  onCleanStale,
}: {
  tabBaseId?: string;
  draft: MeetingDraft;
  linkedTodos: TodoItem[];
  staleTodoCount: number;
  todos: TodoItem[];
  occurrenceScoped: boolean;
  editable: boolean;
  busy: boolean;
  onOpenTodo: (todo: TodoItem) => void;
  onUnlinkLink: (todoId: string) => void;
  onOpenPicker: () => void;
  onCleanStale: () => void;
  updateDraft: (patch: Partial<MeetingDraft>) => void;
}) {
  const linkedTodoCount = linkedTodos.length;
  return (
    <div
      id={`${tabBaseId}-links-panel`}
      role="tabpanel"
      aria-labelledby={`${tabBaseId}-links-tab`}
      className="meeting-editor-tab-panel"
    >
      <fieldset className="meeting-link-card">
        <legend>关联待办</legend>
        <div className="meeting-links-toolbar">
          <div className="meeting-link-head">
            <span>关联清单事项</span>
            <small>
              {linkedTodoCount} 项
              {staleTodoCount > 0
                ? ` · ${staleTodoCount} 条已失效`
                : draft.todo_ids.length >= MEETING_TODO_LINKS_MAX
                  ? " · 已达上限"
                  : ""}
            </small>
          </div>
          <button
            type="button"
            className="secondary-button meeting-link-add"
            disabled={
              busy ||
              todos.length === 0 ||
              draft.todo_ids.length >= MEETING_TODO_LINKS_MAX
            }
            onClick={onOpenPicker}
          >
            <Plus size={13} aria-hidden="true" />
            添加关联
          </button>
        </div>
        {todos.length === 0 ? (
          <p className="meeting-link-empty">
            还没有待办事项，可先到「清单」页签创建后再回来关联。
          </p>
        ) : linkedTodos.length === 0 ? (
          <div className="meeting-link-empty-card">
            <p className="meeting-link-empty">
              还没有关联待办，点击「添加关联」搜索并选择可关联的待办。
            </p>
          </div>
        ) : (
          <ul className="meeting-linked-list" aria-label="已关联待办">
            {linkedTodos.map((todo) => (
              <li key={todo.id} className="meeting-linked-item">
                <button
                  type="button"
                  className="meeting-linked-main meeting-linked-jump"
                  disabled={busy}
                  data-tip={`打开待办：${todo.title}`}
                  aria-label={`打开待办：${todo.title}`}
                  onClick={() => onOpenTodo(todo)}
                >
                  <span className="meeting-link-row-title">
                    {todo.title}
                    <ChevronRight
                      size={13}
                      className="meeting-link-jump-icon"
                      aria-hidden="true"
                    />
                  </span>
                  {(todo.done || todo.due_date || todo.parent_id) && (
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
                </button>
                <button
                  type="button"
                  className="text-button meeting-unlink-button"
                  disabled={busy}
                  aria-label={`取消关联待办：${todo.title}`}
                  onClick={() => onUnlinkLink(todo.id)}
                >
                  <X size={12} aria-hidden="true" />
                  取消关联
                </button>
              </li>
            ))}
          </ul>
        )}
        <div className="meeting-link-foot">
          <p className="meeting-field-hint">
            只显示已关联的待办；点击待办可打开详情，当前弹窗未保存的修改不会保留。添加或取消关联会先更新当前草稿，保存会议后生效，在待办详情里也能查看关联。
            {occurrenceScoped
              ? "关联关系只属于本次会议，不会同步到其他周期。"
              : ""}
          </p>
          {staleTodoCount > 0 && (
            <button
              type="button"
              className="text-button"
              disabled={busy}
              onClick={onCleanStale}
            >
              清理 {staleTodoCount} 条失效关联
            </button>
          )}
        </div>
      </fieldset>
    </div>
  );
}
