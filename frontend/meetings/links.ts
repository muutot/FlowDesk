import { isValidDateKey } from "../lib";
import type { MeetingInput, MeetingItem } from "../types";
import { meetingDefaultOccurrenceDate, meetingToInput } from "./draft";
import { MEETING_TODO_LINKS_MAX } from "./model";
import { meetingOccurrenceData } from "./occurrence";
import { ERR_TOO_MANY_TODO_LINKS } from "./validation";

/** Return the linked todo ids with one id added or removed. */
export function setTodoLink(
  todoIds: string[],
  todoId: string,
  linked: boolean,
): string[] {
  const without = todoIds.filter((id) => id !== todoId);
  return linked ? [...without, todoId] : without;
}

/** Existing todo ids may be passed as a Set or an array. */
export type KnownTodoIds = ReadonlySet<string> | readonly string[];

function knownTodoIdSet(knownIds: KnownTodoIds): ReadonlySet<string> {
  return knownIds instanceof Set ? knownIds : new Set(knownIds);
}

/** Stored todo links that still resolve to an existing todo, in order and
 *  without duplicates. */
export function meetingValidTodoIds(
  todoIds: readonly string[],
  knownIds: KnownTodoIds,
): string[] {
  const known = knownTodoIdSet(knownIds);
  const seen = new Set<string>();
  const valid: string[] = [];
  for (const id of todoIds) {
    if (!known.has(id) || seen.has(id)) continue;
    seen.add(id);
    valid.push(id);
  }
  return valid;
}

/** Split stored links into valid and stale todo ids, and report whether the
 *  valid links already fill the per-occurrence quota. */
export function meetingTodoLinkState(
  todoIds: readonly string[],
  knownIds: KnownTodoIds,
): { valid: string[]; stale: string[]; atLimit: boolean } {
  const known = knownTodoIdSet(knownIds);
  const valid = meetingValidTodoIds(todoIds, known);
  const stale: string[] = [];
  for (const id of todoIds) {
    if (!known.has(id) && !stale.includes(id)) stale.push(id);
  }
  return {
    valid,
    stale,
    atLimit: valid.length >= MEETING_TODO_LINKS_MAX,
  };
}

function meetingLinkDate(meeting: MeetingItem, occurrenceDate: string): string {
  return meeting.repeat === "none"
    ? meeting.date
    : isValidDateKey(occurrenceDate)
      ? occurrenceDate
      : meetingDefaultOccurrenceDate(meeting);
}

/** Build the complete update payload that links or unlinks one todo on one
 *  occurrence while preserving every other field. When `knownIds` is given,
 *  stale links to deleted todos are dropped before applying the change. */
export function setMeetingTodoLink(
  meeting: MeetingItem,
  occurrenceDate: string,
  todoId: string,
  linked: boolean,
  knownIds?: KnownTodoIds,
): MeetingInput {
  const date = meetingLinkDate(meeting, occurrenceDate);
  const data = meetingOccurrenceData(meeting, date);
  const baseIds = knownIds
    ? meetingValidTodoIds(data.todo_ids, knownIds)
    : data.todo_ids;
  const nextIds = setTodoLink(baseIds, todoId, linked);
  if (nextIds.length > MEETING_TODO_LINKS_MAX)
    throw new Error(ERR_TOO_MANY_TODO_LINKS);
  return {
    ...meetingToInput(meeting, date),
    occurrence: {
      ...data,
      todo_ids: nextIds,
    },
  };
}

/** Build the complete update payload that drops stale todo links from one
 *  occurrence while preserving every other field. */
export function cleanMeetingTodoLinks(
  meeting: MeetingItem,
  occurrenceDate: string,
  knownIds: KnownTodoIds,
): MeetingInput {
  const date = meetingLinkDate(meeting, occurrenceDate);
  const data = meetingOccurrenceData(meeting, date);
  return {
    ...meetingToInput(meeting, date),
    occurrence: {
      ...data,
      todo_ids: meetingValidTodoIds(data.todo_ids, knownIds),
    },
  };
}

export type LinkedMeeting = {
  meeting: MeetingItem;
  occurrenceDate: string;
};

/** Meeting occurrences currently linked to one todo, preserving the meeting
 *  list order and sorting each meeting's dates. */
export function linkedMeetingsForTodo(
  meetings: MeetingItem[],
  todoId: string,
): LinkedMeeting[] {
  const linked: LinkedMeeting[] = [];
  for (const meeting of meetings) {
    const dates = Object.keys(meeting.occurrences ?? {})
      .filter((date) =>
        (meeting.occurrences[date]?.todo_ids ?? []).includes(todoId),
      )
      .sort();
    for (const occurrenceDate of dates) {
      linked.push({ meeting, occurrenceDate });
    }
  }
  return linked;
}
