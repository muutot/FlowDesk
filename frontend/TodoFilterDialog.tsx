import type { RefObject } from "react";
import { Trash2, X } from "lucide-react";
import { DropdownSelect } from "./components";
import { TodoModal } from "./TodoModal";
import {
  SAVED_FILTER_OPERATORS,
  SAVED_FILTER_VALUES,
  TODO_FILTER_CONDITIONS_MAX,
  TODO_FILTER_NAME_MAX,
  type TodoSavedFilter,
  type TodoSavedFilterField,
  type TodoSavedFilterOperator,
} from "./savedFilters";

export function TodoFilterDialog({
  nameRef: filterNameRef,
  savedFilters,
  draft: filterDraft,
  setDraft: setFilterDraft,
  error: filterEditorError,
  onClose,
  onSave: saveFilter,
  onDelete,
}: {
  nameRef: RefObject<HTMLInputElement | null>;
  savedFilters: TodoSavedFilter[];
  draft: TodoSavedFilter;
  setDraft: (draft: TodoSavedFilter) => void;
  error: string;
  onClose: () => void;
  onSave: () => void;
  onDelete: () => void;
}) {
  return (
        <TodoModal
          aria-label="保存筛选"
          className="todo-filter-dialog"
          initialFocusRef={filterNameRef}
          onClose={onClose}
        >
          <div className="dialog-heading">
            <h2>保存筛选</h2>
            <button
              type="button"
              className="icon-button"
              aria-label="关闭筛选编辑"
              onClick={onClose}
            >
              <X size={14} />
            </button>
          </div>
          <p className="todo-filter-note">
            仅保存在本机浏览器视图设置中，不写入 todos.json。
          </p>
          <label className="todo-filter-name">
            <span>名称</span>
            <input
              ref={filterNameRef}
              aria-label="筛选名称"
              maxLength={TODO_FILTER_NAME_MAX}
              value={filterDraft.name}
              onChange={(e) =>
                setFilterDraft({ ...filterDraft, name: e.target.value })
              }
            />
          </label>
          <div className="todo-filter-match-row">
            <span className="todo-filter-label" id="todo-filter-match-label">
              条件组合
            </span>
            <div
              className="todo-filter-match"
              role="group"
              aria-labelledby="todo-filter-match-label"
            >
              {(
                [
                  { value: "all", label: "满足全部" },
                  { value: "any", label: "满足任一" },
                ] as const
              ).map((option) => (
                <button
                  key={option.value}
                  type="button"
                  aria-pressed={filterDraft.match === option.value}
                  className={
                    filterDraft.match === option.value ? "selected" : ""
                  }
                  onClick={() =>
                    setFilterDraft({
                      ...filterDraft,
                      match: option.value,
                    })
                  }
                >
                  {option.label}
                </button>
              ))}
            </div>
          </div>
          <div className="todo-filter-conditions">
            {filterDraft.conditions.map((condition, index) => {
              const operators = SAVED_FILTER_OPERATORS[condition.field];
              const values = SAVED_FILTER_VALUES[condition.field];
              const needsValue =
                condition.operator !== "is_empty" &&
                condition.operator !== "not_empty";
              const changeCondition = (patch: Partial<typeof condition>) => {
                const next = [...filterDraft.conditions];
                next[index] = { ...condition, ...patch };
                setFilterDraft({ ...filterDraft, conditions: next });
              };
              return (
                <div
                  key={index}
                  className={`todo-filter-condition${
                    needsValue ? "" : " no-value"
                  }`}
                >
                  <DropdownSelect
                    ariaLabel={`第 ${index + 1} 条筛选字段`}
                    value={condition.field}
                    options={Object.keys(SAVED_FILTER_OPERATORS).map(
                      (field) => ({
                        value: field,
                        label: {
                          title: "标题",
                          notes: "备注",
                          tags: "标签",
                          priority: "优先级",
                          due_date: "截止日期",
                          status: "状态",
                        }[field as TodoSavedFilterField],
                      }),
                    )}
                    onChange={(field) => {
                      const nextField = field as TodoSavedFilterField;
                      const nextOperator =
                        SAVED_FILTER_OPERATORS[nextField][0].value;
                      changeCondition({
                        field: nextField,
                        operator: nextOperator,
                        value: undefined,
                      });
                    }}
                  />
                  <DropdownSelect
                    ariaLabel={`第 ${index + 1} 条筛选比较`}
                    value={condition.operator}
                    options={operators}
                    onChange={(operator) =>
                      changeCondition({
                        operator: operator as TodoSavedFilterOperator,
                        value: undefined,
                      })
                    }
                  />
                  {needsValue && (
                    <div className="todo-filter-value">
                      {values.length ? (
                        <DropdownSelect
                          ariaLabel={`第 ${index + 1} 条筛选值`}
                          value={String(condition.value ?? "")}
                          options={values}
                          onChange={(value) =>
                            changeCondition({
                              value:
                                condition.field === "priority"
                                  ? Number(value)
                                  : value,
                            })
                          }
                        />
                      ) : (
                        <input
                          aria-label={`第 ${index + 1} 条筛选值`}
                          placeholder="输入关键词"
                          value={String(condition.value ?? "")}
                          onChange={(e) =>
                            changeCondition({ value: e.target.value })
                          }
                        />
                      )}
                    </div>
                  )}
                  <button
                    type="button"
                    className="icon-button"
                    aria-label={`删除第 ${index + 1} 条条件`}
                    disabled={filterDraft.conditions.length === 1}
                    onClick={() =>
                      setFilterDraft({
                        ...filterDraft,
                        conditions: filterDraft.conditions.filter(
                          (_, i) => i !== index,
                        ),
                      })
                    }
                  >
                    <Trash2 size={13} />
                  </button>
                </div>
              );
            })}
          </div>
          {filterEditorError && (
            <p className="error-text" role="alert">
              {filterEditorError}
            </p>
          )}
          <div className="todo-filter-actions">
            {filterDraft.id.trim() !== "" &&
              savedFilters.some((entry) => entry.id === filterDraft.id) && (
                <button
                  type="button"
                  className="secondary-button todo-filter-delete"
                  onClick={onDelete}
                >
                  删除筛选
                </button>
              )}
            <button
              type="button"
              className="secondary-button"
              disabled={
                filterDraft.conditions.length >= TODO_FILTER_CONDITIONS_MAX
              }
              onClick={() =>
                setFilterDraft({
                  ...filterDraft,
                  conditions: [
                    ...filterDraft.conditions,
                    { field: "title", operator: "contains", value: "" },
                  ],
                })
              }
            >
              添加条件
            </button>
            <button
              type="button"
              className="primary-button"
              onClick={saveFilter}
            >
              保存筛选
            </button>
          </div>
        </TodoModal>
  );
}
