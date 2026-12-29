import { isValidDateKey } from "./lib";
import type { MeetingItem, MeetingRepeat } from "./types";
import {
  emptyMeetingDraft,
  meetingToDraft,
  weekdayOfDate,
  type MeetingDraft,
} from "./meetings";

export type MeetingEditorState =
  | { mode: "create"; date: string }
  | { mode: "edit"; meeting: MeetingItem; occurrenceDate: string };

export type MeetingEditorTab = "basic" | "links" | "summary" | "schedule";

export const MEETING_EDITOR_TABS: { value: MeetingEditorTab; label: string }[] = [
  { value: "basic", label: "基本信息" },
  { value: "links", label: "关联待办" },
  { value: "summary", label: "会议总结" },
  { value: "schedule", label: "周期与预览" },
];

/** Land on the tab that owns the field reported by draft validation. */
export function meetingErrorTab(message: string): MeetingEditorTab {
  if (message.includes("总结")) return "summary";
  if (message.includes("关联") || message.includes("待办 ID")) return "links";
  if (/重复|间隔|每周|结束日期|周期/.test(message)) return "schedule";
  return "basic";
}

export function initialDraft(
  editor: MeetingEditorState,
  baseNow: Date,
): MeetingDraft {
  if (editor.mode === "edit")
    return meetingToDraft(editor.meeting, editor.occurrenceDate);
  const draft = emptyMeetingDraft(baseNow);
  if (isValidDateKey(editor.date)) {
    return {
      ...draft,
      date: editor.date,
      repeat_weekdays: [weekdayOfDate(editor.date)],
    };
  }
  return draft;
}

export function applyStartChange(
  previous: MeetingDraft,
  date: string,
  time: string,
): MeetingDraft {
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
}

export function applyRepeatChange(
  previous: MeetingDraft,
  repeat: MeetingRepeat,
): MeetingDraft {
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
}

export function toggleWeekdayInDraft(
  previous: MeetingDraft,
  day: number,
): MeetingDraft {
  const exists = previous.repeat_weekdays.includes(day);
  const next = exists
    ? previous.repeat_weekdays.filter((entry) => entry !== day)
    : [...previous.repeat_weekdays, day];
  return {
    ...previous,
    repeat_weekdays: Array.from(new Set(next)).sort((a, b) => a - b),
  };
}
