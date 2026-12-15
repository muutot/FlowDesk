import { useMemo, useState } from "react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import type { TodoItem } from "./types";
import { Panel, Note } from "./components";
import {
  CALENDAR_SCALES,
  bucketByDay,
  bucketByHour,
  calendarTitle,
  calendarWindow,
  formatDueLabel,
  monthGrid,
  shiftAnchor,
  todayKeyOf,
  dueState,
} from "./todos";

const WEEKDAYS = ["一", "二", "三", "四", "五", "六", "日"];

/**
 * Day / week / month view over the same flat list. Every cell is derived from
 * the due date, falling back to the day it was created, so an undated item is
 * still findable in "what did I add that week" without inventing a due date.
 */
export default function TodoCalendar({
  items,
  onOpen,
  onMove,
}: {
  items: TodoItem[];
  onOpen: (item: TodoItem) => void;
  onMove: (item: TodoItem, day: string) => void;
}) {
  const today = todayKeyOf(new Date());
  const [scale, setScale] = useState<"day" | "week" | "month" | "agenda">(
    "week",
  );
  const [anchor, setAnchor] = useState(today);

  const { start, end } = useMemo(
    () => calendarWindow(scale, anchor),
    [scale, anchor],
  );
  // The calendar is a day-index of top-level tasks only: sub-items belong to
  // their parent's detail view and would otherwise crowd the same cell.
  const parents = useMemo(
    () => items.filter((item) => !item.parent_id),
    [items],
  );
  const buckets = useMemo(
    () => bucketByDay(parents, start, end),
    [parents, start, end],
  );

  const hourBuckets = useMemo(
    () => (scale === "agenda" ? bucketByHour(parents, anchor) : new Map()),
    [scale, parents, anchor],
  );
  const hourRows = [
    ...Array.from(
      { length: 24 },
      (_, hour) => `${String(hour).padStart(2, "0")}:00`,
    ),
    "全天/未设时间",
  ];
  const chip = (item: TodoItem) => {
    const state = dueState(item);
    return (
      <button
        key={item.id}
        type="button"
        className={
          "todo-chip" +
          (item.done ? " done" : "") +
          (item.due_date ? " " + state : "") +
          (item.priority > 0 ? " p" + item.priority : "")
        }
        title={`${item.title}${item.due_date ? " · " + formatDueLabel(item) : ""}`}
        draggable
        onDragStart={(e) => {
          e.dataTransfer.setData("text/plain", item.id);
          e.dataTransfer.effectAllowed = "move";
        }}
        onClick={() => onOpen(item)}
      >
        {item.done && <span aria-hidden="true">✓</span>}
        {item.title}
      </button>
    );
  };

  const dayList = (day: string) => buckets.get(day) ?? [];

  return (
    <>
      <div className="todo-calendar-bar">
        <div className="range-control">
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
            {scale === "day" || scale === "agenda"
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
        <span className="todo-calendar-title">
          {calendarTitle(scale, anchor)}
        </span>
      </div>

      {scale === "agenda" ? (
        <Panel
          title="日程"
          eyebrow="AGENDA"
          action={
            <span className="panel-tag">{anchor.replaceAll("-", ".")}</span>
          }
        >
          <div className="todo-agenda-list">
            {hourRows.map((hour) => {
              const list = hourBuckets.get(hour) ?? [];
              return (
                <div key={hour} className="todo-agenda-row">
                  <time>{hour === "全天/未设时间" ? "未设时间" : hour}</time>
                  <div className="todo-agenda-items">
                    {list.length === 0 ? (
                      <span className="todo-hint">—</span>
                    ) : (
                      list.map(chip)
                    )}
                  </div>
                </div>
              );
            })}
          </div>
          <Note>
            仅按已有的截止日期与时间展示；“未设时间”不会被当作 00:00 截止。
          </Note>
        </Panel>
      ) : scale === "month" ? (
        <Panel title="月视图" eyebrow="MONTH">
          <div className="todo-month-week" aria-hidden="true">
            {WEEKDAYS.map((day) => (
              <i key={day}>{day}</i>
            ))}
          </div>
          <div className="todo-month-grid">
            {monthGrid(anchor).map((day) => {
              const list = dayList(day);
              const inMonth = day.slice(0, 7) === anchor.slice(0, 7);
              return (
                <div
                  key={day}
                  className={
                    "todo-month-cell" +
                    (inMonth ? "" : " out") +
                    (day === today ? " today" : "")
                  }
                  onDragOver={(e) => {
                    e.preventDefault();
                    e.dataTransfer.dropEffect = "move";
                  }}
                  onDrop={(e) => {
                    e.preventDefault();
                    const id = e.dataTransfer.getData("text/plain");
                    const item = parents.find((i) => i.id === id);
                    if (item) onMove(item, day);
                  }}
                >
                  <span className="todo-month-day">{Number(day.slice(8))}</span>
                  <div className="todo-month-items">
                    {list.slice(0, 3).map(chip)}
                    {list.length > 3 && (
                      <span className="todo-more">
                        还有 {list.length - 3} 条
                      </span>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
          <Note>
            格子按截止日期落位；没有截止日期的条目落在创建当天，方便回看“那天加了什么”。
          </Note>
        </Panel>
      ) : (
        <div className={"todo-day-columns " + scale}>
          {Array.from({ length: scale === "day" ? 1 : 7 }, (_, index) => {
            const day = (() => {
              const d = new Date(start + "T12:00:00");
              d.setDate(d.getDate() + index);
              return todayKeyOf(d);
            })();
            const list = dayList(day);
            const weekday = WEEKDAYS[(index + 0) % 7];
            return (
              <div
                key={day}
                className="todo-day-drop"
                onDragOver={(e) => {
                  e.preventDefault();
                  e.dataTransfer.dropEffect = "move";
                }}
                onDrop={(e) => {
                  e.preventDefault();
                  const id = e.dataTransfer.getData("text/plain");
                  const item = parents.find((i) => i.id === id);
                  if (item) onMove(item, day);
                }}
              >
                <Panel
                  className={"todo-day-panel" + (day === today ? " today" : "")}
                  title={
                    scale === "day"
                      ? day.replaceAll("-", ".")
                      : `周${weekday} ${day.slice(5).replace("-", ".")}`
                  }
                  eyebrow={day === today ? "TODAY" : undefined}
                  action={
                    scale === "day" ? (
                      <span className="panel-tag">{list.length}</span>
                    ) : (
                      <button
                        type="button"
                        className="panel-tag panel-tag-link"
                        aria-label={"查看 " + day + " 的待办"}
                        title={"查看 " + day + " 的待办"}
                        onClick={() => {
                          setAnchor(day);
                          setScale("day");
                        }}
                      >
                        {list.length}
                      </button>
                    )
                  }
                >
                  {list.length === 0 ? (
                    <p className="todo-hint">—</p>
                  ) : (
                    <div className="todo-chip-list">{list.map(chip)}</div>
                  )}
                </Panel>
              </div>
            );
          })}
        </div>
      )}
    </>
  );
}
