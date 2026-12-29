import { useEffect, useMemo, useState } from "react";
import { createPortal } from "react-dom";
import {
  ChevronLeft,
  ChevronRight,
  Clock3,
  FileText,
  ListTodo,
  MapPin,
  Plus,
  Repeat,
} from "lucide-react";
import { Panel } from "./components";
import * as service from "./service";
import type { MeetingItem, TodoItem } from "./types";
import { dateKey, isValidDateKey } from "./lib";
import { calendarWeekColumns } from "./todos";
import {
  MEETING_CALENDAR_SCALES,
  formatMeetingShortDate,
  meetingCalendarTitle,
  meetingCalendarWindow,
  meetingDurationLabel,
  meetingEndTimeLabel,
  meetingEventsForRange,
  meetingKind,
  meetingKindLabel,
  meetingMonthGrid,
  meetingOccurrenceData,
  meetingDefaultOccurrenceDate,
  meetingRepeatLabel,
  meetingTimeRange,
  meetingVisibleRange,
  meetingWeekdayLabel,
  shiftMeetingAnchor,
  type MeetingCalendarEntry,
  type MeetingCalendarScale,
} from "./meetings";
import { KindIcon } from "./MeetingKindIcon";
import { MeetingEditor } from "./MeetingEditor";
import type { MeetingEditorState } from "./meetingEditorModel";

export { MeetingEditor };

const MONTH_WEEKDAYS = ["一", "二", "三", "四", "五", "六", "日"];

function entryAriaLabel(entry: MeetingCalendarEntry, now: Date): string {
  const kind = meetingKind(entry.meeting);
  return `编辑${meetingKindLabel(kind)}：${entry.meeting.title}，${formatMeetingShortDate(entry.occurrence.date, now)} ${meetingTimeRange(entry.meeting)}`;
}

/**
 * Meetings tab: a day / week / month calendar over recurring series.
 * Recurring meetings are blue and one-off meetings are gold; clicking any
 * event opens the editor modal for that occurrence (its own location, notes,
 * summary and linked todos are edited independently of other dates).
 */
export default function TodoMeetings({
  meetings,
  todos,
  onChanged,
  onOpenTodo,
  openMeetingTarget = null,
  onOpenMeetingHandled,
}: {
  meetings: MeetingItem[];
  todos: TodoItem[];
  onChanged: (scope?: "todos" | "meetings") => Promise<void>;
  /** Open a linked todo's detail panel (closes the meeting editor first). */
  onOpenTodo: (todo: TodoItem) => void;
  /** One-shot meeting occurrence requested by a jump from the todo detail. */
  openMeetingTarget?: { id: string; date: string } | null;
  onOpenMeetingHandled?: () => void;
}) {
  const [now, setNow] = useState(() => new Date());
  const today = dateKey(now);
  const [scale, setScale] = useState<MeetingCalendarScale>("month");
  const [anchor, setAnchor] = useState(today);
  const [editor, setEditor] = useState<MeetingEditorState | null>(null);
  const editable = service.desktop || service.todosDemo;

  // Completed and archived todos are not part of the active list. Resolve only
  // the ids linked from meetings so existing links (and day-card counts) stay
  // valid without loading the whole completed view or archive. Refetch when
  // the sorted set of missing linked ids changes, not on unrelated todo
  // refreshes.
  const [resolvedTodos, setResolvedTodos] = useState<TodoItem[]>([]);
  const linkedTodoIds = useMemo(() => {
    const ids = new Set<string>();
    for (const meeting of meetings)
      for (const data of Object.values(meeting.occurrences ?? {}))
        for (const id of data.todo_ids ?? []) ids.add(id);
    return ids;
  }, [meetings]);
  const missingTodoIds = useMemo(() => {
    const activeIds = new Set(todos.map((todo) => todo.id));
    return [...linkedTodoIds].filter((id) => !activeIds.has(id)).sort();
  }, [linkedTodoIds, todos]);
  // Depend on the sorted missing id string rather than every new `todos`
  // reference: an unrelated todo refresh must not refetch the same rows.
  const missingTodoKey = missingTodoIds.join("\u0000");
  useEffect(() => {
    if (missingTodoKey === "") {
      setResolvedTodos((prev) => (prev.length === 0 ? prev : []));
      return;
    }
    const missing = missingTodoKey.split("\u0000");
    let cancelled = false;
    void service
      .getTodoSubtrees(missing)
      .then((rows) => {
        if (cancelled) return;
        setResolvedTodos((prev) =>
          JSON.stringify(prev) === JSON.stringify(rows) ? prev : rows,
        );
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [missingTodoKey]);
  const mergedTodos = useMemo(() => {
    const activeIds = new Set(todos.map((todo) => todo.id));
    return [
      ...todos,
      ...resolvedTodos.filter((todo) => !activeIds.has(todo.id)),
    ];
  }, [todos, resolvedTodos]);

  // No polling timers: refresh "now" when the window regains focus or the
  // user navigates, matching the rest of the tray-friendly UI.
  useEffect(() => {
    const onFocus = () => setNow(new Date());
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, []);

  const { start, end } = useMemo(
    () =>
      scale === "month"
        ? meetingVisibleRange(scale, anchor)
        : meetingCalendarWindow(scale, anchor),
    [scale, anchor],
  );
  const buckets = useMemo(
    () => meetingEventsForRange(meetings, start, end, now),
    [meetings, start, end, now],
  );
  const visibleCount = useMemo(() => {
    let count = 0;
    for (const list of buckets.values()) count += list.length;
    return count;
  }, [buckets]);

  const openCreate = () => {
    const fresh = new Date();
    setNow(fresh);
    setEditor({
      mode: "create",
      date: isValidDateKey(anchor) ? anchor : dateKey(fresh),
    });
  };
  const openEdit = (
    meeting: MeetingItem,
    occurrenceDate: string = meetingDefaultOccurrenceDate(meeting),
  ) => {
    setNow(new Date());
    setEditor({
      mode: "edit",
      meeting,
      occurrenceDate: meeting.repeat === "none" ? meeting.date : occurrenceDate,
    });
  };
  const jumpToDay = (day: string) => {
    setNow(new Date());
    setAnchor(day);
    setScale("day");
  };
  const goToday = () => {
    const fresh = new Date();
    setNow(fresh);
    setAnchor(dateKey(fresh));
  };
  // A jump from the todo detail's linked meetings asks this tab to open one
  // meeting occurrence's editor. It is one-shot: acknowledge immediately so
  // closing the editor afterwards does not reopen it.
  useEffect(() => {
    if (!openMeetingTarget) return;
    const target = meetings.find(
      (meeting) => meeting.id === openMeetingTarget.id,
    );
    if (target) {
      if (isValidDateKey(openMeetingTarget.date))
        setAnchor(openMeetingTarget.date);
      openEdit(target, openMeetingTarget.date);
    }
    onOpenMeetingHandled?.();
  }, [openMeetingTarget, meetings, onOpenMeetingHandled]);
  const openTodoFromEditor = (todo: TodoItem) => {
    setEditor(null);
    onOpenTodo(todo);
  };

  const entriesFor = (day: string) => buckets.get(day) ?? [];
  const todoIds = useMemo(
    () => new Set(mergedTodos.map((todo) => todo.id)),
    [mergedTodos],
  );

  const eventChip = (entry: MeetingCalendarEntry) => {
    const kind = meetingKind(entry.meeting);
    return (
      <button
        key={`${entry.meeting.id}-${entry.occurrence.date}`}
        type="button"
        className={
          "meeting-event-chip meeting-kind-" +
          kind +
          (entry.occurrence.active ? " active" : "")
        }
        data-meeting-id={entry.meeting.id}
        data-meeting-date={entry.occurrence.date}
        data-meeting-kind={kind}
        data-tip={`${entry.meeting.title} · ${meetingTimeRange(entry.meeting)} · ${meetingKindLabel(kind)}`}
        aria-label={entryAriaLabel(entry, now)}
        onClick={() => openEdit(entry.meeting, entry.occurrence.date)}
      >
        <span className="meeting-chip-icon">
          <KindIcon kind={kind} />
        </span>
        <span className="meeting-chip-time">{entry.meeting.start_time}</span>
        <span className="meeting-chip-title">{entry.meeting.title}</span>
      </button>
    );
  };

  const dayCard = (entry: MeetingCalendarEntry) => {
    const kind = meetingKind(entry.meeting);
    const content = meetingOccurrenceData(entry.meeting, entry.occurrence.date);
    const linkedTodoCount = content.todo_ids.filter((id) =>
      todoIds.has(id),
    ).length;
    return (
      <button
        key={`${entry.meeting.id}-${entry.occurrence.date}`}
        type="button"
        className={
          "meeting-day-card meeting-kind-" +
          kind +
          (entry.occurrence.active ? " active" : "")
        }
        data-meeting-id={entry.meeting.id}
        data-meeting-date={entry.occurrence.date}
        data-meeting-kind={kind}
        data-tip={`编辑：${entry.meeting.title}`}
        aria-label={entryAriaLabel(entry, now)}
        onClick={() => openEdit(entry.meeting, entry.occurrence.date)}
      >
        <span className="meeting-day-time">
          <b>{entry.meeting.start_time}</b>
          <small>
            至{" "}
            {meetingEndTimeLabel(
              entry.meeting.start_time,
              entry.meeting.duration_minutes,
            )}
          </small>
        </span>
        <span className="meeting-day-body">
          <span className="meeting-day-title-row">
            <strong>{entry.meeting.title}</strong>
            <span className="meeting-kind-badge">
              <KindIcon kind={kind} />
              {meetingKindLabel(kind)}
            </span>
            {entry.occurrence.active && (
              <span className="meeting-active-badge">进行中</span>
            )}
          </span>
          <span className="meeting-day-meta">
            <Clock3 size={12} aria-hidden="true" />
            {meetingTimeRange(entry.meeting)} ·{" "}
            {meetingDurationLabel(entry.meeting.duration_minutes)}
            {entry.meeting.repeat !== "none" &&
              ` · ${meetingRepeatLabel(entry.meeting)}`}
          </span>
          {content.location && (
            <span className="meeting-day-meta">
              <MapPin size={12} aria-hidden="true" />
              {content.location}
            </span>
          )}
          {linkedTodoCount > 0 && (
            <span className="meeting-day-meta">
              <ListTodo size={12} aria-hidden="true" />
              关联 {linkedTodoCount} 条待办
            </span>
          )}
          {content.summary && (
            <span className="meeting-day-meta meeting-day-summary">
              <FileText size={12} aria-hidden="true" />
              已填写会议总结
            </span>
          )}
          {content.notes && (
            <span className="meeting-day-notes">{content.notes}</span>
          )}
        </span>
      </button>
    );
  };

  const dayEntries = entriesFor(anchor);
  const weekColumns = scale === "week" ? calendarWeekColumns(start) : [];
  const monthCells = scale === "month" ? meetingMonthGrid(anchor) : [];
  const todayLabel =
    scale === "day" ? "回到今天" : scale === "week" ? "回到本周" : "回到本月";

  return (
    <Panel
      className={
        "meeting-calendar-panel" +
        (scale === "week" || scale === "month" ? " calendar-fill" : "")
      }
      title="会议日历"
      eyebrow="MEETINGS"
      hint="点击会议可打开编辑弹窗；周期会议用蓝色、一次性会议用金色区分。每次会议的地点、备注、会议总结和关联待办分别保存、互不共享，主题、时间、提前提醒与周期规则作用于整个系列。弹窗里可以关联清单待办，待办详情也能查看和调整关联。会议只保存在本机 meetings.json，不进入键鼠统计与备份文件。"
      action={
        <button
          type="button"
          className="primary-button meeting-add-button"
          disabled={!editable}
          data-tip={!editable ? "仅桌面端可保存会议" : "增加会议"}
          onClick={openCreate}
        >
          <Plus size={14} aria-hidden="true" />
          增加会议
        </button>
      }
    >
      <div className="todo-calendar-bar meeting-calendar-bar">
        <div className="range-control" role="group" aria-label="日历视图">
          {MEETING_CALENDAR_SCALES.map((option) => (
            <button
              key={option.value}
              type="button"
              className={scale === option.value ? "selected" : ""}
              aria-pressed={scale === option.value}
              onClick={() => {
                setNow(new Date());
                setScale(option.value);
              }}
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
            data-tip="上一段"
            onClick={() => {
              setNow(new Date());
              setAnchor(shiftMeetingAnchor(scale, anchor, -1));
            }}
          >
            <ChevronLeft size={15} />
          </button>
          <button type="button" className="text-button" onClick={goToday}>
            {todayLabel}
          </button>
          <button
            type="button"
            className="icon-button"
            aria-label="下一段"
            data-tip="下一段"
            onClick={() => {
              setNow(new Date());
              setAnchor(shiftMeetingAnchor(scale, anchor, 1));
            }}
          >
            <ChevronRight size={15} />
          </button>
        </div>
        <div className="meeting-legend" aria-label="会议类型图例">
          <span className="meeting-legend-item meeting-kind-recurring">
            <i className="meeting-kind-dot" aria-hidden="true" />
            <Repeat size={11} aria-hidden="true" />
            周期会议
          </span>
          <span className="meeting-legend-item meeting-kind-once">
            <i className="meeting-kind-dot" aria-hidden="true" />
            一次性会议
          </span>
        </div>
        <span className="todo-calendar-title meeting-calendar-title">
          {meetingCalendarTitle(scale, anchor, now)}
        </span>
        <span className="panel-tag">本视图 {visibleCount} 场</span>
      </div>

      {meetings.length === 0 && (
        <p className="meeting-empty-hint">
          {editable
            ? "还没有会议，点击右上角「增加会议」创建一次性会议或周期会议。"
            : "当前浏览器预览不可保存会议；请在桌面端创建和编辑会议。"}
        </p>
      )}

      {scale === "day" ? (
        <div className="meeting-day-view">
          {dayEntries.length === 0 ? (
            <p className="todo-hint meeting-empty">这一天还没有会议安排。</p>
          ) : (
            <div className="meeting-day-timeline">
              {dayEntries.map(dayCard)}
            </div>
          )}
        </div>
      ) : scale === "week" ? (
        <div className="meeting-week-grid" role="group" aria-label="周视图会议">
          {weekColumns.map((days, columnIndex) => (
            <div
              key={days[0]}
              className={
                "meeting-week-pair" + (days.length === 1 ? " single" : "")
              }
              data-week-column={columnIndex}
            >
              {days.map((day) => {
                const entries = entriesFor(day);
                const isToday = day === today;
                return (
                  <div
                    key={day}
                    className={
                      "meeting-week-col" +
                      (isToday ? " today" : "") +
                      (day === anchor ? " anchor" : "")
                    }
                    data-date={day}
                  >
                    <button
                      type="button"
                      className="meeting-week-head"
                      aria-label={`查看 ${day} 的日视图`}
                      data-tip={`查看 ${day} 的日视图`}
                      onClick={() => jumpToDay(day)}
                    >
                      <span>{meetingWeekdayLabel(day)}</span>
                      <b>{Number(day.slice(8))}</b>
                      {isToday && <small>今天</small>}
                    </button>
                    <div className="meeting-week-items">
                      {entries.length === 0 ? (
                        <span className="meeting-week-empty" aria-hidden="true">
                          —
                        </span>
                      ) : (
                        entries.map(eventChip)
                      )}
                    </div>
                  </div>
                );
              })}
            </div>
          ))}
        </div>
      ) : (
        <div className="meeting-month-view">
          <div className="todo-month-week" aria-hidden="true">
            {MONTH_WEEKDAYS.map((day) => (
              <i key={day}>{day}</i>
            ))}
          </div>
          <div
            className="todo-month-grid meeting-month-grid"
            role="group"
            aria-label="月视图会议"
          >
            {monthCells.map((day) => {
              const entries = entriesFor(day);
              const inMonth = day.slice(0, 7) === anchor.slice(0, 7);
              const isToday = day === today;
              return (
                <div
                  key={day}
                  className={
                    "todo-month-cell meeting-month-cell" +
                    (inMonth ? "" : " out") +
                    (isToday ? " today" : "")
                  }
                  data-date={day}
                >
                  <div className="meeting-month-head">
                    <span className="todo-month-day">
                      {Number(day.slice(8))}
                    </span>
                    {isToday && <span className="meeting-today-tag">今天</span>}
                  </div>
                  <div className="todo-month-items meeting-month-items">
                    {entries.slice(0, 3).map(eventChip)}
                    {entries.length > 3 && (
                      <button
                        type="button"
                        className="todo-more meeting-more"
                        aria-label={`查看 ${day} 的全部 ${entries.length} 场会议`}
                        onClick={() => jumpToDay(day)}
                      >
                        还有 {entries.length - 3} 场
                      </button>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        </div>
      )}

      {editor &&
        createPortal(
          <MeetingEditor
            key={
              editor.mode === "edit"
                ? `edit-${editor.meeting.id}-${editor.occurrenceDate}`
                : `create-${editor.date}`
            }
            editor={editor}
            todos={mergedTodos}
            onOpenTodo={openTodoFromEditor}
            onClose={() => setEditor(null)}
            onChanged={onChanged}
          />,
          document.body,
        )}
    </Panel>
  );
}
