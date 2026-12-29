import { useMemo, useState } from "react";
import type { DragEvent } from "react";
import { Check, ChevronLeft, ChevronRight, Star, X } from "lucide-react";
import type { TodoItem } from "./types";
import { Panel } from "./components";
import {
  mergeMyDayIntoDay,
  mergePlannedIntoDay,
  orderedMyDayItems,
  performCalendarDrop,
  plannedTodayItems,
  resolveCalendarDrop,
} from "./myDay";
import {
  CALENDAR_SCALES,
  PRIORITIES,
  bucketByDay,
  calendarTitle,
  calendarWeekColumns,
  calendarWindow,
  formatDueLabel,
  monthGrid,
  shiftAnchor,
  todayKeyOf,
  dueState,
  type CalendarScale,
} from "./todos";

const WEEKDAYS = ["一", "二", "三", "四", "五", "六", "日"];

function weekdayLabelOf(day: string): string {
  const date = new Date(day + "T12:00:00");
  return WEEKDAYS[(date.getDay() + 6) % 7];
}

/**
 * Week/month chip. Focus items keep the state border but show a gold star in
 * place of the generic dot; My Today items (planned for today) carry a
 * lavender left spine and wash instead of an extra outline, plus a remove
 * button to clear the planned day. Past-day plans (rows whose planned_date is
 * that day and that the due/created bucket does not already place there) use a
 * dashed lavender spine and are read-only (not draggable, no remove button)
 * because they record what was planned that day. Dragging records the source
 * cell so dropping a planned item elsewhere can clear its planned day.
 */
export function TodoCalendarChip({
  item,
  day,
  focus,
  myDay,
  historical = false,
  onOpen,
  onRemoveFromMyDay,
}: {
  item: TodoItem;
  day: string;
  focus: boolean;
  myDay: boolean;
  historical?: boolean;
  onOpen: (item: TodoItem) => void;
  onRemoveFromMyDay?: (id: string) => void;
}) {
  const state = dueState(item);
  const time = item.due_time ? item.due_time.slice(0, 5) : "";
  const removable = myDay && Boolean(onRemoveFromMyDay);
  // Completed rows stay visible (struck through) but are read-only history.
  const draggable = !item.parent_id && !historical && !item.done;
  return (
    <div className={"todo-cal-chip-wrap" + (removable ? " has-unplan" : "")}>
      <button
        type="button"
        className={
          "meeting-event-chip todo-cal-chip" +
          (item.done ? " done" : "") +
          (item.due_date ? " " + state : "") +
          (item.priority > 0 ? " p" + item.priority : "") +
          (myDay ? " my-day" : "") +
          (historical ? " planned-history" : "") +
          (focus ? " focus" : "")
        }
        data-todo-id={item.id}
        data-todo-my-day={myDay ? "true" : undefined}
        data-todo-history={historical ? "true" : undefined}
        data-todo-focus={focus ? "true" : undefined}
        data-tip={`${item.title}${item.due_date ? " · " + formatDueLabel(item) : ""}${historical ? " · 当日计划" : ""}`}
        aria-label={`打开待办：${item.title}${myDay ? "，我的今天" : ""}${historical ? "，当日计划" : ""}${focus ? "，今日重点" : ""}`}
        draggable={draggable}
        onDragStart={(e) => {
          if (!draggable) {
            e.preventDefault();
            return;
          }
          e.dataTransfer.setData("text/plain", item.id);
          e.dataTransfer.setData("application/x-todo-day", day);
          e.dataTransfer.effectAllowed = "move";
        }}
        onClick={() => onOpen(item)}
      >
        <span className="meeting-chip-icon" aria-hidden="true">
          {item.done ? (
            <Check size={10} />
          ) : focus ? (
            <Star size={10} fill="currentColor" />
          ) : (
            <i className="meeting-kind-dot" />
          )}
        </span>
        {time && <span className="meeting-chip-time">{time}</span>}
        <span className="meeting-chip-title">{item.title}</span>
      </button>
      {removable && (
        <button
          type="button"
          className="todo-cal-unplan"
          aria-label={`移出今天：${item.title}`}
          data-tip="移出今天，只清除计划日期"
          onClick={() => onRemoveFromMyDay?.(item.id)}
        >
          <X size={11} aria-hidden="true" />
        </button>
      )}
    </div>
  );
}

/** Day view card; My Today and focus markers sit beside the title. My Today
 *  cards also get a 移出今天 button beside the card to clear the planned date
 *  without changing the due date. Past-day planned rows show a read-only
 *  当日计划 badge instead. Completed rows keep their card and show struck
 *  through. */
export function TodoCalendarDayCard({
  item,
  focus,
  myDay,
  historical = false,
  onOpen,
  onRemoveFromMyDay,
}: {
  item: TodoItem;
  focus: boolean;
  myDay: boolean;
  historical?: boolean;
  onOpen: (item: TodoItem) => void;
  onRemoveFromMyDay?: (id: string) => void;
}) {
  const state = dueState(item);
  const time = item.due_time ? item.due_time.slice(0, 5) : "";
  const stateLabel = item.done
    ? "已完成"
    : state === "overdue"
      ? "逾期"
      : state === "today"
        ? "今天"
        : item.due_date
          ? "待办"
          : "无截止";
  const priorityLabel =
    item.priority > 0 ? PRIORITIES[item.priority]?.label : "";
  const removable = myDay && Boolean(onRemoveFromMyDay);
  return (
    <div className={"todo-cal-day-wrap" + (removable ? " has-unplan" : "")}>
      <button
        type="button"
        className={
          "meeting-day-card todo-cal-day-card" +
          (item.done ? " done" : "") +
          (item.due_date ? " " + state : "") +
          (item.priority > 0 ? " p" + item.priority : "") +
          (myDay ? " my-day" : "") +
          (historical ? " planned-history" : "") +
          (focus ? " focus" : "")
        }
        data-todo-id={item.id}
        data-todo-my-day={myDay ? "true" : undefined}
        data-todo-history={historical ? "true" : undefined}
        data-todo-focus={focus ? "true" : undefined}
        data-tip={`${item.title}${item.due_date ? " · " + formatDueLabel(item) : ""}${historical ? " · 当日计划" : ""}`}
        aria-label={`打开待办：${item.title}${myDay ? "，我的今天" : ""}${historical ? "，当日计划" : ""}${focus ? "，今日重点" : ""}`}
        onClick={() => onOpen(item)}
      >
        <span className="meeting-day-time">
          <b>{time || "全天"}</b>
          <small>{stateLabel}</small>
        </span>
        <span className="meeting-day-body">
          <span className="meeting-day-title-row">
            <strong>{item.title}</strong>
            {focus && (
              <span className="todo-cal-focus">
                <Star size={10} aria-hidden="true" fill="currentColor" />
                重点
              </span>
            )}
            {myDay && <span className="todo-cal-myday">我的今天</span>}
            {historical && <span className="todo-cal-history">当日计划</span>}
            {!item.done && priorityLabel && (
              <span className={"todo-cal-priority p" + item.priority}>
                优先级 {priorityLabel}
              </span>
            )}
            {item.tags.map((tag) => (
              <span key={tag} className="todo-cal-tag">
                #{tag}
              </span>
            ))}
          </span>
          {/* The left column already carries the time and due state for this
              day; repeating the deadline label here only added an empty line.
              The full due text stays in the card's hover tooltip. */}
          {item.notes && (
            <span className="meeting-day-notes">{item.notes}</span>
          )}
        </span>
      </button>
      {removable && (
        <button
          type="button"
          className="todo-cal-unplan-day"
          aria-label={`移出今天：${item.title}`}
          data-tip="移出今天，只清除计划日期"
          onClick={() => onRemoveFromMyDay?.(item.id)}
        >
          <X size={12} aria-hidden="true" />
          移出今天
        </button>
      )}
    </div>
  );
}

/**
 * Day / week / month view over the same flat list. The calendar uses the same
 * visual language as the meetings calendar, with todo state colors and
 * drag-to-reschedule. Every cell is derived from the due date, falling back to
 * the day it was created, so an undated item is still findable in "what did I
 * add that week" without inventing a due date. Planned rows are the exception:
 * rows whose `planned_date` is today appear on today's cell (sub-items
 * included) ahead of that day's bucket, with focus items marked. Rows whose
 * `planned_date` is an earlier visible day appear there as a read-only 当日计划
 * overlay (completed rows included, struck through), so yesterday's plan does
 * not vanish at midnight without any local snapshot.
 */
export default function TodoCalendar({
  items,
  onOpen,
  onMove,
  plannedItems = [],
  plannedOrder = [],
  focusIds = [],
  onRemoveFromMyDay,
  initialScale = "week",
  initialAnchor,
}: {
  items: TodoItem[];
  onOpen: (item: TodoItem) => void;
  onMove: (
    item: TodoItem,
    day: string,
  ) => void | boolean | Promise<void | boolean>;
  /** Non-archived rows that carry a planned_date (completed rows included). */
  plannedItems?: TodoItem[];
  /** Manual order of today's planned rows (from the My Today state). */
  plannedOrder?: readonly string[];
  focusIds?: string[];
  onRemoveFromMyDay?: (id: string) => void;
  initialScale?: CalendarScale;
  initialAnchor?: string;
}) {
  const today = todayKeyOf(new Date());
  const [scale, setScale] = useState<CalendarScale>(initialScale);
  const [anchor, setAnchor] = useState(initialAnchor ?? today);

  // Month view renders the padded month grid, including the leading/trailing
  // days of adjacent months. Bucket and overlay the full rendered range so a
  // today cell in that padding is not silently left without its My Today
  // items, and dropping onto a padding day lands inside the visible window.
  const monthCells = useMemo(
    () => (scale === "month" ? monthGrid(anchor) : null),
    [scale, anchor],
  );
  const { start, end } = useMemo(() => {
    if (monthCells) {
      return {
        start: monthCells[0],
        end: monthCells[monthCells.length - 1],
      };
    }
    return calendarWindow(scale, anchor);
  }, [monthCells, scale, anchor]);
  // The calendar is a day-index of top-level tasks only: sub-items belong to
  // their parent's detail view and would otherwise crowd the same cell. The
  // My Today overlay below is the one exception, because choosing a sub-item
  // for today is an explicit act.
  const parents = useMemo(
    () => items.filter((item) => !item.parent_id),
    [items],
  );
  const buckets = useMemo(
    () => bucketByDay(parents, start, end),
    [parents, start, end],
  );

  const plannedToday = useMemo(
    () =>
      orderedMyDayItems(plannedTodayItems(plannedItems, today), plannedOrder),
    [plannedItems, plannedOrder, today],
  );
  const myDayVisible = today >= start && today <= end;
  const myDayIds = useMemo(
    () => new Set(plannedToday.map((item) => item.id)),
    [plannedToday],
  );
  // Past planned days inside the rendered range. Today keeps rendering the
  // live planned rows above; future planned dates are ignored, and rows the
  // day's due/created bucket already contains keep their regular chip (still
  // draggable). Only rows placed purely by their planned_date are read-only.
  const historyByDay = useMemo(() => {
    const byDay = new Map<string, { items: TodoItem[]; ids: Set<string> }>();
    for (const item of plannedItems) {
      const day = item.planned_date;
      if (!day || item.archived) continue;
      if (day < start || day > end || day >= today) continue;
      let entry = byDay.get(day);
      if (!entry) {
        entry = { items: [], ids: new Set() };
        byDay.set(day, entry);
      }
      entry.items.push(item);
    }
    for (const [day, entry] of byDay) {
      const bucketIds = new Set(
        (buckets.get(day) ?? []).map((item) => item.id),
      );
      entry.ids = new Set(
        entry.items
          .filter((item) => !bucketIds.has(item.id))
          .map((item) => item.id),
      );
    }
    return byDay;
  }, [plannedItems, start, end, today, buckets]);
  const focusSet = useMemo(() => new Set(focusIds), [focusIds]);

  const visibleCount = useMemo(() => {
    const ids = new Set<string>();
    for (const list of buckets.values())
      for (const item of list) ids.add(item.id);
    if (myDayVisible) for (const item of plannedToday) ids.add(item.id);
    for (const entry of historyByDay.values())
      for (const item of entry.items) ids.add(item.id);
    return ids.size;
  }, [buckets, plannedToday, myDayVisible, historyByDay]);

  const dayList = (day: string) => {
    const dayItems = buckets.get(day) ?? [];
    if (day === today && myDayVisible && plannedToday.length > 0) {
      return mergeMyDayIntoDay(day, today, dayItems, plannedToday);
    }
    const planned = historyByDay.get(day);
    return planned ? mergePlannedIntoDay(dayItems, planned.items) : dayItems;
  };
  const dayEntries = dayList(anchor);
  const anchorHistoryIds = historyByDay.get(anchor)?.ids;

  const onDragOverDay = (e: DragEvent<HTMLDivElement>) => {
    e.preventDefault();
    e.dataTransfer.dropEffect = "move";
  };
  const onDropDay = (day: string, e: DragEvent<HTMLDivElement>) => {
    e.preventDefault();
    const id = e.dataTransfer.getData("text/plain");
    const sourceDay = e.dataTransfer.getData("application/x-todo-day");
    const decision = resolveCalendarDrop(
      items.find((i) => i.id === id),
      sourceDay,
      day,
      today,
      myDayIds.has(id),
    );
    if (!decision) return;
    void performCalendarDrop(decision, { onMove, onRemoveFromMyDay });
  };

  const calendarBar = (
    <div className="todo-calendar-bar meeting-calendar-bar">
      <div className="range-control" role="group" aria-label="日历视图">
        {CALENDAR_SCALES.map((option) => (
          <button
            key={option.value}
            className={scale === option.value ? "selected" : ""}
            aria-pressed={scale === option.value}
            onClick={() => setScale(option.value)}
          >
            {option.label}
          </button>
        ))}
      </div>
      <div className="todo-calendar-nav">
        <button
          type="button"
          className="icon-button"
          aria-label="上一段"
          onClick={() => setAnchor(shiftAnchor(scale, anchor, -1))}
        >
          <ChevronLeft size={15} />
        </button>
        {/* The target is the current window, so the label follows the scale:
            "today" would be wrong in week/month, where the window is a range
            and the anchor must jump back to *this* week or *this* month. */}
        <button
          type="button"
          className="text-button"
          onClick={() => setAnchor(today)}
        >
          {scale === "day"
            ? "回到今天"
            : scale === "week"
              ? "回到本周"
              : "回到本月"}
        </button>
        <button
          type="button"
          className="icon-button"
          aria-label="下一段"
          onClick={() => setAnchor(shiftAnchor(scale, anchor, 1))}
        >
          <ChevronRight size={15} />
        </button>
      </div>
      <div
        className="meeting-legend todo-calendar-legend"
        aria-label="待办状态图例"
      >
        <span className="meeting-legend-item todo-legend-normal">
          <i className="meeting-kind-dot" aria-hidden="true" />
          普通
        </span>
        <span className="meeting-legend-item todo-legend-today">
          <i className="meeting-kind-dot" aria-hidden="true" />
          今天
        </span>
        <span className="meeting-legend-item todo-legend-overdue">
          <i className="meeting-kind-dot" aria-hidden="true" />
          逾期
        </span>
        <span className="meeting-legend-item todo-legend-done">
          <i className="meeting-kind-dot" aria-hidden="true" />
          已完成
        </span>
        <span className="meeting-legend-item todo-legend-myday">
          <i className="todo-legend-spine" aria-hidden="true" />
          我的今天
        </span>
        <span className="meeting-legend-item todo-legend-history">
          <i className="todo-legend-spine history" aria-hidden="true" />
          当日计划
        </span>
        <span className="meeting-legend-item todo-legend-focus">
          <Star size={10} aria-hidden="true" fill="currentColor" />
          重点
        </span>
      </div>
      <span className="todo-calendar-title">
        {calendarTitle(scale, anchor)}
      </span>
      <span className="panel-tag">本视图 {visibleCount} 条</span>
    </div>
  );

  return (
    <Panel
      className={
        "meeting-calendar-panel todo-calendar-panel" +
        (scale === "week" || scale === "month" ? " calendar-fill" : "")
      }
      title="待办日历"
      eyebrow="CALENDAR"
      hint="拖动顶层条目到其他日期可改期；格子按截止日期落位，没有截止日期的条目落在创建当天，方便回看“那天加了什么”。“加入今天”会把条目的计划日期设为当天并随条目保存，计划日期是今天的条目（含子项）显示在今天的格子里并排在最前，以淡紫色左侧标记区分，★ 为今日重点；已完成但仍计划在今天的条目留在「我的今天」里并显示删除线。其他日期按计划日期显示「当日计划」（淡紫色虚线，只读，已按截止或创建日期落在那天的条目仍可拖动，已完成的条目不可拖动）。点条目上的 × 或「移出今天」只清除计划日期，不改截止日期；从今天的格子拖到其他日期会在改期成功后同时移出“我的今天”。子项请在详情中改期，点击条目打开详情。"
    >
      {calendarBar}

      {items.length === 0 && visibleCount === 0 && (
        <p className="meeting-empty-hint">
          还没有待办；先在清单页添加一条，它会按截止日期出现在日历里。
        </p>
      )}

      {scale === "day" ? (
        <div className="meeting-day-view todo-cal-day-view">
          {dayEntries.length === 0 ? (
            <p className="todo-hint meeting-empty">这一天还没有待办安排。</p>
          ) : (
            <div className="meeting-day-timeline">
              {dayEntries.map((item) => {
                const historical = Boolean(anchorHistoryIds?.has(item.id));
                return (
                  <TodoCalendarDayCard
                    key={item.id}
                    item={item}
                    focus={focusSet.has(item.id) && !historical && !item.done}
                    myDay={myDayIds.has(item.id) && !historical}
                    historical={historical}
                    onOpen={onOpen}
                    onRemoveFromMyDay={onRemoveFromMyDay}
                  />
                );
              })}
            </div>
          )}
        </div>
      ) : scale === "week" ? (
        <div
          className="meeting-week-grid todo-cal-week-grid"
          role="group"
          aria-label="周视图待办"
        >
          {calendarWeekColumns(start).map((days, columnIndex) => (
            <div
              key={days[0]}
              className={
                "meeting-week-pair" + (days.length === 1 ? " single" : "")
              }
              data-week-column={columnIndex}
            >
              {days.map((day) => {
                const list = dayList(day);
                const isToday = day === today;
                const historyIds = historyByDay.get(day)?.ids;
                return (
                  <div
                    key={day}
                    className={
                      "meeting-week-col todo-day-drop" +
                      (isToday ? " today" : "") +
                      (day === anchor ? " anchor" : "")
                    }
                    data-date={day}
                    onDragOver={onDragOverDay}
                    onDrop={(e) => onDropDay(day, e)}
                  >
                    <button
                      type="button"
                      className="meeting-week-head"
                      aria-label={`查看 ${day} 的待办`}
                      data-tip={`查看 ${day} 的待办`}
                      onClick={() => {
                        setAnchor(day);
                        setScale("day");
                      }}
                    >
                      <span>周{weekdayLabelOf(day)}</span>
                      <b>{Number(day.slice(8))}</b>
                      {isToday && <small>今天</small>}
                    </button>
                    <div className="meeting-week-items">
                      {list.length === 0 ? (
                        <span className="meeting-week-empty" aria-hidden="true">
                          —
                        </span>
                      ) : (
                        list.map((item) => {
                          const historical = Boolean(historyIds?.has(item.id));
                          return (
                            <TodoCalendarChip
                              key={item.id}
                              item={item}
                              day={day}
                              focus={focusSet.has(item.id) && !historical && !item.done}
                              myDay={myDayIds.has(item.id) && !historical}
                              historical={historical}
                              onOpen={onOpen}
                              onRemoveFromMyDay={onRemoveFromMyDay}
                            />
                          );
                        })
                      )}
                    </div>
                  </div>
                );
              })}
            </div>
          ))}
        </div>
      ) : (
        <div className="meeting-month-view todo-cal-month-view">
          <div className="todo-month-week" aria-hidden="true">
            {WEEKDAYS.map((day) => (
              <i key={day}>{day}</i>
            ))}
          </div>
          <div
            className="todo-month-grid meeting-month-grid"
            role="group"
            aria-label="月视图待办"
          >
            {(monthCells ?? monthGrid(anchor)).map((day) => {
              const list = dayList(day);
              const inMonth = day.slice(0, 7) === anchor.slice(0, 7);
              const isToday = day === today;
              const historyIds = historyByDay.get(day)?.ids;
              return (
                <div
                  key={day}
                  className={
                    "todo-month-cell meeting-month-cell" +
                    (inMonth ? "" : " out") +
                    (isToday ? " today" : "")
                  }
                  data-date={day}
                  onDragOver={onDragOverDay}
                  onDrop={(e) => onDropDay(day, e)}
                >
                  <div className="meeting-month-head">
                    <span className="todo-month-day">
                      {Number(day.slice(8))}
                    </span>
                    {isToday && <span className="meeting-today-tag">今天</span>}
                  </div>
                  <div className="todo-month-items meeting-month-items">
                    {list.slice(0, 3).map((item) => {
                      const historical = Boolean(historyIds?.has(item.id));
                      return (
                        <TodoCalendarChip
                          key={item.id}
                          item={item}
                          day={day}
                          focus={focusSet.has(item.id) && !historical && !item.done}
                          myDay={myDayIds.has(item.id) && !historical}
                          historical={historical}
                          onOpen={onOpen}
                          onRemoveFromMyDay={onRemoveFromMyDay}
                        />
                      );
                    })}
                    {list.length > 3 && (
                      <button
                        type="button"
                        className="todo-more meeting-more"
                        aria-label={`查看 ${day} 的全部 ${list.length} 条待办`}
                        onClick={() => {
                          setAnchor(day);
                          setScale("day");
                        }}
                      >
                        还有 {list.length - 3} 条
                      </button>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        </div>
      )}
    </Panel>
  );
}
