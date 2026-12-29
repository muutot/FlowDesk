import { isValidDateKey } from "../lib";
import { leadDraftFor } from "../leadTime";
import type { MeetingInput, MeetingItem } from "../types";
import { meetingOccurrenceData } from "./occurrence";
import { firstOccurrenceDate } from "./recurrence";
import type { MeetingDraft } from "./model";

/** Occurrence used when no explicit date is given: the meeting's own date for
 *  a one-off, or the first scheduled occurrence for a recurring series (the
 *  anchor date itself may not be an occurrence, e.g. a weekly rule without the
 *  anchor weekday). */
export function meetingDefaultOccurrenceDate(
  item: Pick<
    MeetingItem,
    "date" | "repeat" | "repeat_interval" | "repeat_weekdays"
  >,
): string {
  if (item.repeat === "none") return item.date;
  return (
    firstOccurrenceDate(
      item.date,
      item.repeat,
      item.repeat_interval,
      item.repeat_weekdays,
    ) ?? item.date
  );
}

/** Draft for editing one occurrence. Recurring meetings open the content of
 *  `occurrenceDate` (never shared with other dates); a one-off always uses its
 *  own date. */
export function meetingToDraft(
  item: MeetingItem,
  occurrenceDate: string = meetingDefaultOccurrenceDate(item),
): MeetingDraft {
  const fallback = meetingDefaultOccurrenceDate(item);
  const date =
    item.repeat === "none"
      ? item.date
      : isValidDateKey(occurrenceDate)
        ? occurrenceDate
        : fallback;
  const content = meetingOccurrenceData(item, date);
  return {
    title: item.title,
    date: item.date,
    occurrence_date: item.repeat === "none" ? "" : date,
    start_time: item.start_time,
    duration_minutes: String(item.duration_minutes),
    ...leadDraftFor(item.reminder_lead_seconds),
    location: content.location,
    notes: content.notes,
    summary: content.summary,
    repeat: item.repeat,
    repeat_interval: String(item.repeat_interval),
    repeat_weekdays: [...item.repeat_weekdays],
    repeat_until: item.repeat_until ?? "",
    todo_ids: content.todo_ids,
  };
}

/** Complete wire input for an existing meeting occurrence, used when another
 *  surface (the todo detail) changes only the linked todo ids. */
export function meetingToInput(
  item: MeetingItem,
  occurrenceDate: string = meetingDefaultOccurrenceDate(item),
): MeetingInput {
  const date =
    item.repeat === "none"
      ? item.date
      : isValidDateKey(occurrenceDate)
        ? occurrenceDate
        : meetingDefaultOccurrenceDate(item);
  return {
    title: item.title,
    date: item.date,
    start_time: item.start_time,
    duration_minutes: item.duration_minutes,
    reminder_lead_seconds: item.reminder_lead_seconds ?? null,
    repeat: item.repeat,
    repeat_interval: item.repeat_interval,
    repeat_weekdays: [...item.repeat_weekdays],
    repeat_until: item.repeat_until,
    occurrence_date: item.repeat === "none" ? null : date,
    occurrence: meetingOccurrenceData(item, date),
  };
}
