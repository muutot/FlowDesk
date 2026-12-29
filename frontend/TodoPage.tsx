import {
  memo,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { createPortal } from "react-dom";
import {
  Archive,
  ArrowUpToLine,
  CalendarCheck,
  CalendarDays,
  CalendarPlus,
  Check,
  ChevronDown,
  ChevronRight,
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
import type { MeetingItem, TodoItem, TodoSummary } from "./types";
import { Empty, Panel, DropdownSelect } from "./components";
import { useModalFocus } from "./modalFocus";
import TodoDetail from "./TodoDetail";
import TodoWorkbench from "./TodoWorkbench";
import TodoCalendar from "./TodoCalendar";
import TodoQuadrants from "./TodoQuadrants";
import TodoMeetings from "./TodoMeetings";
import TodoArchive from "./TodoArchive";
import { mergeTodoDetailRows, todoDetailNeedsFamily } from "./todoDetailFamily";
import { decideDetailAfterReload } from "./todoDetailSync";
import { detailNavState } from "./todoDetailNav";
import { resolveListLoadState } from "./todoLoadState";
import {
  formatStoreHealthWarning,
  storeHealthWarnings,
  type StoreHealthWarning,
} from "./storeHealth";
import {
  formatQuickAddPreview,
  parseQuickAdd,
  quickAddToTodoInput,
  type QuickAddToken,
} from "./quickAdd";
import {
  TODO_MY_DAY_KEY,
  dismissMyDayLeftover,
  emptyMyDayState,
  formatMyDayState,
  matchesTodaySmartView,
  myDaySelectedItems,
  parseMyDayState,
  promoteMyDayLeftover,
  reconcileLoadedMyDay,
  removeMyDaySelection,
  reorderMyDaySelection,
  toggleMyDayFocus,
  toggleMyDaySelection,
  type MyDayState,
} from "./myDay";
import {
  TODO_FILTER_CONDITIONS_MAX,
  TODO_FILTER_KEY,
  TODO_FILTER_NAME_MAX,
  TODO_FILTER_VIEW_KEY,
  SAVED_FILTER_OPERATORS,
  SAVED_FILTER_VALUES,
  createSavedFilterDraft,
  filterDescription,
  formatFilterView,
  formatSavedFilters,
  matchesSavedFilter,
  parseFilterView,
  parseSavedFilters,
  saveSavedFilter,
  type TodoSavedFilter,
  type TodoSavedFilterField,
  type TodoSavedFilterOperator,
} from "./savedFilters";
import {
  weeklyReview,
  type WeeklyReview,
  type WeeklyReviewDecision,
  type WeeklyReviewStep,
} from "./weeklyReview";
import {
  TODO_TITLE_MAX,
  buildTodoTree,
  buildTodoTreeNested,
  canToggleTodoChildren,
  compareTodoBySavedOrder,
  type TodoNode,
  dueState,
  type DueState,
  filterTodos,
  formatChildView,
  formatDueLabel,
  isTodoRowDoubleClickTarget,
  isTodoRowDragTarget,
  parseChildView,
  isImportantTodo,
  canJoinMyDay,
  reorderIdsByPosition,
  resolveTodoParentDrop,
  todoParentCounts,
  TODO_CHILD_PREVIEW_LIMITS,
  TODO_CHILD_VIEW_KEY,
  todoRowDropZone,
  todoStats,
  todayKeyOf,
  validateTodoTitle,
  visibleTodoChildren,
} from "./todos";

type TodoListDrag = {
  draggedId: string;
  active: boolean;
  /** Row highlighted as the new parent (dropped on its middle). */
  targetId: string | null;
  root: boolean;
  /** Sibling row the dragged row would be inserted before/after. */
  insertId: string | null;
  insertAfter: boolean;
};

/** Stable empty row list so derived detail memos keep their identity. */
const NO_TODO_ROWS: TodoItem[] = [];

function TodoDeleteDialog({
  title,
  message,
  note,
  confirmLabel = "确认删除",
  onCancel,
  onConfirm,
}: {
  title: string;
  message: string;
  note?: string;
  confirmLabel?: string;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const d = ref.current;
    d?.showModal();
    return () => d?.close();
  }, []);
  return (
    <dialog
      ref={ref}
      className="dialog"
      aria-label={title}
      onCancel={(e) => {
        e.preventDefault();
        onCancel();
      }}
      onClick={(e) => {
        if (e.target === e.currentTarget) onCancel();
      }}
    >
      <div className="dialog-heading">
        <h2>{title}</h2>
        <button
          className="icon-button"
          aria-label="关闭对话框"
          onClick={onCancel}
        >
          <X size={18} />
        </button>
      </div>
      <p className="todo-delete-warning">{message}</p>
      {note && (
        <p className="todo-filter-note" data-testid="todo-clear-snapshot-note">
          {note}
        </p>
      )}
      <div className="todo-delete-actions">
        <button type="button" className="secondary-button" onClick={onCancel}>
          取消
        </button>
        <button type="button" className="danger-button" onClick={onConfirm}>
          {confirmLabel}
        </button>
      </div>
    </dialog>
  );
}

/**
 * Portaled detail shell: the panel is the dialog's initial focus target
 * (tabIndex=-1), Tab stays inside it, the rest of the page is inert while it
 * is open and focus returns to the row that opened it on unmount.
 */
function TodoDetailOverlay({
  busy,
  onClose,
  children,
}: {
  busy: boolean;
  onClose: () => void;
  children: ReactNode;
}) {
  const panelRef = useRef<HTMLDivElement>(null);
  useModalFocus(panelRef, panelRef);
  return (
    <div
      className="todo-detail-overlay"
      role="dialog"
      aria-modal="true"
      aria-label="待办详情"
      onClick={(e) => {
        if (e.target === e.currentTarget && !busy) onClose();
      }}
    >
      {/* data-popup-host: DateField positions its calendar in this
        element's coordinate space, not the window's. */}
      <div
        ref={panelRef}
        className="todo-detail-panel"
        data-popup-host
        tabIndex={-1}
      >
        {children}
      </div>
    </div>
  );
}

/**
 * Portaled modal shell for the todo-list dialogs. Rendering into document.body
 * keeps the fixed scrim viewport-sized: `.panel` carries backdrop-filter and
 * overflow:hidden, which otherwise make it the containing block for fixed
 * descendants and clip the scrim to the panel. The dialog stays in normal
 * document stacking instead of the native showModal top layer so DropdownSelect
 * menus (portaled to document.body at z-index 1000) remain above the scrim.
 */
function TodoModal({
  "aria-label": ariaLabel,
  className = "",
  onClose,
  initialFocusRef,
  children,
}: {
  "aria-label": string;
  className?: string;
  onClose: () => void;
  initialFocusRef?: RefObject<HTMLElement | null>;
  children: ReactNode;
}) {
  const panelRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const previous = document.activeElement as HTMLElement | null;
    const preferred = initialFocusRef?.current;
    // A disabled initial target (e.g. the create input in plain browser
    // preview) cannot take focus, so fall through to the first enabled control.
    const target =
      preferred && !preferred.matches(":disabled")
        ? preferred
        : panelRef.current?.querySelector<HTMLElement>(
            'button:not(:disabled), input:not(:disabled), [tabindex]:not([tabindex="-1"])',
          );
    target?.focus();
    return () => {
      if (previous?.isConnected) previous.focus();
    };
  }, [initialFocusRef]);
  // Runs after the mount-focus effect above: focus is already inside the
  // panel, so the shared hook only adds the Tab trap and background inert.
  useModalFocus(panelRef, initialFocusRef);
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      // Open dropdowns/date pickers consume Escape on document and stop the
      // event here; without a nested layer Escape closes this dialog.
      event.preventDefault();
      onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);
  return createPortal(
    <div
      className="todo-filter-backdrop"
      role="dialog"
      aria-modal="true"
      aria-label={ariaLabel}
      onClick={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div
        ref={panelRef}
        className={className ? `dialog ${className}` : "dialog"}
      >
        {children}
      </div>
    </div>,
    document.body,
  );
}

type TodoListRowProps = {
  item: TodoItem;
  childTotal: number;
  childDone: number;
  ratio: number;
  due: DueState;
  dueLabel: string;
  inMyDay: boolean;
  canExpand: boolean;
  canDoubleExpand: boolean;
  expanded: boolean;
  expandLabel: string;
  editing: boolean;
  editDraft: string;
  busy: boolean;
  childViewHidden: boolean;
  draggable: boolean;
  dragDrop: "child" | "before" | "after" | undefined;
  dragging: boolean;
  dropLabel: boolean;
  onRowPointerDown: (
    event: ReactPointerEvent<HTMLLIElement>,
    item: TodoItem,
  ) => void;
  toggleParent: (id: string) => void;
  toggle: (item: TodoItem) => void;
  saveEdit: (item: TodoItem) => void;
  setEditDraft: (value: string) => void;
  setEditingId: (id: string | null) => void;
  openDetail: (
    id: string,
    tab?: "detail" | "subs" | "progress" | "meetings",
  ) => void;
  rowActions: (item: TodoItem, inMyDay: boolean) => ReactNode;
};

/**
 * One list row isolated behind React.memo: unrelated TodoPage state (search
 * box text, dialogs, drag hover on other rows) re-renders only the rows whose
 * copied props actually changed.
 */
const TodoListRow = memo(function TodoListRow({
  item,
  childTotal,
  childDone,
  ratio,
  due,
  dueLabel,
  inMyDay,
  canExpand,
  canDoubleExpand,
  expanded,
  expandLabel,
  editing,
  editDraft,
  busy,
  childViewHidden,
  draggable,
  dragDrop,
  dragging,
  dropLabel,
  onRowPointerDown,
  toggleParent,
  toggle,
  saveEdit,
  setEditDraft,
  setEditingId,
  openDetail,
  rowActions,
}: TodoListRowProps) {
  return (
    <li
      key={item.id}
      data-todo-id={item.id}
      data-todo-parent={item.parent_id ?? ""}
      data-todo-draggable={draggable ? "true" : undefined}
      data-todo-drop={dragDrop}
      data-todo-dragging={dragging ? "true" : undefined}
      data-window-drag-block
      className={"todo-row" + (item.done ? " done" : "")}
      onPointerDown={(e) => onRowPointerDown(e, item)}
      onMouseDown={
        canDoubleExpand
          ? (e) => {
              // Chromium starts word selection on the second mousedown,
              // before dblclick fires; cancel only that second press.
              if (e.detail > 1 && isTodoRowDoubleClickTarget(e.target))
                e.preventDefault();
            }
          : undefined
      }
      onDoubleClick={
        canDoubleExpand
          ? (e) => {
              if (!isTodoRowDoubleClickTarget(e.target)) return;
              e.preventDefault();
              toggleParent(item.id);
            }
          : undefined
      }
    >
      {canExpand && (
        <button
          type="button"
          className="todo-expand"
          aria-label={expandLabel}
          data-tip={expandLabel}
          aria-expanded={expanded}
          disabled={busy}
          onClick={() => toggleParent(item.id)}
        >
          {expanded ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
        </button>
      )}
      <button
        type="button"
        className="todo-check"
        aria-pressed={item.done}
        aria-label={item.done ? "标记为未完成" : "标记为已完成"}
        disabled={busy}
        onClick={() => toggle(item)}
      >
        {item.done && <Check size={13} />}
      </button>
      {editing ? (
        <form
          className="todo-edit"
          onSubmit={(e) => {
            e.preventDefault();
            saveEdit(item);
          }}
        >
          <input
            autoFocus
            aria-label="编辑待办内容"
            maxLength={TODO_TITLE_MAX}
            value={editDraft}
            onChange={(e) => setEditDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape") setEditingId(null);
            }}
          />
          <button type="submit" aria-label="保存标题" disabled={busy}>
            <Check size={13} />
          </button>
          <button
            type="button"
            aria-label="取消修改"
            onClick={() => setEditingId(null)}
          >
            <X size={13} />
          </button>
        </form>
      ) : (
        <div className="todo-body">
          <b>{item.title}</b>
          <small>
            {item.due_date && (
              <span className={"todo-due " + due}>
                {dueLabel}
              </span>
            )}
            {childTotal > 0 && (
              <span className="todo-child-count">
                {childDone}/{childTotal}
                {childViewHidden && " · 已隐藏"}
              </span>
            )}
            {item.tags.map((tag) => (
              <span key={tag} className="todo-tag">
                {tag}
              </span>
            ))}
          </small>
        </div>
      )}
      {childTotal > 0 && !editing && (
        <span className="todo-mini-bar" aria-hidden="true">
          <i style={{ width: `${ratio * 100}%` }} />
        </span>
      )}
      {dropLabel && <span className="todo-drop-label">松开设为子项</span>}
      {item.priority > 0 && (
        <span className={"todo-priority-dot p" + item.priority} />
      )}
      {!editing && (
        <>
          {/* With progress notes this button is the shortcut to the 进展
              tab, so its label says what it carries instead of "详情". */}
          {item.progress.length > 0 && (
            <button
              type="button"
              className="todo-open"
              aria-label={`查看 ${item.progress.length} 条进展`}
              onClick={() => openDetail(item.id, "progress")}
            >
              {item.progress.length} 条进展
            </button>
          )}
          {rowActions(item, inMyDay)}
        </>
      )}
    </li>
  );
});

type TodoTab =
  | "workbench"
  | "calendar"
  | "quadrants"
  | "list"
  | "archive"
  | "meetings";

// Global dialogs live at the TodoPage root instead of inside a tab branch so
// opening them never depends on which tab is active. Using one discriminated
// union also prevents two dialogs from being open (or stuck) at the same time.
type TodoDialog =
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
  const reviewTitleRef = useRef<HTMLHeadingElement>(null);
  const [tab, setTab] = useState<TodoTab>("workbench");
  const [items, setItems] = useState<TodoItem[]>([]);
  const [itemsLoaded, setItemsLoaded] = useState(false);
  // Completed and archived rows stay null until their view is opened; normal
  // views never fetch them. `summary` carries the counts those views need.
  const [completedItems, setCompletedItems] = useState<TodoItem[] | null>(null);
  const [completedLoading, setCompletedLoading] = useState(false);
  // Load failures stay distinct from "loaded and empty" so the carved views can
  // show an error with a retry button instead of claiming there is nothing.
  const [completedError, setCompletedError] = useState("");
  const [archivedItems, setArchivedItems] = useState<TodoItem[] | null>(null);
  const [archiveLoading, setArchiveLoading] = useState(false);
  const [archiveError, setArchiveError] = useState("");
  // While the open detail's family rows are being fetched, convergence must not
  // treat a row that is missing from the loaded lists as deleted (for example
  // a finished todo opened from a meeting link).
  const detailFamilyPendingRef = useRef(false);
  // Family rows fetched on demand for the open detail, bound to the detail id
  // they were resolved for so navigating to another detail never reads the
  // previous detail's snapshot.
  const [detailExtras, setDetailExtras] = useState<{
    forId: string;
    rows: TodoItem[];
  } | null>(null);
  // True while the open detail's finished children are being fetched; the
  // detail shows a loading hint instead of the "not loaded here" fallback.
  const [detailFamilyLoading, setDetailFamilyLoading] = useState(false);
  // Last resolved row of the open detail, kept while its fresh family loads so
  // completing the root (or its last child, which auto-completes it) does not
  // unmount the panel and drop its tab and unsaved drafts mid-refresh.
  const [detailSnapshot, setDetailSnapshot] = useState<TodoItem | null>(null);
  const [summary, setSummary] = useState<TodoSummary | null>(null);
  // The active list plus the opened family omit finished rows of other
  // parents, so parent limits read all-state counts from the summary.
  const parentCounts = useMemo(() => todoParentCounts(summary), [summary]);
  const [meetings, setMeetings] = useState<MeetingItem[]>([]);
  const [loading, setLoading] = useState(true);
  const [draft, setDraft] = useState("");
  const [cancelledQuickAddTokens, setCancelledQuickAddTokens] = useState<
    string[]
  >([]);
  const [quickAddJoinMyDay, setQuickAddJoinMyDay] = useState(false);
  const [createError, setCreateError] = useState("");
  const [query, setQuery] = useState("");
  const [error, setError] = useState("");
  // Load-time read-only / quarantine warnings for todos.json and
  // meetings.json: persistent and never dismissed by the user.
  const [storeWarnings, setStoreWarnings] = useState<StoreHealthWarning[]>([]);
  const [busy, setBusy] = useState(false);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editDraft, setEditDraft] = useState("");
  const [detailId, setDetailId] = useState<string | null>(null);
  const [detailBusy, setDetailBusy] = useState(false);
  // Set when the todo detail jumps to a linked meeting occurrence: the
  // meetings tab opens that occurrence's editor once and then clears it.
  const [openMeetingTarget, setOpenMeetingTarget] = useState<{
    id: string;
    date: string;
  } | null>(null);
  const [dialog, setDialog] = useState<TodoDialog | null>(null);
  const [smartView, setSmartView] = useState<
    "all" | "today" | "important" | "planned" | "completed"
  >("all");
  const [sortBy, setSortBy] = useState<"smart" | "date" | "priority" | "title">(
    "smart",
  );
  const [detailTab, setDetailTab] = useState<
    "detail" | "subs" | "progress" | "meetings"
  >("detail");
  const [childView, setChildView] = useState(() =>
    service.todosDemo
      ? { mode: "all" as const }
      : parseChildView(localStorage.getItem(TODO_CHILD_VIEW_KEY)),
  );
  const [expandedParents, setExpandedParents] = useState<string[]>([]);
  const completedView = smartView === "completed";
  // Drag from a row's blank area: capture the pointer on the list once the
  // gesture passes a small threshold, show an insertion line between siblings
  // or highlight a new parent, and commit one write on release.
  const [todoDragUi, setTodoDragUi] = useState<TodoListDrag | null>(null);
  const [reorderStatus, setReorderStatus] = useState("");
  const todoDragRef = useRef<{
    id: string;
    pointerId: number;
    startX: number;
    startY: number;
    active: boolean;
    targetKey: string | null;
  } | null>(null);
  const todoDragUiRef = useRef<TodoListDrag | null>(null);
  const listRef = useRef<HTMLUListElement | null>(null);
  const rootDropRef = useRef<HTMLDivElement | null>(null);
  const itemsRef = useRef(items);
  useEffect(() => {
    itemsRef.current = items;
  }, [items]);
  const summaryRef = useRef(summary);
  useEffect(() => {
    summaryRef.current = summary;
  }, [summary]);
  const sortByRef = useRef(sortBy);
  sortByRef.current = sortBy;
  const setTodoDragUiIfChanged = useCallback((next: TodoListDrag | null) => {
    const prev = todoDragUiRef.current;
    if (
      prev === next ||
      (prev &&
        next &&
        prev.draggedId === next.draggedId &&
        prev.active === next.active &&
        prev.targetId === next.targetId &&
        prev.root === next.root &&
        prev.insertId === next.insertId &&
        prev.insertAfter === next.insertAfter)
    )
      return;
    todoDragUiRef.current = next;
    setTodoDragUi(next);
  }, []);
  const [savedFilters, setSavedFilters] = useState<TodoSavedFilter[]>(() =>
    service.todosDemo
      ? service.demoSavedFilters()
      : parseSavedFilters(localStorage.getItem(TODO_FILTER_KEY)),
  );
  const [filterView, setFilterView] = useState(() =>
    parseFilterView(localStorage.getItem(TODO_FILTER_VIEW_KEY)),
  );
  const [myDay, setMyDay] = useState<MyDayState>(() =>
    service.todosDemo
      ? service.demoMyDayState()
      : (parseMyDayState(localStorage.getItem(TODO_MY_DAY_KEY)) ??
        emptyMyDayState()),
  );
  const myDayRef = useRef(myDay);
  const storeMyDay = useCallback(
    (update: MyDayState | ((prev: MyDayState) => MyDayState)) => {
      const next =
        typeof update === "function" ? update(myDayRef.current) : update;
      myDayRef.current = next;
      setMyDay(next);
      if (service.todosDemo) return;
      try {
        localStorage.setItem(TODO_MY_DAY_KEY, formatMyDayState(next));
      } catch {
        // View preferences are optional; storage denial must not block the list.
      }
    },
    [],
  );
  // App re-renders at local midnight; recomputing now/todayKey on render lets
  // memoized views keyed by todayKey roll My Today into yesterday's leftovers
  // without waiting for a todo write.
  const now = new Date();
  const todayKey = todayKeyOf(now);
  const myDayView = useMemo(
    () => reconcileLoadedMyDay(myDay, items, itemsLoaded, now),
    [itemsLoaded, items, myDay, todayKey],
  );
  useEffect(() => {
    if (itemsLoaded && myDayView.changed) storeMyDay(myDayView.state);
  }, [itemsLoaded, myDayView, storeMyDay]);
  const myDayItems = useMemo(
    () => ({
      selected: myDaySelectedItems(items, myDayView.state.selectedIds),
      leftovers: myDaySelectedItems(items, myDayView.state.leftoverIds),
    }),
    [items, myDayView.state],
  );
  const myDaySelectedIds = useMemo(
    () => new Set(myDayView.state.selectedIds),
    [myDayView.state.selectedIds],
  );
  const [filterEditorError, setFilterEditorError] = useState("");
  const [reviewStep, setReviewStep] = useState<WeeklyReviewStep>("inbox");
  const [reviewDecisions, setReviewDecisions] = useState<
    WeeklyReviewDecision[]
  >([]);
  const [reviewNote, setReviewNote] = useState("");
  const [reviewChoice, setReviewChoice] = useState("");
  const [reviewTargetId, setReviewTargetId] = useState<string | null>(null);
  const [filterDraft, setFilterDraft] = useState<TodoSavedFilter>(() =>
    createSavedFilterDraft(),
  );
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
  const storeFilters = (next: TodoSavedFilter[]) => {
    setSavedFilters(next);
    if (service.todosDemo) return;
    try {
      localStorage.setItem(TODO_FILTER_KEY, formatSavedFilters(next));
    } catch {
      // View preferences are optional; storage denial must not block the list.
    }
  };
  const selectFilterView = (next: typeof filterView) => {
    setFilterView(next);
    if (service.todosDemo) return;
    try {
      localStorage.setItem(TODO_FILTER_VIEW_KEY, formatFilterView(next));
    } catch {
      // Ignore private-mode storage errors.
    }
  };
  const openFilterEditor = (saved?: TodoSavedFilter) => {
    setFilterEditorError("");
    setFilterDraft(
      saved
        ? (JSON.parse(JSON.stringify(saved)) as TodoSavedFilter)
        : createSavedFilterDraft(savedFilters.map((entry) => entry.id)),
    );
    setDialog({ kind: "filter-editor" });
  };
  const saveFilter = () => {
    const result = saveSavedFilter(savedFilters, filterDraft);
    if (!result.ok) {
      setFilterEditorError(result.error);
      return;
    }
    storeFilters(result.filters);
    selectFilterView({ type: "saved", id: result.saved.id });
    setDialog(null);
  };
  const openCreate = useCallback(() => {
    setCreateError("");
    setDialog({ kind: "create" });
  }, []);
  const closeCreate = useCallback(() => {
    // Mirror TodoMeetings: a save in flight owns the dialog until it settles,
    // otherwise a stale completion would clear or close a reopened dialog.
    if (busy) return;
    setCreateError("");
    setDraft("");
    setCancelledQuickAddTokens([]);
    setQuickAddJoinMyDay(false);
    setDialog(null);
  }, [busy]);

  const openDetail = useCallback(
    (
      id: string,
      tab: "detail" | "subs" | "progress" | "meetings" = "detail",
      seed?: TodoItem,
    ) => {
      setDetailTab(tab);
      setDetailId(id);
      setDetailBusy(false);
      // Keep the row already on hand as the snapshot so the panel does not close
      // while the new detail's family loads (for example a finished child opened
      // from its parent's 子项 tab, which only lived in the previous family rows).
      setDetailSnapshot(
        seed ??
          items.find((row) => row.id === id) ??
          detailExtras?.rows.find((row) => row.id === id) ??
          null,
      );
      // A resolved row handed over by a caller (a meeting-linked finished todo)
      // seeds the family copy immediately so the panel never flashes empty while
      // the authoritative subtree loads.
      setDetailExtras((prev) => {
        if (seed) {
          const rows = prev && prev.forId === id ? prev.rows : [];
          const nextRows = rows.some((row) => row.id === id)
            ? rows.map((row) => (row.id === id ? seed : row))
            : [...rows, seed];
          return { forId: id, rows: nextRows };
        }
        return prev && prev.forId === id ? prev : null;
      });
      // The family effect below decides whether this detail needs finished rows
      // (its own completed/archived children, or a linked completed/archived row
      // outside the active list); start in the loading state so the subs tab
      // never flashes the "not loaded here" fallback first.
      setDetailFamilyLoading(true);
    },
    [items, detailExtras],
  );
  // Jumping from a todo's linked meeting closes the todo detail, switches to
  // the meetings tab and hands that meeting occurrence to TodoMeetings
  // (one-shot).
  const openMeeting = (meeting: MeetingItem, occurrenceDate: string) => {
    setDetailId(null);
    setOpenMeetingTarget({ id: meeting.id, date: occurrenceDate });
    setTab("meetings");
  };
  const clearOpenMeeting = useCallback(() => setOpenMeetingTarget(null), []);

  const reload = useCallback(async (clearError = true) => {
    // Browser preview calls listTodos too: it returns deterministic fixtures
    // under ?demo=1, ?todos-demo=1 (or the todos-demo localStorage flag),
    // otherwise [] — so the same render path is exercised for visual
    // verification without touching desktop data. Only open rows are fetched;
    // the summary carries the counts completed/archived rows would otherwise
    // provide. Meetings load separately so a todo write never waits on them.
    try {
      const [todoResult, summaryResult, healthResult] =
        await Promise.allSettled([
          service.listTodos(),
          service.getTodoSummary(),
          service.getStoreHealth(),
        ]);
      if (todoResult.status === "fulfilled") {
        setItems(todoResult.value);
        setItemsLoaded(true);
      }
      if (summaryResult.status === "fulfilled")
        setSummary(summaryResult.value);
      // Store health is diagnostic only: a failed probe must never turn the
      // list into an error or clear a previously reported warning.
      if (healthResult.status === "fulfilled")
        setStoreWarnings(storeHealthWarnings(healthResult.value));
      const failure =
        todoResult.status === "rejected"
          ? todoResult
          : summaryResult.status === "rejected"
            ? summaryResult
            : null;
      if (failure) {
        setError(String(failure.reason));
        return false;
      }
      if (clearError) setError("");
      return true;
    } catch (e) {
      setError(String(e));
      return false;
    }
  }, []);

  const reloadMeetings = useCallback(async (clearError = true) => {
    try {
      setMeetings(await service.listMeetings());
      if (clearError) setError("");
      return true;
    } catch (e) {
      setError(String(e));
      return false;
    }
  }, []);

  useEffect(() => {
    // The list and meetings load independently on first paint so neither
    // blocks the other; any earlier error only clears when both succeeded.
    let cancelled = false;
    void Promise.all([reload(false), reloadMeetings(false)]).then(
      ([todosOk, meetingsOk]) => {
        if (cancelled) return;
        if (todosOk && meetingsOk) setError("");
        setLoading(false);
      },
    );
    return () => {
      cancelled = true;
    };
  }, [reload, reloadMeetings]);

  // Family rows belong to the detail they were fetched for: navigating to
  // another detail (for example a child row) must not reuse the previous
  // detail's snapshot.
  const familyExtras =
    detailExtras && detailExtras.forId === detailId
      ? detailExtras.rows
      : NO_TODO_ROWS;

  // The main list only carries open rows, but the detail's 子项 tab shows
  // completed and archived children too (and drag-reorder needs every sibling
  // id). Resolve the open detail's family on demand whenever the summary says
  // finished children exist, a count drifted after a write, or the detail row
  // is no longer active (e.g. a completed todo linked from a meeting).
  // Closing the detail drops the family copy so a later detail can never read
  // stale rows from an earlier one. `detailExtras` is intentionally not a
  // dependency: loading the family must not loop.
  useEffect(() => {
    if (!detailId) {
      detailFamilyPendingRef.current = false;
      setDetailExtras((prev) => (prev === null ? prev : null));
      setDetailSnapshot((prev) => (prev === null ? prev : null));
      setDetailFamilyLoading(false);
      return;
    }
    const missingFromActive = !items.some((row) => row.id === detailId);
    if (
      !missingFromActive &&
      !todoDetailNeedsFamily(detailId, items, familyExtras, summary)
    ) {
      detailFamilyPendingRef.current = false;
      setDetailFamilyLoading(false);
      return;
    }
    let cancelled = false;
    detailFamilyPendingRef.current = true;
    setDetailFamilyLoading(true);
    void service
      .getTodoSubtrees([detailId])
      .then((fetched) => {
        if (cancelled) return;
        if (!fetched.some((row) => row.id === detailId)) {
          // The row disappeared before the family could load: surface the
          // failure and drop the stale panel instead of leaving a blank one.
          setError("待办详情加载失败：未找到该待办");
          setDetailId(null);
          setDetailExtras((prev) => (prev === null ? prev : null));
          return;
        }
        setDetailExtras((prev) =>
          prev &&
          prev.forId === detailId &&
          JSON.stringify(prev.rows) === JSON.stringify(fetched)
            ? prev
            : { forId: detailId, rows: fetched },
        );
      })
      .catch((e) => {
        if (!cancelled) {
          setError(String(e));
          setDetailId(null);
          setDetailExtras((prev) => (prev === null ? prev : null));
        }
      })
      .finally(() => {
        if (!cancelled) {
          detailFamilyPendingRef.current = false;
          setDetailFamilyLoading(false);
        }
      });
    return () => {
      cancelled = true;
      detailFamilyPendingRef.current = false;
    };
  }, [detailId, items, summary]);

  // A detail only stays open while a refreshed source still holds it: an id
  // that left the active, completed and archived lists must not be resurrected
  // later by a stale cache. A freshly loaded family copy is authoritative for
  // finished or archived rows the loaded lists do not carry yet (for example a
  // completed todo opened from a meeting link), while a family fetch in flight
  // is skipped until it settles.
  useEffect(() => {
    if (!detailId || detailFamilyLoading || detailFamilyPendingRef.current)
      return;
    const kept = decideDetailAfterReload(
      detailId,
      items,
      completedItems,
      archivedItems,
      familyExtras,
    );
    if (kept === detailId) return;
    if (
      detailExtras &&
      detailExtras.forId === detailId &&
      detailExtras.rows.some((row) => row.id === detailId)
    )
      return;
    setDetailId(null);
    setDetailExtras((prev) => (prev === null ? prev : null));
  }, [
    detailId,
    items,
    completedItems,
    archivedItems,
    detailExtras,
    familyExtras,
    detailFamilyLoading,
  ]);

  const loadCompleted = useCallback(async () => {
    setCompletedLoading(true);
    setCompletedError("");
    try {
      setCompletedItems(await service.listCompletedTodos());
      return true;
    } catch (e) {
      setCompletedError(String(e));
      setError(String(e));
      return false;
    } finally {
      setCompletedLoading(false);
    }
  }, []);

  const loadArchive = useCallback(async () => {
    setArchiveLoading(true);
    setArchiveError("");
    try {
      setArchivedItems(await service.listArchivedTodos());
      return true;
    } catch (e) {
      setArchiveError(String(e));
      setError(String(e));
      return false;
    } finally {
      setArchiveLoading(false);
    }
  }, []);

  // Completed rows load only while the completed smart view is active. The
  // archive list is fetched only from openArchive (clicking the archive tab or
  // archiving completed rows), never on mount or from the normal page load.
  useEffect(() => {
    if (tab === "list" && smartView === "completed") void loadCompleted();
  }, [tab, smartView, loadCompleted]);
  const openArchive = useCallback(() => {
    if (tab !== "archive") {
      setTab("archive");
      void loadArchive();
    }
  }, [tab, loadArchive]);

  // Child components (detail, meeting editor) call this after a write with the
  // data domain they changed: meeting operations only reload meetings, while
  // todo writes reload the visible todo caches and drop stale detail family
  // rows so the detail refetches the row it shows.
  const refreshCurrent = useCallback(
    async (scope: "todos" | "meetings" = "todos") => {
      if (scope === "meetings") {
        await reloadMeetings();
        return;
      }
      const reloaded = await reload();
      if (!reloaded) return;
      setDetailExtras((prev) => (prev === null ? prev : null));
      if (archivedItems !== null || tab === "archive") await loadArchive();
      if (
        completedItems !== null ||
        (tab === "list" && smartView === "completed")
      )
        await loadCompleted();
    },
    [
      reload,
      reloadMeetings,
      loadArchive,
      loadCompleted,
      tab,
      smartView,
      archivedItems,
      completedItems,
    ],
  );

  const run = useCallback(
    async (fn: () => Promise<unknown>): Promise<boolean> => {
      setBusy(true);
      setError("");
      try {
        await fn();
        await refreshCurrent();
        return true;
      } catch (e) {
        setError(String(e));
        return false;
      } finally {
        setBusy(false);
      }
    },
    [refreshCurrent],
  );

  const moveTodoToParent = useCallback(
    async (id: string, parentId: string | null): Promise<boolean> => {
      const moved = itemsRef.current.find((entry) => entry.id === id);
      const target = parentId
        ? itemsRef.current.find((entry) => entry.id === parentId)
        : null;
      const ok = await run(() =>
        service.updateTodo(id, { parent_id: parentId }),
      );
      if (ok) {
        if (parentId) {
          setExpandedParents((prev) =>
            prev.includes(parentId) ? prev : [...prev, parentId],
          );
          onToast?.(
            target
              ? `已移动到「${target.title}」下：${moved?.title ?? "待办"}`
              : `已修改父项：${moved?.title ?? "待办"}`,
          );
        } else {
          onToast?.(`已设为顶层待办：${moved?.title ?? "待办"}`);
        }
      }
      return ok;
    },
    [run, onToast],
  );

  // Move a row before/after a sibling and persist the sibling group's order.
  // The normal list loads active rows only, so a child group with finished
  // siblings fetches its family first: the store rejects a partial order.
  const commitSiblingReorder = useCallback(
    async (
      draggedId: string,
      targetId: string,
      position: "before" | "after",
    ) => {
      const dragged = itemsRef.current.find((entry) => entry.id === draggedId);
      const target = itemsRef.current.find((entry) => entry.id === targetId);
      if (!dragged || !target || dragged.parent_id !== target.parent_id) return;
      const parentId = dragged.parent_id;
      void run(async () => {
        let siblings: string[];
        if (parentId === null) {
          siblings = itemsRef.current
            .filter((entry) => !entry.parent_id)
            .sort(compareTodoBySavedOrder)
            .map((entry) => entry.id);
        } else {
          const active = itemsRef.current
            .filter((entry) => entry.parent_id === parentId)
            .sort(compareTodoBySavedOrder);
          const total = summaryRef.current?.children[parentId]?.total;
          if (total === active.length) {
            siblings = active.map((entry) => entry.id);
          } else {
            const family = await service.getTodoSubtrees([parentId]);
            siblings = family
              .filter((entry) => entry.parent_id === parentId)
              .sort(compareTodoBySavedOrder)
              .map((entry) => entry.id);
          }
        }
        const next = reorderIdsByPosition(
          siblings,
          draggedId,
          targetId,
          position,
        );
        if (next.every((id, index) => id === siblings[index])) return;
        if (parentId === null) await service.reorderTopLevelTodos(next);
        else await service.reorderTodoChildren(parentId, next);
        const at = next.indexOf(draggedId);
        setReorderStatus(
          `已将「${dragged.title}」移到第 ${at + 1} 项，共 ${next.length} 项`,
        );
      });
    },
    [run],
  );

  const finishTodoDrag = useCallback(
    (commit: boolean) => {
      const drag = todoDragRef.current;
      const ui = todoDragUiRef.current;
      const list = listRef.current;
      todoDragRef.current = null;
      setTodoDragUiIfChanged(null);
      if (list && drag) {
        try {
          if (list.hasPointerCapture(drag.pointerId))
            list.releasePointerCapture(drag.pointerId);
        } catch {
          // Capture may already be released by the browser.
        }
      }
      if (!commit || !drag || !ui?.active) return;
      if (ui.insertId) {
        void commitSiblingReorder(
          drag.id,
          ui.insertId,
          ui.insertAfter ? "after" : "before",
        );
        return;
      }
      // Releasing over empty space is a cancel; only the root drop zone means
      // "move to top level".
      if (!ui.root && ui.targetId === null) return;
      const drop = resolveTodoParentDrop(
        itemsRef.current,
        drag.id,
        ui.root ? null : ui.targetId,
        parentCounts,
      );
      if (!drop) return;
      void moveTodoToParent(drop.itemId, drop.parentId);
    },
    [
      commitSiblingReorder,
      moveTodoToParent,
      parentCounts,
      setTodoDragUiIfChanged,
    ],
  );

  // Window listeners see the whole gesture even when pointer capture retargets
  // events to the list or the WebView retargets them.
  useEffect(() => {
    const onMove = (event: PointerEvent) => {
      const drag = todoDragRef.current;
      const list = listRef.current;
      if (!drag || !list || drag.pointerId !== event.pointerId) return;
      if (
        !drag.active &&
        Math.hypot(event.clientX - drag.startX, event.clientY - drag.startY) < 4
      )
        return;
      if (!drag.active) {
        drag.active = true;
        // Capture only once the gesture is a real drag: capturing on
        // pointerdown would retarget the click/double-click on the row.
        try {
          if (!list.hasPointerCapture(event.pointerId))
            list.setPointerCapture(event.pointerId);
        } catch {
          // Capture can be refused once the pointer is gone; the window
          // listeners still see the gesture.
        }
      }
      event.preventDefault();
      const hit = document.elementFromPoint(event.clientX, event.clientY);
      let root = false;
      let targetId: string | null = null;
      let insertId: string | null = null;
      let insertAfter = false;
      if (hit && rootDropRef.current?.contains(hit)) {
        root = true;
      } else {
        const row = hit?.closest?.("li.todo-row[data-todo-id]") as
          | HTMLElement
          | null;
        const rowId =
          row && list.contains(row) ? (row.dataset.todoId ?? null) : null;
        if (row && rowId && rowId !== drag.id) {
          const dragged = itemsRef.current.find(
            (entry) => entry.id === drag.id,
          );
          const sameParent =
            (row.dataset.todoParent ?? "") === (dragged?.parent_id ?? "");
          const rect = row.getBoundingClientRect();
          const zone =
            sameParent && sortByRef.current === "smart"
              ? todoRowDropZone(event.clientY, rect.top, rect.height)
              : "child";
          if (zone === "before" || zone === "after") {
            insertId = rowId;
            insertAfter = zone === "after";
          } else {
            targetId = rowId;
          }
        }
      }
      // Only re-validate when the hovered row or zone changes; pointermove
      // fires often and the parent checks walk the whole list.
      const targetKey = `${root ? "root" : ""}|${insertId ?? ""}|${
        insertId && insertAfter ? "after" : "before"
      }|${targetId ?? ""}`;
      if (drag.targetKey === targetKey) return;
      drag.targetKey = targetKey;
      const drop = root
        ? resolveTodoParentDrop(itemsRef.current, drag.id, null, parentCounts)
        : targetId !== null
          ? resolveTodoParentDrop(
              itemsRef.current,
              drag.id,
              targetId,
              parentCounts,
            )
          : null;
      setTodoDragUiIfChanged({
        draggedId: drag.id,
        active: true,
        targetId: !root && drop !== null ? targetId : null,
        root: root && drop !== null,
        insertId,
        insertAfter: insertId !== null && insertAfter,
      });
    };
    const onUp = (event: PointerEvent) => {
      const drag = todoDragRef.current;
      if (!drag || drag.pointerId !== event.pointerId) return;
      // A plain click on the row must still reach its expand/double-click
      // handler; only a real drag swallows the release.
      if (drag.active) event.preventDefault();
      finishTodoDrag(true);
    };
    // In WebView2 a native gesture can emit pointercancel before pointerup;
    // treat it as a release so slight movement never drops a drag.
    const onCancel = (event: PointerEvent) => {
      const drag = todoDragRef.current;
      if (!drag || drag.pointerId !== event.pointerId) return;
      finishTodoDrag(true);
    };
    const onBlur = () => finishTodoDrag(true);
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
  }, [finishTodoDrag, parentCounts, setTodoDragUiIfChanged]);

  const quickAdd = useMemo(
    () =>
      cancelledQuickAddTokens.length
        ? parseQuickAdd(draft, new Date(), cancelledQuickAddTokens)
        : parseQuickAdd(draft),
    [draft, cancelledQuickAddTokens],
  );
  const quickAddTokens: QuickAddToken[] = quickAdd.ok ? quickAdd.tokens : [];
  const quickAddCanJoinMyDay = quickAdd.ok && !quickAdd.patch.due_date;
  const quickAddHint =
    draft.trim() && quickAdd.ok
      ? formatQuickAddPreview(quickAdd.preview)
      : "支持“明天 15:00 !高 #工作”“每周一”“每月”等快捷写法";

  const add = () => {
    if (busy) return;
    if (!quickAdd.ok) {
      setCreateError(quickAdd.error);
      return;
    }
    // Clear the box only after the write landed: a failed save keeps the text
    // the user just typed instead of dropping it on the floor.
    if (!quickAddCanJoinMyDay && quickAddJoinMyDay) setQuickAddJoinMyDay(false);
    const joinMyDay = quickAddJoinMyDay && quickAddCanJoinMyDay;
    setBusy(true);
    setCreateError("");
    void service
      .createTodo(quickAddToTodoInput(quickAdd.patch))
      .then((created) => {
        setDraft("");
        setQuickAddJoinMyDay(false);
        setCancelledQuickAddTokens([]);
        setDialog(null);
        return reload().then(() => {
          if (joinMyDay && canJoinMyDay(created))
            storeMyDay((prev) => toggleMyDaySelection(prev, created.id));
        });
      })
      .catch((e) => setCreateError(String(e)))
      .finally(() => setBusy(false));
  };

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

  const stats = todoStats(items, now);
  // Active rows first, then the open detail's freshly fetched family rows, then
  // the completed/archived view caches, so detail/delete can find them.
  const byId = useMemo(() => {
    const map = new Map(items.map((i) => [i.id, i]));
    for (const list of [
      familyExtras,
      archivedItems ?? [],
      completedItems ?? [],
    ])
      for (const item of list) if (!map.has(item.id)) map.set(item.id, item);
    return map;
  }, [items, familyExtras, completedItems, archivedItems]);
  const liveDetail = detailId ? (byId.get(detailId) ?? null) : null;
  const detail =
    liveDetail ??
    (detailSnapshot && detailSnapshot.id === detailId ? detailSnapshot : null);
  useEffect(() => {
    if (liveDetail) setDetailSnapshot(liveDetail);
  }, [liveDetail]);
  const draggingTodo = todoDragUi
    ? (byId.get(todoDragUi.draggedId) ?? null)
    : null;
  // The open detail sees every row of its family: active rows plus the family
  // rows resolved for the detail (its ancestors and subtree). Whole-table
  // completed/archived caches stay out so a stale cache cannot resurrect a
  // deleted child or revert a fresh row. The main list keeps reading `items`
  // only, so finished children stay hidden there.
  const detailItems = useMemo(
    () =>
      detail
        ? mergeTodoDetailRows(items, familyExtras, detail)
        : items,
    [detail, items, familyExtras],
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

  const onRowPointerDown = (
    event: ReactPointerEvent<HTMLLIElement>,
    item: TodoItem,
  ) => {
    if (
      event.button !== 0 ||
      busy ||
      completedView ||
      editingId === item.id ||
      todoDragRef.current ||
      !isTodoRowDragTarget(event.target)
    )
      return;
    const list = listRef.current;
    if (!list) return;
    todoDragRef.current = {
      id: item.id,
      pointerId: event.pointerId,
      startX: event.clientX,
      startY: event.clientY,
      active: false,
      targetKey: null,
    };
    setTodoDragUiIfChanged({
      draggedId: item.id,
      active: false,
      targetId: null,
      root: false,
      insertId: null,
      insertAfter: false,
    });
  };

  // The handler declaration stays inline (drag tests anchor on it); this memo
  // wrapper gives the rows a stable prop reference across unrelated renders.
  const onRowPointerDownRef = useRef(onRowPointerDown);
  onRowPointerDownRef.current = onRowPointerDown;
  const rowPointerDown = useCallback(
    (event: ReactPointerEvent<HTMLLIElement>, item: TodoItem) =>
      onRowPointerDownRef.current(event, item),
    [],
  );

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

  // Normal views render active rows; the completed view swaps in its on-demand
  // rows without touching the active list state.
  const listSource = completedView ? (completedItems ?? []) : items;
  const completedViewState = resolveListLoadState({
    loading: completedLoading,
    loaded: completedItems !== null,
    error: completedError,
    count: listSource.length,
  });
  const searched = useMemo(
    () => filterTodos(listSource, query),
    [listSource, query],
  );
  const activeFilter =
    filterView.type === "saved"
      ? (savedFilters.find((entry) => entry.id === filterView.id) ?? null)
      : null;
  const visible = useMemo(() => {
    const today = todayKey;
    const base = activeFilter
      ? searched.filter((item) => matchesSavedFilter(activeFilter, item, now))
      : searched;
    switch (smartView) {
      case "today":
        return base.filter((i) =>
          matchesTodaySmartView(i, today, myDaySelectedIds),
        );
      case "important":
        return base.filter(isImportantTodo);
      case "planned":
        return base.filter((i) => Boolean(i.due_date));
      default:
        return base;
    }
  }, [searched, smartView, activeFilter, myDaySelectedIds, todayKey]);
  const ordered = useMemo(() => {
    const copy = [...visible];
    if (sortBy === "date") {
      copy.sort(
        (a, b) =>
          (a.due_date ?? "9999").localeCompare(b.due_date ?? "9999") ||
          (a.due_time ?? "").localeCompare(b.due_time ?? ""),
      );
    } else if (sortBy === "priority") {
      copy.sort((a, b) => b.priority - a.priority);
    } else if (sortBy === "title") {
      copy.sort((a, b) => a.title.localeCompare(b.title, "zh-CN"));
    }
    return copy;
  }, [visible, sortBy]);
  // Normal views only ever receive open rows; completed rows come from the
  // completed view and archived rows from the archive tab. Finished children of
  // an open parent stay out of this tree and are reflected through `summary`
  // counts instead.
  const { tree, nestedRoots } = useMemo(() => {
    const forest = buildTodoTreeNested(ordered);
    const nestedRoots = new Map(
      forest.map((node): [string, TodoNode] => [node.item.id, node]),
    );
    // Mirror the flat grouping from the same forest instead of rebuilding it
    // through `const tree = buildTodoTree(ordered)` a second time.
    const tree = forest.map(({ item, children }) => ({
      parent: item,
      children: children.map((child) => child.item),
    }));
    return { tree, nestedRoots };
  }, [ordered]);
  const completedRoots = useMemo(
    () =>
      buildTodoTree(
        [...(completedItems ?? [])].sort((a, b) =>
          (b.done_at ?? "").localeCompare(a.done_at ?? ""),
        ),
      ).map(({ parent }) => parent),
    [completedItems],
  );
  const archiveRoots = useMemo(
    () =>
      buildTodoTree(
        [...(archivedItems ?? [])].sort((a, b) =>
          (b.done_at ?? "").localeCompare(a.done_at ?? ""),
        ),
      ).map(({ parent }) => parent),
    [archivedItems],
  );
  const activeRootIds = useMemo(
    () => ordered.filter((i) => !i.parent_id).map((i) => i.id),
    [ordered],
  );
  const completedRootIds = useMemo(
    () => completedRoots.map((item) => item.id),
    [completedRoots],
  );
  const archiveRootIds = useMemo(
    () => archiveRoots.map((item) => item.id),
    [archiveRoots],
  );
  const detailNav = detailNavState(
    detail,
    activeRootIds,
    completedRootIds,
    archiveRootIds,
  );

  const reviewData = useMemo<WeeklyReview>(
    () =>
      dialog?.kind === "review"
        ? weeklyReview(items, new Date())
        : {
            start: "",
            end: "",
            completed: [],
            overdue: [],
            stale: [],
            load: { totalMinutes: 0, taskCount: 0, byDay: [] },
          },
    [dialog?.kind, items],
  );
  const reviewSteps: { key: WeeklyReviewStep; label: string }[] = [
    { key: "inbox", label: "1 整理收集箱" },
    { key: "overdue", label: "2 处理逾期" },
    { key: "stale", label: "3 推进停滞" },
    { key: "load", label: "4 检查负荷" },
    { key: "next_week", label: "5 下周重点" },
  ];
  const reviewChoiceOptions: Record<WeeklyReviewStep, string[]> = {
    inbox: ["归类", "安排日期", "删除"],
    overdue: ["补做", "改真实截止", "取消截止"],
    stale: ["补下一步", "重新安排", "放弃"],
    load: ["减少安排", "保持", "拆分任务"],
    next_week: ["选为重点", "保持", "移到下周"],
  };
  const reviewTargets: Record<WeeklyReviewStep, TodoItem[]> = useMemo(() => {
    if (dialog?.kind !== "review")
      return {
        inbox: [],
        overdue: [],
        stale: [],
        load: [],
        next_week: [],
      };
    return {
      inbox: items.filter(
        (item) => !item.parent_id && !item.due_date && !item.done,
      ),
      overdue: reviewData.overdue,
      stale: reviewData.stale,
      load: items.filter(
        (item) =>
          item.due_date &&
          item.due_date >= reviewData.start &&
          item.due_date <= reviewData.end &&
          (item.duration_minutes ?? 0) > 0,
      ),
      next_week: items.filter(
        (item) => !item.parent_id && isImportantTodo(item) && !item.done,
      ),
    };
  }, [dialog?.kind, items, reviewData]);
  const reviewTargetButton = (target: TodoItem) => {
    const selected = reviewTargetId === target.id;
    return (
      <li key={target.id}>
        <button
          type="button"
          className="todo-review-target"
          aria-pressed={selected}
          aria-label={`${selected ? "取消选择" : "选择"}回顾对象：${target.title}`}
          onClick={() => setReviewTargetId(selected ? null : target.id)}
        >
          <span className="todo-body">
            <b>{target.title}</b>
            {target.due_date && <small>{formatDueLabel(target)}</small>}
          </span>
          {selected && <span className="todo-review-selected">已选择</span>}
        </button>
      </li>
    );
  };

  const recordReviewDecision = () => {
    if (!reviewChoice) return;
    setReviewDecisions((prev) => [
      ...prev,
      {
        id: `${Date.now()}-${prev.length}`,
        at: new Date().toISOString(),
        step: reviewStep,
        targetId: reviewTargetId,
        decision: reviewChoice,
        note: reviewNote.trim(),
      },
    ]);
    setReviewTargetId(null);
    setReviewNote("");
    setReviewChoice("");
  };

  const listTabShortcut = useCallback(
    (action: "add" | "search" | "previous" | "next" | "clear") => {
      setTab("list");
      if (action === "add") {
        openCreate();
        return;
      }
      if (action === "search") {
        window.requestAnimationFrame(() => searchRef.current?.focus());
        return;
      }
      if (action === "clear") {
        selectFilterView({ type: "all" });
        setSmartView("all");
        setQuery("");
        return;
      }
      const index = ordered.findIndex((i) => i.id === detailId);
      if (index < 0) return;
      const target =
        action === "previous" ? ordered[index - 1] : ordered[index + 1];
      if (target) openDetail(target.id);
    },
    [ordered, detailId, selectFilterView, openCreate, openDetail],
  );

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey) return;
      const target = e.target as HTMLElement | null;
      if (
        target &&
        (target.isContentEditable ||
          target.closest(
            "input, textarea, select, dialog, [role='dialog'], [contenteditable]",
          ))
      )
        return;
      // A portaled dropdown menu owns the keys while open: the trigger button
      // receives focus outside the menu DOM, so closest() alone misses it.
      if (
        document.querySelector(".app-sort-menu.portal, [role='listbox']")
      )
        return;
      if (detail || dialog) return;
      if (e.key === "a" || e.key === "A") {
        e.preventDefault();
        listTabShortcut("add");
      } else if (e.key === "/") {
        e.preventDefault();
        listTabShortcut("search");
      } else if (e.key === "j" || e.key === "J") {
        e.preventDefault();
        listTabShortcut("next");
      } else if (e.key === "k" || e.key === "K") {
        e.preventDefault();
        listTabShortcut("previous");
      } else if (e.key === "0") {
        e.preventDefault();
        listTabShortcut("clear");
      } else if (e.key === "r" || e.key === "R") {
        e.preventDefault();
        setTab("list");
        setDialog({ kind: "review" });
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [detail, dialog, listTabShortcut]);

  const completedCount =
    summary?.completed ??
    completedItems?.filter((item) => item.done && !item.archived).length ??
    0;
  const archivedCount = summary?.archived ?? archivedItems?.length ?? 0;
  const hiddenSummary = [
    completedCount > 0 ? `已完成的 ${completedCount} 条待办在「已完成」里` : "",
    archivedCount > 0 ? `已归档的 ${archivedCount} 条待办在「归档」里` : "",
  ]
    .filter(Boolean)
    .join("，");
  const archiveCompleted = async () => {
    if (busy || completedCount === 0) return;
    setBusy(true);
    setError("");
    try {
      const count = await service.archiveCompletedTodos();
      await reload();
      setCompletedItems(null);
      setArchivedItems(null);
      openArchive();
      if (count > 0) onToast?.(`已归档 ${count} 条已完成待办`);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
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
        <TodoModal
          aria-label="周回顾"
          className="todo-review-dialog"
          initialFocusRef={reviewTitleRef}
          onClose={() => setDialog(null)}
        >
          <div className="dialog-heading">
            <h2 ref={reviewTitleRef} tabIndex={-1}>周回顾</h2>
            <button
              type="button"
              className="icon-button"
              aria-label="关闭周回顾"
              onClick={() => setDialog(null)}
            >
              <X size={14} />
            </button>
          </div>
          <p className="todo-filter-note">
            {reviewData.start} ~ {reviewData.end} ·
            手动整理与决定，不写入待办内容。
          </p>
          <div
            className="todo-review-steps"
            role="tablist"
            aria-label="回顾步骤"
          >
            {reviewSteps.map((step) => (
              <button
                key={step.key}
                type="button"
                role="tab"
                aria-selected={reviewStep === step.key}
                className={reviewStep === step.key ? "selected" : ""}
                onClick={() => {
                  setReviewStep(step.key);
                  setReviewChoice("");
                  setReviewTargetId(null);
                }}
              >
                {step.label}
              </button>
            ))}
          </div>
          <div className="todo-review-body" role="tabpanel">
            {reviewStep === "load" ? (
              <>
                <p>
                  本周估时{" "}
                  {Math.round((reviewData.load.totalMinutes / 60) * 10) / 10}{" "}
                  小时， 共 {reviewData.load.taskCount} 项带估时任务。
                </p>
                <div className="todo-review-load">
                  {reviewData.load.byDay.map((day) => (
                    <span
                      key={day.date}
                      aria-label={`${day.date} · ${day.minutes} 分钟`}
                      data-tip={`${day.date} · ${day.minutes} 分钟`}
                    >
                      <i>{day.date.slice(5)}</i>
                      <b
                        style={{
                          height: `${Math.min(100, day.minutes / 3)}%`,
                        }}
                      />
                    </span>
                  ))}
                </div>
                <div
                  className="todo-review-targets"
                  role="group"
                  aria-label="选择本周估时任务"
                >
                  <ul className="todo-list">
                    {reviewTargets.load.slice(0, 8).map(reviewTargetButton)}
                  </ul>
                </div>
              </>
            ) : (
              <>
                <p>
                  {reviewStep === "inbox"
                    ? `${reviewTargets.inbox.length} 项未安排任务等待整理。`
                    : reviewStep === "overdue"
                      ? `${reviewTargets.overdue.length} 项逾期，截止日不会被回顾改动。`
                      : reviewStep === "stale"
                        ? `${reviewTargets.stale.length} 项超过 14 天没有新进展。`
                        : `${reviewTargets.next_week.length} 项高优先级任务可成为下周重点。`}
                </p>
                <ul className="todo-list">
                  {reviewTargets[reviewStep]
                    .slice(0, 8)
                    .map(reviewTargetButton)}
                </ul>
              </>
            )}
            <label className="todo-review-choice">
              本步决定
              <DropdownSelect
                ariaLabel="回顾决定"
                value={reviewChoice}
                options={[
                  { value: "", label: "请选择" },
                  ...reviewChoiceOptions[reviewStep].map((choice) => ({
                    value: choice,
                    label: choice,
                  })),
                ]}
                onChange={setReviewChoice}
              />
            </label>
            <label className="todo-review-note">
              备注（可选）
              <input
                aria-label="回顾备注"
                value={reviewNote}
                onChange={(e) => setReviewNote(e.target.value)}
              />
            </label>
            <button
              type="button"
              className="primary-button"
              disabled={!reviewChoice}
              onClick={recordReviewDecision}
            >
              记录决定
            </button>
          </div>
          {reviewDecisions.length > 0 && (
            <div className="todo-review-decisions" role="status">
              <b>本轮决定 {reviewDecisions.length} 条</b>
              {reviewDecisions.slice(-3).map((decision) => (
                <span key={decision.id}>
                  {
                    reviewSteps.find((step) => step.key === decision.step)
                      ?.label
                  }{" "}
                  · {decision.decision}
                  <span className="todo-review-decision-target">
                    {decision.targetId
                      ? (byId.get(decision.targetId)?.title ?? "已移除的对象")
                      : "未选择对象"}
                  </span>
                  {decision.note ? ` · ${decision.note}` : ""}
                </span>
              ))}
            </div>
          )}
        </TodoModal>
      )}

      {dialog?.kind === "filter-editor" && (
        <TodoModal
          aria-label="保存筛选"
          className="todo-filter-dialog"
          initialFocusRef={filterNameRef}
          onClose={() => setDialog(null)}
        >
          <div className="dialog-heading">
            <h2>保存筛选</h2>
            <button
              type="button"
              className="icon-button"
              aria-label="关闭筛选编辑"
              onClick={() => setDialog(null)}
            >
              <X size={14} />
            </button>
          </div>
          <p className="todo-filter-note">
            仅保存在本机浏览器视图设置中，不写入 todos.json。
          </p>
          <label className="todo-filter-name">
            <span>名称</span>
            <input
              ref={filterNameRef}
              aria-label="筛选名称"
              maxLength={TODO_FILTER_NAME_MAX}
              value={filterDraft.name}
              onChange={(e) =>
                setFilterDraft({ ...filterDraft, name: e.target.value })
              }
            />
          </label>
          <div className="todo-filter-match-row">
            <span className="todo-filter-label" id="todo-filter-match-label">
              条件组合
            </span>
            <div
              className="todo-filter-match"
              role="group"
              aria-labelledby="todo-filter-match-label"
            >
              {(
                [
                  { value: "all", label: "满足全部" },
                  { value: "any", label: "满足任一" },
                ] as const
              ).map((option) => (
                <button
                  key={option.value}
                  type="button"
                  aria-pressed={filterDraft.match === option.value}
                  className={
                    filterDraft.match === option.value ? "selected" : ""
                  }
                  onClick={() =>
                    setFilterDraft({
                      ...filterDraft,
                      match: option.value,
                    })
                  }
                >
                  {option.label}
                </button>
              ))}
            </div>
          </div>
          <div className="todo-filter-conditions">
            {filterDraft.conditions.map((condition, index) => {
              const operators = SAVED_FILTER_OPERATORS[condition.field];
              const values = SAVED_FILTER_VALUES[condition.field];
              const needsValue =
                condition.operator !== "is_empty" &&
                condition.operator !== "not_empty";
              const changeCondition = (patch: Partial<typeof condition>) => {
                const next = [...filterDraft.conditions];
                next[index] = { ...condition, ...patch };
                setFilterDraft({ ...filterDraft, conditions: next });
              };
              return (
                <div
                  key={index}
                  className={`todo-filter-condition${
                    needsValue ? "" : " no-value"
                  }`}
                >
                  <DropdownSelect
                    ariaLabel={`第 ${index + 1} 条筛选字段`}
                    value={condition.field}
                    options={Object.keys(SAVED_FILTER_OPERATORS).map(
                      (field) => ({
                        value: field,
                        label: {
                          title: "标题",
                          notes: "备注",
                          tags: "标签",
                          priority: "优先级",
                          due_date: "截止日期",
                          status: "状态",
                        }[field as TodoSavedFilterField],
                      }),
                    )}
                    onChange={(field) => {
                      const nextField = field as TodoSavedFilterField;
                      const nextOperator =
                        SAVED_FILTER_OPERATORS[nextField][0].value;
                      changeCondition({
                        field: nextField,
                        operator: nextOperator,
                        value: undefined,
                      });
                    }}
                  />
                  <DropdownSelect
                    ariaLabel={`第 ${index + 1} 条筛选比较`}
                    value={condition.operator}
                    options={operators}
                    onChange={(operator) =>
                      changeCondition({
                        operator: operator as TodoSavedFilterOperator,
                        value: undefined,
                      })
                    }
                  />
                  {needsValue && (
                    <div className="todo-filter-value">
                      {values.length ? (
                        <DropdownSelect
                          ariaLabel={`第 ${index + 1} 条筛选值`}
                          value={String(condition.value ?? "")}
                          options={values}
                          onChange={(value) =>
                            changeCondition({
                              value:
                                condition.field === "priority"
                                  ? Number(value)
                                  : value,
                            })
                          }
                        />
                      ) : (
                        <input
                          aria-label={`第 ${index + 1} 条筛选值`}
                          placeholder="输入关键词"
                          value={String(condition.value ?? "")}
                          onChange={(e) =>
                            changeCondition({ value: e.target.value })
                          }
                        />
                      )}
                    </div>
                  )}
                  <button
                    type="button"
                    className="icon-button"
                    aria-label={`删除第 ${index + 1} 条条件`}
                    disabled={filterDraft.conditions.length === 1}
                    onClick={() =>
                      setFilterDraft({
                        ...filterDraft,
                        conditions: filterDraft.conditions.filter(
                          (_, i) => i !== index,
                        ),
                      })
                    }
                  >
                    <Trash2 size={13} />
                  </button>
                </div>
              );
            })}
          </div>
          {filterEditorError && (
            <p className="error-text" role="alert">
              {filterEditorError}
            </p>
          )}
          <div className="todo-filter-actions">
            {filterDraft.id.trim() !== "" &&
              savedFilters.some((entry) => entry.id === filterDraft.id) && (
                <button
                  type="button"
                  className="secondary-button todo-filter-delete"
                  onClick={() => {
                    storeFilters(
                      savedFilters.filter(
                        (entry) => entry.id !== filterDraft.id,
                      ),
                    );
                    selectFilterView({ type: "all" });
                    setDialog(null);
                  }}
                >
                  删除筛选
                </button>
              )}
            <button
              type="button"
              className="secondary-button"
              disabled={
                filterDraft.conditions.length >= TODO_FILTER_CONDITIONS_MAX
              }
              onClick={() =>
                setFilterDraft({
                  ...filterDraft,
                  conditions: [
                    ...filterDraft.conditions,
                    { field: "title", operator: "contains", value: "" },
                  ],
                })
              }
            >
              添加条件
            </button>
            <button
              type="button"
              className="primary-button"
              onClick={saveFilter}
            >
              保存筛选
            </button>
          </div>
        </TodoModal>
      )}

      {dialog?.kind === "create" && (
        <TodoModal
          aria-label="新建待办"
          className="todo-create-dialog"
          initialFocusRef={composeRef}
          onClose={closeCreate}
        >
          <div className="dialog-heading">
            <h2>新建待办</h2>
            <button
              type="button"
              className="icon-button"
              aria-label="关闭新建待办"
              disabled={busy}
              onClick={closeCreate}
            >
              <X size={14} />
            </button>
          </div>
          {!service.desktop && !service.todosDemo && (
            <p className="todo-create-note">
              浏览器预览不会保存待办：请使用桌面端，或打开 ?demo=1 演示模式。
            </p>
          )}
          <form
            className="todo-compose todo-create-form"
            onSubmit={(e) => {
              e.preventDefault();
              add();
            }}
          >
            <div className="todo-compose-field">
              <input
                ref={composeRef}
                aria-label="新增待办"
                aria-describedby="todo-quick-add-hint"
                placeholder="要做什么？可写“明天 15:00 !高 #工作”"
                maxLength={TODO_TITLE_MAX}
                value={draft}
                disabled={!service.desktop && !service.todosDemo}
                onChange={(e) => {
                  setDraft(e.target.value);
                  setCancelledQuickAddTokens([]);
                  if (createError) setCreateError("");
                }}
              />
              <div
                id="todo-quick-add-hint"
                className="todo-quick-hint"
                role="status"
              >
                {quickAddHint}
              </div>
              {quickAddTokens.length > 0 && (
                <div
                  className="todo-quick-tokens"
                  aria-label="快速添加识别字段"
                >
                  {quickAddTokens.map((token) => (
                    <button
                      key={token.id}
                      type="button"
                      className="todo-quick-token"
                      aria-pressed={!token.cancelled}
                      aria-label={
                        token.cancelled
                          ? `恢复识别${token.label}`
                          : `取消识别${token.label}`
                      }
                      onClick={() =>
                        setCancelledQuickAddTokens((current) =>
                          current.includes(token.id)
                            ? current.filter((id) => id !== token.id)
                            : [...current, token.id],
                        )
                      }
                    >
                      {token.cancelled ? `恢复 ${token.label}` : token.label}
                    </button>
                  ))}
                </div>
              )}
            </div>
            {createError && (
              <p className="error-text todo-create-error" role="alert">
                {createError}
              </p>
            )}
            <div className="todo-create-actions">
              <label className="todo-quick-join">
                <input
                  type="checkbox"
                  checked={quickAddJoinMyDay}
                  disabled={
                    (!service.desktop && !service.todosDemo) ||
                    busy ||
                    !quickAddCanJoinMyDay
                  }
                  aria-label="保存并加入我的今天"
                  onChange={(e) => setQuickAddJoinMyDay(e.target.checked)}
                />
                保存并加入我的今天
              </label>
              <div className="todo-create-buttons">
                <button
                  type="button"
                  className="secondary-button"
                  disabled={busy}
                  onClick={closeCreate}
                >
                  取消
                </button>
                <button
                  type="submit"
                  className="primary-button"
                  disabled={
                    (!service.desktop && !service.todosDemo) ||
                    busy ||
                    !draft.trim()
                  }
                >
                  <Plus size={14} aria-hidden="true" />
                  添加
                </button>
              </div>
            </div>
          </form>
        </TodoModal>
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
