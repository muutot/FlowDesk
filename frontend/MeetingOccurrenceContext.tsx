import type { Dispatch, SetStateAction } from "react";
import { Info } from "lucide-react";
import type { MeetingItem } from "./types";
import {
  formatMeetingDateLabel,
  meetingCollapseWarning,
  meetingEditedOccurrenceWarning,
  meetingTimeRange,
  type MeetingCollapsePlan,
  type MeetingDraft,
  type MeetingKind,
} from "./meetings";

export function MeetingOccurrenceChip({
  editing,
  kind,
  effectiveOccurrenceDate,
  baseNow,
  startValid,
  validDuration,
  draft,
  occurrenceHintOpen,
  setOccurrenceHintOpen,
  occurrenceHintId,
}: {
  editing: MeetingItem | null;
  kind: MeetingKind;
  effectiveOccurrenceDate: string;
  baseNow: Date;
  startValid: boolean;
  validDuration: boolean;
  draft: MeetingDraft;
  occurrenceHintOpen: boolean;
  setOccurrenceHintOpen: Dispatch<SetStateAction<boolean>>;
  occurrenceHintId: string;
}) {
  const durationNumber = Number(draft.duration_minutes.trim());
  return (
    <span className={`meeting-occurrence-chip meeting-kind-${kind}`} role="note">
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
        aria-controls={occurrenceHintOpen ? occurrenceHintId : undefined}
        data-tip="修改范围说明"
        onClick={() => setOccurrenceHintOpen((open) => !open)}
      >
        <Info size={13} aria-hidden="true" />
      </button>
    </span>
  );
}

export function MeetingOccurrenceContext({
  occurrenceScoped,
  editing,
  kind,
  effectiveOccurrenceDate,
  baseNow,
  draft,
  occurrenceHintOpen,
  occurrenceHintId,
  editedOccurrenceMissing,
  hasOccurrenceContent,
  collapsePlan,
  orphanedDates,
}: {
  occurrenceScoped: boolean;
  editing: MeetingItem | null;
  kind: MeetingKind;
  effectiveOccurrenceDate: string;
  baseNow: Date;
  startValid: boolean;
  validDuration: boolean;
  draft: MeetingDraft;
  occurrenceHintOpen: boolean;
  setOccurrenceHintOpen: Dispatch<SetStateAction<boolean>>;
  occurrenceHintId: string;
  editedOccurrenceMissing: boolean;
  hasOccurrenceContent: boolean;
  collapsePlan: MeetingCollapsePlan | null;
  orphanedDates: string[];
}) {
  if (!occurrenceScoped) return null;
  const collapseDroppedDates = collapsePlan?.droppedDates ?? [];
  const collapseWarning = collapsePlan
    ? meetingCollapseWarning(collapsePlan)
    : null;
  if (
    !(
      occurrenceHintOpen ||
      editedOccurrenceMissing ||
      collapseWarning !== null ||
      collapseDroppedDates.length > 0 ||
      orphanedDates.length > 0
    )
  )
    return null;
  return (
    <div className={`meeting-occurrence-notes meeting-kind-${kind}`}>
      {occurrenceHintOpen && (
        <span id={occurrenceHintId} className="meeting-occurrence-hint">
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
            hasOccurrenceContent,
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
  );
}
