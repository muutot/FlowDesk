import { useEffect, useMemo, useRef, useState } from "react";
import type { FormEvent } from "react";
import { createPortal } from "react-dom";
import {
  Check,
  ChevronLeft,
  ChevronRight,
  Clock3,
  MapPin,
  Plus,
  Repeat,
  Trash2,
  X,
} from "lucide-react";
import { DateField } from "./DateField";
import { DateTimeFields } from "./DateTimeFields";
import { Note, Panel } from "./components";
import * as service from "./service";
import type { MeetingItem, MeetingRepeat } from "./types";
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
  MEETING_TITLE_MAX,
  MEETING_WEEKDAYS,
  draftToMeetingInput,
  emptyMeetingDraft,
  firstMeetingOccurrences,
  formatMeetingShortDate,
  meetingCalendarTitle,
  meetingCalendarWindow,
  meetingDurationLabel,
  meetingEndTimeLabel,
  meetingEventsForRange,
  meetingKind,
  meetingKindLabel,
  meetingMonthGrid,
  meetingRepeatLabel,
  meetingTimeRange,
  meetingToDraft,
  meetingWeekdayLabel,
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
  | { mode: "edit"; meeting: MeetingItem };

function KindIcon({ kind }: { kind: "recurring" | "once" }) {
  return kind === "recurring" ? (
    <Repeat size={10} aria-hidden="true" />
  ) : (
    <i className="meeting-kind-dot" aria-hidden="true" />
  );
}

function entryAriaLabel(
  entry: MeetingCalendarEntry,
  now: Date,
): string {
  const kind = meetingKind(entry.meeting);
  return `编辑${meetingKindLabel(kind)}：${entry.meeting.title}，${formatMeetingShortDate(entry.occurrence.date, now)} ${meetingTimeRange(entry.meeting)}`;
}

function initialDraft(editor: MeetingEditorState): MeetingDraft {
  if (editor.mode === "edit") return meetingToDraft(editor.meeting);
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

function MeetingEditor({
  editor,
  onClose,
  onChanged,
}: {
  editor: MeetingEditorState;
  onClose: () => void;
  onChanged: () => Promise<void>;
}) {
  const editing = editor.mode === "edit" ? editor.meeting : null;
  const [draft, setDraft] = useState<MeetingDraft>(() => initialDraft(editor));
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [baseNow] = useState(() => new Date());
  const titleRef = useRef<HTMLInputElement>(null);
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
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      // Let an open date/time picker consume Escape first.
      if (
        document.querySelector(
          ".dt-date-pop, .dt-time-pop, .dt-backdrop, .fg-datepicker",
        )
      )
        return;
      event.preventDefault();
      if (!busy) onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [busy, onClose]);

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
      return { ...previous, repeat, repeat_weekdays: repeatWeekdays };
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
  const repeatUnit = draft.repeat === "none" ? "" : MEETING_REPEAT_UNITS[draft.repeat];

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
      await onChanged();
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
      await onChanged();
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
        className="todo-detail-panel meeting-editor-panel"
        data-popup-host
      >
        <div className="todo-detail-head">
          <div>
            <span className="eyebrow">
              {editing ? "EDIT MEETING" : "NEW MEETING"}
            </span>
            <h2>{heading}</h2>
          </div>
          <div className="todo-detail-nav">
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

        <form className="meeting-editor-form" onSubmit={handleSubmit} noValidate>
          {error && (
            <div className="error-banner" role="alert">
              <span>{error}</span>
              <button type="button" onClick={() => setError("")}>
                知道了
              </button>
            </div>
          )}

          <label className="todo-field">
            <span>会议主题</span>
            <input
              ref={titleRef}
              type="text"
              value={draft.title}
              maxLength={MEETING_TITLE_MAX}
              placeholder="例如：产品周会"
              aria-required="true"
              onChange={(event) => updateDraft({ title: event.target.value })}
            />
          </label>

          <div className="todo-field">
            <span>开始时间</span>
            <div role="group" aria-label="开始日期与时间">
              <DateTimeFields
                date={draft.date}
                time={draft.start_time}
                showSeconds={false}
                onChange={changeStart}
              />
            </div>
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
              <span>地点（可选）</span>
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
            <span>备注（可选）</span>
            <textarea
              rows={3}
              value={draft.notes}
              maxLength={MEETING_NOTES_MAX}
              placeholder="议程、参会人或其他说明"
              onChange={(event) => updateDraft({ notes: event.target.value })}
            />
          </label>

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
                  周期会议按整个系列保存：保存修改或删除会作用于该系列的全部日程。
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
                      {formatMeetingShortDate(occurrence.date, baseNow)} ·{" "}
                      {preview.timeRange}
                    </span>
                  ))}
                </div>
              ) : (
                <p className="meeting-field-hint">该周期没有未来的会议日期。</p>
              )}
            </div>
          ) : (
            <p className="meeting-preview meeting-preview-empty">
              填写完整的开始时间、时长与重复规则后，将在这里预览接下来的会议日期。
            </p>
          )}

          {confirmDelete && editing ? (
            <div
              className="meeting-delete-confirm"
              role="group"
              aria-label="确认删除会议"
            >
              <p>
                {editing.repeat !== "none"
                  ? "将删除整个周期会议系列及该系列的全部日程，且不可恢复。"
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
      </div>
    </div>
  );
}

/**
 * Meetings tab: a day / week / month calendar over recurring series.
 * Recurring meetings are blue and one-off meetings are gold; clicking any
 * event opens the editor modal for its series.
 */
export default function TodoMeetings({
  meetings,
  onChanged,
}: {
  meetings: MeetingItem[];
  onChanged: () => Promise<void>;
}) {
  const [now, setNow] = useState(() => new Date());
  const today = dateKey(now);
  const [scale, setScale] = useState<MeetingCalendarScale>("month");
  const [anchor, setAnchor] = useState(today);
  const [editor, setEditor] = useState<MeetingEditorState | null>(null);
  const editable = service.desktop || service.todosDemo;

  // No polling timers: refresh "now" when the window regains focus or the
  // user navigates, matching the rest of the tray-friendly UI.
  useEffect(() => {
    const onFocus = () => setNow(new Date());
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, []);

  const { start, end } = useMemo(
    () => meetingCalendarWindow(scale, anchor),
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
  const openEdit = (meeting: MeetingItem) => {
    setNow(new Date());
    setEditor({ mode: "edit", meeting });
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

  const entriesFor = (day: string) => buckets.get(day) ?? [];

  const eventChip = (entry: MeetingCalendarEntry) => {
    const kind = meetingKind(entry.meeting);
    return (
      <button
        key={entry.meeting.id}
        type="button"
        className={
          "meeting-event-chip meeting-kind-" +
          kind +
          (entry.occurrence.active ? " active" : "")
        }
        data-meeting-id={entry.meeting.id}
        data-meeting-kind={kind}
        title={`${entry.meeting.title} · ${meetingTimeRange(entry.meeting)} · ${meetingKindLabel(kind)}`}
        aria-label={entryAriaLabel(entry, now)}
        onClick={() => openEdit(entry.meeting)}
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
    return (
      <button
        key={entry.meeting.id}
        type="button"
        className={
          "meeting-day-card meeting-kind-" +
          kind +
          (entry.occurrence.active ? " active" : "")
        }
        data-meeting-id={entry.meeting.id}
        data-meeting-kind={kind}
        title={`编辑：${entry.meeting.title}`}
        aria-label={entryAriaLabel(entry, now)}
        onClick={() => openEdit(entry.meeting)}
      >
        <span className="meeting-day-time">
          <b>{entry.meeting.start_time}</b>
          <small>至 {meetingEndTimeLabel(entry.meeting.start_time, entry.meeting.duration_minutes)}</small>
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
          {entry.meeting.location && (
            <span className="meeting-day-meta">
              <MapPin size={12} aria-hidden="true" />
              {entry.meeting.location}
            </span>
          )}
          {entry.meeting.notes && (
            <span className="meeting-day-notes">{entry.meeting.notes}</span>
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
      action={
        <button
          type="button"
          className="primary-button meeting-add-button"
          disabled={!editable}
          title={!editable ? "仅桌面端可保存会议" : "增加会议"}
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
            title="上一段"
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
            title="下一段"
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
            <p className="todo-hint meeting-empty">
              这一天还没有会议安排。
            </p>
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
                      title={`查看 ${day} 的日视图`}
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

      <Note>
        点击会议可打开编辑弹窗；周期会议用蓝色、一次性会议用金色区分。会议只保存在本机{" "}
        <code>meetings.json</code>
        ，不进入键鼠统计与备份文件；周期会议按整个系列保存，修改或删除会作用于全部日程。
      </Note>

      {editor &&
        createPortal(
          <MeetingEditor
            key={
              editor.mode === "edit"
                ? `edit-${editor.meeting.id}`
                : `create-${editor.date}`
            }
            editor={editor}
            onClose={() => setEditor(null)}
            onChanged={onChanged}
          />,
          document.body,
        )}
    </Panel>
  );
}
