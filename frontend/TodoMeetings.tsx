import { useEffect, useId, useMemo, useRef, useState } from "react";
import type { FormEvent, KeyboardEvent as ReactKeyboardEvent } from "react";
import { createPortal } from "react-dom";
import {
  Check,
  ChevronLeft,
  ChevronRight,
  Clock3,
  FileText,
  Info,
  ListTodo,
  MapPin,
  Plus,
  Repeat,
  Trash2,
  X,
} from "lucide-react";
import { DateField } from "./DateField";
import { DateTimeFields } from "./DateTimeFields";
import { Panel } from "./components";
import * as service from "./service";
import type { MeetingItem, MeetingRepeat, TodoItem } from "./types";
import { dateKey, isValidDateKey } from "./lib";
import { calendarWeekColumns } from "./todos";
import {
  MEETING_CALENDAR_SCALES,
  MEETING_DURATION_MAX,
  MEETING_DURATION_MIN,
  MEETING_LOCATION_MAX,
  MEETING_NOTES_MAX,
  MEETING_REPEAT_OPTIONS,
  MEETING_REPEAT_UNITS,
  MEETING_SUMMARY_MAX,
  MEETING_TITLE_MAX,
  MEETING_TODO_LINKS_MAX,
  MEETING_WEEKDAYS,
  draftToMeetingInput,
  emptyMeetingDraft,
  firstMeetingOccurrences,
  firstOccurrenceDate,
  formatMeetingDateLabel,
  formatMeetingShortDate,
  isMeetingOccurrenceDate,
  meetingCalendarTitle,
  meetingCalendarWindow,
  meetingCollapsePlan,
  meetingCollapseWarning,
  meetingDurationLabel,
  meetingDraftHasContent,
  meetingEditedOccurrenceWarning,
  meetingEndTimeLabel,
  meetingEventsForRange,
  meetingKind,
  meetingKindLabel,
  meetingMonthGrid,
  meetingOccurrenceData,
  meetingDefaultOccurrenceDate,
  meetingRepeatLabel,
  meetingTimeRange,
  meetingToDraft,
  meetingVisibleRange,
  meetingWeekdayLabel,
  setTodoLink,
  shiftMeetingAnchor,
  upcomingMeetingOccurrences,
  weekdayOfDate,
  type MeetingCalendarEntry,
  type MeetingCalendarScale,
  type MeetingDraft,
} from "./meetings";

const MONTH_WEEKDAYS = ["一", "二", "三", "四", "五", "六", "日"];

type MeetingEditorState =
  | { mode: "create"; date: string }
  | { mode: "edit"; meeting: MeetingItem; occurrenceDate: string };

type MeetingEditorTab = "basic" | "links" | "summary" | "schedule";

const MEETING_EDITOR_TABS: { value: MeetingEditorTab; label: string }[] = [
  { value: "basic", label: "基本信息" },
  { value: "links", label: "关联待办" },
  { value: "summary", label: "会议总结" },
  { value: "schedule", label: "周期与预览" },
];

/** Land on the tab that owns the field reported by draft validation. */
function meetingErrorTab(message: string): MeetingEditorTab {
  if (message.includes("总结")) return "summary";
  if (message.includes("关联") || message.includes("待办 ID")) return "links";
  if (/重复|间隔|每周|结束日期|周期/.test(message)) return "schedule";
  return "basic";
}

function KindIcon({ kind }: { kind: "recurring" | "once" }) {
  return kind === "recurring" ? (
    <Repeat size={10} aria-hidden="true" />
  ) : (
    <i className="meeting-kind-dot" aria-hidden="true" />
  );
}

function entryAriaLabel(entry: MeetingCalendarEntry, now: Date): string {
  const kind = meetingKind(entry.meeting);
  return `编辑${meetingKindLabel(kind)}：${entry.meeting.title}，${formatMeetingShortDate(entry.occurrence.date, now)} ${meetingTimeRange(entry.meeting)}`;
}

function initialDraft(editor: MeetingEditorState): MeetingDraft {
  if (editor.mode === "edit")
    return meetingToDraft(editor.meeting, editor.occurrenceDate);
  const draft = emptyMeetingDraft(new Date());
  if (isValidDateKey(editor.date)) {
    return {
      ...draft,
      date: editor.date,
      repeat_weekdays: [weekdayOfDate(editor.date)],
    };
  }
  return draft;
}

export function MeetingEditor({
  editor,
  todos,
  onClose,
  onChanged,
  onOpenTodo,
}: {
  editor: MeetingEditorState;
  todos: TodoItem[];
  onClose: () => void;
  onChanged: (scope?: "todos" | "meetings") => Promise<void>;
  /** Jump to a linked todo's detail panel (closes this editor first). */
  onOpenTodo: (todo: TodoItem) => void;
}) {
  const editing = editor.mode === "edit" ? editor.meeting : null;
  const sourceOccurrenceDate =
    editor.mode === "edit" ? editor.occurrenceDate : "";
  const [draft, setDraft] = useState<MeetingDraft>(() => initialDraft(editor));
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [todoQuery, setTodoQuery] = useState("");
  const [tab, setTab] = useState<MeetingEditorTab>("basic");
  const [occurrenceHintOpen, setOccurrenceHintOpen] = useState(false);
  const [baseNow] = useState(() => new Date());
  const [todoPickerOpen, setTodoPickerOpen] = useState(false);
  const [todoSelected, setTodoSelected] = useState<string[]>([]);
  const [todoPickerError, setTodoPickerError] = useState("");
  const titleRef = useRef<HTMLInputElement>(null);
  const todoPickerSearchRef = useRef<HTMLInputElement | null>(null);
  const tabListRef = useRef<HTMLDivElement>(null);
  const tabBaseId = useId();
  const occurrenceHintId = `${tabBaseId}-occurrence-hint`;
  const editable = service.desktop || service.todosDemo;

  // Focus the first field and restore the opener's focus on close.
  useEffect(() => {
    const previous = document.activeElement as HTMLElement | null;
    titleRef.current?.focus();
    return () => {
      if (previous?.isConnected) previous.focus();
    };
  }, []);

  useEffect(() => {
    if (!todoPickerOpen) return;
    const previous = document.activeElement as HTMLElement | null;
    todoPickerSearchRef.current?.focus();
    return () => {
      if (previous?.isConnected) previous.focus();
    };
  }, [todoPickerOpen]);

  const onTabKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    const currentIndex = MEETING_EDITOR_TABS.findIndex(
      (entry) => entry.value === tab,
    );
    let nextIndex = currentIndex;
    if (event.key === "ArrowRight") {
      nextIndex = (currentIndex + 1) % MEETING_EDITOR_TABS.length;
    } else if (event.key === "ArrowLeft") {
      nextIndex =
        (currentIndex - 1 + MEETING_EDITOR_TABS.length) %
        MEETING_EDITOR_TABS.length;
    } else if (event.key === "Home") {
      nextIndex = 0;
    } else if (event.key === "End") {
      nextIndex = MEETING_EDITOR_TABS.length - 1;
    } else {
      return;
    }
    event.preventDefault();
    setTab(MEETING_EDITOR_TABS[nextIndex].value);
    tabListRef.current
      ?.querySelectorAll<HTMLButtonElement>('[role="tab"]')
      [nextIndex]?.focus();
  };

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      if (todoPickerOpen) {
        event.preventDefault();
        if (!busy) {
          setTodoPickerOpen(false);
          setTodoQuery("");
          setTodoSelected([]);
          setTodoPickerError("");
        }
        return;
      }
      // Open date/time pickers consume Escape before it reaches the window.
      event.preventDefault();
      if (!busy) onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [busy, onClose, todoPickerOpen]);

  const updateDraft = (patch: Partial<MeetingDraft>) =>
    setDraft((previous) => ({ ...previous, ...patch }));

  const changeStart = (date: string, time: string) =>
    setDraft((previous) => {
      let repeatWeekdays = previous.repeat_weekdays;
      if (
        previous.repeat === "weekly" &&
        date !== previous.date &&
        isValidDateKey(date) &&
        previous.repeat_weekdays.length <= 1
      ) {
        const oldWeekday = isValidDateKey(previous.date)
          ? weekdayOfDate(previous.date)
          : null;
        if (
          previous.repeat_weekdays.length === 0 ||
          previous.repeat_weekdays[0] === oldWeekday
        ) {
          repeatWeekdays = [weekdayOfDate(date)];
        }
      }
      return {
        ...previous,
        date,
        start_time: time,
        repeat_weekdays: repeatWeekdays,
      };
    });

  const changeRepeat = (repeat: MeetingRepeat) =>
    setDraft((previous) => {
      let repeatWeekdays = previous.repeat_weekdays;
      if (
        repeat === "weekly" &&
        repeatWeekdays.length === 0 &&
        isValidDateKey(previous.date)
      ) {
        repeatWeekdays = [weekdayOfDate(previous.date)];
      }
      // Collapsing a recurring series to a one-off keeps the occurrence being
      // edited: its content follows that date as the new single meeting.
      const editedOccurrence = previous.occurrence_date.trim();
      const collapseToOnce =
        repeat === "none" &&
        previous.repeat !== "none" &&
        isValidDateKey(editedOccurrence);
      const date = collapseToOnce ? editedOccurrence : previous.date;
      if (collapseToOnce) repeatWeekdays = [weekdayOfDate(date)];
      // Switching between one-off and recurring changes which occurrence owns
      // the content; let the draft derive the target date again.
      const occurrence_date =
        repeat === "none" || previous.repeat === "none"
          ? ""
          : previous.occurrence_date;
      return {
        ...previous,
        date,
        repeat,
        repeat_weekdays: repeatWeekdays,
        occurrence_date,
      };
    });

  const toggleWeekday = (day: number) =>
    setDraft((previous) => {
      const exists = previous.repeat_weekdays.includes(day);
      const next = exists
        ? previous.repeat_weekdays.filter((entry) => entry !== day)
        : [...previous.repeat_weekdays, day];
      return {
        ...previous,
        repeat_weekdays: Array.from(new Set(next)).sort((a, b) => a - b),
      };
    });

  const kind = meetingKind({ repeat: draft.repeat });
  const kindLabel = meetingKindLabel(kind);
  const repeatUnit =
    draft.repeat === "none" ? "" : MEETING_REPEAT_UNITS[draft.repeat];
  // Content (location/notes/summary/todo links) is always scoped to one
  // occurrence; the context bar explains that while a series is involved.
  const occurrenceScoped =
    draft.repeat !== "none" || (editing !== null && editing.repeat !== "none");
  const intervalNumber = /^\d+$/.test(draft.repeat_interval.trim())
    ? Number(draft.repeat_interval.trim())
    : 1;
  const explicitOccurrence = draft.occurrence_date.trim();
  const effectiveOccurrenceDate =
    draft.repeat === "none"
      ? draft.date
      : isValidDateKey(explicitOccurrence)
        ? explicitOccurrence
        : (firstOccurrenceDate(
            draft.date,
            draft.repeat,
            intervalNumber,
            draft.repeat_weekdays,
          ) ?? draft.date);
  const summaryLength = [...draft.summary].length;
  const todoById = useMemo(
    () => new Map(todos.map((todo) => [todo.id, todo])),
    [todos],
  );
  const staleTodoCount = draft.todo_ids.filter(
    (id) => !todoById.has(id),
  ).length;
  const linkedTodos = useMemo(
    () =>
      draft.todo_ids
        .map((id) => todoById.get(id))
        .filter((todo): todo is TodoItem => Boolean(todo)),
    [draft.todo_ids, todoById],
  );
  const linkedTodoCount = linkedTodos.length;
  const linkableTodos = useMemo(
    () => todos.filter((todo) => !draft.todo_ids.includes(todo.id)),
    [todos, draft.todo_ids],
  );
  const remainingTodoLinks = Math.max(
    0,
    MEETING_TODO_LINKS_MAX - draft.todo_ids.length - todoSelected.length,
  );
  const todoNeedle = todoQuery.trim().toLowerCase();
  const visibleTodos = useMemo(() => {
    if (!todoNeedle) return linkableTodos;
    return linkableTodos.filter(
      (todo) =>
        todo.title.toLowerCase().includes(todoNeedle) ||
        todo.tags.some((tag) => tag.toLowerCase().includes(todoNeedle)),
    );
  }, [linkableTodos, todoNeedle]);
  const toggleTodoLink = (todoId: string, linked: boolean) => {
    if (
      linked &&
      !draft.todo_ids.includes(todoId) &&
      draft.todo_ids.length >= MEETING_TODO_LINKS_MAX
    ) {
      setError(`单次会议最多关联 ${MEETING_TODO_LINKS_MAX} 条待办`);
      return;
    }
    setError("");
    updateDraft({ todo_ids: setTodoLink(draft.todo_ids, todoId, linked) });
  };

  const openTodoPicker = () => {
    if (
      busy ||
      todos.length === 0 ||
      draft.todo_ids.length >= MEETING_TODO_LINKS_MAX
    )
      return;
    setTodoQuery("");
    setTodoSelected([]);
    setTodoPickerError("");
    setTodoPickerOpen(true);
  };

  const closeTodoPicker = () => {
    if (busy) return;
    setTodoPickerOpen(false);
    setTodoQuery("");
    setTodoSelected([]);
    setTodoPickerError("");
  };

  const toggleTodoSelection = (todoId: string, selected: boolean) => {
    if (selected) {
      if (
        !todoSelected.includes(todoId) &&
        draft.todo_ids.length + todoSelected.length >= MEETING_TODO_LINKS_MAX
      ) {
        setTodoPickerError(`单次会议最多关联 ${MEETING_TODO_LINKS_MAX} 条待办`);
        return;
      }
      setTodoPickerError("");
      setTodoSelected((previous) =>
        previous.includes(todoId) ? previous : [...previous, todoId],
      );
      return;
    }
    setTodoPickerError("");
    setTodoSelected((previous) => previous.filter((id) => id !== todoId));
  };

  const confirmTodoLinks = () => {
    if (todoSelected.length === 0) return;
    let nextIds = draft.todo_ids;
    for (const todoId of todoSelected) {
      if (nextIds.includes(todoId) || !todoById.has(todoId)) continue;
      if (nextIds.length >= MEETING_TODO_LINKS_MAX) {
        setTodoPickerError(`单次会议最多关联 ${MEETING_TODO_LINKS_MAX} 条待办`);
        return;
      }
      nextIds = setTodoLink(nextIds, todoId, true);
    }
    updateDraft({ todo_ids: nextIds });
    setError("");
    closeTodoPicker();
  };

  const rawDuration = draft.duration_minutes.trim();
  const durationNumber = /^\d+$/.test(rawDuration) ? Number(rawDuration) : NaN;
  const validDuration =
    Number.isInteger(durationNumber) &&
    durationNumber >= MEETING_DURATION_MIN &&
    durationNumber <= MEETING_DURATION_MAX;
  const startValid = /^([01]\d|2[0-3]):[0-5]\d$/.test(draft.start_time);
  const timePreview =
    startValid && validDuration
      ? `${draft.start_time}–${meetingEndTimeLabel(draft.start_time, durationNumber)} · ${meetingDurationLabel(durationNumber)}`
      : "1–1440 分钟";

  const preview = useMemo(() => {
    // Preview only depends on scheduling fields; a still-empty title should
    // not hide the dates while the user is filling out the form.
    const result = draftToMeetingInput({
      ...draft,
      title: draft.title.trim() || "预览",
      summary: "",
      todo_ids: [],
    });
    if (!result.ok) return null;
    const input = result.input;
    const spec = {
      date: input.date,
      start_time: input.start_time,
      duration_minutes: input.duration_minutes,
      repeat: input.repeat ?? "none",
      repeat_interval: input.repeat_interval ?? 1,
      repeat_weekdays: input.repeat_weekdays ?? [],
      repeat_until: input.repeat_until ?? null,
    };
    const upcoming = upcomingMeetingOccurrences(spec, baseNow, 3);
    const ended = upcoming.length === 0;
    return {
      spec,
      label: meetingRepeatLabel(spec),
      timeRange: meetingTimeRange(spec),
      ended,
      occurrences: ended
        ? spec.repeat === "none"
          ? firstMeetingOccurrences(spec, 1, baseNow)
          : []
        : upcoming,
    };
  }, [draft, baseNow]);

  const editedOccurrenceMissing =
    editing !== null &&
    editing.repeat !== "none" &&
    draft.repeat !== "none" &&
    isValidDateKey(explicitOccurrence) &&
    preview !== null &&
    !isMeetingOccurrenceDate(preview.spec, explicitOccurrence);

  const hasOccurrenceContent = (meeting: MeetingItem, date: string) => {
    const data = meetingOccurrenceData(meeting, date);
    return (
      data.location !== "" ||
      data.notes !== "" ||
      data.summary !== "" ||
      data.todo_ids.length > 0
    );
  };

  // Stored dates that would leave the schedule after saving (kept losslessly
  // by the backend, but no longer shown in the calendar).
  const orphanedDates = useMemo(() => {
    if (
      editing === null ||
      editing.repeat === "none" ||
      draft.repeat === "none" ||
      preview === null
    )
      return [];
    return Object.keys(editing.occurrences ?? {})
      .filter(
        (date) =>
          isValidDateKey(date) &&
          !isMeetingOccurrenceDate(preview.spec, date) &&
          hasOccurrenceContent(editing, date),
      )
      .sort();
  }, [editing, draft.repeat, preview]);

  // Save target, edited source date and stored content dates drive the
  // collapse warning so it matches the backend's overwrite/drop semantics.
  const collapsePlan = useMemo(
    () =>
      editing !== null && editing.repeat !== "none" && draft.repeat === "none"
        ? meetingCollapsePlan(editing, draft, sourceOccurrenceDate)
        : null,
    [editing, draft, sourceOccurrenceDate],
  );
  const collapseDroppedDates = collapsePlan?.droppedDates ?? [];
  const collapseWarning = collapsePlan
    ? meetingCollapseWarning(collapsePlan)
    : null;
  const draftHasContent = meetingDraftHasContent(draft);

  const monthlyDay = isValidDateKey(draft.date)
    ? Number(draft.date.slice(8, 10))
    : null;
  const endChecked = draft.repeat_until !== "";

  async function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy) return;
    if (!editable) {
      setError("仅桌面端可保存会议");
      return;
    }
    const result = draftToMeetingInput(draft);
    if (!result.ok) {
      setError(result.error);
      setTab(meetingErrorTab(result.error));
      return;
    }
    setBusy(true);
    setError("");
    try {
      if (editor.mode === "edit") {
        await service.updateMeeting(editor.meeting.id, result.input);
      } else {
        await service.createMeeting(result.input);
      }
      await onChanged("meetings");
      onClose();
    } catch (caught) {
      setError(String(caught));
    } finally {
      setBusy(false);
    }
  }

  async function handleDelete() {
    if (!editing || busy) return;
    setBusy(true);
    setError("");
    try {
      await service.deleteMeeting(editing.id);
      await onChanged("meetings");
      onClose();
    } catch (caught) {
      setError(String(caught));
    } finally {
      setBusy(false);
    }
  }

  const heading = editing ? "编辑会议" : "增加会议";

  return (
    <div
      className="todo-detail-overlay meeting-editor-overlay"
      role="dialog"
      aria-modal="true"
      aria-label={heading}
      onClick={(event) => {
        if (event.target === event.currentTarget && !busy) onClose();
      }}
    >
      {/* data-popup-host: DateField renders its calendar inside this panel so
          it stacks above the modal rather than behind the overlay. */}
      <div className="todo-detail-panel meeting-editor-panel" data-popup-host>
        <div className="meeting-editor-head">
          <div className="todo-detail-head">
            <div>
              <span className="eyebrow">
                {editing ? "EDIT MEETING" : "NEW MEETING"}
              </span>
              <h2>{heading}</h2>
            </div>
            <div className="todo-detail-nav meeting-editor-nav">
              {occurrenceScoped && (
                <span
                  className={`meeting-occurrence-chip meeting-kind-${kind}`}
                  role="note"
                >
                  <span className="meeting-occurrence-chip-text">
                    <b>{editing === null ? "首次会议：" : "本次："}</b>
                    {formatMeetingDateLabel(effectiveOccurrenceDate, baseNow)}
                    {startValid && validDuration && (
                      <span className="meeting-occurrence-chip-time">
                        {" "}
                        {meetingTimeRange({
                          start_time: draft.start_time,
                          duration_minutes: durationNumber,
                        })}
                      </span>
                    )}
                  </span>
                  <button
                    type="button"
                    className="meeting-occurrence-help"
                    aria-label="修改范围说明"
                    aria-expanded={occurrenceHintOpen}
                    aria-controls={
                      occurrenceHintOpen ? occurrenceHintId : undefined
                    }
                    data-tip="修改范围说明"
                    onClick={() => setOccurrenceHintOpen((open) => !open)}
                  >
                    <Info size={13} aria-hidden="true" />
                  </button>
                </span>
              )}
              <span className={`meeting-kind-pill meeting-kind-${kind}`}>
                <KindIcon kind={kind} />
                {kindLabel}
              </span>
              <button
                type="button"
                className="icon-button"
                aria-label="关闭会议编辑"
                disabled={busy}
                onClick={() => onClose()}
              >
                <X size={15} />
              </button>
            </div>
          </div>
          {occurrenceScoped &&
            (occurrenceHintOpen ||
              editedOccurrenceMissing ||
              collapseWarning !== null ||
              collapseDroppedDates.length > 0 ||
              orphanedDates.length > 0) && (
              <div className={`meeting-occurrence-notes meeting-kind-${kind}`}>
                {occurrenceHintOpen && (
                  <span
                    id={occurrenceHintId}
                    className="meeting-occurrence-hint"
                  >
                    {draft.repeat === "none"
                      ? "改为单次会议后，只保留这一次会议的内容；主题、开始时间、时长作用于整个会议。"
                      : editing === null
                        ? `新建周期会议时，地点、备注、会议总结和关联待办只保存到首次会议（${formatMeetingDateLabel(effectiveOccurrenceDate, baseNow)}），其他日程不会共享；主题、开始时间、时长和周期规则作用于整个系列。`
                        : "地点、备注、会议总结和关联待办只属于这一次会议，不会与其他周期共享；主题、开始时间、时长和周期规则作用于整个系列。"}
                  </span>
                )}
                {editedOccurrenceMissing && (
                  <span className="meeting-occurrence-warn" role="status">
                    {meetingEditedOccurrenceWarning(
                      effectiveOccurrenceDate,
                      draftHasContent,
                    )}
                  </span>
                )}
                {collapseWarning !== null && (
                  <span className="meeting-occurrence-warn" role="status">
                    {collapseWarning}
                  </span>
                )}
                {orphanedDates.length > 0 && (
                  <span className="meeting-occurrence-warn" role="status">
                    保存后 {orphanedDates.join("、")}{" "}
                    不在新的周期规则内：这些日期已填写的内容仍会保留，但不会显示在日历中。
                  </span>
                )}
              </div>
            )}
        </div>

        <form
          className="meeting-editor-form"
          onSubmit={handleSubmit}
          noValidate
        >
          {error && (
            <div className="error-banner" role="alert">
              <span>{error}</span>
              <button type="button" onClick={() => setError("")}>
                知道了
              </button>
            </div>
          )}

          <div
            ref={tabListRef}
            className="settings-tabs todo-detail-tabs meeting-editor-tabs"
            role="tablist"
            aria-label="会议编辑分组"
            onKeyDown={onTabKeyDown}
          >
            {MEETING_EDITOR_TABS.map((entry) => {
              const selected = tab === entry.value;
              return (
                <button
                  key={entry.value}
                  id={`${tabBaseId}-${entry.value}-tab`}
                  type="button"
                  role="tab"
                  aria-selected={selected}
                  aria-controls={`${tabBaseId}-${entry.value}-panel`}
                  tabIndex={selected ? 0 : -1}
                  className={selected ? "selected" : ""}
                  onClick={() => setTab(entry.value)}
                >
                  {entry.label}
                  {entry.value === "links" && (
                    <span className="todo-tab-count">{linkedTodoCount}</span>
                  )}
                </button>
              );
            })}
          </div>

          {tab === "basic" && (
            <div
              id={`${tabBaseId}-basic-panel`}
              role="tabpanel"
              aria-labelledby={`${tabBaseId}-basic-tab`}
              className="meeting-editor-tab-panel"
            >
              <label className="todo-field">
                <span>会议主题</span>
                <input
                  ref={titleRef}
                  type="text"
                  value={draft.title}
                  maxLength={MEETING_TITLE_MAX}
                  placeholder="例如：产品周会"
                  aria-required="true"
                  onChange={(event) =>
                    updateDraft({ title: event.target.value })
                  }
                />
              </label>

              <div className="todo-field">
                <span>
                  {draft.repeat === "none" ? "开始时间" : "周期开始时间"}
                </span>
                <div role="group" aria-label="开始日期与时间">
                  <DateTimeFields
                    date={draft.date}
                    time={draft.start_time}
                    showSeconds={false}
                    onChange={changeStart}
                  />
                </div>
                {draft.repeat !== "none" && (
                  <small className="meeting-field-hint">
                    周期开始日期是系列的起点，具体日程按重复规则生成。
                  </small>
                )}
              </div>

              <div className="todo-field-row">
                <label className="todo-field">
                  <span>时长（分钟）</span>
                  <input
                    type="text"
                    inputMode="numeric"
                    value={draft.duration_minutes}
                    maxLength={4}
                    aria-label="会议时长（分钟）"
                    onChange={(event) =>
                      updateDraft({
                        duration_minutes: event.target.value
                          .replace(/\D/g, "")
                          .slice(0, 4),
                      })
                    }
                  />
                  <small className="meeting-field-hint">{timePreview}</small>
                </label>
                <label className="todo-field">
                  <span>
                    {occurrenceScoped ? "地点（仅本次，可选）" : "地点（可选）"}
                  </span>
                  <input
                    type="text"
                    value={draft.location}
                    maxLength={MEETING_LOCATION_MAX}
                    placeholder="会议室 / 线上链接"
                    onChange={(event) =>
                      updateDraft({ location: event.target.value })
                    }
                  />
                </label>
              </div>

              <label className="todo-field">
                <span>
                  {occurrenceScoped ? "备注（仅本次，可选）" : "备注（可选）"}
                </span>
                <textarea
                  rows={3}
                  value={draft.notes}
                  maxLength={MEETING_NOTES_MAX}
                  placeholder="议程、参会人或其他说明"
                  onChange={(event) =>
                    updateDraft({ notes: event.target.value })
                  }
                />
              </label>
            </div>
          )}

          {tab === "links" && (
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
                    onClick={openTodoPicker}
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
                          onClick={() => toggleTodoLink(todo.id, false)}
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
                      onClick={() => {
                        setError("");
                        updateDraft({
                          todo_ids: draft.todo_ids.filter((id) =>
                            todoById.has(id),
                          ),
                        });
                      }}
                    >
                      清理 {staleTodoCount} 条失效关联
                    </button>
                  )}
                </div>
              </fieldset>
            </div>
          )}

          {tab === "summary" && (
            <div
              id={`${tabBaseId}-summary-panel`}
              role="tabpanel"
              aria-labelledby={`${tabBaseId}-summary-tab`}
              className="meeting-editor-tab-panel"
            >
              <label className="todo-field">
                <span>
                  {occurrenceScoped ? "会议总结（仅本次）" : "会议总结"}
                </span>
                <textarea
                  className="meeting-summary-input"
                  rows={9}
                  value={draft.summary}
                  maxLength={MEETING_SUMMARY_MAX}
                  aria-label="会议总结"
                  placeholder="记录本次会议的结论、决定和后续跟进…"
                  onChange={(event) =>
                    updateDraft({ summary: event.target.value })
                  }
                />
                <small className="meeting-field-hint">
                  {occurrenceScoped
                    ? `会议总结只保存在 ${effectiveOccurrenceDate} 这一次会议上，不会与其他周期共享。`
                    : "会议总结只属于本次会议。"}{" "}
                  {summaryLength} / {MEETING_SUMMARY_MAX}
                </small>
              </label>
            </div>
          )}

          {tab === "schedule" && (
            <div
              id={`${tabBaseId}-schedule-panel`}
              role="tabpanel"
              aria-labelledby={`${tabBaseId}-schedule-tab`}
              className="meeting-editor-tab-panel"
            >
              <fieldset className={`meeting-repeat-card meeting-kind-${kind}`}>
                <legend>周期设置</legend>
                <div className="meeting-repeat-head">
                  <span>重复规则</span>
                  <small>{kindLabel}</small>
                </div>
                <div
                  className="meeting-repeat-options"
                  role="group"
                  aria-label="重复规则"
                >
                  {MEETING_REPEAT_OPTIONS.map((option) => (
                    <button
                      key={option.value}
                      type="button"
                      className={
                        "meeting-repeat-option" +
                        (draft.repeat === option.value ? " selected" : "")
                      }
                      aria-pressed={draft.repeat === option.value}
                      onClick={() => changeRepeat(option.value)}
                    >
                      {option.label}
                    </button>
                  ))}
                </div>

                {draft.repeat !== "none" && (
                  <div className="meeting-repeat-body">
                    <div className="meeting-repeat-row">
                      <label className="meeting-interval">
                        <span>重复间隔</span>
                        <span className="meeting-interval-control">
                          每
                          <input
                            type="text"
                            inputMode="numeric"
                            value={draft.repeat_interval}
                            maxLength={2}
                            aria-label="重复间隔"
                            onChange={(event) =>
                              updateDraft({
                                repeat_interval: event.target.value
                                  .replace(/\D/g, "")
                                  .slice(0, 2),
                              })
                            }
                          />
                          {repeatUnit}
                        </span>
                      </label>
                      {preview && (
                        <span className="meeting-repeat-summary">
                          {preview.label}
                        </span>
                      )}
                    </div>

                    {draft.repeat === "weekly" && (
                      <div className="meeting-weekdays-field">
                        <span>每周重复日期</span>
                        <div
                          className="meeting-weekdays"
                          role="group"
                          aria-label="每周重复日期"
                        >
                          {MEETING_WEEKDAYS.map((day) => (
                            <button
                              key={day.value}
                              type="button"
                              className={
                                "meeting-weekday" +
                                (draft.repeat_weekdays.includes(day.value)
                                  ? " selected"
                                  : "")
                              }
                              aria-pressed={draft.repeat_weekdays.includes(
                                day.value,
                              )}
                              onClick={() => toggleWeekday(day.value)}
                            >
                              {day.label}
                            </button>
                          ))}
                        </div>
                      </div>
                    )}

                    <div className="meeting-repeat-end">
                      <label className="meeting-check">
                        <input
                          type="checkbox"
                          checked={endChecked}
                          onChange={(event) =>
                            updateDraft({
                              repeat_until: event.target.checked
                                ? isValidDateKey(draft.date)
                                  ? draft.date
                                  : dateKey(baseNow)
                                : "",
                            })
                          }
                        />
                        <span>设置结束日期（含当天）</span>
                      </label>
                      {endChecked && (
                        <div className="meeting-until-input">
                          <DateField
                            name="meeting-repeat-until"
                            value={draft.repeat_until}
                            ariaLabel="结束日期"
                            onChange={(value) =>
                              updateDraft({ repeat_until: value })
                            }
                          />
                        </div>
                      )}
                    </div>

                    {draft.repeat === "monthly" &&
                      monthlyDay !== null &&
                      monthlyDay >= 29 && (
                        <p className="meeting-field-hint">
                          没有 {monthlyDay} 日的月份会安排在当月最后一天。
                        </p>
                      )}
                    <p className="meeting-field-hint">
                      主题、开始时间、时长和周期规则作用于整个系列；地点、备注、会议总结和关联待办按每次会议分别保存。删除会议会移除整个系列及全部日程。
                    </p>
                  </div>
                )}
              </fieldset>

              {preview ? (
                <div className="meeting-preview" aria-live="polite">
                  <div className="meeting-preview-head">
                    <b>
                      {preview.ended
                        ? draft.repeat === "none"
                          ? "会议时间（已结束）"
                          : "周期已结束"
                        : draft.repeat === "none"
                          ? "会议时间"
                          : "接下来的会议"}
                    </b>
                    <small>{preview.label}</small>
                  </div>
                  {preview.occurrences.length > 0 ? (
                    <div className="meeting-preview-dates">
                      {preview.occurrences.map((occurrence) => (
                        <span
                          key={occurrence.date}
                          className={`meeting-preview-date meeting-kind-${kind}`}
                        >
                          <KindIcon kind={kind} />
                          {formatMeetingShortDate(
                            occurrence.date,
                            baseNow,
                          )} · {preview.timeRange}
                        </span>
                      ))}
                    </div>
                  ) : (
                    <p className="meeting-field-hint">
                      该周期没有未来的会议日期。
                    </p>
                  )}
                </div>
              ) : (
                <p className="meeting-preview meeting-preview-empty">
                  填写完整的开始时间、时长与重复规则后，将在这里预览接下来的会议日期。
                </p>
              )}
            </div>
          )}

          {confirmDelete && editing ? (
            <div
              className="meeting-delete-confirm"
              role="group"
              aria-label="确认删除会议"
            >
              <p>
                {editing.repeat !== "none"
                  ? "将删除整个周期会议系列、该系列的全部日程以及每次会议的总结、备注和关联，且不可恢复。"
                  : "删除后将无法恢复。"}
              </p>
              <div className="todo-delete-actions">
                <button
                  type="button"
                  className="secondary-button"
                  disabled={busy}
                  onClick={() => setConfirmDelete(false)}
                >
                  取消
                </button>
                <button
                  type="button"
                  className="danger-button"
                  disabled={busy}
                  onClick={() => void handleDelete()}
                >
                  {busy ? "删除中…" : "确认删除"}
                </button>
              </div>
            </div>
          ) : (
            <div className="todo-detail-actions meeting-editor-actions">
              {editing && (
                <button
                  type="button"
                  className="danger-button meeting-editor-delete"
                  disabled={busy}
                  onClick={() => setConfirmDelete(true)}
                >
                  <Trash2 size={13} aria-hidden="true" />
                  删除会议
                </button>
              )}
              <button
                type="button"
                className="secondary-button"
                disabled={busy}
                onClick={() => onClose()}
              >
                取消
              </button>
              <button
                type="submit"
                className="primary-button"
                disabled={busy || !editable}
              >
                <Check size={14} aria-hidden="true" />
                {busy ? "保存中…" : editing ? "保存修改" : "保存会议"}
              </button>
            </div>
          )}
        </form>

        {todoPickerOpen &&
          createPortal(
            <div
              className="meeting-link-overlay"
              role="dialog"
              aria-modal="true"
              aria-label="添加关联待办"
              onClick={(event) => {
                if (event.target === event.currentTarget) closeTodoPicker();
              }}
            >
              <div className="meeting-link-dialog">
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
                    onClick={closeTodoPicker}
                  >
                    <X size={15} />
                  </button>
                </div>

                {todoPickerError && (
                  <div className="error-banner" role="alert">
                    <span>{todoPickerError}</span>
                    <button
                      type="button"
                      onClick={() => setTodoPickerError("")}
                    >
                      知道了
                    </button>
                  </div>
                )}

                {todos.length === 0 ? (
                  <p className="meeting-link-empty">
                    还没有待办事项，可先到「清单」页签创建后再回来关联。
                  </p>
                ) : linkableTodos.length === 0 ? (
                  <p className="meeting-link-empty">
                    所有待办都已关联到这场会议。
                  </p>
                ) : (
                  <>
                    <input
                      ref={todoPickerSearchRef}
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
                          const atLimit =
                            !selected &&
                            draft.todo_ids.length + todoSelected.length >=
                              MEETING_TODO_LINKS_MAX;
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
                                  toggleTodoSelection(
                                    todo.id,
                                    event.target.checked,
                                  )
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
                                      <span
                                        key={tag}
                                        className="meeting-link-meta-tag"
                                      >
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
                    onClick={closeTodoPicker}
                  >
                    取消
                  </button>
                  <button
                    type="button"
                    className="primary-button"
                    disabled={busy || todoSelected.length === 0}
                    onClick={confirmTodoLinks}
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
          )}
      </div>
    </div>
  );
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
      hint="点击会议可打开编辑弹窗；周期会议用蓝色、一次性会议用金色区分。每次会议的地点、备注、会议总结和关联待办分别保存、互不共享，主题、时间与周期规则作用于整个系列。弹窗里可以关联清单待办，待办详情也能查看和调整关联。会议只保存在本机 meetings.json，不进入键鼠统计与备份文件。"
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
