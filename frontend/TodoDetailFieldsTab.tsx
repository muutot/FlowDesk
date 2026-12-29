import type { Dispatch, SetStateAction } from "react";
import {
  CalendarCheck,
  CalendarX2,
  Check,
  Trash2,
} from "lucide-react";
import { DateTimeFields } from "./DateTimeFields";
import { DropdownSelect } from "./components";
import { PriorityPicker } from "./PriorityPicker";
import TodoParentPicker from "./TodoParentPicker";
import type { TodoItem } from "./types";
import {
  TODO_MAX_DEPTH,
  TODO_NOTES_MAX,
  TODO_TAGS_MAX,
  formatTodoTime,
  normalizeDueDraft,
  todayKeyOf,
  type LeadUnit,
  type TodoDetailDraft,
  type TodoParentNode,
} from "./todos";

export function TodoDetailFieldsTab({
  item,
  draft,
  setDraft,
  busy,
  parentEditable,
  parentTree,
  selectedParentTitle,
  topDisabledReason,
  parentLabel,
  canSetManualComplete,
  onSave: save,
  onToggleDone,
  onDelete,
}: {
  item: TodoItem;
  draft: TodoDetailDraft;
  setDraft: Dispatch<SetStateAction<TodoDetailDraft>>;
  busy: boolean;
  parentEditable: boolean;
  parentTree: TodoParentNode[];
  selectedParentTitle: string | undefined;
  topDisabledReason: string | null;
  parentLabel: string;
  canSetManualComplete: boolean;
  onSave: () => void;
  onToggleDone: () => void;
  onDelete: (item: TodoItem) => void;
}) {
  return (
        <>
        <label className="todo-field">
          <span>标题</span>
          <input
            value={draft.title}
            aria-label="待办标题"
            onChange={(e) => setDraft({ ...draft, title: e.target.value })}
          />
        </label>

        <div className="todo-field-row todo-field-row-full">
          <label className="todo-field">
            <span>父项</span>
            {parentEditable ? (
              <TodoParentPicker
                ariaLabel="父项"
                value={draft.parent_id}
                nodes={parentTree}
                fallbackTitle={selectedParentTitle}
                searchPlaceholder="搜索父项标题"
                topDisabledReason={topDisabledReason}
                onChange={(next: string) =>
                  setDraft({ ...draft, parent_id: next })
                }
              />
            ) : (
              <input
                aria-label="父项"
                value={parentLabel}
                disabled
                readOnly
              />
            )}
            <small className="todo-field-hint">
              {parentEditable
                ? `可选未完成且移动后不超过 ${TODO_MAX_DEPTH} 层的待办；重复任务需先取消重复。`
                : "已完成或已归档的待办不能修改父项；恢复为未完成后可重新选择。"}
            </small>
          </label>
        </div>

        <div className="todo-field-row">
          <label className="todo-field todo-due-field">
            <span>截止日期与时间</span>
            <div className="todo-dt-field">
              <DateTimeFields
                date={draft.due_date}
                time={draft.due_time}
                disabledTime={!draft.due_date}
                onChange={(date, time) => {
                  const due = normalizeDueDraft(date, time);
                  setDraft((d) => ({
                    ...d,
                    due_date: due.date,
                    due_time: due.time,
                  }));
                }}
              />
              <span className="todo-due-actions">
                <button
                  type="button"
                  aria-label="填充今日"
                  data-tip="填充今日"
                  onClick={() => setDraft((d) => ({ ...d, due_date: todayKeyOf(new Date()), due_time: d.due_time || "23:59" }))}
                >
                  <CalendarCheck size={14} />
                </button>
                <button
                  type="button"
                  aria-label="清空截止日期"
                  data-tip="清空截止日期"
                  onClick={() => setDraft((d) => ({ ...d, due_date: "", due_time: "" }))}
                >
                  <CalendarX2 size={14} />
                </button>
              </span>
            </div>
          </label>
        </div>

        <div className="todo-field-row">
          <label className="todo-field">
            <span>重复</span>
            <DropdownSelect
              ariaLabel="重复规则"
              value={draft.repeat_rule}
              options={[
                { value: "", label: "不重复" },
                { value: "daily", label: "每天" },
                { value: "weekly", label: "每周" },
                { value: "monthly", label: "每月" },
              ]}
              onChange={(next: string) => setDraft({ ...draft, repeat_rule: next })}
            />
          </label>
          <label className="todo-field">
            <span>优先级</span>
            <PriorityPicker
              value={draft.priority}
              onChange={(priority) => setDraft({ ...draft, priority })}
            />
          </label>
        </div>

        <div className="todo-field-row">
          <label className="todo-field">
            <span>时长（分钟）</span>
            <input
              aria-label="时长"
              inputMode="numeric"
              placeholder="例如 90"
              value={draft.duration_minutes}
              onChange={(e) => setDraft({ ...draft, duration_minutes: e.target.value })}
            />
          </label>
          <label className="todo-field">
            <span>提前提醒（留空用全局）</span>
            <div className="todo-lead-field">
              <input
                aria-label="提前提醒"
                inputMode="numeric"
                placeholder="例如 30"
                value={draft.lead}
                onChange={(e) => setDraft({ ...draft, lead: e.target.value })}
              />
              <DropdownSelect
                ariaLabel="提前提醒单位"
                value={draft.lead_unit}
                options={[
                  { value: "second", label: "秒" },
                  { value: "minute", label: "分钟" },
                  { value: "hour", label: "小时" },
                  { value: "day", label: "天" },
                ]}
                onChange={(next: string) => setDraft({ ...draft, lead_unit: next as LeadUnit })}
              />
            </div>
          </label>
        </div>

        <div className="todo-field-row todo-field-row-full">
          <label className="todo-field">
            <span>标签（逗号分隔，最多 {TODO_TAGS_MAX} 个）</span>
            <input
              aria-label="标签"
              placeholder="工作, 本周"
              value={draft.tags}
              onChange={(e) => setDraft({ ...draft, tags: e.target.value })}
            />
          </label>
        </div>

        <label className="todo-field">
          <span>备注</span>
          <textarea
            aria-label="备注"
            rows={3}
            maxLength={TODO_NOTES_MAX}
            placeholder="补充说明、链接、验收标准…"
            value={draft.notes}
            onChange={(e) => setDraft({ ...draft, notes: e.target.value })}
          />
        </label>

        {canSetManualComplete && (
          <div className="todo-manual-row">
            <div>
              <b>手动完成</b>
              <p id="todo-manual-complete-hint">
                开启后，子项全部完成时不会自动完成本项，需要手动勾选完成本项。
              </p>
            </div>
            <button
              type="button"
              className={"switch " + (draft.manual_complete ? "on" : "")}
              role="switch"
              aria-label="手动完成"
              aria-describedby="todo-manual-complete-hint"
              aria-checked={draft.manual_complete}
              onClick={() =>
                setDraft({ ...draft, manual_complete: !draft.manual_complete })
              }
            >
              <i />
            </button>
          </div>
        )}

        <div className="todo-detail-actions">
          <button
            type="button"
            className="primary-button"
            disabled={busy}
            onClick={() => void save()}
          >
            保存修改
          </button>
          <button
            type="button"
            className="secondary-button"
            disabled={busy}
            onClick={onToggleDone}
          >
            <Check size={14} />
            {item.done ? "标记为未完成" : "标记为完成"}
          </button>
          <button
            type="button"
            className="danger-button"
            disabled={busy}
            onClick={() => onDelete(item)}
          >
            <Trash2 size={14} />
            删除
          </button>
        </div>
      <div className="todo-detail-meta">
        <span>建于 {formatTodoTime(item.created_at) || "—"}</span>
        {item.done_at && <span>完成于 {formatTodoTime(item.done_at)}</span>}
      </div>
        </>
  );
}
