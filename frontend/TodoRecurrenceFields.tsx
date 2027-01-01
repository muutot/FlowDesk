import type { Dispatch, SetStateAction } from "react";
import { DateField } from "./DateField";
import { DropdownSelect } from "./components";
import { isValidDateKey } from "./lib";
import { weekdayOfDate } from "./meetings/dates";
import { WEEKDAY_OPTIONS, formatRecurrenceDateLabel } from "./recurrence";
import type { TodoItem } from "./types";
import type { TodoDetailDraft } from "./todos/draft";
import {
  isRecurringTodo,
  normalizeWeekdays,
  todoRecurrencePreview,
  type TodoRecurrenceDraft,
} from "./todos/recurrence";
import { todayKeyOf } from "./todos/dates";

/**
 * Advanced recurrence controls for the todo detail form: interval, weekly
 * weekdays, monthly layout, basis, catch-up, end conditions, pause, edit
 * scope and the shared three-date preview. Hidden when the task does not
 * repeat; a "this only" edit keeps the stored rule read-only.
 */
export function TodoRecurrenceFields({
  item,
  draft,
  setDraft,
  busy,
}: {
  item: TodoItem;
  draft: TodoDetailDraft;
  setDraft: Dispatch<SetStateAction<TodoDetailDraft>>;
  busy: boolean;
}) {
  if (!draft.repeat_rule) return null;
  const today = todayKeyOf(new Date());
  const series = isRecurringTodo(item);
  const locked = series && draft.recurrence_scope === "this";
  const preview = todoRecurrencePreview(item, draft, today, 3);
  const endMode = draft.repeat_until.trim()
    ? "until"
    : draft.repeat_count.trim()
      ? "count"
      : "never";
  const unit =
    draft.repeat_rule === "daily"
      ? "天"
      : draft.repeat_rule === "weekly"
        ? "周"
        : "个月";
  const monthMode =
    draft.repeat_month_mode === "nth_weekday" ||
    draft.repeat_month_mode === "last_day"
      ? draft.repeat_month_mode
      : "day";
  const dueWeekday = isValidDateKey(draft.due_date)
    ? weekdayOfDate(draft.due_date)
    : 1;
  const update = (patch: Partial<TodoRecurrenceDraft>) =>
    setDraft((current) => ({ ...current, ...patch }));

  return (
    <section className="todo-recurrence-card" aria-label="重复设置">
      {series && (
        <div className="todo-recurrence-scope">
          <div>
            <b>编辑范围</b>
            <p id="todo-recurrence-scope-hint">
              仅本次只改当前这一期的内容和日期；本次及以后同时更新系列规则和之后待生成的期次。
            </p>
          </div>
          <div
            className="todo-recurrence-scope-options"
            role="group"
            aria-label="编辑范围"
            aria-describedby="todo-recurrence-scope-hint"
          >
            <button
              type="button"
              className={
                "todo-recurrence-choice" +
                (draft.recurrence_scope === "future" ? " selected" : "")
              }
              aria-pressed={draft.recurrence_scope === "future"}
              disabled={busy}
              onClick={() => update({ recurrence_scope: "future" })}
            >
              本次及以后
            </button>
            <button
              type="button"
              className={
                "todo-recurrence-choice" +
                (draft.recurrence_scope === "this" ? " selected" : "")
              }
              aria-pressed={draft.recurrence_scope === "this"}
              disabled={busy}
              onClick={() => update({ recurrence_scope: "this" })}
            >
              仅本次
            </button>
          </div>
        </div>
      )}

      {locked ? (
        <p className="todo-field-hint todo-recurrence-locked">
          仅本次编辑只修改当前这一期的内容和日期，重复规则保持不变。要修改重复规则请选择“本次及以后”。
        </p>
      ) : (
        <div className="todo-recurrence-controls">
          <div className="todo-field-row">
            <label className="todo-field">
              <span>重复间隔</span>
              <span className="todo-recurrence-interval">
                <span>每</span>
                <input
                  aria-label="重复间隔"
                  inputMode="numeric"
                  maxLength={2}
                  disabled={busy}
                  value={draft.repeat_interval}
                  onChange={(event) =>
                    update({
                      repeat_interval: event.target.value
                        .replace(/\D/g, "")
                        .slice(0, 2),
                    })
                  }
                />
                <span>{unit}</span>
              </span>
            </label>
            <label className="todo-field">
              <span>重复基准</span>
              <DropdownSelect
                ariaLabel="重复基准"
                value={
                  draft.repeat_basis === "completion" ? "completion" : "due"
                }
                options={[
                  { value: "due", label: "按截止日期" },
                  { value: "completion", label: "按完成日" },
                ]}
                onChange={(next: string) => update({ repeat_basis: next })}
              />
            </label>
          </div>

          {draft.repeat_basis !== "completion" && (
            <div className="todo-field-row todo-field-row-full">
              <label className="todo-field">
                <span>落后策略</span>
                <DropdownSelect
                  ariaLabel="落后策略"
                  value={
                    draft.repeat_catch_up === "latest_only" ||
                    draft.repeat_catch_up === "wait_done"
                      ? draft.repeat_catch_up
                      : "keep_all"
                  }
                  options={[
                    { value: "keep_all", label: "保留全部（按原计划顺延）" },
                    { value: "latest_only", label: "只保留最新（折叠已错过）" },
                    { value: "wait_done", label: "等完成再做（跳到今天之后）" },
                  ]}
                  onChange={(next: string) => update({ repeat_catch_up: next })}
                />
                <small className="todo-field-hint">
                  每次完成只生成下一期，不会一次补出多个已逾期实例。
                </small>
              </label>
            </div>
          )}

          {draft.repeat_rule === "weekly" && (
            <div className="todo-field">
              <span>每周重复日期</span>
              <div
                className="todo-recurrence-weekdays"
                role="group"
                aria-label="每周重复日期"
              >
                {WEEKDAY_OPTIONS.map((day) => {
                  const selected = draft.repeat_weekdays.includes(day.value);
                  return (
                    <button
                      key={day.value}
                      type="button"
                      className={
                        "todo-recurrence-choice" + (selected ? " selected" : "")
                      }
                      aria-pressed={selected}
                      disabled={busy}
                      onClick={() =>
                        update({
                          repeat_weekdays: normalizeWeekdays(
                            selected
                              ? draft.repeat_weekdays.filter(
                                  (value) => value !== day.value,
                                )
                              : [...draft.repeat_weekdays, day.value],
                          ),
                        })
                      }
                    >
                      {day.label}
                    </button>
                  );
                })}
              </div>
              <small className="todo-field-hint">
                可多选；不选时沿用截止日期所在星期。
              </small>
            </div>
          )}

          {draft.repeat_rule === "monthly" && (
            <div className="todo-field-row">
              <label className="todo-field">
                <span>每月方式</span>
                <DropdownSelect
                  ariaLabel="每月重复方式"
                  value={monthMode}
                  options={[
                    { value: "day", label: "按日期（短月取月末）" },
                    { value: "nth_weekday", label: "第 N 个周几" },
                    { value: "last_day", label: "最后一天" },
                  ]}
                  onChange={(next: string) =>
                    update({
                      repeat_month_mode: next,
                      repeat_month_nth:
                        next === "nth_weekday"
                          ? draft.repeat_month_nth || "1"
                          : draft.repeat_month_nth,
                      repeat_month_weekday:
                        next === "nth_weekday"
                          ? draft.repeat_month_weekday || String(dueWeekday)
                          : draft.repeat_month_weekday,
                    })
                  }
                />
              </label>
              {monthMode === "nth_weekday" && (
                <div className="todo-recurrence-inline-pair">
                  <label className="todo-field">
                    <span>第几个</span>
                    <DropdownSelect
                      ariaLabel="每月第几个周几"
                      value={draft.repeat_month_nth || "1"}
                      options={[
                        { value: "1", label: "第 1 个" },
                        { value: "2", label: "第 2 个" },
                        { value: "3", label: "第 3 个" },
                        { value: "4", label: "第 4 个" },
                        { value: "5", label: "第 5 个（不足取最后一个）" },
                      ]}
                      onChange={(next: string) =>
                        update({ repeat_month_nth: next })
                      }
                    />
                  </label>
                  <label className="todo-field">
                    <span>星期</span>
                    <DropdownSelect
                      ariaLabel="每月第几个周几的星期"
                      value={draft.repeat_month_weekday || String(dueWeekday)}
                      options={WEEKDAY_OPTIONS.map((day) => ({
                        value: String(day.value),
                        label: day.label,
                      }))}
                      onChange={(next: string) =>
                        update({ repeat_month_weekday: next })
                      }
                    />
                  </label>
                </div>
              )}
            </div>
          )}

          <div className="todo-field-row">
            <label className="todo-field">
              <span>结束条件</span>
              <DropdownSelect
                ariaLabel="结束条件"
                value={endMode}
                options={[
                  { value: "never", label: "永不结束" },
                  { value: "until", label: "到某日结束" },
                  { value: "count", label: "共 N 次" },
                ]}
                onChange={(next: string) =>
                  update(
                    next === "never"
                      ? { repeat_until: "", repeat_count: "" }
                      : next === "until"
                        ? {
                            repeat_until: isValidDateKey(draft.due_date)
                              ? draft.due_date
                              : today,
                            repeat_count: "",
                          }
                        : {
                            repeat_until: "",
                            repeat_count: draft.repeat_count.trim() || "3",
                          },
                  )
                }
              />
            </label>
            {endMode === "until" && (
              <label className="todo-field">
                <span>结束日期（含当天）</span>
                <DateField
                  name="todo-repeat-until"
                  value={draft.repeat_until}
                  ariaLabel="重复结束日期"
                  onChange={(value) => update({ repeat_until: value })}
                />
              </label>
            )}
            {endMode === "count" && (
              <label className="todo-field">
                <span>总次数（含第一期）</span>
                <input
                  aria-label="重复次数"
                  inputMode="numeric"
                  maxLength={3}
                  placeholder="例如 10"
                  disabled={busy}
                  value={draft.repeat_count}
                  onChange={(event) =>
                    update({
                      repeat_count: event.target.value
                        .replace(/\D/g, "")
                        .slice(0, 3),
                    })
                  }
                />
              </label>
            )}
          </div>

          <div className="todo-manual-row todo-recurrence-pause">
            <div>
              <b>暂停系列</b>
              <p id="todo-repeat-pause-hint">
                暂停后保留当前待办，但完成后不会生成下一期；随时可以恢复。
              </p>
            </div>
            <button
              type="button"
              className={"switch " + (draft.repeat_paused ? "on" : "")}
              role="switch"
              aria-label="暂停系列"
              aria-describedby="todo-repeat-pause-hint"
              aria-checked={draft.repeat_paused}
              disabled={busy}
              onClick={() => update({ repeat_paused: !draft.repeat_paused })}
            >
              <i />
            </button>
          </div>
        </div>
      )}

      {preview && (
        <div className="todo-recurrence-preview" aria-live="polite">
          <div className="todo-recurrence-preview-head">
            <b>未来日期预览</b>
            <small>{preview.label}</small>
          </div>
          {preview.dates.length > 0 ? (
            <div className="todo-recurrence-preview-dates">
              {preview.dates.map((date) => (
                <span key={date} className="todo-recurrence-preview-date">
                  {formatRecurrenceDateLabel(date)}
                </span>
              ))}
            </div>
          ) : (
            <p className="todo-field-hint">
              {draft.repeat_paused
                ? "系列已暂停，不会生成下一期。"
                : "按当前规则和结束条件没有下一期。"}
            </p>
          )}
          <p className="todo-field-hint">
            按截止日期时从当前截止日期起算；按完成日时假设今天完成。预览与保存后后端生成共用同一规则。
          </p>
        </div>
      )}
    </section>
  );
}
