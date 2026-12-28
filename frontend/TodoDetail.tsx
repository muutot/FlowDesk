import { useEffect, useMemo, useRef, useState } from "react";
import type {
  PointerEvent as ReactPointerEvent,
  RefObject,
} from "react";
import { createPortal } from "react-dom";
import {
  CalendarCheck,
  CalendarX2,
  Check,
  ChevronLeft,
  ChevronRight,
  GripVertical,
  Pencil,
  Plus,
  Trash2,
  X,
} from "lucide-react";
import { DateTimeFields } from "./DateTimeFields";
import {
  resolveDetailEscape,
  resolveDetailKeyAction,
} from "./escapeLayer";
import { useModalFocus } from "./modalFocus";
import {
  commitDragSession,
  moveDragSession,
  startDragSession,
  type DragSession,
} from "./reorderGesture";
import { DropdownSelect } from "./components";
import { PriorityPicker } from "./PriorityPicker";
import TodoParentPicker from "./TodoParentPicker";
import * as service from "./service";
import type {
  MeetingItem,
  TodoChildStat,
  TodoItem,
  TodoPatch,
  TodoProgress,
} from "./types";
import {
  MEETING_TODO_LINKS_MAX,
  cleanMeetingTodoLinks,
  isMeetingOccurrenceDate,
  linkedMeetingsForTodo,
  meetingKind,
  meetingKindLabel,
  meetingOccurrenceData,
  meetingOccurrenceLabel,
  meetingOccurrenceOptions,
  meetingTodoLinkState,
  meetingTimeRange,
  setMeetingTodoLink,
  type LinkedMeeting,
} from "./meetings";
import {
  TODO_DEPTH_ERROR,
  TODO_MAX_CHILDREN,
  TODO_MAX_DEPTH,
  TODO_NOTES_MAX,
  TODO_PROGRESS_MAX,
  TODO_TAGS_MAX,
  TODO_TITLE_MAX,
  TODO_TOO_MANY_CHILDREN_ERROR,
  compareTodoBySavedOrder,
  findTodoNode,
  formatTodoTime,
  leadDraftFor,
  leadToSeconds,
  normalizeDueDraft,
  reparentTodoError,
  todoParentTopBlockedReason,
  todoParentTree,
  type LeadUnit,
  type TodoDetailDraft,
  type TodoNode,
  type TodoParentCounts,
  todayKeyOf,
  todoSubtree,
  buildTodoPatch,
  validateDueDate,
  validateDueTime,
  validateTags,
  validateTodoDuration,
  validateTodoNotes,
  validateTodoProgress,
  validateTodoRepeat,
  validateTodoTitle,
} from "./todos";

/** Selection key for one meeting occurrence in the link picker. */
const meetingSelectionKey = (meetingId: string, date: string) =>
  `${meetingId}::${date}`;

/** Finished rows cannot take new sub-items: a fresh active child under a
 *  completed/archived parent would be promoted to a top-level row in the list. */
const TODO_FINISHED_SUB_ERROR = "已完成或已归档的待办不能添加子项";

/** Identity of the progress entry being edited; resolving it against the
 *  current list keeps the editor attached when earlier entries are deleted. */
export type ProgressEditTarget = Pick<TodoProgress, "at" | "text">;

export function resolveProgressEditIndex(
  progress: readonly TodoProgress[],
  target: ProgressEditTarget | null,
): number | null {
  if (!target) return null;
  const index = progress.findIndex(
    (entry) => entry.at === target.at && entry.text === target.text,
  );
  return index >= 0 ? index : null;
}

/** Mounts the shared modal focus contract for the meeting picker portal. */
function MeetingPickerFocus({
  panelRef,
  initialFocusRef,
}: {
  panelRef: RefObject<HTMLElement | null>;
  initialFocusRef: RefObject<HTMLElement | null>;
}) {
  useModalFocus(panelRef, initialFocusRef);
  return null;
}

/**
 * Full editor for one todo. Every field is edited in a local draft and written
 * with a single sparse patch on save, so a cancelled edit leaves the stored
 * item untouched — the row list stays authoritative while the dialog is open.
 */
export default function TodoDetail({
  item,
  items,
  meetings,
  parent,
  children,
  childStats = null,
  childrenLoading = false,
  parentCounts = null,
  onClose,
  onChanged,
  onBusyChange,
  onError,
  onOpenMeeting,
  onOpenParent,
  onDelete,
  onNavigate,
  canNavigatePrev,
  canNavigateNext,
  initialTab = "detail",
  onOpenChild,
  onReparented,
}: {
  item: TodoItem;
  /** The whole list, so the detail can resolve this item's depth, direct children and any nested add target. */
  items: TodoItem[];
  /** Meetings that this todo can link to; links are stored on the meeting. */
  meetings: MeetingItem[];
  /** The parent when this item is a sub-task; null for a top-level todo. */
  parent: TodoItem | null;
  children: TodoItem[];
  /** Direct-child counts including completed/archived children, so progress
   *  stays true even while finished children are still loading. Falls back to
   *  `children`. */
  childStats?: TodoChildStat | null;
  /** True while the detail's completed/archived children are being fetched. */
  childrenLoading?: boolean;
  /** Store-wide child and top-level counts for parent limits, when loaded. */
  parentCounts?: TodoParentCounts | null;
  onClose: () => void;
  /** Jump to the parent's own detail view. */
  onOpenParent: (parent: TodoItem) => void;
  /** Open a sub-task's own detail panel. */
  onOpenChild: (child: TodoItem) => void;
  /** Jump to a linked meeting occurrence's editor in the meetings tab. */
  onOpenMeeting: (meeting: MeetingItem, occurrenceDate: string) => void;
  /** Shared delete guard; asks for confirmation when children exist. */
  onDelete: (item: TodoItem) => void;
  /** Move to the previous/next task in the current list. */
  onNavigate: (delta: number) => void;
  canNavigatePrev: boolean;
  canNavigateNext: boolean;
  /** Where to land when opened from a row shortcut (e.g. "N 条进展"). */
  initialTab?: "detail" | "subs" | "progress" | "meetings";
  onChanged: (scope?: "todos" | "meetings") => Promise<void>;
  /** Reports write-in-flight state so the page can block closing the overlay. */
  onBusyChange?: (busy: boolean) => void;
  /** Surfaces write failures even if the panel unmounts before the error lands. */
  onError?: (message: string) => void;
  /** Called after a successful save that changed the parent. */
  onReparented?: (parentId: string | null) => void;
}) {
  const [draft, setDraft] = useState<TodoDetailDraft>(() => {
    const leadDraft = leadDraftFor(item.reminder_lead_seconds);
    return {
      title: item.title,
      parent_id: item.parent_id ?? "",
      notes: item.notes,
      due_date: item.due_date ?? "",
      due_time: item.due_time ?? "",
      repeat_rule: item.repeat_rule ?? "",
      duration_minutes: item.duration_minutes?.toString() ?? "",
      lead: leadDraft.lead,
      lead_unit: leadDraft.lead_unit,
      priority: item.priority,
      tags: item.tags.join(", "),
      manual_complete: item.manual_complete === true,
    };
  });
  const [progressDraft, setProgressDraft] = useState("");
  const [subDraft, setSubDraft] = useState("");
  /** Row that the next sub-item should be attached to; null = this item. */
  const [subTargetId, setSubTargetId] = useState<string | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  // The panel used to be one long column: fields, actions, sub-items, progress.
  // Splitting it into tabs keeps the editable fields reachable without scrolling
  // past two lists, which is the shape the rest of the app uses for dense pages.
  const [tab, setTab] = useState<"detail" | "subs" | "progress" | "meetings">(initialTab);
  const [meetingQuery, setMeetingQuery] = useState("");
  const [meetingPickerOpen, setMeetingPickerOpen] = useState(false);
  const [meetingSelected, setMeetingSelected] = useState<string[]>([]);
  const [meetingPickerError, setMeetingPickerError] = useState("");
  const meetingPickerSearchRef = useRef<HTMLInputElement | null>(null);
  const meetingPickerPanelRef = useRef<HTMLDivElement | null>(null);
  const [editingProgress, setEditingProgress] =
    useState<ProgressEditTarget | null>(null);
  const editingProgressIndex = resolveProgressEditIndex(
    item.progress,
    editingProgress,
  );
  const [progressEditDraft, setProgressEditDraft] = useState("");
  const [editingChildId, setEditingChildId] = useState<string | null>(null);
  const [childEditDraft, setChildEditDraft] = useState("");
  // The webview's window-drag layer listens on window-level pointer events, so
  // child reordering uses the same stream: capture on the persistent list node,
  // track movement with a small threshold, and finish on release.
  const [dragOrder, setDragOrder] = useState<string[] | null>(null);
  const [dropTargetId, setDropTargetId] = useState<string | null>(null);
  // Which sibling group (any parent id, at any level) the current drag moves.
  const [dragParentId, setDragParentId] = useState<string | null>(null);
  const dragSessionRef = useRef<DragSession | null>(null);
  const listRef = useRef<HTMLUListElement | null>(null);
  const subInputRef = useRef<HTMLInputElement | null>(null);

  // Subtree view of this item. `subtree` is the authoritative source when the
  // whole list is passed; `children` remains a fallback for callers that only
  // supply direct children. The subs tab lists only `rootChildren`; deeper
  // levels open through each child's own detail.
  const subtree = useMemo(() => todoSubtree(items, item.id), [items, item.id]);
  const itemDepth = subtree?.depth ?? 1;
  const rootChildren = useMemo<TodoNode[]>(() => {
    if (subtree) return subtree.children;
    return [...children]
      .sort(compareTodoBySavedOrder)
      .map((child) => ({ item: child, depth: 2, children: [] }));
  }, [subtree, children]);
  const childrenByParent = useMemo(() => {
    const map = new Map<string, string[]>();
    map.set(
      item.id,
      rootChildren.map((child) => child.item.id),
    );
    const walk = (nodes: TodoNode[]) => {
      for (const node of nodes) {
        map.set(
          node.item.id,
          node.children.map((child) => child.item.id),
        );
        walk(node.children);
      }
    };
    walk(rootChildren);
    return map;
  }, [rootChildren, item.id]);
  const parentById = useMemo(() => {
    const map = new Map<string, string>();
    const walk = (parentId: string, nodes: TodoNode[]) => {
      for (const node of nodes) {
        map.set(node.item.id, parentId);
        walk(node.item.id, node.children);
      }
    };
    walk(item.id, rootChildren);
    return map;
  }, [rootChildren, item.id]);
  const stats = useMemo(() => {
    if (childStats) return { total: childStats.total, done: childStats.done };
    let done = 0;
    for (const node of rootChildren) if (node.item.done) done += 1;
    return { total: rootChildren.length, done };
  }, [rootChildren, childStats]);
  // Finished children are not part of the main list; the detail fetches them
  // on demand. Keep the true ratio above and say what is still loading (or,
  // when the fetch failed, where the rest live) instead of dropping them.
  const hiddenChildCount = Math.max(0, stats.total - rootChildren.length);
  // Drag-reorder needs positive proof that the sibling list is complete: the
  // summary must be available (it counts finished children the active list does
  // not carry), nothing may be loading, and the loaded direct children must
  // match it exactly. Both hidden finished children and stale rows left after a
  // delete fail this check.
  const childrenComplete =
    childStats != null &&
    !childrenLoading &&
    rootChildren.length === stats.total;
  // The manual-completion switch belongs to a parent item; keep it visible
  // while the stored setting is on even if the parent currently has no
  // children left (for example after clearing finished sub-items), so turning
  // it off does not make the row vanish before the edit is saved.
  const canSetManualComplete =
    stats.total > 0 || item.manual_complete === true || draft.manual_complete;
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
  const subTargetNode =
    subTargetId && subTargetId !== item.id
      ? findTodoNode(subtree ? [subtree] : [], subTargetId)
      : null;
  const effectiveSubTargetId = subTargetNode ? subTargetNode.item.id : item.id;
  const subParentDepth =
    effectiveSubTargetId === item.id
      ? itemDepth
      : (subTargetNode?.depth ?? itemDepth);
  const subParentFinished = subTargetNode
    ? subTargetNode.item.done || subTargetNode.item.archived
    : item.done || item.archived;
  const subParentCanAdd = subParentDepth < TODO_MAX_DEPTH && !subParentFinished;
  const subTargetDirectCount = subTargetNode
    ? subTargetNode.children.length
    : stats.total;
  const subTargetFull = subTargetDirectCount >= TODO_MAX_CHILDREN;
  const subTargetAcceptsChildren = subParentCanAdd && !subTargetFull;
  const subTargetTitle = subTargetNode?.item.title ?? null;
  const orderedNodes = (nodes: TodoNode[], parentId: string): TodoNode[] => {
    if (dragParentId !== parentId || !dragOrder) return nodes;
    const rank = new Map(dragOrder.map((id, index) => [id, index]));
    return [...nodes].sort(
      (a, b) => (rank.get(a.item.id) ?? 0) - (rank.get(b.item.id) ?? 0),
    );
  };

  // A patch carries only what actually changed: sending every field would also
  // rewrite down_at / created_at semantics on the Rust side for no reason.
  const patch = useMemo<TodoPatch>(
    () => buildTodoPatch(item, draft),
    [draft, item],
  );
  const dirty = Object.keys(patch).length > 0;

  // Keyboard shortcuts while the detail panel is open: Esc closes, Up/Down
  // step through tasks. Escape is layered: inner popovers and inline editors
  // consume it before it reaches this window handler, and here the meeting
  // picker, active inline edits and text fields take precedence over closing
  // the whole panel. Native dialogs and open popup layers own the keyboard
  // until they close.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const el = e.target as HTMLElement | null;
      const typing =
        !!el &&
        (el.tagName === "INPUT" ||
          el.tagName === "TEXTAREA" ||
          el.tagName === "SELECT" ||
          el.isContentEditable);
      const targetInDialog =
        !!el?.closest("dialog") || !!document.querySelector("dialog[open]");
      const popupOpen = !!document.querySelector(
        "[data-popup-layer], .app-sort-menu.portal, [role='listbox']",
      );
      if (e.key === "Escape") {
        const action = resolveDetailEscape({
          defaultPrevented: e.defaultPrevented,
          targetInDialog,
          popupOpen,
          meetingPickerOpen,
          editingChildId,
          editingProgressIndex,
          typing,
        });
        if (action === "ignore") return;
        e.preventDefault();
        if (action === "close-meeting-picker") {
          if (!busy) {
            setMeetingPickerOpen(false);
            setMeetingQuery("");
            setMeetingSelected([]);
            setMeetingPickerError("");
          }
          return;
        }
        if (action === "cancel-child-edit") {
          setEditingChildId(null);
          return;
        }
        if (action === "cancel-progress-edit") {
          setEditingProgress(null);
          return;
        }
        if (busy) return;
        onClose();
        return;
      }
      if (e.key === "ArrowUp" || e.key === "ArrowDown") {
        if (e.defaultPrevented) return;
        const action = resolveDetailKeyAction({
          key: e.key,
          targetInDialog,
          popupOpen,
          meetingPickerOpen,
          typing,
          dirty,
          busy,
        });
        if (action === "ignore") return;
        if (action === "navigate-prev" && canNavigatePrev) {
          e.preventDefault();
          onNavigate(-1);
        } else if (action === "navigate-next" && canNavigateNext) {
          e.preventDefault();
          onNavigate(1);
        }
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [
    onClose,
    onNavigate,
    canNavigatePrev,
    canNavigateNext,
    meetingPickerOpen,
    editingChildId,
    editingProgressIndex,
    dirty,
    busy,
  ]);

  const parentEditable = !item.done && !item.archived;
  const parentTree = useMemo(
    () =>
      todoParentTree(
        items,
        item.id,
        draft.repeat_rule || null,
        parentCounts,
      ),
    [items, item.id, draft.repeat_rule, parentCounts],
  );
  const topDisabledReason = todoParentTopBlockedReason(item, parentCounts);
  const selectedParentTitle = draft.parent_id
    ? (items.find((entry) => entry.id === draft.parent_id)?.title ??
      parent?.title ??
      "未知父项")
    : undefined;
  const parentLabel = item.parent_id
    ? (parent?.title ??
      items.find((entry) => entry.id === item.parent_id)?.title ??
      "未知父项")
    : "无（顶层）";

  const run = async (
    fn: () => Promise<unknown>,
    scope?: "todos" | "meetings",
  ): Promise<boolean> => {
    setBusy(true);
    onBusyChange?.(true);
    setError("");
    try {
      await fn();
      try {
        await onChanged(scope);
      } catch (changedError) {
        setError(String(changedError));
        onError?.(String(changedError));
      }
      return true;
    } catch (e) {
      setError(String(e));
      onError?.(String(e));
      return false;
    } finally {
      setBusy(false);
      onBusyChange?.(false);
    }
  };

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

  const validateDraft = (): string | null => {
    const next = patch;
    if ("title" in next) {
      const bad = validateTodoTitle(next.title ?? "");
      if (bad) return bad;
    }
    if ("notes" in next) {
      const bad = validateTodoNotes(next.notes ?? "");
      if (bad) return bad;
    }
    const due = validateDueDate(draft.due_date);
    if (due) return due;
    const time = validateDueTime(due === null ? draft.due_time : "");
    if (time) return time;
    const nextParentId = draft.parent_id || null;
    if (nextParentId !== item.parent_id) {
      if (!parentEditable) return "已完成或已归档的待办不能修改父项";
      const parentError = reparentTodoError(
        items,
        item.id,
        nextParentId,
        draft.repeat_rule || null,
        parentCounts,
      );
      if (parentError) return parentError;
    }
    const repeatError = validateTodoRepeat(
      draft.repeat_rule,
      draft.due_date,
      nextParentId !== null,
    );
    if (repeatError) return repeatError;
    const durationError = validateTodoDuration(draft.duration_minutes);
    if (durationError) return durationError;
    if (draft.lead && (!Number.isFinite(Number(draft.lead)) || Number(draft.lead) < 0 || (leadToSeconds(draft.lead, draft.lead_unit) ?? 0) > 86400)) {
      return "提前提醒不能超过 1 天";
    }
    if (draft.due_time && !draft.due_date) return "截止时间必须配合截止日期";
    if ("tags" in next) {
      const bad = validateTags(next.tags ?? []);
      if (bad) return bad;
    }
    return null;
  };

  const save = async () => {
    const bad = validateDraft();
    if (bad) {
      setError(bad);
      return;
    }
    if (Object.keys(patch).length === 0) {
      onClose();
      return;
    }
    await run(async () => {
      await service.updateTodo(item.id, patch);
      if (patch.parent_id !== undefined) onReparented?.(patch.parent_id);
      onClose();
    });
  };

  const addProgress = () => {
    const bad = validateTodoProgress(progressDraft);
    if (bad) {
      setError(bad);
      return;
    }
    const text = progressDraft.trim();
    void run(() => service.addTodoProgress(item.id, text)).then((ok) => {
      if (ok) setProgressDraft("");
    });
  };

  const addSub = () => {
    if (subParentFinished) {
      setError(TODO_FINISHED_SUB_ERROR);
      return;
    }
    if (!subParentCanAdd) {
      setError(TODO_DEPTH_ERROR);
      return;
    }
    if (subTargetFull) {
      setError(TODO_TOO_MANY_CHILDREN_ERROR);
      return;
    }
    const bad = validateTodoTitle(subDraft);
    if (bad) {
      setError(bad);
      return;
    }
    const title = subDraft.trim();
    void run(() =>
      service.createTodo({ title, parent_id: effectiveSubTargetId }),
    ).then((ok) => {
      if (ok) setSubDraft("");
    });
  };

  const startProgressEdit = (entry: TodoProgress) => {
    setEditingProgress({ at: entry.at, text: entry.text });
    setProgressEditDraft(entry.text);
    setError("");
  };

  const saveProgressEdit = (index: number) => {
    const invalid = validateTodoProgress(progressEditDraft);
    if (invalid) {
      setError(invalid);
      return;
    }
    const text = progressEditDraft.trim();
    const current = item.progress[index];
    if (!current) {
      setEditingProgress(null);
      return;
    }
    if (text === current.text) {
      setEditingProgress(null);
      setProgressEditDraft("");
      return;
    }
    void run(() => service.updateTodoProgress(item.id, index, text)).then(
      (ok) => {
        if (ok) {
          setEditingProgress(null);
          setProgressEditDraft("");
        }
      },
    );
  };

  const deleteProgress = (index: number) => {
    const editingDeleted = editingProgressIndex === index;
    void run(() => service.deleteTodoProgress(item.id, index)).then((ok) => {
      if (ok && editingDeleted) {
        setEditingProgress(null);
        setProgressEditDraft("");
      }
    });
  };

  const saveChildEdit = (child: TodoItem) => {
    const invalid = validateTodoTitle(childEditDraft);
    if (invalid) {
      setError(invalid);
      return;
    }
    const title = childEditDraft.trim();
    if (title === child.title) {
      setEditingChildId(null);
      return;
    }
    void run(() => service.updateTodo(child.id, { title })).then((ok) => {
      if (ok) setEditingChildId(null);
    });
  };

  const finishDrag = (cancelled = false) => {
    const session = dragSessionRef.current;
    if (!session) return;
    dragSessionRef.current = null;
    setDropTargetId(null);
    setDragOrder(null);
    setDragParentId(null);
    const list = listRef.current;
    const pointerId = session.pointerId;
    if (list && pointerId !== null) {
      try {
        if (list.hasPointerCapture(pointerId))
          list.releasePointerCapture(pointerId);
      } catch {
        // Capture may already be released by the browser.
      }
    }
    const parentId = session.parentId;
    if (!parentId) return;
    const commit = commitDragSession(session, {
      cancelled,
      currentIds: childrenByParent.get(parentId) ?? [],
      requireSameLength: true,
    });
    if (commit.kind !== "commit") return;
    const next = commit.order;
    void run(() => service.reorderTodoChildren(parentId, next));
  };

  const onDragHandlePointerDown = (
    event: ReactPointerEvent<HTMLButtonElement>,
    childId: string,
  ) => {
    const parentId = parentById.get(childId);
    const siblings = parentId ? (childrenByParent.get(parentId) ?? []) : [];
    if (
      event.button !== 0 ||
      busy ||
      !parentId ||
      siblings.length < 2 ||
      !childrenComplete ||
      dragSessionRef.current
    )
      return;
    event.preventDefault();
    event.stopPropagation();
    const list = listRef.current;
    if (!list) return;
    list.setPointerCapture(event.pointerId);
    dragSessionRef.current = startDragSession({
      draggedId: childId,
      pointerId: event.pointerId,
      startY: event.clientY,
      order: siblings,
      parentId,
    });
    setDragParentId(parentId);
    setDropTargetId(null);
    setDragOrder(null);
  };

  // Window listeners see the whole gesture even if the preview reorders rows
  // or the WebView retargets pointer events.
  useEffect(() => {
    const onMove = (event: PointerEvent) => {
      const session = dragSessionRef.current;
      const list = listRef.current;
      if (!session || !list || session.pointerId !== event.pointerId) return;
      const parentId = session.parentId;
      if (!parentId) return;
      // Only rows in the dragged sibling group take part; rows of other
      // groups (ancestors, uncles, nested children) are ignored.
      const rows = Array.from(
        list.querySelectorAll<HTMLElement>("li.todo-row"),
      ).filter((row) => row.dataset.todoParent === parentId);
      const outcome = moveDragSession(session, {
        pointerId: event.pointerId,
        clientY: event.clientY,
        currentIds: childrenByParent.get(parentId) ?? [],
        rows,
      });
      if (outcome.status === "ignore") return;
      if (outcome.status === "abort") {
        finishDrag(true);
        return;
      }
      if (outcome.status === "pending") {
        dragSessionRef.current = outcome.session;
        return;
      }
      dragSessionRef.current = outcome.session;
      setDropTargetId(outcome.targetId);
      if (outcome.orderChanged) setDragOrder(outcome.order);
    };
    const onUp = (event: PointerEvent) => {
      const session = dragSessionRef.current;
      if (!session || session.pointerId !== event.pointerId) return;
      event.preventDefault();
      finishDrag();
    };
    // In WebView2 a native gesture can emit pointercancel before pointerup;
    // treat it as a release, not an abort, so slight movement never drops a drag.
    const onCancel = (event: PointerEvent) => {
      const session = dragSessionRef.current;
      if (!session || session.pointerId !== event.pointerId) return;
      finishDrag();
    };
    const onBlur = () => finishDrag();
    window.addEventListener("pointermove", onMove, { passive: false });
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onCancel);
    window.addEventListener("blur", onBlur);
    return () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onCancel);
      window.removeEventListener("blur", onBlur);
    };
  }, [items, item.id, childrenByParent]);

  // One row of the direct-children list. A child that has sub-items of its own
  // shows their count and opens into its own detail instead of expanding here.
  const renderChildBranch = (
    childNode: TodoNode,
    parentId: string,
    siblingCount: number,
  ) => {
    const child = childNode.item;
    const childChildren = childNode.children;
    const childDone = childChildren.filter((entry) => entry.item.done).length;
    // Finished children are shown for review; they cannot take new sub-items.
    const childFinished = child.done || child.archived;
    const canAddBelow = childNode.depth < TODO_MAX_DEPTH && !childFinished;
    // Reordering needs every sibling id; until the summary confirms the loaded
    // children are the full sibling set a partial or stale order would be
    // rejected by the store.
    const dragDisabled = busy || siblingCount < 2 || !childrenComplete;
    return (
      <div key={child.id} className="todo-detail-branch">
        <li
          data-todo-id={child.id}
          data-todo-parent={parentId}
          data-window-drag-block
          className={
            "todo-row" +
            (child.done ? " done" : "") +
            (dropTargetId === child.id ? " drop-target" : "")
          }
        >
          <button
            type="button"
            className="todo-drag-handle"
            aria-label="拖动子项排序"
            data-tip={
              childrenComplete
                ? "按住拖动排序"
                : "子项尚未加载完整，暂不能拖动排序"
            }
            data-window-drag-block
            draggable={false}
            disabled={dragDisabled}
            onPointerDown={(e) => onDragHandlePointerDown(e, child.id)}
          >
            <GripVertical size={13} aria-hidden="true" />
          </button>
          <button
            type="button"
            className="todo-check"
            aria-pressed={child.done}
            aria-label={child.done ? "标记为未完成" : "标记为已完成"}
            disabled={busy}
            onClick={() =>
              void run(() => service.setTodoDone(child.id, !child.done))
            }
          >
            {child.done && <Check size={12} />}
          </button>
          {editingChildId === child.id ? (
            <form
              className="todo-edit"
              onSubmit={(e) => {
                e.preventDefault();
                saveChildEdit(child);
              }}
            >
              <input
                autoFocus
                aria-label="编辑子项标题"
                maxLength={TODO_TITLE_MAX}
                value={childEditDraft}
                onChange={(e) => setChildEditDraft(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Escape") {
                    e.preventDefault();
                    e.stopPropagation();
                    setEditingChildId(null);
                  }
                }}
              />
              <button type="submit" aria-label="保存子项标题" disabled={busy}>
                <Check size={13} />
              </button>
            </form>
          ) : (
            <div
              className="todo-body"
              role="button"
              tabIndex={0}
              data-tip="打开子项详情"
              onClick={() => onOpenChild(child)}
              onKeyDown={(e) => {
                if (e.key === "Enter" || e.key === " ") {
                  e.preventDefault();
                  onOpenChild(child);
                }
              }}
            >
              <b>{child.title}</b>
              {childChildren.length > 0 && (
                <small>
                  <span className="todo-child-count">
                    {childDone}/{childChildren.length} 子项
                  </span>
                </small>
              )}
            </div>
          )}
          <div className="todo-actions">
            <button
              type="button"
              aria-label="添加子项"
              data-tip={
                childFinished
                  ? "已完成或已归档的子项不能添加下级子项"
                  : canAddBelow
                    ? "在这个子项下添加下级子项"
                    : TODO_DEPTH_ERROR
              }
              disabled={busy || !canAddBelow}
              onClick={() => {
                setSubTargetId(child.id);
                setError("");
                subInputRef.current?.focus();
              }}
            >
              <Plus size={12} />
            </button>
            <button
              type="button"
              aria-label="编辑子项"
              data-tip="编辑子项"
              disabled={busy}
              onClick={() => {
                setEditingChildId(child.id);
                setChildEditDraft(child.title);
                setError("");
              }}
            >
              <Pencil size={12} />
            </button>
            <button
              type="button"
              aria-label="删除子项"
              disabled={busy}
              onClick={() => onDelete(child)}
            >
              <Trash2 size={12} />
            </button>
          </div>
        </li>
      </div>
    );
  };

  return (
    <div className="todo-detail">
      <div className="todo-detail-head">
        <div className="todo-detail-title-wrap">
          <div>
            <span className="eyebrow">TASK DETAIL</span>
            <h2>
              {item.archived
                ? "已归档待办"
                : item.done
                  ? "已完成待办"
                  : "待办详情"}
            </h2>
          </div>
          {parent && (
            <button
              type="button"
              className="todo-parent-link"
              onClick={() => onOpenParent(parent)}
              data-tip={`打开父待办：${parent.title}`}
            >
              属于
              <b>{parent.title}</b>
              <ChevronRight size={12} aria-hidden="true" />
            </button>
          )}
        </div>
        <div className="todo-detail-nav">
          <button
            type="button"
            className="icon-button"
            aria-label="上一个待办"
            data-tip="上一个待办"
            disabled={busy || !canNavigatePrev}
            onClick={() => {
              if (busy) return;
              onNavigate(-1);
            }}
          >
            <ChevronLeft size={14} />
          </button>
          <button
            type="button"
            className="icon-button"
            aria-label="下一个待办"
            data-tip="下一个待办"
            disabled={busy || !canNavigateNext}
            onClick={() => {
              if (busy) return;
              onNavigate(1);
            }}
          >
            <ChevronRight size={14} />
          </button>
          <button
            type="button"
            className="icon-button"
            aria-label="关闭详情"
            disabled={busy}
            onClick={onClose}
          >
            <X size={15} />
          </button>
        </div>
      </div>

      {error && (
        <div className="error-banner" role="alert">
          <span>{error}</span>
          <button type="button" onClick={() => setError("")}>
            知道了
          </button>
        </div>
      )}

      <div className="settings-tabs todo-detail-tabs" role="tablist" aria-label="详情分组">
        <button
          type="button"
          role="tab"
          aria-selected={tab === "detail"}
          className={tab === "detail" ? "selected" : ""}
          onClick={() => setTab("detail")}
        >
          详情
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={tab === "subs"}
          className={tab === "subs" ? "selected" : ""}
          onClick={() => setTab("subs")}
        >
          子项
          <span className="todo-tab-count">{stats.total}</span>
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={tab === "progress"}
          className={tab === "progress" ? "selected" : ""}
          onClick={() => setTab("progress")}
        >
          进展
          <span className="todo-tab-count">{item.progress.length}</span>
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={tab === "meetings"}
          className={tab === "meetings" ? "selected" : ""}
          onClick={() => setTab("meetings")}
        >
          关联会议
          <span className="todo-tab-count">{linkedMeetings.length}</span>
        </button>
      </div>

      {tab === "detail" && (
        <>
        <label className="todo-field">
          <span>标题</span>
          <input
            value={draft.title}
            aria-label="待办标题"
            onChange={(e) => setDraft({ ...draft, title: e.target.value })}
          />
        </label>

        <div className="todo-field-row todo-field-row-full">
          <label className="todo-field">
            <span>父项</span>
            {parentEditable ? (
              <TodoParentPicker
                ariaLabel="父项"
                value={draft.parent_id}
                nodes={parentTree}
                fallbackTitle={selectedParentTitle}
                searchPlaceholder="搜索父项标题"
                topDisabledReason={topDisabledReason}
                onChange={(next: string) =>
                  setDraft({ ...draft, parent_id: next })
                }
              />
            ) : (
              <input
                aria-label="父项"
                value={parentLabel}
                disabled
                readOnly
              />
            )}
            <small className="todo-field-hint">
              {parentEditable
                ? `可选未完成且移动后不超过 ${TODO_MAX_DEPTH} 层的待办；重复任务需先取消重复。`
                : "已完成或已归档的待办不能修改父项；恢复为未完成后可重新选择。"}
            </small>
          </label>
        </div>

        <div className="todo-field-row">
          <label className="todo-field todo-due-field">
            <span>截止日期与时间</span>
            <div className="todo-dt-field">
              <DateTimeFields
                date={draft.due_date}
                time={draft.due_time}
                disabledTime={!draft.due_date}
                onChange={(date, time) => {
                  const due = normalizeDueDraft(date, time);
                  setDraft((d) => ({
                    ...d,
                    due_date: due.date,
                    due_time: due.time,
                  }));
                }}
              />
              <span className="todo-due-actions">
                <button
                  type="button"
                  aria-label="填充今日"
                  data-tip="填充今日"
                  onClick={() => setDraft((d) => ({ ...d, due_date: todayKeyOf(new Date()), due_time: d.due_time || "23:59" }))}
                >
                  <CalendarCheck size={14} />
                </button>
                <button
                  type="button"
                  aria-label="清空截止日期"
                  data-tip="清空截止日期"
                  onClick={() => setDraft((d) => ({ ...d, due_date: "", due_time: "" }))}
                >
                  <CalendarX2 size={14} />
                </button>
              </span>
            </div>
          </label>
        </div>

        <div className="todo-field-row">
          <label className="todo-field">
            <span>重复</span>
            <DropdownSelect
              ariaLabel="重复规则"
              value={draft.repeat_rule}
              options={[
                { value: "", label: "不重复" },
                { value: "daily", label: "每天" },
                { value: "weekly", label: "每周" },
                { value: "monthly", label: "每月" },
              ]}
              onChange={(next: string) => setDraft({ ...draft, repeat_rule: next })}
            />
          </label>
          <label className="todo-field">
            <span>优先级</span>
            <PriorityPicker
              value={draft.priority}
              onChange={(priority) => setDraft({ ...draft, priority })}
            />
          </label>
        </div>

        <div className="todo-field-row">
          <label className="todo-field">
            <span>时长（分钟）</span>
            <input
              aria-label="时长"
              inputMode="numeric"
              placeholder="例如 90"
              value={draft.duration_minutes}
              onChange={(e) => setDraft({ ...draft, duration_minutes: e.target.value })}
            />
          </label>
          <label className="todo-field">
            <span>提前提醒（留空用全局）</span>
            <div className="todo-lead-field">
              <input
                aria-label="提前提醒"
                inputMode="numeric"
                placeholder="例如 30"
                value={draft.lead}
                onChange={(e) => setDraft({ ...draft, lead: e.target.value })}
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
                onChange={(next: string) => setDraft({ ...draft, lead_unit: next as LeadUnit })}
              />
            </div>
          </label>
        </div>

        <div className="todo-field-row todo-field-row-full">
          <label className="todo-field">
            <span>标签（逗号分隔，最多 {TODO_TAGS_MAX} 个）</span>
            <input
              aria-label="标签"
              placeholder="工作, 本周"
              value={draft.tags}
              onChange={(e) => setDraft({ ...draft, tags: e.target.value })}
            />
          </label>
        </div>

        <label className="todo-field">
          <span>备注</span>
          <textarea
            aria-label="备注"
            rows={3}
            maxLength={TODO_NOTES_MAX}
            placeholder="补充说明、链接、验收标准…"
            value={draft.notes}
            onChange={(e) => setDraft({ ...draft, notes: e.target.value })}
          />
        </label>

        {canSetManualComplete && (
          <div className="todo-manual-row">
            <div>
              <b>手动完成</b>
              <p id="todo-manual-complete-hint">
                开启后，子项全部完成时不会自动完成本项，需要手动勾选完成本项。
              </p>
            </div>
            <button
              type="button"
              className={"switch " + (draft.manual_complete ? "on" : "")}
              role="switch"
              aria-label="手动完成"
              aria-describedby="todo-manual-complete-hint"
              aria-checked={draft.manual_complete}
              onClick={() =>
                setDraft({ ...draft, manual_complete: !draft.manual_complete })
              }
            >
              <i />
            </button>
          </div>
        )}

        <div className="todo-detail-actions">
          <button
            type="button"
            className="primary-button"
            disabled={busy}
            onClick={() => void save()}
          >
            保存修改
          </button>
          <button
            type="button"
            className="secondary-button"
            disabled={busy}
            onClick={() =>
              void run(() => service.setTodoDone(item.id, !item.done))
            }
          >
            <Check size={14} />
            {item.done ? "标记为未完成" : "标记为完成"}
          </button>
          <button
            type="button"
            className="danger-button"
            disabled={busy}
            onClick={() => onDelete(item)}
          >
            <Trash2 size={14} />
            删除
          </button>
        </div>
      <div className="todo-detail-meta">
        <span>建于 {formatTodoTime(item.created_at) || "—"}</span>
        {item.done_at && <span>完成于 {formatTodoTime(item.done_at)}</span>}
      </div>
        </>
      )}


      {tab === "subs" ? (
        <section className="todo-subsection">
          {/* The tab already names the section, so this row carries only the
              status line instead of repeating "子项" as a bold heading. */}
          <div className="todo-tab-meta">
            {stats.total > 0
              ? `${stats.done}/${stats.total} 完成 · ${Math.round((stats.done / stats.total) * 100)}%`
              : itemDepth >= TODO_MAX_DEPTH
                ? `已达最大层级（${TODO_MAX_DEPTH} 层），不能再添加子项`
                : item.done || item.archived
                  ? "已完成或已归档，不能再添加子项"
                  : "拆成可勾选的小步"}
          </div>
          {stats.total > 0 && (
            <div className="todo-subbar" aria-hidden="true">
              <i style={{ width: `${(stats.done / stats.total) * 100}%` }} />
            </div>
          )}
          {hiddenChildCount > 0 && (
            <p className="todo-hint todo-sub-archived-hint">
              {childrenLoading
                ? `正在加载 ${hiddenChildCount} 个已完成或已归档子项…`
                : `另有 ${hiddenChildCount} 个已完成或已归档子项在「已完成」/「归档」中管理，不在这里加载。`}
            </p>
          )}
          {/* The add form sits above the list: new sub-items are inserted at
              the top of their sibling group, so the new row lands right under
              the input instead of at the bottom of a long list. */}
          {subTargetTitle && (
            <div className="todo-sub-target">
              <span>
                添加到「{subTargetTitle}」
                <small>（第 {subTargetNode?.depth ?? itemDepth} 层）</small>
              </span>
              <button
                type="button"
                className="text-button"
                aria-label="取消指定父项"
                disabled={busy}
                onClick={() => setSubTargetId(null)}
              >
                取消
              </button>
            </div>
          )}
          <form
            className="todo-compose"
            onSubmit={(e) => {
              e.preventDefault();
              addSub();
            }}
          >
            <input
              ref={subInputRef}
              aria-label="新增子项"
              placeholder={
                subParentFinished
                  ? TODO_FINISHED_SUB_ERROR
                  : subTargetFull
                    ? TODO_TOO_MANY_CHILDREN_ERROR
                    : subParentCanAdd
                      ? subTargetTitle
                        ? `添加到「${subTargetTitle}」，回车添加`
                        : "新增子项，回车添加"
                      : `已达最大层级（${TODO_MAX_DEPTH} 层）`
              }
              disabled={!subTargetAcceptsChildren}
              value={subDraft}
              onChange={(e) => setSubDraft(e.target.value)}
            />
            <button
              type="submit"
              className="secondary-button"
              disabled={
                busy || !subDraft.trim() || !subTargetAcceptsChildren
              }
            >
              <Plus size={13} />
              {subTargetTitle ? "下级子项" : "子项"}
            </button>
          </form>
          <ul className="todo-list" ref={listRef}>
            {orderedNodes(rootChildren, item.id).map((childNode) =>
              renderChildBranch(childNode, item.id, rootChildren.length),
            )}
          </ul>
        </section>
      ) : tab === "progress" ? (
        <section className="todo-subsection">
          {/* Same as the sub-items tab: the tab is the heading, so only the
              status line is left here. */}
          <div className="todo-tab-meta">
            {item.progress.length > 0
              ? `${item.progress.length} 条记录`
              : "每次 push 完写下一条，回顾时能看到过程"}
          </div>
          {item.progress.length > 0 && (
            <ul className="todo-progress-list">
              {/* Newest first: the log is read from the latest push backwards. */}
              {item.progress
                .map((entry, index) => ({ entry, index }))
                .reverse()
                .map(({ entry, index }) => (
                <li key={`${entry.at}-${index}`}>
                  <div>
                    {editingProgressIndex === index ? (
                      <input
                        autoFocus
                        aria-label="修改进展"
                        maxLength={TODO_PROGRESS_MAX}
                        value={progressEditDraft}
                        onChange={(e) => setProgressEditDraft(e.target.value)}
                        onKeyDown={(e) => {
                          if (e.key === "Enter") {
                            e.preventDefault();
                            saveProgressEdit(index);
                          } else if (e.key === "Escape") {
                            e.preventDefault();
                            e.stopPropagation();
                            setEditingProgress(null);
                          }
                        }}
                      />
                    ) : (
                      <b
                        role="button"
                        tabIndex={0}
                        data-tip="点击修改进展"
                        onClick={() => startProgressEdit(entry)}
                        onKeyDown={(e) => {
                          if (e.key === "Enter" || e.key === " ") {
                            e.preventDefault();
                            startProgressEdit(entry);
                          }
                        }}
                      >
                        {entry.text}
                      </b>
                    )}
                    <small>
                      {formatTodoTime(entry.at)}
                      {editingProgressIndex !== index && " · 点击修改"}
                    </small>
                  </div>
                  {editingProgressIndex === index ? (
                    <button
                      type="button"
                      className="todo-progress-save"
                      aria-label="保存进展修改"
                      disabled={busy}
                      onClick={() => saveProgressEdit(index)}
                    >
                      <Check size={13} />
                    </button>
                  ) : (
                    <button
                      type="button"
                      aria-label="删除这条进展"
                      disabled={busy}
                      onClick={() => deleteProgress(index)}
                    >
                      <Trash2 size={12} />
                    </button>
                  )}
                </li>
              ))}
            </ul>
          )}
          <form
            className="todo-compose"
            onSubmit={(e) => {
              e.preventDefault();
              addProgress();
            }}
          >
            <input
              aria-label="新增进展"
              placeholder="记录进展，回车添加"
              value={progressDraft}
              onChange={(e) => setProgressDraft(e.target.value)}
            />
            <button
              type="submit"
              className="secondary-button"
              disabled={busy || !progressDraft.trim()}
            >
              <Plus size={13} />
              记录
            </button>
          </form>
        </section>
      ) : null}

      {tab === "meetings" && (
        <section className="todo-subsection meeting-links-section">
          <div className="meeting-links-toolbar">
            <div className="todo-tab-meta">
              {linkedMeetings.length > 0
                ? `${linkedMeetings.length} 个关联日程`
                : "只显示已关联的会议"}
            </div>
            <button
              type="button"
              className="secondary-button meeting-link-add"
              disabled={busy || meetings.length === 0}
              onClick={openMeetingPicker}
            >
              <Plus size={13} aria-hidden="true" />
              添加关联
            </button>
          </div>
          {meetings.length === 0 ? (
            <p className="meeting-link-empty">
              还没有会议，请先到「会议」页签创建后再来关联。
            </p>
          ) : linkedMeetings.length === 0 ? (
            <div className="meeting-link-empty-card">
              <p className="meeting-link-empty">
                还没有关联会议，点击「添加关联」搜索并选择可关联的会议。
              </p>
            </div>
          ) : (
            <ul className="meeting-linked-list" aria-label="已关联会议">
              {linkedMeetings.map(({ meeting, occurrenceDate }) => {
                const kind = meetingKind(meeting);
                const content = meetingOccurrenceData(meeting, occurrenceDate);
                const label = meetingOccurrenceLabel(meeting, occurrenceDate);
                const orphan =
                  meeting.repeat !== "none" &&
                  !isMeetingOccurrenceDate(meeting, occurrenceDate);
                return (
                  <li
                    key={meetingSelectionKey(meeting.id, occurrenceDate)}
                    className={`meeting-linked-item meeting-kind-${kind}`}
                  >
                    <button
                      type="button"
                      className="meeting-linked-main meeting-linked-jump"
                      disabled={busy}
                      data-tip={`打开会议：${label}`}
                      aria-label={`打开会议：${label}`}
                      onClick={() => onOpenMeeting(meeting, occurrenceDate)}
                    >
                      <span className="meeting-link-row-title">
                        {meeting.title}
                        <ChevronRight
                          size={13}
                          className="meeting-link-jump-icon"
                          aria-hidden="true"
                        />
                      </span>
                      <span className="meeting-link-row-meta">
                        <span className="meeting-kind-badge">
                          <i className="meeting-kind-dot" aria-hidden="true" />
                          {meetingKindLabel(kind)}
                        </span>
                        {orphan && (
                          <span className="meeting-link-meta-tag meeting-orphan-tag">
                            不在当前周期
                          </span>
                        )}
                        <span className="meeting-link-meta-text">
                          {occurrenceDate} · {meetingTimeRange(meeting)}
                        </span>
                        {content.location && (
                          <span className="meeting-link-meta-text">
                            {content.location}
                          </span>
                        )}
                      </span>
                    </button>
                    <button
                      type="button"
                      className="text-button meeting-unlink-button"
                      disabled={busy || linkResolutionPending}
                      aria-label={`取消关联会议：${label}`}
                      onClick={() =>
                        toggleMeetingLink({ meeting, occurrenceDate }, false)
                      }
                    >
                      <X size={12} aria-hidden="true" />
                      取消关联
                    </button>
                  </li>
                );
              })}
            </ul>
          )}
          <p className="meeting-field-hint">
            这里只显示已关联的会议日程；点击会议可打开对应日期的编辑，取消关联会立即保存，会议弹窗里也会同步更新。周期会议只关联所选日期的那一次；已不在当前周期的关联会标记为「不在当前周期」，仍可在这里取消关联。
          </p>
        </section>
      )}

      {meetingPickerOpen && (
        <MeetingPickerFocus
          panelRef={meetingPickerPanelRef}
          initialFocusRef={meetingPickerSearchRef}
        />
      )}
      {meetingPickerOpen &&
        createPortal(
          <div
            className="meeting-link-overlay"
            role="dialog"
            aria-modal="true"
            aria-label="添加关联会议"
            onClick={(event) => {
              if (event.target === event.currentTarget) closeMeetingPicker();
            }}
          >
            <div className="meeting-link-dialog" ref={meetingPickerPanelRef}>
              <div className="meeting-link-dialog-head">
                <div>
                  <span className="eyebrow">LINK MEETINGS</span>
                  <h2>添加关联会议</h2>
                </div>
                <button
                  type="button"
                  className="icon-button"
                  aria-label="关闭添加关联会议"
                  disabled={busy}
                  onClick={closeMeetingPicker}
                >
                  <X size={15} />
                </button>
              </div>

              {meetingPickerError && (
                <div className="error-banner" role="alert">
                  <span>{meetingPickerError}</span>
                  <button
                    type="button"
                    onClick={() => setMeetingPickerError("")}
                  >
                    知道了
                  </button>
                </div>
              )}

              {meetings.length === 0 ? (
                <p className="meeting-link-empty">
                  还没有会议，请先到「会议」页签创建后再来关联。
                </p>
              ) : linkableMeetings.length === 0 ? (
                <p className="meeting-link-empty">
                  所有会议日程都已关联到这条待办。
                </p>
              ) : (
                <>
                  <input
                    ref={meetingPickerSearchRef}
                    type="search"
                    className="meeting-link-search"
                    aria-label="搜索会议"
                    placeholder="搜索会议主题、地点或日期"
                    value={meetingQuery}
                    onChange={(event) => setMeetingQuery(event.target.value)}
                  />
                  <div className="meeting-link-picker-meta">
                    可关联 {linkableMeetings.length} 个日程
                    {meetingNeedle
                      ? ` · 匹配 ${filteredMeetings.length} 个`
                      : ""}
                    {meetingSelected.length > 0
                      ? ` · 已选 ${meetingSelected.length} 个`
                      : ""}
                    {linkResolutionPending
                      ? " · 正在检查失效关联…"
                      : ""}
                    {" · 勾选后点击「关联所选」保存"}
                  </div>
                  {filteredMeetings.length === 0 ? (
                    <p className="meeting-link-empty">
                      没有匹配的会议日程。
                    </p>
                  ) : (
                    <div
                      className="meeting-link-list"
                      role="group"
                      aria-label="选择关联会议"
                    >
                      {filteredMeetings.map((option) => {
                        const { meeting, date, data } = option;
                        const kind = meetingKind(meeting);
                        const linkState = todoLinkState(data.todo_ids);
                        const atLimit = linkState
                          ? linkState.atLimit
                          : data.todo_ids.length >= MEETING_TODO_LINKS_MAX;
                        const staleCount = linkState?.stale.length ?? 0;
                        const key = meetingSelectionKey(meeting.id, date);
                        const selected = meetingSelected.includes(key);
                        const label = meetingOccurrenceLabel(meeting, date);
                        return (
                          <label
                            key={key}
                            className={
                              "meeting-link-row meeting-link-meeting meeting-kind-" +
                              kind +
                              (selected ? " selected" : "") +
                              (atLimit ? " disabled" : "")
                            }
                          >
                            <input
                              type="checkbox"
                              checked={selected}
                              disabled={
                                busy || atLimit || linkResolutionPending
                              }
                              aria-label={`${selected ? "取消选择会议" : "选择会议"}：${label}`}
                              onChange={(event) =>
                                toggleMeetingSelection(
                                  key,
                                  event.target.checked,
                                )
                              }
                            />
                            <span className="meeting-link-row-main">
                              <span className="meeting-link-row-title">
                                {meeting.title}
                              </span>
                              <span className="meeting-link-row-meta">
                                <span className="meeting-kind-badge">
                                  <i
                                    className="meeting-kind-dot"
                                    aria-hidden="true"
                                  />
                                  {meetingKindLabel(kind)}
                                </span>
                                <span className="meeting-link-meta-text">
                                  {date} · {meetingTimeRange(meeting)}
                                </span>
                                {data.location && (
                                  <span className="meeting-link-meta-text">
                                    {data.location}
                                  </span>
                                )}
                              </span>
                              {atLimit && (
                                <span className="meeting-link-row-note">
                                  已达 {MEETING_TODO_LINKS_MAX} 条待办关联上限
                                </span>
                              )}
                              {staleCount > 0 && (
                                <span className="meeting-link-row-note">
                                  含 {staleCount} 条已删除待办，不计入上限
                                  <button
                                    type="button"
                                    className="text-button meeting-link-clean"
                                    disabled={busy}
                                    onClick={(event) => {
                                      event.preventDefault();
                                      event.stopPropagation();
                                      cleanStaleMeetingLinks(meeting, date);
                                    }}
                                  >
                                    清理失效关联
                                  </button>
                                </span>
                              )}
                            </span>
                          </label>
                        );
                      })}
                    </div>
                  )}
                </>
              )}

              <div className="meeting-link-dialog-actions">
                <button
                  type="button"
                  className="secondary-button"
                  disabled={busy}
                  onClick={closeMeetingPicker}
                >
                  取消
                </button>
                <button
                  type="button"
                  className="primary-button"
                  disabled={
                    busy ||
                    linkResolutionPending ||
                    meetingSelected.length === 0
                  }
                  onClick={() => void confirmMeetingLinks()}
                >
                  <Check size={14} aria-hidden="true" />
                  {busy
                    ? "关联中…"
                    : meetingSelected.length > 0
                      ? `关联所选 (${meetingSelected.length})`
                      : "关联所选"}
                </button>
              </div>
            </div>
          </div>,
          document.body,
        )}
    </div>
  );
}