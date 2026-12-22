import { Star } from "lucide-react";
import { myDayEstimatedMinutes } from "./myDay";
import type { TodoChildStat, TodoItem } from "./types";
import { Panel, Note } from "./components";
import {
  buildTodoTree,
  canJoinMyDay,
  dueState,
  formatDueLabel,
  todoStats,
  todayKeyOf,
} from "./todos";

const MY_DAY_HINT =
  "这是本地当天选择；加入和移出都不会修改截止日期，未做完的选择次日进入待整理。用「上移/下移」调整执行顺序。";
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
  const todayKey = todayKeyOf(new Date());

  const dueToday = tree.filter(
    ({ parent }) =>
      !parent.done && parent.due_date && parent.due_date <= todayKey,
  );
  const upcoming = tree
    .filter(
      ({ parent }) =>
        !parent.done && parent.due_date && parent.due_date > todayKey,
    )
    .slice(0, 5);

  const selectedMinutes = myDayEstimatedMinutes(selectedItems);
  const selectedLabel = `我的今天 ${selectedItems.length} 条，预估 ${selectedMinutes} 分钟`;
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
    <li key={item.id} className="todo-row todo-my-day-row">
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
              aria-label={`上移：${item.title}`}
              data-tip="在今天的清单中上移"
              disabled={index === 0}
              onClick={() => onReorder?.(item.id, index - 1)}
            >
              上移
            </button>
            <button
              type="button"
              aria-label={`下移：${item.title}`}
              data-tip="在今天的清单中下移"
              disabled={index >= total - 1}
              onClick={() => onReorder?.(item.id, index + 1)}
            >
              下移
            </button>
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
            {stats.dueToday}
            <small>条</small>
          </strong>
        </div>
        <div>
          <span>已过期</span>
          <strong>
            {stats.overdue}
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
            <ul className="todo-list">
              {selectedItems.map((item, index) =>
                choiceRow(item, "selected", index, selectedItems.length),
              )}
            </ul>
          )}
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
