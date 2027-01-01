import {
  useEffect,
  useId,
  useImperativeHandle,
  useMemo,
  useState,
  type Ref,
} from "react";
import { ChevronLeft, ChevronRight, X } from "lucide-react";
import {
  DETAIL_UNSAVED_CONFIRM,
  resolveDetailEscape,
  resolveDetailKeyAction,
  resolveDetailLeave,
} from "./escapeLayer";
import * as service from "./service";
import type { MeetingItem, TodoChildStat, TodoItem, TodoPatch } from "./types";
import {
  buildTodoPatch,
  compareTodoBySavedOrder,
  draftTouchesRecurrenceRule,
  leadDraftFor,
  normalizeBasis,
  normalizeCatchUp,
  normalizeMonthMode,
  normalizeWeekdays,
  validateLeadDraft,
  reparentTodoError,
  todoParentTopBlockedReason,
  todoParentTree,
  todoSubtree,
  validateDueDate,
  validateDueTime,
  validateTags,
  validateTodoDuration,
  validateTodoNotes,
  validateTodoRecurrenceOptions,
  validateTodoRepeat,
  validateTodoTitle,
  type TodoDetailDraft,
  type TodoNode,
  type TodoParentCounts,
} from "./todos";
import { TodoDetailFieldsTab } from "./TodoDetailFieldsTab";
import { TaskSessionPanel } from "./TaskSessionPanel";
import type { TaskSessionsController } from "./useTaskSessions";
import { TodoDetailSubsTab } from "./TodoDetailSubsTab";
import { TodoDetailProgressTab } from "./TodoDetailProgressTab";
import { TodoDetailMeetingsTab } from "./TodoDetailMeetingsTab";
import { MeetingPickerFocus, TodoMeetingPicker } from "./TodoMeetingPicker";
import { useTodoDetailSubs } from "./useTodoDetailSubs";
import { useTodoChildReorder } from "./useTodoChildReorder";
import { useTodoProgressEditor } from "./useTodoProgressEditor";
import { useTodoMeetingLinks } from "./useTodoMeetingLinks";
import { Tabs, tabId, tabPanelId, type TabEntry } from "./components/Tabs";

export {
  resolveProgressEditIndex,
  type ProgressEditTarget,
} from "./todoProgressEdit";

/** Guarded actions the enclosing detail overlay may call. */
export interface TodoDetailHandle {
  /** Close the panel through the unsaved-draft guard. */
  requestClose: () => void;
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
  taskSessions,
  ref,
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
  /** Lets the overlay shell route backdrop close through the leave guard. */
  ref?: Ref<TodoDetailHandle>;
  /** Optional task timing controller; omitted in standalone detail tests. */
  taskSessions?: TaskSessionsController;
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
      repeat_interval: item.repeat_interval?.toString() ?? "1",
      repeat_weekdays: normalizeWeekdays(item.repeat_weekdays),
      repeat_month_mode: normalizeMonthMode(
        item.repeat_month_mode,
        item.repeat_rule,
      ),
      repeat_month_nth: item.repeat_month_nth?.toString() ?? "",
      repeat_month_weekday: item.repeat_month_weekday?.toString() ?? "",
      repeat_basis: normalizeBasis(item.repeat_basis),
      repeat_catch_up: normalizeCatchUp(item.repeat_catch_up),
      repeat_until: item.repeat_until ?? "",
      repeat_count: item.repeat_count?.toString() ?? "",
      repeat_paused: item.repeat_paused === true,
      recurrence_scope: "future",
      duration_minutes: item.duration_minutes?.toString() ?? "",
      lead: leadDraft.lead,
      lead_unit: leadDraft.lead_unit,
      priority: item.priority,
      tags: item.tags.join(", "),
      manual_complete: item.manual_complete === true,
    };
  });
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  // The panel used to be one long column: fields, actions, sub-items, progress.
  // Splitting it into tabs keeps the editable fields reachable without scrolling
  // past two lists, which is the shape the rest of the app uses for dense pages.
  const [tab, setTab] = useState<"detail" | "subs" | "progress" | "meetings">(
    initialTab,
  );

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

  // A patch carries only what actually changed: sending every field would also
  // rewrite down_at / created_at semantics on the Rust side for no reason.
  const patch = useMemo<TodoPatch>(
    () => buildTodoPatch(item, draft),
    [draft, item],
  );
  const dirty = Object.keys(patch).length > 0;

  const requestLeave = (action: () => void) => {
    if (
      !resolveDetailLeave({ dirty, busy }, () =>
        window.confirm(DETAIL_UNSAVED_CONFIRM),
      )
    ) {
      return;
    }
    action();
  };
  const requestClose = () => requestLeave(onClose);
  const requestOpenChild = (child: TodoItem) =>
    requestLeave(() => onOpenChild(child));
  const requestOpenMeeting = (meeting: MeetingItem, occurrenceDate: string) =>
    requestLeave(() => onOpenMeeting(meeting, occurrenceDate));
  useImperativeHandle(ref, () => ({ requestClose }));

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

  const {
    progressDraft,
    setProgressDraft,
    editingProgress,
    editingProgressIndex,
    progressEditDraft,
    setProgressEditDraft,
    setEditingProgress,
    addProgress,
    startProgressEdit,
    saveProgressEdit,
    deleteProgress,
  } = useTodoProgressEditor({ item, run, setError });

  const {
    subDraft,
    setSubDraft,
    subTargetId,
    setSubTargetId,
    subTargetNode,
    subTargetTitle,
    subParentFinished,
    subParentCanAdd,
    subTargetFull,
    subTargetAcceptsChildren,
    subInputRef,
    editingChildId,
    setEditingChildId,
    childEditDraft,
    setChildEditDraft,
    startSubTarget,
    startChildEdit,
    addSub,
    saveChildEdit,
  } = useTodoDetailSubs({
    item,
    subtree,
    stats,
    itemDepth,
    run,
    setError,
  });

  const {
    listRef,
    orderedNodes,
    dropTargetId,
    onDragHandlePointerDown,
    dragDisabledFor,
  } = useTodoChildReorder({
    items,
    itemId: item.id,
    childrenByParent,
    parentById,
    childrenComplete,
    busy,
    run,
    setError,
  });

  const {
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
  } = useTodoMeetingLinks({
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
  });

  const tabBaseId = useId();
  const tabs: TabEntry<"detail" | "subs" | "progress" | "meetings">[] = [
    { key: "detail", label: "详情" },
    {
      key: "subs",
      label: (
        <>
          子项<span className="todo-tab-count">{stats.total}</span>
        </>
      ),
    },
    {
      key: "progress",
      label: (
        <>
          进展
          <span className="todo-tab-count">{item.progress.length}</span>
        </>
      ),
    },
    {
      key: "meetings",
      label: (
        <>
          关联会议
          <span className="todo-tab-count">{linkedMeetings.length}</span>
        </>
      ),
    },
  ];

  const parentEditable = !item.done && !item.archived;
  const parentTree = useMemo(
    () =>
      todoParentTree(items, item.id, draft.repeat_rule || null, parentCounts),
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
        !!el?.closest("dialog, [data-modal-layer]") ||
        !!document.querySelector("dialog[open], [data-modal-layer]");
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
        requestClose();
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
          busy,
        });
        if (action === "ignore") return;
        if (action === "navigate-prev" && canNavigatePrev) {
          e.preventDefault();
          requestLeave(() => onNavigate(-1));
        } else if (action === "navigate-next" && canNavigateNext) {
          e.preventDefault();
          requestLeave(() => onNavigate(1));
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
    const recurrenceError = validateTodoRecurrenceOptions(
      draft,
      draft.due_date,
    );
    if (recurrenceError) return recurrenceError;
    if (draftTouchesRecurrenceRule(item, draft)) {
      return "仅本次编辑不能修改重复规则，请选择本次及以后";
    }
    const durationError = validateTodoDuration(draft.duration_minutes);
    if (durationError) return durationError;
    const leadError = validateLeadDraft(draft.lead, draft.lead_unit);
    if (leadError) return leadError;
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

  const toggleDone = () => {
    void run(() => service.setTodoDone(item.id, !item.done));
  };

  const toggleChildDone = (child: TodoItem) => {
    void run(() => service.setTodoDone(child.id, !child.done));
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
              onClick={() => requestLeave(() => onOpenParent(parent))}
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
            onClick={() => requestLeave(() => onNavigate(-1))}
          >
            <ChevronLeft size={14} />
          </button>
          <button
            type="button"
            className="icon-button"
            aria-label="下一个待办"
            data-tip="下一个待办"
            disabled={busy || !canNavigateNext}
            onClick={() => requestLeave(() => onNavigate(1))}
          >
            <ChevronRight size={14} />
          </button>
          <button
            type="button"
            className="icon-button"
            aria-label="关闭详情"
            disabled={busy}
            onClick={requestClose}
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

      <Tabs
        idBase={tabBaseId}
        className="settings-tabs todo-detail-tabs"
        ariaLabel="详情分组"
        items={tabs}
        value={tab}
        onChange={setTab}
      />

      <div
        id={tabPanelId(tabBaseId, tab)}
        role="tabpanel"
        aria-labelledby={tabId(tabBaseId, tab)}
      >
        {tab === "detail" && (
          <>
            <TodoDetailFieldsTab
              item={item}
              draft={draft}
              setDraft={setDraft}
              busy={busy}
              parentEditable={parentEditable}
              parentTree={parentTree}
              selectedParentTitle={selectedParentTitle}
              topDisabledReason={topDisabledReason}
              parentLabel={parentLabel}
              canSetManualComplete={canSetManualComplete}
              onSave={save}
              onToggleDone={toggleDone}
              onDelete={onDelete}
            />
            <TaskSessionPanel
              todoId={item.id}
              estimateMinutes={item.duration_minutes}
              controller={taskSessions}
            />
          </>
        )}

        {tab === "subs" ? (
          <TodoDetailSubsTab
            item={item}
            itemDepth={itemDepth}
            stats={stats}
            rootChildren={rootChildren}
            orderedNodes={orderedNodes}
            listRef={listRef}
            hiddenChildCount={hiddenChildCount}
            childrenLoading={childrenLoading}
            busy={busy}
            childrenComplete={childrenComplete}
            subDraft={subDraft}
            setSubDraft={setSubDraft}
            subTargetId={subTargetId}
            subTargetNode={subTargetNode}
            subTargetTitle={subTargetTitle}
            subParentFinished={subParentFinished}
            subParentCanAdd={subParentCanAdd}
            subTargetFull={subTargetFull}
            subTargetAcceptsChildren={subTargetAcceptsChildren}
            subInputRef={subInputRef}
            onAddSub={addSub}
            onCancelSubTarget={setSubTargetId}
            editingChildId={editingChildId}
            childEditDraft={childEditDraft}
            setChildEditDraft={setChildEditDraft}
            onStartChildEdit={startChildEdit}
            onSaveChildEdit={saveChildEdit}
            onCancelChildEdit={setEditingChildId}
            onOpenChild={requestOpenChild}
            onDelete={onDelete}
            dropTargetId={dropTargetId}
            onDragHandlePointerDown={onDragHandlePointerDown}
            dragDisabledFor={dragDisabledFor}
            onSelectSubTarget={startSubTarget}
            onToggleChild={toggleChildDone}
          />
        ) : tab === "progress" ? (
          <TodoDetailProgressTab
            item={item}
            progressDraft={progressDraft}
            setProgressDraft={setProgressDraft}
            editingProgress={editingProgress}
            editingProgressIndex={editingProgressIndex}
            progressEditDraft={progressEditDraft}
            setProgressEditDraft={setProgressEditDraft}
            busy={busy}
            onAdd={addProgress}
            onStartEdit={startProgressEdit}
            onSaveEdit={saveProgressEdit}
            onDelete={deleteProgress}
            onCancelEdit={setEditingProgress}
          />
        ) : null}

        {tab === "meetings" && (
          <TodoDetailMeetingsTab
            item={item}
            meetings={meetings}
            busy={busy}
            linkedMeetings={linkedMeetings}
            linkResolutionPending={linkResolutionPending}
            todoLinkState={todoLinkState}
            onOpenMeeting={requestOpenMeeting}
            onToggleMeetingLink={toggleMeetingLink}
            onOpenPicker={openMeetingPicker}
          />
        )}
      </div>

      {meetingPickerOpen && (
        <MeetingPickerFocus
          panelRef={meetingPickerPanelRef}
          initialFocusRef={meetingPickerSearchRef}
        />
      )}
      {meetingPickerOpen && (
        <TodoMeetingPicker
          open={meetingPickerOpen}
          item={item}
          meetings={meetings}
          busy={busy}
          query={meetingQuery}
          setQuery={setMeetingQuery}
          selected={meetingSelected}
          filteredMeetings={filteredMeetings}
          linkableMeetings={linkableMeetings}
          meetingNeedle={meetingNeedle}
          linkResolutionPending={linkResolutionPending}
          todoLinkState={todoLinkState}
          error={meetingPickerError}
          setError={setMeetingPickerError}
          searchRef={meetingPickerSearchRef}
          panelRef={meetingPickerPanelRef}
          onToggle={toggleMeetingSelection}
          onCleanStale={cleanStaleMeetingLinks}
          onConfirm={confirmMeetingLinks}
          onClose={closeMeetingPicker}
        />
      )}
    </div>
  );
}
