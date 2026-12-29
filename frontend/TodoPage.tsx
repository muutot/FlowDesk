import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { createPortal } from "react-dom";
import {
  Archive,
  ArrowUpToLine,
  CalendarCheck,
  CalendarDays,
  CalendarPlus,
  ClipboardCheck,
  Filter,
  PanelRightOpen,
  LayoutDashboard,
  LayoutGrid,
  ListTodo,
  LoaderCircle,
  Pencil,
  Plus,
  Search,
  Trash2,
  UsersRound,
  X,
} from "lucide-react";
import * as service from "./service";
import type { TodoItem } from "./types";
import { Empty, Panel, DropdownSelect } from "./components";
import TodoDetail from "./TodoDetail";
import TodoWorkbench from "./TodoWorkbench";
import TodoCalendar from "./TodoCalendar";
import TodoQuadrants from "./TodoQuadrants";
import TodoMeetings from "./TodoMeetings";
import TodoArchive from "./TodoArchive";
import { TodoDetailOverlay } from "./TodoModal";
import { TodoDeleteDialog } from "./TodoDeleteDialog";
import { TodoListRow } from "./TodoListRow";
import { TodoReviewDialog } from "./TodoReviewDialog";
import { TodoFilterDialog } from "./TodoFilterDialog";
import { TodoCreateDialog } from "./TodoCreateDialog";
import { formatStoreHealthWarning } from "./storeHealth";
import { filterDescription } from "./savedFilters";
import {
  dismissMyDayLeftover,
  promoteMyDayLeftover,
  removeMyDaySelection,
  reorderMyDaySelection,
  toggleMyDayFocus,
  toggleMyDaySelection,
} from "./myDay";
import {
  TODO_CHILD_PREVIEW_LIMITS,
  TODO_CHILD_VIEW_KEY,
  canJoinMyDay,
  canToggleTodoChildren,
  type TodoNode,
  dueState,
  formatChildView,
  formatDueLabel,
  parseChildView,
  todoParentCounts,
  validateTodoTitle,
  visibleTodoChildren,
} from "./todos";
import { useTodoData } from "./useTodoData";
import { useTodoDetailController } from "./useTodoDetailController";
import { useTodoMyDay } from "./useTodoMyDay";
import { useTodoFilters } from "./useTodoFilters";
import { useTodoCreateDialog } from "./useTodoCreateDialog";
import { useWeeklyReviewDialog } from "./useWeeklyReviewDialog";
import { useTodoListModel } from "./useTodoListModel";
import { useTodoListDrag } from "./useTodoListDrag";
import { useTodoShortcuts } from "./useTodoShortcuts";


export type TodoSmartView =
  | "all"
  | "today"
  | "important"
  | "planned"
  | "completed";
export type TodoSortBy = "smart" | "date" | "priority" | "title";
export type TodoDetailTab = "detail" | "subs" | "progress" | "meetings";

export type TodoTab =
  | "workbench"
  | "calendar"
  | "quadrants"
  | "list"
  | "archive"
  | "meetings";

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

const TABS: { key: TodoTab; label: string; icon: typeof LayoutDashboard }[] = [
  { key: "workbench", label: "工作台", icon: LayoutDashboard },
  { key: "calendar", label: "日历", icon: CalendarDays },
  { key: "quadrants", label: "四象限", icon: LayoutGrid },
  { key: "list", label: "清单", icon: ListTodo },
  { key: "archive", label: "归档", icon: Archive },
  { key: "meetings", label: "会议", icon: UsersRound },
];

/**
 * To-do area. Unlike every other page this one owns no collected data, so it
 * keeps its own fetch state and never goes through useDashboardData (which is
 * driven by input revisions). The backend returns a stable base order and the
 * optional sort dropdown reorders a copy in memory only — the file on disk is
 * never rewritten by a sort toggle.
 */
export default function TodoPage({
  onToast,
}: { onToast?: (message: string) => void } = {}) {
  const composeRef = useRef<HTMLInputElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const filterNameRef = useRef<HTMLInputElement>(null);
  const [tab, setTab] = useState<TodoTab>("workbench");
  // Family rows fetched on demand for the open detail, bound to the detail id
  // they were resolved for so navigating to another detail never reads the
  // previous detail's snapshot.
  const [detailExtras, setDetailExtras] = useState<{
    forId: string;
    rows: TodoItem[];
  } | null>(null);
  const [query, setQuery] = useState("");
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editDraft, setEditDraft] = useState("");
  const [dialog, setDialog] = useState<TodoDialog | null>(null);
  const [smartView, setSmartView] = useState<TodoSmartView>("all");
  const [sortBy, setSortBy] = useState<TodoSortBy>("smart");
  const [childView, setChildView] = useState(() =>
    service.todosDemo
      ? { mode: "all" as const }
      : parseChildView(localStorage.getItem(TODO_CHILD_VIEW_KEY)),
  );
  const [expandedParents, setExpandedParents] = useState<string[]>([]);

  const {
    items,
    itemsLoaded,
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
  const expandParent = useCallback((id: string) => {
    setExpandedParents((prev) =>
      prev.includes(id) ? prev : [...prev, id],
    );
  }, []);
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
    useTodoMyDay({ items, itemsLoaded });
  const {
    savedFilters,
    filterView,
    filterDraft,
    setFilterDraft,
    filterEditorError,
    storeFilters,
    selectFilterView,
    openFilterEditor,
    saveFilter,
  } = useTodoFilters({ setDialog });
  const {
    draft,
    setDraft,
    cancelledQuickAddTokens,
    setCancelledQuickAddTokens,
    quickAddJoinMyDay,
    setQuickAddJoinMyDay,
    quickAdd,
    quickAddTokens,
    quickAddCanJoinMyDay,
    quickAddHint,
    createError,
    setCreateError,
    openCreate,
    closeCreate,
    add,
  } = useTodoCreateDialog({
    busy,
    setBusy,
    reload,
    storeMyDay,
    setDialog,
  });
  const {
    reviewStep,
    setReviewStep,
    reviewDecisions,
    setReviewDecisions,
    reviewNote,
    setReviewNote,
    reviewChoice,
    setReviewChoice,
    reviewTargetId,
    setReviewTargetId,
    reviewData,
    reviewTargets,
    recordReviewDecision,
  } = useWeeklyReviewDialog({ open: dialog?.kind === "review", items });
  const {
    stats,
    listSource,
    completedView,
    completedViewState,
    activeFilter,
    visible,
    ordered,
    tree,
    nestedRoots,
    detailNav,
    completedCount,
    archivedCount,
    hiddenSummary,
  } = useTodoListModel({
    items,
    completedItems,
    completedLoading,
    completedError,
    archivedItems,
    summary,
    query,
    smartView,
    filterView,
    savedFilters,
    myDaySelectedIds,
    now,
    todayKey,
    sortBy,
    detail,
  });
  const { todoDragUi, reorderStatus, listRef, rootDropRef, rowPointerDown } =
    useTodoListDrag({
      items,
      summary,
      sortBy,
      parentCounts,
      busy,
      completedView,
      editingId,
      run,
      onToast,
      onExpandParent: expandParent,
    });
  useTodoShortcuts({
    detail,
    dialog,
    ordered,
    detailId,
    openDetail,
    openCreate,
    selectFilterView,
    setTab,
    setSmartView,
    setQuery,
    searchRef,
    setDialog,
  });

  const childViewOptions = [
    { value: "collapsed", label: "折叠子项" },
    ...TODO_CHILD_PREVIEW_LIMITS.map((limit) => ({
      value: `first:${limit}`,
      label: `显示前 ${limit} 个`,
    })),
    { value: "hidden", label: "隐藏子项" },
    { value: "all", label: "显示全部" },
  ];
  const childViewValue =
    childView.mode === "first" ? `first:${childView.limit}` : childView.mode;
  const changeChildView = (value: string) => {
    const next = value.startsWith("first:")
      ? { mode: "first" as const, limit: Number(value.slice(6)) }
      : {
          mode: value as "collapsed" | "hidden" | "all",
        };
    setChildView(next);
    setExpandedParents([]);
    if (!service.todosDemo) {
      try {
        localStorage.setItem(TODO_CHILD_VIEW_KEY, formatChildView(next));
      } catch {
        // Private-mode storage can throw; the view still works for this session.
      }
    }
  };
  const toggleParent = useCallback(
    (id: string) => {
      if (busy) return;
      setExpandedParents((prev) =>
        prev.includes(id) ? prev.filter((entry) => entry !== id) : [...prev, id],
      );
    },
    [busy],
  );
  // Read the draft from a ref so the row prop stays stable while the edit input
  // changes on every keystroke and memoized rows do not all re-render.
  const editDraftRef = useRef(editDraft);
  editDraftRef.current = editDraft;
  const saveEdit = useCallback(
    (item: TodoItem) => {
      const invalid = validateTodoTitle(editDraftRef.current);
      if (invalid) {
        setError(invalid);
        return;
      }
      const title = editDraftRef.current.trim();
      if (title === item.title) {
        setEditingId(null);
        return;
      }
      void run(() => service.updateTodo(item.id, { title })).then((ok) => {
        if (ok) setEditingId(null);
      });
    },
    [run],
  );
  const pendingDelete =
    dialog?.kind === "delete" ? (byId.get(dialog.id) ?? null) : null;
  useEffect(() => {
    if (itemsLoaded && dialog?.kind === "delete" && !byId.has(dialog.id)) {
      setDialog(null);
    }
  }, [byId, dialog, itemsLoaded]);
  const deleteItem = useCallback(
    (item: TodoItem) => {
      const hasChildren =
        items.some((candidate) => candidate.parent_id === item.id) ||
        (completedItems ?? []).some(
          (candidate) => candidate.parent_id === item.id,
        ) ||
        (archivedItems ?? []).some(
          (candidate) => candidate.parent_id === item.id,
        ) ||
        (summary?.children[item.id]?.total ?? 0) > 0;
      if (hasChildren && !(dialog?.kind === "delete" && dialog.id === item.id)) {
        setDialog({ kind: "delete", id: item.id });
        return;
      }
      setDialog(null);
      void run(async () => {
        await service.deleteTodo(item.id);
        if (detailId === item.id) setDetailId(null);
      });
    },
    [items, completedItems, archivedItems, summary, dialog, run, detailId],
  );

  const toggle = useCallback(
    (item: TodoItem) =>
      void run(() => service.setTodoDone(item.id, !item.done)),
    [run],
  );

  const toggleMyDayItem = useCallback(
    (item: TodoItem) => {
      const inMyDay = myDaySelectedIds.has(item.id);
      storeMyDay((prev) => toggleMyDaySelection(prev, item.id));
      onToast?.(
        inMyDay
          ? `已移出我的今天：${item.title}`
          : `已加入我的今天，可在「日历」查看：${item.title}`,
      );
    },
    [myDaySelectedIds, storeMyDay, onToast],
  );

  const rowActions = useCallback(
    (item: TodoItem, inMyDay: boolean) => (
      <div className="todo-actions">
        {canJoinMyDay(item) && (
          <button
            type="button"
            className="todo-my-day-toggle"
            aria-pressed={inMyDay}
            aria-label={
              inMyDay ? `移出今天：${item.title}` : `加入今天：${item.title}`
            }
            data-tip={
              inMyDay
                ? "已加入今天，点击移出；不改截止日期"
                : "只加入今天，不改截止日期"
            }
            disabled={busy}
            onClick={() => toggleMyDayItem(item)}
          >
            {inMyDay ? <CalendarCheck size={13} /> : <CalendarPlus size={13} />}
          </button>
        )}
        <button
          type="button"
          aria-label="打开详情"
          disabled={busy}
          onClick={() => openDetail(item.id)}
        >
          <PanelRightOpen size={13} />
        </button>
        <button
          type="button"
          aria-label="编辑标题"
          disabled={busy}
          onClick={() => {
            setEditingId(item.id);
            setEditDraft(item.title);
            setError("");
          }}
        >
          <Pencil size={13} />
        </button>
        <button
          type="button"
          aria-label="删除待办"
          disabled={busy}
          onClick={() => deleteItem(item)}
        >
          <Trash2 size={13} />
        </button>
      </div>
    ),
    [busy, toggleMyDayItem, openDetail, deleteItem],
  );
  const draggingTodo = todoDragUi
    ? (byId.get(todoDragUi.draggedId) ?? null)
    : null;
  const listRow = (
    item: TodoItem,
    children: TodoItem[],
    groupExpanded = false,
  ) => {
    // Finished children live in the completed view or archive and are not
    // loaded here; the summary still gives the true done/total ratio.
    const childStat = summary?.children[item.id];
    const childTotal = childStat ? childStat.total : children.length;
    const childDone = childStat
      ? childStat.done
      : children.filter((child) => child.done).length;
    const ratio = childTotal > 0 ? childDone / childTotal : 0;
    const state = dueState(item, now);
    const inMyDay = myDaySelectedIds.has(item.id);
    const canExpand = canToggleTodoChildren(item, children, childView);
    const editing = editingId === item.id;
    const canDoubleExpand = canExpand && !editing;
    const expanded = expandedParents.includes(item.id) || groupExpanded;
    const expandLabel = expanded ? "折叠子项" : "展开子项";
    return (
      <TodoListRow
        key={item.id}
        item={item}
        childTotal={childTotal}
        childDone={childDone}
        ratio={ratio}
        due={state}
        dueLabel={item.due_date ? formatDueLabel(item, now) : ""}
        inMyDay={inMyDay}
        canExpand={canExpand}
        canDoubleExpand={canDoubleExpand}
        expanded={expanded}
        expandLabel={expandLabel}
        editing={editing}
        editDraft={editing ? editDraft : ""}
        busy={busy}
        childViewHidden={childView.mode === "hidden"}
        draggable={!completedView && editingId !== item.id}
        dragDrop={
          todoDragUi?.active
            ? todoDragUi.targetId === item.id
              ? "child"
              : todoDragUi.insertId === item.id
                ? todoDragUi.insertAfter
                  ? "after"
                  : "before"
                : undefined
            : undefined
        }
        dragging={Boolean(
          todoDragUi?.active && todoDragUi.draggedId === item.id,
        )}
        dropLabel={
          Boolean(todoDragUi?.active) && todoDragUi?.targetId === item.id
        }
        onRowPointerDown={rowPointerDown}
        toggleParent={toggleParent}
        toggle={toggle}
        saveEdit={saveEdit}
        setEditDraft={setEditDraft}
        setEditingId={setEditingId}
        openDetail={openDetail}
        rowActions={rowActions}
      />
    );
  };

  // One branch of the nested list: the row plus, when visible, its own children
  // through the same childView / expandedParents rules at every level.
  const renderNodeChildren = (node: TodoNode) => {
    const expanded = expandedParents.includes(node.item.id);
    const shown = visibleTodoChildren(node.children, childView, expanded);
    if (shown.length === 0) return null;
    return (
      <ul className="todo-list todo-children">
        {shown.map((childNode) => renderNodeBranch(childNode))}
        {!expanded && shown.length < node.children.length && (
          <li className="todo-more-children">
            <button
              type="button"
              className="text-button"
              disabled={busy}
              onClick={() => toggleParent(node.item.id)}
            >
              展开其余 {node.children.length - shown.length} 个子项
            </button>
            <button
              type="button"
              className="text-button"
              disabled={busy}
              onClick={() => openDetail(node.item.id, "subs")}
            >
              在详情中查看
            </button>
          </li>
        )}
      </ul>
    );
  };

  const renderNodeBranch = (node: TodoNode) => {
    const children = node.children.map((child) => child.item);
    return (
      <div key={node.item.id} className="todo-group">
        {listRow(node.item, children, expandedParents.includes(node.item.id))}
        {renderNodeChildren(node)}
      </div>
    );
  };
  const clearDoneDialog = dialog?.kind === "clear-done" && (
    <TodoDeleteDialog
      title="清空已完成？"
      message={`将删除 ${completedCount} 条已完成的待办（含已完成父项和子项），不会影响已归档的待办。`}
      note={
        service.desktop
          ? "删除前会在本机保存一份快照；之后可在设置 → 备份 → 恢复清单快照中恢复。"
          : "浏览器演示没有本地快照文件，也不会写入本地数据。"
      }
      confirmLabel="确认清空"
      onCancel={() => setDialog(null)}
      onConfirm={() => {
        setDialog(null);
        void run(() => service.clearDoneTodosWithSnapshot());
      }}
    />
  );
  const clearArchivedDialog = dialog?.kind === "clear-archived" && (
    <TodoDeleteDialog
      title="清空归档？"
      message={`将删除 ${archivedCount} 条已归档的待办（含已归档父项和子项）。`}
      note={
        service.desktop
          ? "删除前会在本机保存一份快照；之后可在设置 → 备份 → 恢复清单快照中恢复。"
          : "浏览器演示没有本地快照文件，也不会写入本地数据。"
      }
      confirmLabel="确认清空"
      onCancel={() => setDialog(null)}
      onConfirm={() => {
        setDialog(null);
        void run(() => service.clearArchivedTodosWithSnapshot());
      }}
    />
  );
  return (
    <>
      <div
        className="settings-tabs todo-tabs"
        role="tablist"
        aria-label="待办分组"
      >
        {TABS.map((entry) => (
          <button
            key={entry.key}
            type="button"
            role="tab"
            aria-selected={tab === entry.key}
            className={tab === entry.key ? "selected" : ""}
            onClick={() => {
              if (entry.key === "archive") openArchive();
              else setTab(entry.key);
            }}
          >
            <entry.icon size={14} />
            {entry.label}
          </button>
        ))}
      </div>

      {!service.desktop && (
        <div className="demo-banner">
          <ListTodo size={15} />
          <span>
            <b>演示预览</b> ·
            {service.todosDemo
              ? "演示数据只保存在内存中，可以新增、编辑和删除；刷新页面后恢复初始示例，不会写入本机数据。"
              : "待办与会议只保存在桌面端的本机文件里，浏览器预览不读写本机数据。"}
          </span>
        </div>
      )}

      {storeWarnings.map((warning) => (
        <div className="error-banner" role="alert" key={warning.key}>
          <span>{formatStoreHealthWarning(warning)}</span>
        </div>
      ))}

      {error && (
        <div className="error-banner" role="alert">
          <span>{error}</span>
          <button type="button" onClick={() => setError("")}>
            知道了
          </button>
        </div>
      )}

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
          onOpen={(item) => openDetail(item.id)}
          busy={busy}
          selectedIds={myDayView.state.selectedIds}
          onToggleJoin={(id) =>
            storeMyDay(toggleMyDaySelection(myDayView.state, id))
          }
          onComplete={(id) => {
            const item = byId.get(id);
            if (item) toggle(item);
          }}
          selectedItems={myDayItems.selected}
          leftoverItems={myDayItems.leftovers}
          focusIds={myDayView.state.focusIds}
          leftoverFrom={myDayView.state.leftoverFrom}
          clockBack={myDayView.clockBack}
          onToggleSelect={(id) =>
            storeMyDay(toggleMyDaySelection(myDayView.state, id))
          }
          onToggleFocus={(id) =>
            storeMyDay(toggleMyDayFocus(myDayView.state, id))
          }
          onReorder={(id, targetIndex) =>
            storeMyDay(
              reorderMyDaySelection(myDayView.state, targetIndex, id),
            )
          }
          onPromote={(id) =>
            storeMyDay(promoteMyDayLeftover(myDayView.state, id))
          }
          onDismiss={(id) =>
            storeMyDay(dismissMyDayLeftover(myDayView.state, id))
          }
        />
      ) : tab === "calendar" ? (
        <TodoCalendar
          items={items}
          selectedIds={myDayView.state.selectedIds}
          focusIds={myDayView.state.focusIds}
          history={myDayView.state.history}
          onOpen={(item) => openDetail(item.id)}
          onMove={(item, day) =>
            run(() => service.updateTodo(item.id, { due_date: day }))
          }
          onRemoveFromMyDay={(id) => {
            storeMyDay((prev) => removeMyDaySelection(prev, id));
            const removed = items.find((entry) => entry.id === id);
            if (removed) onToast?.(`已移出我的今天：${removed.title}`);
          }}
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
        <Panel
          className="todo-list-tab"
          title={completedView ? "已完成" : "全部待办"}
          eyebrow={completedView ? "COMPLETED" : "ALL TASKS"}
          hint="待办只存本机 todos.json，不进入键鼠统计与备份文件；只记录你写的文字，绝不读取输入内容。"
          action={
            <div className="ranking-tools">
              <span className="panel-tag">
                {completedView
                  ? `${completedCount} 项已完成`
                  : `${stats.active} 项待办`}
              </span>
              <button
                type="button"
                className="secondary-button todo-review-open"
                aria-label="开始周回顾"
                data-tip="快捷键：R"
                onClick={() => setDialog({ kind: "review" })}
              >
                <ClipboardCheck size={13} aria-hidden="true" />
                周回顾
              </button>
              <DropdownSelect
                ariaLabel="保存的筛选"
                value={filterView.type === "saved" ? filterView.id : "all"}
                options={[
                  { value: "all", label: "不限筛选" },
                  ...savedFilters.map((entry) => ({
                    value: entry.id,
                    label: entry.name,
                  })),
                ]}
                onChange={(value) =>
                  selectFilterView(
                    value === "all"
                      ? { type: "all" }
                      : { type: "saved", id: value },
                  )
                }
              />
              <button
                type="button"
                className="secondary-button todo-filter-edit"
                aria-label="新建保存筛选"
                onClick={() => openFilterEditor()}
              >
                <Filter size={13} aria-hidden="true" />
                新筛选
              </button>
              <DropdownSelect
                ariaLabel="子项显示方式"
                value={childViewValue}
                options={childViewOptions}
                onChange={changeChildView}
              />
              <label className="search-box">
                <Search size={13} aria-hidden="true" />
                <input
                  ref={searchRef}
                  aria-label="搜索待办"
                  data-tip="快捷键：/"
                  placeholder="搜索标题 / 备注 / 标签"
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                />
              </label>
            </div>
          }
        >
          {activeFilter && (
            <div className="todo-filter-active" role="status">
              <span>
                正在使用「{activeFilter.name}」：
                {filterDescription(activeFilter)}
              </span>
              <button
                type="button"
                className="icon-button"
                aria-label="编辑当前筛选"
                data-tip="编辑当前筛选"
                onClick={() => openFilterEditor(activeFilter)}
              >
                <Pencil size={13} />
              </button>
              <button
                type="button"
                className="icon-button"
                aria-label="清除当前筛选"
                data-tip="清除当前筛选"
                onClick={() => selectFilterView({ type: "all" })}
              >
                <X size={13} />
              </button>
            </div>
          )}

          <div className="todo-list-toolbar">
            <div className="todo-smart-views-row">
              <div
                className="todo-smart-views"
                role="group"
                aria-label="智能视图"
              >
                {(
                  ["all", "today", "important", "planned", "completed"] as const
                ).map((view) => (
                  <button
                    key={view}
                    type="button"
                    className={smartView === view ? "selected" : ""}
                    aria-pressed={smartView === view}
                    onClick={() => setSmartView(view)}
                  >
                    {
                      {
                        all: "全部",
                        today: "今天",
                        important: "重要",
                        planned: "计划",
                        completed: "已完成",
                      }[view]
                    }
                  </button>
                ))}
              </div>
              <button
                type="button"
                className="secondary-button todo-archive-completed"
                aria-label="归档已完成待办"
                data-tip={
                  completedCount > 0
                    ? "把已完成的待办移入归档"
                    : "没有已完成的待办"
                }
                disabled={busy || completedCount === 0}
                onClick={() => void archiveCompleted()}
              >
                <Archive size={13} aria-hidden="true" />
                归档
              </button>
            </div>
            <div className="todo-list-toolbar-actions">
              <DropdownSelect
                ariaLabel="排序方式"
                value={sortBy}
                options={[
                  { value: "smart", label: "智能排序" },
                  { value: "date", label: "按日期" },
                  { value: "priority", label: "按优先级" },
                  { value: "title", label: "按标题" },
                ]}
                onChange={(next: string) => setSortBy(next as typeof sortBy)}
              />
              <button
                type="button"
                className="primary-button todo-create-open"
                aria-label="新增待办"
                data-tip="快捷键：A"
                onClick={openCreate}
              >
                <Plus size={14} aria-hidden="true" />
                新增
              </button>
            </div>
          </div>

          {completedView && completedCount > 0 && (
            <div className="todo-section-head">
              <span>已完成 {completedCount}</span>
              <button
                type="button"
                className="text-button"
                disabled={busy}
                onClick={() => setDialog({ kind: "clear-done" })}
              >
                <Trash2 size={13} aria-hidden="true" />
                清空已完成
              </button>
            </div>
          )}

          {completedView && completedViewState === "error" ? (
            <div className="error-banner" role="alert">
              <span>{completedError}</span>
              <button
                type="button"
                disabled={completedLoading}
                onClick={() => void loadCompleted()}
              >
                重试
              </button>
            </div>
          ) : completedView && completedViewState === "loading" ? (
            <div className="loading-state">
              <LoaderCircle size={20} className="spinning" />
              <p>正在读取已完成…</p>
            </div>
          ) : listSource.length === 0 ? (
            <Empty
              text={completedView ? "还没有已完成待办" : "还没有待办"}
              detail={
                completedView
                  ? "在清单里勾选完成后会出现在这里；点击上方「归档」可把已完成的待办移入归档。"
                  : hiddenSummary
                    ? `${hiddenSummary}；这里只显示进行中的待办。`
                    : "点击上方「新增」写下第一件事，它会保存在本机 todos.json，不联网、不上传。"
              }
            />
          ) : visible.length === 0 ? (
            <Empty
              text={completedView ? "没有匹配的已完成待办" : "没有匹配的待办"}
              detail={`没有内容包含「${query.trim()}」`}
            />
          ) : (
            <ul
              className={
                "todo-list" + (todoDragUi ? " todo-list-dragging" : "")
              }
              ref={listRef}
            >
              {tree.map(({ parent, children }) => {
                const groupExpanded = expandedParents.includes(parent.id);
                const rootNode = nestedRoots.get(parent.id);
                return (
                  <div key={parent.id} className="todo-group">
                    {listRow(parent, children, groupExpanded)}
                    {rootNode && renderNodeChildren(rootNode)}
                  </div>
                );
              })}
            </ul>
          )}
          <p className="todo-reorder-status" role="status" aria-live="polite">
            {reorderStatus}
          </p>
        </Panel>
      )}

      {dialog?.kind === "review" && (
        <TodoReviewDialog
          step={reviewStep}
          decisions={reviewDecisions}
          note={reviewNote}
          choice={reviewChoice}
          targetId={reviewTargetId}
          data={reviewData}
          targets={reviewTargets}
          byId={byId}
          onStepChange={setReviewStep}
          onDecisionsChange={setReviewDecisions}
          onNoteChange={setReviewNote}
          onChoiceChange={setReviewChoice}
          onTargetChange={setReviewTargetId}
          onRecordDecision={recordReviewDecision}
          onClose={() => setDialog(null)}
          onOpenCreate={openCreate}
        />
      )}

      {dialog?.kind === "filter-editor" && (
        <TodoFilterDialog
          nameRef={filterNameRef}
          savedFilters={savedFilters}
          draft={filterDraft}
          setDraft={setFilterDraft}
          error={filterEditorError}
          onClose={() => setDialog(null)}
          onSave={saveFilter}
          onDelete={() => {
            storeFilters(
              savedFilters.filter((entry) => entry.id !== filterDraft.id),
            );
            selectFilterView({ type: "all" });
            setDialog(null);
          }}
        />
      )}

      {dialog?.kind === "create" && (
        <TodoCreateDialog
          composeRef={composeRef}
          draft={draft}
          setDraft={setDraft}
          cancelledQuickAddTokens={cancelledQuickAddTokens}
          setCancelledQuickAddTokens={setCancelledQuickAddTokens}
          quickAddJoinMyDay={quickAddJoinMyDay}
          setQuickAddJoinMyDay={setQuickAddJoinMyDay}
          quickAdd={quickAdd}
          quickAddTokens={quickAddTokens}
          quickAddCanJoinMyDay={quickAddCanJoinMyDay}
          quickAddHint={quickAddHint}
          createError={createError}
          setCreateError={setCreateError}
          busy={busy}
          onClose={closeCreate}
          onSubmit={add}
        />
      )}


      {clearDoneDialog}
      {clearArchivedDialog}
      {pendingDelete && (
        <TodoDeleteDialog
          title="删除待办？"
          message="该待办含有子项，删除会同时删除所有子项及其下级子项，且不可恢复。"
          onCancel={() => setDialog(null)}
          onConfirm={() => deleteItem(pendingDelete)}
        />
      )}

      {detail &&
        createPortal(
          <TodoDetailOverlay
            busy={detailBusy}
            onClose={() => setDetailId(null)}
          >
            <TodoDetail
              key={detail.id}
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
              children={detailItems.filter(
                (i) => i.parent_id === detail.id,
              )}
              onClose={() => {
                setDetailBusy(false);
                setDetailId(null);
              }}
              onChanged={refreshCurrent}
              onBusyChange={setDetailBusy}
              onError={onToast}
              onReparented={(parentId) => {
                if (parentId)
                  setExpandedParents((prev) =>
                    prev.includes(parentId) ? prev : [...prev, parentId],
                  );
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
