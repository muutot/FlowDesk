import { useEffect, useMemo, useRef, useState } from "react";
import * as service from "./service";
import type { MeetingItem, TodoItem } from "./types";
import {
  MEETING_TODO_LINKS_MAX,
  cleanMeetingTodoLinks,
  linkedMeetingsForTodo,
  meetingOccurrenceData,
  meetingOccurrenceLabel,
  meetingOccurrenceOptions,
  meetingTodoLinkState,
  setMeetingTodoLink,
  type LinkedMeeting,
} from "./meetings";

/** Selection key for one meeting occurrence in the link picker. */
export const meetingSelectionKey = (meetingId: string, date: string) =>
  `${meetingId}::${date}`;

export function useTodoMeetingLinks({
  item,
  items,
  meetings,
  tab,
  busy,
  setBusy,
  run,
  setError,
  onError,
  onBusyChange,
  onChanged,
}: {
  item: TodoItem;
  items: TodoItem[];
  meetings: MeetingItem[];
  tab: "detail" | "subs" | "progress" | "meetings";
  busy: boolean;
  setBusy: (busy: boolean) => void;
  run: (
    fn: () => Promise<unknown>,
    scope?: "todos" | "meetings",
  ) => Promise<boolean>;
  setError: (message: string) => void;
  onError?: (message: string) => void;
  onBusyChange?: (busy: boolean) => void;
  onChanged: (scope?: "todos" | "meetings") => Promise<void>;
}) {
  const [meetingQuery, setMeetingQuery] = useState("");
  const [meetingPickerOpen, setMeetingPickerOpen] = useState(false);
  const [meetingSelected, setMeetingSelected] = useState<string[]>([]);
  const [meetingPickerError, setMeetingPickerError] = useState("");
  const meetingPickerSearchRef = useRef<HTMLInputElement | null>(null);
  const meetingPickerPanelRef = useRef<HTMLDivElement | null>(null);

  const linkedMeetings = useMemo(
    () => linkedMeetingsForTodo(meetings, item.id),
    [meetings, item.id],
  );
  const meetingNeedle = meetingQuery.trim().toLowerCase();
  // Candidate occurrences (recent past + upcoming) that do not already link
  // this todo. One-off meetings contribute their single date.
  const linkableMeetings = useMemo(
    () =>
      tab === "meetings"
        ? meetingOccurrenceOptions(meetings).filter(
            (option) => !option.data.todo_ids.includes(item.id),
          )
        : [],
    [tab, meetings, item.id],
  );
  const filteredMeetings = useMemo(() => {
    if (!meetingNeedle) return linkableMeetings;
    return linkableMeetings.filter(
      (option) =>
        option.meeting.title.toLowerCase().includes(meetingNeedle) ||
        option.data.location.toLowerCase().includes(meetingNeedle) ||
        option.date.includes(meetingNeedle) ||
        meetingOccurrenceLabel(option.meeting, option.date)
          .toLowerCase()
          .includes(meetingNeedle),
    );
  }, [linkableMeetings, meetingNeedle]);
  // Linked meeting occurrences can outlive a deleted todo. Resolve every
  // referenced id missing from the loaded list so the picker/linker counts only
  // live links and can clean stale ones before enforcing the 50-link quota.
  const knownItemIds = useMemo(() => {
    const ids = new Set(items.map((entry) => entry.id));
    ids.add(item.id);
    return ids;
  }, [items, item.id]);
  const missingReferencedIds = useMemo(() => {
    const ids = new Set<string>();
    for (const meeting of meetings) {
      for (const data of Object.values(meeting.occurrences ?? {})) {
        for (const id of data.todo_ids ?? []) ids.add(id);
      }
    }
    return Array.from(ids)
      .filter((id) => !knownItemIds.has(id))
      .sort();
  }, [meetings, knownItemIds]);
  const missingLinkKey = missingReferencedIds.join("\n");
  const [resolvedLinks, setResolvedLinks] = useState<{
    key: string;
    resolved: boolean;
    known: ReadonlySet<string>;
    stale: string[];
  } | null>(null);
  const resolveMeetingsTab = tab === "meetings" || meetingPickerOpen;
  useEffect(() => {
    if (!resolveMeetingsTab || !missingLinkKey) return;
    let cancelled = false;
    const missing = missingLinkKey.split("\n");
    void service.getTodoSubtrees(missing).then(
      (rows) => {
        if (cancelled) return;
        const found = new Set(rows.map((row) => row.id));
        const known = new Set(knownItemIds);
        for (const row of rows) known.add(row.id);
        setResolvedLinks({
          key: missingLinkKey,
          resolved: true,
          known,
          stale: missing.filter((id) => !found.has(id)),
        });
      },
      () => {
        if (cancelled) return;
        setResolvedLinks({
          key: missingLinkKey,
          resolved: false,
          known: knownItemIds,
          stale: [],
        });
      },
    );
    return () => {
      cancelled = true;
    };
  }, [resolveMeetingsTab, missingLinkKey]);
  const linkResolution = !missingLinkKey
    ? { key: "", resolved: true, known: knownItemIds, stale: [] as string[] }
    : resolvedLinks && resolvedLinks.key === missingLinkKey
      ? resolvedLinks
      : null;
  const knownLinkIds = linkResolution?.resolved
    ? linkResolution.known
    : undefined;
  const linkResolutionPending = !!missingLinkKey && !linkResolution;
  const todoLinkState = (todoIds: readonly string[]) =>
    knownLinkIds ? meetingTodoLinkState(todoIds, knownLinkIds) : null;

  const toggleMeetingLink = (target: LinkedMeeting, linked: boolean) => {
    if (busy || linkResolutionPending) return;
    const data = meetingOccurrenceData(target.meeting, target.occurrenceDate);
    const state = todoLinkState(data.todo_ids);
    const atLimit = state
      ? state.atLimit
      : data.todo_ids.length >= MEETING_TODO_LINKS_MAX;
    if (linked && !data.todo_ids.includes(item.id) && atLimit) {
      setError(`单次会议最多关联 ${MEETING_TODO_LINKS_MAX} 条待办`);
      return;
    }
    void run(
      () =>
        service.updateMeeting(
          target.meeting.id,
          setMeetingTodoLink(
            target.meeting,
            target.occurrenceDate,
            item.id,
            linked,
            knownLinkIds,
          ),
        ),
      "meetings",
    );
  };

  const openMeetingPicker = () => {
    if (busy || meetings.length === 0) return;
    setMeetingQuery("");
    setMeetingSelected([]);
    setMeetingPickerError("");
    setMeetingPickerOpen(true);
  };

  const closeMeetingPicker = () => {
    if (busy) return;
    setMeetingPickerOpen(false);
    setMeetingQuery("");
    setMeetingSelected([]);
    setMeetingPickerError("");
  };

  const cleanStaleMeetingLinks = (
    meeting: MeetingItem,
    occurrenceDate: string,
  ) => {
    if (busy || !knownLinkIds) return;
    void run(
      () =>
        service.updateMeeting(
          meeting.id,
          cleanMeetingTodoLinks(meeting, occurrenceDate, knownLinkIds),
        ),
      "meetings",
    );
  };

  const toggleMeetingSelection = (key: string, selected: boolean) => {
    setMeetingSelected((previous) =>
      selected
        ? Array.from(new Set([...previous, key]))
        : previous.filter((entry) => entry !== key),
    );
  };

  const confirmMeetingLinks = async () => {
    if (busy || linkResolutionPending || meetingSelected.length === 0) return;
    const targets = linkableMeetings.filter((option) =>
      meetingSelected.includes(
        meetingSelectionKey(option.meeting.id, option.date),
      ),
    );
    if (targets.length === 0) {
      setMeetingPickerOpen(false);
      setMeetingQuery("");
      setMeetingSelected([]);
      return;
    }
    setBusy(true);
    onBusyChange?.(true);
    setError("");
    setMeetingPickerError("");
    const savedKeys: string[] = [];
    try {
      for (const option of targets) {
        const data = meetingOccurrenceData(option.meeting, option.date);
        const state = todoLinkState(data.todo_ids);
        const atLimit = state
          ? state.atLimit
          : data.todo_ids.length >= MEETING_TODO_LINKS_MAX;
        if (atLimit) {
          throw new Error(`单次会议最多关联 ${MEETING_TODO_LINKS_MAX} 条待办`);
        }
        await service.updateMeeting(
          option.meeting.id,
          setMeetingTodoLink(
            option.meeting,
            option.date,
            item.id,
            true,
            knownLinkIds,
          ),
        );
        savedKeys.push(meetingSelectionKey(option.meeting.id, option.date));
      }
      await onChanged("meetings");
      setMeetingPickerOpen(false);
      setMeetingQuery("");
      setMeetingSelected([]);
    } catch (caught) {
      if (savedKeys.length > 0) {
        setMeetingSelected((previous) =>
          previous.filter((key) => !savedKeys.includes(key)),
        );
        try {
          await onChanged("meetings");
        } catch {
          // Keep the original link error visible.
        }
      }
      setMeetingPickerError(String(caught));
      onError?.(String(caught));
    } finally {
      setBusy(false);
      onBusyChange?.(false);
    }
  };

  return {
    linkedMeetings,
    linkableMeetings,
    filteredMeetings,
    meetingQuery,
    setMeetingQuery,
    meetingNeedle,
    meetingPickerOpen,
    setMeetingPickerOpen,
    meetingSelected,
    setMeetingSelected,
    meetingPickerError,
    setMeetingPickerError,
    meetingPickerSearchRef,
    meetingPickerPanelRef,
    linkResolutionPending,
    todoLinkState,
    toggleMeetingLink,
    openMeetingPicker,
    closeMeetingPicker,
    cleanStaleMeetingLinks,
    toggleMeetingSelection,
    confirmMeetingLinks,
  };
}
