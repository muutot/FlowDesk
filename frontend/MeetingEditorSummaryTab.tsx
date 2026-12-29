import { MEETING_SUMMARY_MAX, type MeetingDraft } from "./meetings";

export function MeetingEditorSummaryTab({
  tabBaseId,
  draft,
  occurrenceScoped,
  effectiveOccurrenceDate,
  summaryLength,
  updateDraft,
}: {
  tabBaseId?: string;
  draft: MeetingDraft;
  occurrenceScoped: boolean;
  editable: boolean;
  effectiveOccurrenceDate: string;
  summaryLength: number;
  updateDraft: (patch: Partial<MeetingDraft>) => void;
}) {
  return (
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
  );
}
