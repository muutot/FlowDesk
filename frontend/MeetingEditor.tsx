import { useEffect, useId, useMemo, useRef, useState } from "react";
import type { FormEvent, KeyboardEvent as ReactKeyboardEvent } from "react";
import { Check, Trash2, X } from "lucide-react";
import * as service from "./service";
import type { MeetingItem, MeetingRepeat, TodoItem } from "./types";
import { isValidDateKey } from "./lib";
import {
  MEETING_DURATION_MAX,
  MEETING_DURATION_MIN,
  MEETING_REPEAT_UNITS,
  MEETING_TODO_LINKS_MAX,
  draftToMeetingInput,
  firstMeetingOccurrences,
  firstOccurrenceDate,
  isMeetingOccurrenceDate,
  meetingCollapsePlan,
  meetingDraftHasContent,
  meetingDurationLabel,
  meetingEndTimeLabel,
  meetingKind,
  meetingKindLabel,
  meetingOccurrenceData,
  meetingRepeatLabel,
  meetingTimeRange,
  setTodoLink,
  upcomingMeetingOccurrences,
  type MeetingDraft,
} from "./meetings";
import { KindIcon } from "./MeetingKindIcon";
import {
  MEETING_EDITOR_TABS,
  applyRepeatChange,
  applyStartChange,
  initialDraft,
  meetingErrorTab,
  toggleWeekdayInDraft,
  type MeetingEditorState,
  type MeetingEditorTab,
} from "./meetingEditorModel";
import {
  MeetingOccurrenceChip,
  MeetingOccurrenceContext,
} from "./MeetingOccurrenceContext";
import { MeetingEditorBasicsTab } from "./MeetingEditorBasicsTab";
import { MeetingEditorLinksTab } from "./MeetingEditorLinksTab";
import { MeetingEditorSummaryTab } from "./MeetingEditorSummaryTab";
import {
  MeetingEditorScheduleTab,
  type MeetingEditorPreview,
} from "./MeetingEditorScheduleTab";
import { MeetingTodoPicker, MeetingTodoPickerFocus } from "./MeetingTodoPicker";
import { useModalFocus } from "./modalFocus";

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
  const [draft, setDraft] = useState<MeetingDraft>(() =>
    initialDraft(editor, new Date()),
  );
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
  const panelRef = useRef<HTMLDivElement>(null);
  const todoPickerSearchRef = useRef<HTMLInputElement | null>(null);
  const todoPickerPanelRef = useRef<HTMLDivElement | null>(null);
  const confirmDeleteRef = useRef<HTMLDivElement>(null);
  const deleteButtonRef = useRef<HTMLButtonElement>(null);
  const confirmWasOpen = useRef(false);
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

  useModalFocus(panelRef, titleRef);

  useEffect(() => {
    if (confirmDelete) {
      confirmWasOpen.current = true;
      const group = confirmDeleteRef.current;
      const target =
        group?.querySelector<HTMLButtonElement>("button:not([disabled])") ??
        group;
      target?.focus();
    } else if (confirmWasOpen.current) {
      confirmWasOpen.current = false;
      deleteButtonRef.current?.focus();
    }
  }, [confirmDelete]);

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
    setDraft((previous) => applyStartChange(previous, date, time));

  const changeRepeat = (repeat: MeetingRepeat) =>
    setDraft((previous) => applyRepeatChange(previous, repeat));

  const toggleWeekday = (day: number) =>
    setDraft((previous) => toggleWeekdayInDraft(previous, day));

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

  const cleanStaleTodoLinks = () => {
    setError("");
    updateDraft({
      todo_ids: draft.todo_ids.filter((id) => todoById.has(id)),
    });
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

  const preview = useMemo((): MeetingEditorPreview => {
    // Preview only depends on scheduling fields; a still-empty title should
    // not hide the dates while the user is filling out the form.
    const result = draftToMeetingInput({
      ...draft,
      title: draft.title.trim() || "预览",
      summary: "",
      todo_ids: [],
      // Lead only affects reminders, never the schedule; an in-progress
      // invalid lead value must not hide the occurrence preview.
      lead: "",
      lead_unit: "second",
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
      <div
        ref={panelRef}
        className="todo-detail-panel meeting-editor-panel"
        data-popup-host
        tabIndex={-1}
      >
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
                <MeetingOccurrenceChip
                  editing={editing}
                  kind={kind}
                  effectiveOccurrenceDate={effectiveOccurrenceDate}
                  baseNow={baseNow}
                  startValid={startValid}
                  validDuration={validDuration}
                  draft={draft}
                  occurrenceHintOpen={occurrenceHintOpen}
                  setOccurrenceHintOpen={setOccurrenceHintOpen}
                  occurrenceHintId={occurrenceHintId}
                />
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
          <MeetingOccurrenceContext
            occurrenceScoped={occurrenceScoped}
            editing={editing}
            kind={kind}
            effectiveOccurrenceDate={effectiveOccurrenceDate}
            baseNow={baseNow}
            startValid={startValid}
            validDuration={validDuration}
            draft={draft}
            occurrenceHintOpen={occurrenceHintOpen}
            setOccurrenceHintOpen={setOccurrenceHintOpen}
            occurrenceHintId={occurrenceHintId}
            editedOccurrenceMissing={editedOccurrenceMissing}
            hasOccurrenceContent={draftHasContent}
            collapsePlan={collapsePlan}
            orphanedDates={orphanedDates}
          />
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
            <MeetingEditorBasicsTab
              tabBaseId={tabBaseId}
              draft={draft}
              updateDraft={updateDraft}
              changeStart={changeStart}
              titleRef={titleRef}
              occurrenceScoped={occurrenceScoped}
              timePreview={timePreview}
              editable={editable}
            />
          )}

          {tab === "links" && (
            <MeetingEditorLinksTab
              tabBaseId={tabBaseId}
              draft={draft}
              linkedTodos={linkedTodos}
              staleTodoCount={staleTodoCount}
              todos={todos}
              occurrenceScoped={occurrenceScoped}
              editable={editable}
              busy={busy}
              onOpenTodo={onOpenTodo}
              onUnlinkLink={(todoId) => toggleTodoLink(todoId, false)}
              onOpenPicker={openTodoPicker}
              onCleanStale={cleanStaleTodoLinks}
              updateDraft={updateDraft}
            />
          )}

          {tab === "summary" && (
            <MeetingEditorSummaryTab
              tabBaseId={tabBaseId}
              draft={draft}
              occurrenceScoped={occurrenceScoped}
              editable={editable}
              effectiveOccurrenceDate={effectiveOccurrenceDate}
              summaryLength={summaryLength}
              updateDraft={updateDraft}
            />
          )}

          {tab === "schedule" && (
            <MeetingEditorScheduleTab
              tabBaseId={tabBaseId}
              draft={draft}
              kind={kind}
              kindLabel={kindLabel}
              repeatUnit={repeatUnit}
              preview={preview}
              monthlyDay={monthlyDay}
              endChecked={endChecked}
              baseNow={baseNow}
              editable={editable}
              updateDraft={updateDraft}
              changeRepeat={changeRepeat}
              toggleWeekday={toggleWeekday}
            />
          )}

          {confirmDelete && editing ? (
            <div
              ref={confirmDeleteRef}
              className="meeting-delete-confirm"
              role="group"
              aria-label="确认删除会议"
              tabIndex={-1}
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
                  ref={deleteButtonRef}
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

        {todoPickerOpen && (
          <MeetingTodoPickerFocus
            panelRef={todoPickerPanelRef}
            initialFocusRef={todoPickerSearchRef}
          />
        )}
        <MeetingTodoPicker
          open={todoPickerOpen}
          todos={todos}
          linkableTodos={linkableTodos}
          visibleTodos={visibleTodos}
          todoSelected={todoSelected}
          remainingTodoLinks={remainingTodoLinks}
          todoQuery={todoQuery}
          setTodoQuery={setTodoQuery}
          todoPickerError={todoPickerError}
          setTodoPickerError={setTodoPickerError}
          busy={busy}
          editable={editable}
          onToggleTodo={toggleTodoSelection}
          onConfirm={confirmTodoLinks}
          onClose={closeTodoPicker}
          searchRef={todoPickerSearchRef}
          panelRef={todoPickerPanelRef}
        />
      </div>
    </div>
  );
}
