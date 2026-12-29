import { DateField } from "./DateField";
import { dateKey, isValidDateKey } from "./lib";
import { KindIcon } from "./MeetingKindIcon";
import type { MeetingRepeat } from "./types";
import {
  MEETING_REPEAT_OPTIONS,
  MEETING_WEEKDAYS,
  formatMeetingShortDate,
  type MeetingDraft,
  type MeetingKind,
  type MeetingOccurrence,
  type MeetingRepeatSpec,
} from "./meetings";

export type MeetingEditorPreview = {
  spec: MeetingRepeatSpec & { start_time: string; duration_minutes: number };
  label: string;
  timeRange: string;
  ended: boolean;
  occurrences: MeetingOccurrence[];
} | null;

export function MeetingEditorScheduleTab({
  tabBaseId,
  draft,
  kind,
  kindLabel,
  repeatUnit,
  preview,
  monthlyDay,
  endChecked,
  baseNow,
  updateDraft,
  changeRepeat,
  toggleWeekday,
}: {
  tabBaseId?: string;
  draft: MeetingDraft;
  kind: MeetingKind;
  kindLabel: string;
  repeatUnit: string;
  preview: MeetingEditorPreview;
  monthlyDay: number | null;
  endChecked: boolean;
  baseNow: Date;
  editable: boolean;
  updateDraft: (patch: Partial<MeetingDraft>) => void;
  changeRepeat: (repeat: MeetingRepeat) => void;
  toggleWeekday: (day: number) => void;
}) {
  return (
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
                      aria-pressed={draft.repeat_weekdays.includes(day.value)}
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
  );
}
