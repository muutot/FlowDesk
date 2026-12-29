import { isValidDateKey } from "../lib";
import type { MeetingItem, MeetingOccurrenceData } from "../types";
import type { MeetingDraft } from "./model";

/** Content stored for one occurrence date; missing records read as empty. */
export function meetingOccurrenceData(
  meeting: Pick<MeetingItem, "occurrences">,
  date: string,
): MeetingOccurrenceData {
  const data = meeting.occurrences?.[date];
  return {
    location: data?.location ?? "",
    notes: data?.notes ?? "",
    summary: data?.summary ?? "",
    todo_ids: [...(data?.todo_ids ?? [])],
  };
}

function occurrenceHasContent(
  meeting: Pick<MeetingItem, "occurrences">,
  date: string,
): boolean {
  const data = meetingOccurrenceData(meeting, date);
  return (
    data.location !== "" ||
    data.notes !== "" ||
    data.summary !== "" ||
    data.todo_ids.length > 0
  );
}

/** Whether the draft carries any per-occurrence content that will be saved. */
export function meetingDraftHasContent(
  draft: Pick<MeetingDraft, "location" | "notes" | "summary" | "todo_ids">,
): boolean {
  return (
    draft.location.trim() !== "" ||
    draft.notes.trim() !== "" ||
    draft.summary.trim() !== "" ||
    draft.todo_ids.some((id) => id.trim() !== "")
  );
}

export type MeetingCollapsePlan = {
  /** Date that receives the edited draft content when the series collapses. */
  targetDate: string;
  /** Occurrence date the editor opened on; empty when not editing one. */
  sourceDate: string;
  /** Whether the draft contains location/notes/summary/todo content. */
  hasContent: boolean;
  /** Whether the source occurrence date already has stored content. */
  sourceHadContent: boolean;
  /** Target date with stored content that the draft overwrites. */
  overwrittenDates: string[];
  /** Other stored content dates that are discarded by the collapse. */
  droppedDates: string[];
};

/**
 * Describe what collapsing a recurring meeting to a one-off will persist.
 * Draft content comes from the edited occurrence (`sourceDate`) but is written
 * to `draft.date`, so both dates stay distinct to match `src/meeting.rs`
 * (target date overwritten, other dates dropped, source content migrated).
 */
export function meetingCollapsePlan(
  editing: Pick<MeetingItem, "occurrences"> | null,
  draft: Pick<
    MeetingDraft,
    "date" | "location" | "notes" | "summary" | "todo_ids"
  >,
  sourceDate: string,
): MeetingCollapsePlan {
  const targetDate = draft.date.trim();
  const source = isValidDateKey(sourceDate) ? sourceDate : "";
  const hasContent = meetingDraftHasContent(draft);
  if (editing === null || !isValidDateKey(targetDate)) {
    return {
      targetDate,
      sourceDate: source,
      hasContent,
      sourceHadContent: false,
      overwrittenDates: [],
      droppedDates: [],
    };
  }
  const storedDates = Object.keys(editing.occurrences ?? {})
    .filter(
      (date) => isValidDateKey(date) && occurrenceHasContent(editing, date),
    )
    .sort();
  const overwrittenDates =
    targetDate !== source && storedDates.includes(targetDate)
      ? [targetDate]
      : [];
  const droppedDates = storedDates.filter(
    (date) => date !== targetDate && date !== source,
  );
  return {
    targetDate,
    sourceDate: source,
    hasContent,
    sourceHadContent: source !== "" && storedDates.includes(source),
    overwrittenDates,
    droppedDates,
  };
}

/** Warning shown when a recurring series collapses to a single meeting. */
export function meetingCollapseWarning(
  plan: MeetingCollapsePlan,
): string | null {
  if (!isValidDateKey(plan.targetDate)) return null;
  const moved = plan.sourceDate !== "" && plan.sourceDate !== plan.targetDate;
  if (!plan.hasContent) {
    if (
      !plan.sourceHadContent &&
      plan.overwrittenDates.length === 0 &&
      plan.droppedDates.length === 0
    )
      return null;
    const parts = [
      "改为单次会议后，当前编辑的内容为空，不会保留地点、备注、会议总结和关联待办。",
    ];
    if (plan.sourceHadContent) {
      const cleared = moved
        ? `原 ${plan.sourceDate} 的日程内容`
        : `${plan.targetDate} 原有的地点、备注、会议总结和关联待办`;
      parts.push(`${cleared}将被清除。`);
    }
    if (plan.overwrittenDates.length > 0)
      parts.push(
        `目标日期 ${plan.overwrittenDates.join("、")} 原有的地点、备注、会议总结和关联待办将被清除。`,
      );
    if (plan.droppedDates.length > 0)
      parts.push(
        `其余 ${plan.droppedDates.length} 个周期（${plan.droppedDates.join("、")}）的地点、备注、会议总结和关联待办将被删除。`,
      );
    return parts.join("");
  }
  const parts: string[] = [];
  if (moved) {
    parts.push(
      `改为单次会议后，原 ${plan.sourceDate} 编辑的内容将保存到 ${plan.targetDate}。`,
    );
  } else if (plan.overwrittenDates.length > 0 || plan.droppedDates.length > 0) {
    parts.push(`改为单次会议后，当前编辑的内容将保存到 ${plan.targetDate}。`);
  } else {
    return null;
  }
  if (plan.overwrittenDates.length > 0)
    parts.push(
      `目标日期 ${plan.overwrittenDates.join("、")} 已有的地点、备注、会议总结和关联待办将被覆盖。`,
    );
  if (plan.droppedDates.length > 0)
    parts.push(
      `其余 ${plan.droppedDates.length} 个周期（${plan.droppedDates.join("、")}）的地点、备注、会议总结和关联待办将被删除。`,
    );
  return parts.join("");
}

/** Warning for an edited recurring occurrence that falls outside its new
 *  repeat rule. Empty drafts remove the stored record instead of keeping one. */
export function meetingEditedOccurrenceWarning(
  date: string,
  hasContent: boolean,
): string {
  return hasContent
    ? `保存后 ${date} 不再是该周期内的会议日期：这次填写的内容仍会保留为该日期的独立记录，但不会显示在日历中。`
    : `保存后 ${date} 不再是该周期内的会议日期：当前没有填写内容，该日期的独立记录将被清除，不会显示在日历中。`;
}
