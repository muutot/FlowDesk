import type { RefObject } from "react";
import { DropdownSelect } from "./components";
import { DateTimeFields } from "./DateTimeFields";
import type { LeadUnit } from "./leadTime";
import {
  MEETING_LOCATION_MAX,
  MEETING_NOTES_MAX,
  MEETING_TITLE_MAX,
  type MeetingDraft,
} from "./meetings";

export function MeetingEditorBasicsTab({
  tabBaseId,
  draft,
  updateDraft,
  changeStart,
  titleRef,
  occurrenceScoped,
  timePreview,
}: {
  tabBaseId?: string;
  draft: MeetingDraft;
  updateDraft: (patch: Partial<MeetingDraft>) => void;
  changeStart: (date: string, time: string) => void;
  titleRef: RefObject<HTMLInputElement | null>;
  occurrenceScoped: boolean;
  timePreview: string | null;
  editable: boolean;
}) {
  return (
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
        <span>提前提醒（留空用全局）</span>
        <div className="todo-lead-field">
          <input
            type="text"
            inputMode="numeric"
            aria-label="提前提醒"
            placeholder="例如 30"
            value={draft.lead}
            onChange={(event) => updateDraft({ lead: event.target.value })}
          />
          <DropdownSelect
            ariaLabel="提前提醒单位"
            value={draft.lead_unit}
            options={[
              { value: "second", label: "秒" },
              { value: "minute", label: "分钟" },
              { value: "hour", label: "小时" },
              { value: "day", label: "天" },
            ]}
            onChange={(next: string) =>
              updateDraft({ lead_unit: next as LeadUnit })
            }
          />
        </div>
        <small className="meeting-field-hint">
          作用于整个会议系列；留空使用全局提前分钟数，0 秒表示会议开始时提醒。
        </small>
      </label>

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
  );
}
