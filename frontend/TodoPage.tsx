import {
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
} from "react";
import { createPortal } from "react-dom";
import { ArrowUpToLine, LoaderCircle } from "lucide-react";
import * as service from "./service";
import type { ReminderOpenTarget, TodoItem } from "./types";
import TodoDetail, { type TodoDetailHandle } from "./TodoDetail";
import TodoWorkbench from "./TodoWorkbench";
import TodoCalendar from "./TodoCalendar";
import TodoQuadrants from "./TodoQuadrants";
import TodoMeetings from "./TodoMeetings";
import TodoArchive from "./TodoArchive";
import { TodoDetailOverlay } from "./TodoModal";
import { reorderMyDaySelection, toggleMyDayFocus } from "./myDay";
import { todoParentCounts } from "./todos";
import { useTodoData } from "./useTodoData";
import { useTodoDetailController } from "./useTodoDetailController";
import { useTodoMyDay } from "./useTodoMyDay";
import { useTodoFilters } from "./useTodoFilters";
import { useTodoCreateDialog } from "./useTodoCreateDialog";
import { useWeeklyReviewDialog } from "./useWeeklyReviewDialog";
import { useTodoListModel } from "./useTodoListModel";
import { useTodoChildView } from "./useTodoChildView";
import { useTodoListDrag } from "./useTodoListDrag";
import { useTodoRowActions } from "./useTodoRowActions";
import { useTodoShortcuts } from "./useTodoShortcuts";
import { useTaskSessions } from "./useTaskSessions";
import { TaskSessionRecoveryNotice } from "./TaskSessionRecoveryNotice";
import { TodoPageHeader } from "./TodoPageHeader";
import { TodoListPanel } from "./TodoListPanel";
import { TodoPageDialogs } from "./TodoPageDialogs";
import { tabId, tabPanelId } from "./components/Tabs";

export type TodoSmartView =
  "all" | "today" | "important" | "planned" | "completed";
export type TodoSortBy = "smart" | "date" | "priority" | "title";
export type TodoDetailTab = "detail" | "subs" | "progress" | "meetings";

export type TodoTab =
  "workbench" | "calendar" | "quadrants" | "list" | "archive" | "meetings";

// Global dialogs live at the TodoPage root instead of inside a tab branch so
// opening them never depends on which tab is active. Using one discriminated
// union also prevents two dialogs from being open (or stuck) at the same time.
export type TodoDialog =
  | { kind: "create" }
  | { kind: "review" }
  | { kind: "filter-editor" }
  | { kind: "clear-done" }
  | { kind: "clear-archived" }
  | { kind: "delete"; id: string };

/**
 * To-do area. Unlike every other page this one owns no collected data, so it
 * keeps its own fetch state and never goes through useDashboardData (which is
 * driven by input revisions). The backend returns a stable base order and the
 * optional sort dropdown reorders a copy in memory only — the file on disk is
 * never rewritten by a sort toggle.
 */
export default function TodoPage({
  onToast,
  openTarget = null,
  onOpenTargetConsumed,
}: {
  onToast?: (message: string) => void;
  openTarget?: ReminderOpenTarget | null;
  onOpenTargetConsumed?: () => void;
} = {}) {
  const composeRef = useRef<HTMLInputElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const filterNameRef = useRef<HTMLInputElement>(null);
  const detailRef = useRef<TodoDetailHandle>(null);
  const [tab, setTab] = useState<TodoTab>("workbench");
  const pageTabBaseId = useId();
  // Family rows fetched on demand for the open detail, bound to the detail id
  // they were resolved for so navigating to another detail never reads the
  // previous detail's snapshot.
  const [detailExtras, setDetailExtras] = useState<{
    forId: string;
    rows: TodoItem[];
  } | null>(null);
  const [query, setQuery] = useState("");
  const [dialog, setDialog] = useState<TodoDialog | null>(null);
  const [smartView, setSmartView] = useState<TodoSmartView>("all");
  const [sortBy, setSortBy] = useState<TodoSortBy>("smart");

  const {
    items,
    itemsLoaded,
    plannedItems,
    plannedLoaded,
    plannedLoadTick,
    completedItems,
    completedLoading,
    completedError,
    archivedItems,
    archiveLoading,
    archiveError,
    summary,
    meetings,
    loading,
    error,
    setError,
    storeWarnings,
    busy,
    setBusy,
    reload,
    loadCompleted,
    loadArchive,
    openArchive,
    refreshCurrent,
    run,
    archiveCompleted,
  } = useTodoData({
    tab,
    setTab,
    smartView,
    setDetailExtras,
    onToast,
  });
  // The active list plus the opened family omit finished rows of other
  // parents, so parent limits read all-state counts from the summary.
  const parentCounts = useMemo(() => todoParentCounts(summary), [summary]);
  const {
    detailId,
    setDetailId,
    detailBusy,
    setDetailBusy,
    detailTab,
    openDetail,
    openMeeting,
    clearOpenMeeting,
    openMeetingTarget,
    detailFamilyLoading,
    detail,
    detailItems,
    byId,
  } = useTodoDetailController({
    items,
    summary,
    completedItems,
    archivedItems,
    setError,
    setTab,
    detailExtras,
    setDetailExtras,
  });
  const { now, todayKey, myDayView, myDayItems, myDaySelectedIds, storeMyDay } =
    useTodoMyDay({ plannedItems, plannedLoaded, plannedLoadTick, reload });
  const taskSessions = useTaskSessions({ onError: onToast });
  const filters = useTodoFilters({ setDialog });
  const createDialog = useTodoCreateDialog({
    busy,
    setBusy,
    reload,
    todayKey,
    setDialog,
  });
  const reviewDialog = useWeeklyReviewDialog({
    open: dialog?.kind === "review",
    items,
    sessions: taskSessions.sessions,
  });
  const listModel = useTodoListModel({
    items,
    completedItems,
    completedLoading,
    completedError,
    archivedItems,
    summary,
    query,
    smartView,
    filterView: filters.filterView,
    savedFilters: filters.savedFilters,
    myDaySelectedIds,
    now,
    todayKey,
    sortBy,
    detail,
  });
  const { completedView, ordered, detailNav, completedCount, archivedCount } =
    listModel;
  const childView = useTodoChildView({ busy });
  const rows = useTodoRowActions({
    items,
    itemsLoaded,
    completedItems,
    archivedItems,
    summary,
    byId,
    dialog,
    setDialog,
    run,
    detailId,
    setDetailId,
    myDaySelectedIds,
    todayKey,
    onToast,
    setError,
    busy,
    openDetail,
  });
  const { pendingDelete, deleteItem, toggle } = rows;
  // 加入今天/移出今天 write planned_date on the todo itself. Rows can come
  // from the active list (due rows, leftovers) or from today's plan (completed
  // rows are no longer in the active list), so look in both.
  const planTodo = (id: string, planned: boolean) => {
    const item =
      byId.get(id) ??
      myDayItems.selected.find((entry) => entry.id === id) ??
      myDayItems.leftovers.find((entry) => entry.id === id);
    if (!item) return;
    void run(() =>
      service.updateTodo(id, { planned_date: planned ? todayKey : null }),
    ).then((ok) => {
      if (!ok) return;
      onToast?.(
        planned
          ? `已加入我的今天，可在「日历」查看：${item.title}`
          : `已移出我的今天：${item.title}`,
      );
    });
  };
  const drag = useTodoListDrag({
    items,
    summary,
    sortBy,
    parentCounts,
    busy,
    completedView,
    editingId: rows.editingId,
    run,
    onToast,
    onExpandParent: childView.expandParent,
  });
  const { todoDragUi, rootDropRef } = drag;
  useTodoShortcuts({
    detail,
    dialog,
    ordered,
    detailId,
    openDetail,
    openCreate: createDialog.openCreate,
    selectFilterView: filters.selectFilterView,
    setTab,
    setSmartView,
    setQuery,
    searchRef,
    setDialog,
  });

  // A reminder 打开/tap target opens the linked todo detail or meeting
  // occurrence once the todo/meeting data has loaded. Finished todos are
  // resolved through getTodoSubtrees, matching the detail panel's own load path.
  const handledOpenTargetRef = useRef<ReminderOpenTarget | null>(null);
  useEffect(() => {
    if (!openTarget) {
      handledOpenTargetRef.current = null;
      return;
    }
    if (loading || handledOpenTargetRef.current === openTarget) return;
    let cancelled = false;
    const finish = () => {
      handledOpenTargetRef.current = openTarget;
      onOpenTargetConsumed?.();
    };
    const todoId = openTarget.todoId;
    if (todoId) {
      const local =
        byId.get(todoId) ?? items.find((item) => item.id === todoId);
      if (local) {
        openDetail(local.id, "detail", local);
        finish();
        return;
      }
      void service
        .getTodoSubtrees([todoId])
        .then((rows) => {
          if (cancelled) return;
          const row = rows.find((item) => item.id === todoId);
          if (row) openDetail(row.id, "detail", row);
          else onToast?.("未找到提醒关联的待办");
          finish();
        })
        .catch((error) => {
          if (cancelled) return;
          setError(String(error));
          finish();
        });
      return () => {
        cancelled = true;
      };
    }
    const meetingId = openTarget.meetingId;
    if (meetingId) {
      const meeting = meetings.find((item) => item.id === meetingId);
      if (meeting) openMeeting(meeting, openTarget.meetingDate || todayKey);
      else onToast?.("未找到提醒关联的会议");
      finish();
      return;
    }
    finish();
    // Only a new target or the initial data load should trigger navigation;
    // todo/meeting list refreshes must not re-open a consumed reminder.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [openTarget, loading]);

  const handleReorder = useCallback(
    (id: string, targetIndex: number) =>
      storeMyDay(reorderMyDaySelection(myDayView.state, targetIndex, id)),
    [myDayView.state, storeMyDay],
  );
  const draggingTodo = todoDragUi
    ? (byId.get(todoDragUi.draggedId) ?? null)
    : null;
  return (
    <>
      <TodoPageHeader
        tabBaseId={pageTabBaseId}
        tab={tab}
        onSelectTab={setTab}
        openArchive={openArchive}
        storeWarnings={storeWarnings}
        error={error}
        onDismissError={() => setError("")}
      />

      <TaskSessionRecoveryNotice
        controller={taskSessions}
        todoTitle={
          taskSessions.activeSession
            ? byId.get(taskSessions.activeSession.todoId)?.title
            : undefined
        }
      />

      <div
        id={tabPanelId(pageTabBaseId, tab)}
        role="tabpanel"
        aria-labelledby={tabId(pageTabBaseId, tab)}
      >
        {loading ? (
          <div className="loading-state">
            <LoaderCircle size={20} className="spinning" />
            <p>正在读取待办与会议…</p>
          </div>
        ) : tab === "workbench" ? (
          <TodoWorkbench
            items={items}
            doneToday={summary?.done_today}
            childStats={summary?.children}
            // Completed planned rows are not in the active list, so hand the row
            // over as the detail seed instead of flashing an empty panel while
            // the family loads.
            onOpen={(item) => openDetail(item.id, "detail", item)}
            busy={busy}
            selectedIds={myDayItems.selected.map((item) => item.id)}
            onToggleJoin={(id) => planTodo(id, !myDaySelectedIds.has(id))}
            onComplete={(id) => {
              const item = byId.get(id);
              if (item) toggle(item);
            }}
            selectedItems={myDayItems.selected}
            leftoverItems={myDayItems.leftovers}
            focusIds={myDayView.state.focusIds}
            leftoverFrom={myDayItems.leftoverFrom}
            clockBack={myDayView.clockBack}
            onToggleSelect={(id) => planTodo(id, false)}
            onToggleFocus={(id) =>
              storeMyDay(toggleMyDayFocus(myDayView.state, id))
            }
            onReorder={handleReorder}
            onPromote={(id) => planTodo(id, true)}
            onDismiss={(id) => planTodo(id, false)}
            taskSessions={taskSessions}
          />
        ) : tab === "calendar" ? (
          <TodoCalendar
            items={items}
            plannedItems={plannedItems}
            plannedOrder={myDayView.state.order}
            focusIds={myDayView.state.focusIds}
            onOpen={(item) => openDetail(item.id, "detail", item)}
            onMove={(item, day) =>
              run(() => service.updateTodo(item.id, { due_date: day }))
            }
            onRemoveFromMyDay={(id) => planTodo(id, false)}
          />
        ) : tab === "quadrants" ? (
          <TodoQuadrants items={items} onOpen={(item) => openDetail(item.id)} />
        ) : tab === "archive" ? (
          <TodoArchive
            items={archivedItems ?? []}
            loading={archiveLoading && archivedItems === null}
            error={archiveError}
            onRetry={() => void loadArchive()}
            busy={busy}
            activeItems={items}
            totalCount={archivedCount}
            onOpen={(item) => openDetail(item.id)}
            onRestore={(item) =>
              void run(() => service.setTodoDone(item.id, false))
            }
            onUnarchive={(item) =>
              void run(() => service.setTodoArchived(item.id, false))
            }
            onDelete={deleteItem}
            onClear={() => setDialog({ kind: "clear-archived" })}
          />
        ) : tab === "meetings" ? (
          <TodoMeetings
            meetings={meetings}
            todos={items}
            onChanged={refreshCurrent}
            onOpenTodo={(todo) => openDetail(todo.id, "detail", todo)}
            openMeetingTarget={openMeetingTarget}
            onOpenMeetingHandled={clearOpenMeeting}
          />
        ) : (
          <TodoListPanel
            model={listModel}
            filters={{
              savedFilters: filters.savedFilters,
              filterView: filters.filterView,
              selectFilterView: filters.selectFilterView,
              openFilterEditor: filters.openFilterEditor,
            }}
            view={{
              smartView,
              setSmartView,
              sortBy,
              setSortBy,
              query,
              setQuery,
              searchRef,
            }}
            childView={childView}
            completed={{
              error: completedError,
              loading: completedLoading,
              reload: loadCompleted,
              archiveCompleted,
            }}
            rows={rows}
            drag={drag}
            busy={busy}
            now={now}
            summary={summary}
            myDaySelectedIds={myDaySelectedIds}
            openCreate={createDialog.openCreate}
            openDetail={openDetail}
            setDialog={setDialog}
          />
        )}
      </div>

      <TodoPageDialogs
        dialog={dialog}
        setDialog={setDialog}
        busy={busy}
        run={run}
        completedCount={completedCount}
        archivedCount={archivedCount}
        pendingDelete={pendingDelete}
        deleteItem={deleteItem}
        byId={byId}
        composeRef={composeRef}
        filterNameRef={filterNameRef}
        createDialog={createDialog}
        reviewDialog={reviewDialog}
        filters={filters}
      />

      {detail &&
        createPortal(
          <TodoDetailOverlay
            busy={detailBusy}
            onClose={() => detailRef.current?.requestClose()}
          >
            <TodoDetail
              key={detail.id}
              ref={detailRef}
              item={detail}
              items={detailItems}
              meetings={meetings}
              childStats={summary?.children[detail.id] ?? null}
              parentCounts={parentCounts}
              childrenLoading={detailFamilyLoading}
              initialTab={detailTab}
              onDelete={deleteItem}
              parent={
                detail.parent_id ? (byId.get(detail.parent_id) ?? null) : null
              }
              children={detailItems.filter((i) => i.parent_id === detail.id)}
              onClose={() => {
                setDetailBusy(false);
                setDetailId(null);
              }}
              onChanged={refreshCurrent}
              onBusyChange={setDetailBusy}
              onError={onToast}
              taskSessions={taskSessions}
              onReparented={(parentId) => {
                if (parentId) childView.expandParent(parentId);
              }}
              onOpenParent={(next) => openDetail(next.id)}
              onOpenChild={(next) => openDetail(next.id, "detail")}
              onOpenMeeting={openMeeting}
              onNavigate={(delta) => {
                if (detailNav.index < 0) return;
                const target = detailNav.ids[detailNav.index + delta];
                if (target) openDetail(target);
              }}
              canNavigatePrev={detailNav.canPrev}
              canNavigateNext={detailNav.canNext}
            />
          </TodoDetailOverlay>,
          document.body,
        )}
      {todoDragUi?.active &&
        draggingTodo?.parent_id &&
        createPortal(
          <div
            ref={rootDropRef}
            className={"todo-root-drop" + (todoDragUi.root ? " over" : "")}
            data-todo-root-drop
          >
            <ArrowUpToLine size={14} aria-hidden="true" />
            拖到此处设为顶层
          </div>,
          document.body,
        )}
    </>
  );
}
