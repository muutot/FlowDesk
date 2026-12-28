import type {
  TodoChildStat,
  TodoItem,
  TodoPatch,
  TodoSummary,
} from "./types";

export const TODO_TITLE_MAX = 200;
export const TODO_NOTES_MAX = 2000;
export const TODO_TAG_MAX = 24;
export const TODO_TAGS_MAX = 8;
export const TODO_PROGRESS_MAX = 500;
/** Deepest a single todo tree may go, counting the top-level item as level 1. */
export const TODO_MAX_DEPTH = 5;
/** Mirrors the Rust store: at most this many direct children per parent. */
export const TODO_MAX_CHILDREN = 100;
/** Mirrors the Rust store: at most this many top-level rows. */
export const TODO_MAX_ITEMS = 500;
export const TODO_DEPTH_ERROR = "待办层级最多 5 层（含顶层）";
export const TODO_PARENT_LOOP_ERROR = "不能把待办移到它自己或它的子项下";
export const TODO_PARENT_MISSING_ERROR = "父待办不存在";
export const TODO_TOO_MANY_CHILDREN_ERROR = "同一父待办下最多 100 个子项";
export const TODO_REPEAT_CHILD_ERROR = "子项不支持独立重复规则";
export const TODO_CYCLE_ERROR = "待办文件存在循环引用";
export const TODO_FULL_ERROR = "待办数量已达上限 500 条";

/** Store-wide counts the partial detail row list cannot see. */
export type TodoParentCounts = {
  /** Direct children per parent, including completed and archived rows. */
  childTotals?: Record<string, Pick<TodoChildStat, "total">> | null;
  /** Top-level rows across all states, when known from the summary. */
  topLevelCount?: number | null;
};

/** Derive the parent picker's store-wide counts from the todo summary. */
export function todoParentCounts(
  summary: TodoSummary | null | undefined,
): TodoParentCounts | null {
  if (!summary) return null;
  let childRows = 0;
  for (const stat of Object.values(summary.children)) childRows += stat.total;
  const total = summary.active + summary.completed + summary.archived;
  return {
    childTotals: summary.children,
    topLevelCount: Math.max(0, total - childRows),
  };
}

/** Why the top-level option cannot take this todo, or null when it can. */
export function todoParentTopBlockedReason(
  item: TodoItem | null | undefined,
  counts?: TodoParentCounts | null,
): string | null {
  if (!item || item.parent_id == null) return null;
  const top = counts?.topLevelCount;
  if (top == null) return null;
  return top >= TODO_MAX_ITEMS ? TODO_FULL_ERROR : null;
}

/** Markdown export: one item per line, completion time as the only property.
 *  Todos use `-`, progress uses a timestamp-first `-` line at a deeper level;
 *  an inclusive YYYY-MM-DD range filters by creation/completion/progress. */
const padStamp = (value: number) => String(value).padStart(2, "0");

/** Accepts RFC 3339 stamps and the loose `YYYY-M-D H:m` form; always emits
 *  zero-padded `YYYY-MM-DD HH:MM` so one-digit inputs cannot leak through. */
function parseStamp(value: string | null | undefined): Date | null {
  if (!value) return null;
  const parsed = new Date(value);
  if (!Number.isNaN(parsed.getTime())) return parsed;
  const loose = value.match(
    /^(\d{4})-(\d{1,2})-(\d{1,2})[T ](\d{1,2}):(\d{1,2})/,
  );
  if (!loose) return null;
  const [, y, m, d, h, min] = loose;
  return new Date(Number(y), Number(m) - 1, Number(d), Number(h), Number(min));
}

function absoluteStamp(iso: string | null): string {
  const at = parseStamp(iso);
  if (!at) return "";
  return `${at.getFullYear()}-${padStamp(at.getMonth() + 1)}-${padStamp(at.getDate())} ${padStamp(at.getHours())}:${padStamp(at.getMinutes())}`;
}

export function formatTodosMarkdown(
  items: TodoItem[],
  range: { start: string; end: string } | null = null,
): string {
  const inRange = (value: string | null | undefined): boolean => {
    const day = localDay(value);
    return !!day && (!range || (day >= range.start && day <= range.end));
  };
  const lines = [
    "# 待办清单",
    range ? `范围：${range.start} ~ ${range.end}` : "范围：全部",
    "",
  ];
  const appendProgress = (item: TodoItem, depth: number) => {
    for (const note of item.progress
      .filter((note) => inRange(note.at))
      .sort((a, b) => a.at.localeCompare(b.at))) {
      lines.push(
        `${"  ".repeat(depth)}- ${absoluteStamp(note.at)}：${note.text}`,
      );
    }
  };
  const appendItem = (item: TodoItem, depth: number) => {
    const doneAt = inRange(item.done_at) ? absoluteStamp(item.done_at) : "";
    const suffix = doneAt ? `（完成时间：${doneAt}）` : "";
    lines.push(`${"  ".repeat(depth)}- ${item.title}${suffix}`);
    appendProgress(item, depth + 1);
  };
  const hasActivity = (item: TodoItem): boolean =>
    inRange(item.created_at) ||
    inRange(item.done_at) ||
    item.progress.some((note) => inRange(note.at));
  const subtreeHasActivity = (node: TodoNode): boolean =>
    hasActivity(node.item) || node.children.some(subtreeHasActivity);
  const appendNode = (node: TodoNode, depth: number) => {
    appendItem(node.item, depth);
    for (const child of node.children) {
      // A matching child keeps its ancestors as context, at every level.
      if (subtreeHasActivity(child)) appendNode(child, depth + 1);
    }
  };
  for (const root of buildTodoTreeNested(items)) {
    if (subtreeHasActivity(root)) appendNode(root, 0);
  }
  return lines.join("\n").trimEnd() + "\n";
}

/** Weekly text export: nested sub-items (one indent level each), then each
 *  item's progress notes on the level below it. */
export type WeeklyListKind = "done" | "active";
export const TODO_INDENT_MIN = 0;
export const TODO_INDENT_MAX = 8;
export const TODO_INDENT_DEFAULT = 2;
const WEEKLY_STATUS: Record<WeeklyListKind, string> = {
  done: "本周已完成清单",
  active: "本周正在进行清单",
};

/** Priorities the backend accepts; 0 renders as "无优先级". */
export const PRIORITIES: { value: number; label: string; tone: string }[] = [
  { value: 0, label: "无", tone: "none" },
  { value: 1, label: "低", tone: "low" },
  { value: 2, label: "中", tone: "mid" },
  { value: 3, label: "高", tone: "high" },
];

/** "重要" has one user-facing meaning across the list and quadrants: high
 *  priority only. Medium priority is intentionally not important. */
export const isImportantTodo = (item: TodoItem): boolean => item.priority >= 3;

/** Any unfinished row — a top-level task or a sub-item at any depth — can be
 *  picked into a personal day. Finished and blank legacy rows stay out. */
export const canJoinMyDay = (item: TodoItem): boolean =>
  !item.done && Boolean(item.title.trim());

const charCount = (value: string) => [...value].length;

/** Same rules as the Rust validator, so the input can reject before the IPC
 * round-trip. Counting is by char, not by byte or UTF-16 unit. */
export function validateTodoTitle(title: string): string | null {
  const trimmed = title.trim();
  if (!trimmed) return "待办内容不能为空";
  if (charCount(trimmed) > TODO_TITLE_MAX)
    return `待办内容最多 ${TODO_TITLE_MAX} 个字符`;
  return null;
}

export function validateTodoNotes(notes: string): string | null {
  return charCount(notes.trim()) > TODO_NOTES_MAX
    ? `备注最多 ${TODO_NOTES_MAX} 个字符`
    : null;
}

export function validateTodoProgress(text: string): string | null {
  const trimmed = text.trim();
  if (!trimmed) return "进展内容不能为空";
  return charCount(trimmed) > TODO_PROGRESS_MAX
    ? `进展内容最多 ${TODO_PROGRESS_MAX} 个字符`
    : null;
}

/** `HH:MM` in 24h form, zero padded, 00:00–23:59. Mirrors the Rust parser. */
export function validateDueTime(time: string): string | null {
  if (!time) return null;
  if (!/^([01]\d|2[0-3]):[0-5]\d(:[0-5]\d)?$/.test(time))
    return "截止时间格式应为 HH:MM 或 HH:MM:SS";
  return null;
}

/** A time without a date cannot be stored: clear it whenever the date is empty. */
export function normalizeDueDraft(
  date: string,
  time: string,
): { date: string; time: string } {
  return { date, time: date ? time : "" };
}

/** Duration is a whole number of minutes, 0..1440; empty means unset. */
export function validateTodoDuration(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  const value = Number(trimmed);
  if (!Number.isInteger(value)) return "时长需为整数分钟";
  if (value < 0 || value > 1440) return "时长需在 0 到 1440 分钟之间";
  return null;
}

/** Only top-level tasks with a due date can open a recurring series. */
export function validateTodoRepeat(
  repeatRule: string | null | undefined,
  dueDate: string | null | undefined,
  isChild: boolean,
): string | null {
  if (!repeatRule) return null;
  if (!["daily", "weekly", "monthly"].includes(repeatRule))
    return "重复规则只能是每天/每周/每月";
  if (isChild) return TODO_REPEAT_CHILD_ERROR;
  if (!dueDate) return "重复任务必须有截止日期";
  return null;
}

/** `YYYY-MM-DD` that is also a real calendar day (rejects 2026-02-30). */
export function validateDueDate(date: string): string | null {
  if (!date) return null;
  if (!/^\d{4}-\d{2}-\d{2}$/.test(date)) return "截止日期格式应为 YYYY-MM-DD";
  const [y, m, d] = date.split("-").map(Number);
  const probe = new Date(y, m - 1, d);
  if (
    probe.getFullYear() !== y ||
    probe.getMonth() !== m - 1 ||
    probe.getDate() !== d
  )
    return "截止日期格式应为 YYYY-MM-DD";
  return null;
}

/** Split a raw tag input on comma / full-width comma / whitespace. */
export function parseTags(raw: string): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const piece of raw.split(/[,，\s]+/)) {
    const tag = piece.trim();
    if (!tag || seen.has(tag)) continue;
    seen.add(tag);
    out.push(tag);
  }
  return out;
}

export function validateTags(tags: string[]): string | null {
  if (tags.length > TODO_TAGS_MAX) return `标签最多 ${TODO_TAGS_MAX} 个`;
  for (const tag of tags)
    if (charCount(tag) > TODO_TAG_MAX)
      return `单个标签最多 ${TODO_TAG_MAX} 个字符`;
  return null;
}

const pad = (n: number) => String(n).padStart(2, "0");

/** Local-time `YYYY-MM-DD`, the one date format the whole todo feature uses. */
export const todayKeyOf = (d: Date) =>
  `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
const todayKey = todayKeyOf;

/**
 * Due-state of one todo. `overdue` is what the workbench counts: an unfinished
 * item whose due moment has already passed — a due date counts as passed only
 * after its day ends, a due time as passed at that minute.
 */
export type DueState = "none" | "overdue" | "today" | "soon" | "later";

export function dueState(item: TodoItem, now: Date = new Date()): DueState {
  if (!item.due_date) return "none";
  const today = todayKey(now);
  if (item.due_date < today) return "overdue";
  if (item.due_date === today) {
    if (item.due_time) {
      const [h, m] = item.due_time.split(":").map(Number);
      const at = new Date(
        now.getFullYear(),
        now.getMonth(),
        now.getDate(),
        h,
        m,
      );
      return now.getTime() > at.getTime() ? "overdue" : "today";
    }
    return "today";
  }
  const tomorrow = new Date(now);
  tomorrow.setDate(tomorrow.getDate() + 1);
  return item.due_date === todayKey(tomorrow) ? "soon" : "later";
}

/** Narrows the list by view; the sort dropdown is applied separately. */
export function filterTodos(items: TodoItem[], query: string): TodoItem[] {
  const needle = query.trim().toLowerCase();
  if (!needle) return items;
  return items.filter((item) => {
    if (item.title.toLowerCase().includes(needle)) return true;
    if (item.notes.toLowerCase().includes(needle)) return true;
    return item.tags.some((tag) => tag.toLowerCase().includes(needle));
  });
}

/**
 * How the list tab shows children of a parent. Stored as a view preference in
 * localStorage, never in todos.json: hiding a sub-item from one view must not
 * change the saved to-do itself.
 * - collapsed: children are reachable through the parent's expander
 * - first: show at most `limit` children (the rest stay in the detail panel)
 * - hidden: never inline; the count remains on the parent row
 * - all: the existing behaviour, show every child
 */
export type TodoChildView =
  | { mode: "collapsed" }
  | { mode: "first"; limit: number }
  | { mode: "hidden" }
  | { mode: "all" };

export const TODO_CHILD_PREVIEW_LIMITS = [3, 5, 10, 20] as const;
export const DEFAULT_CHILD_PREVIEW_LIMIT = 5;

export const TODO_CHILD_VIEW_KEY = "flowdesk-todo-child-view";

/** Preview order during a drag: derive from the saved baseline every time so
 *  the list cannot oscillate as the pointer crosses already-moved rows. */
export function reorderByTargetIndex(
  savedIds: string[],
  draggedId: string,
  targetIndex: number,
): string[] {
  const from = savedIds.indexOf(draggedId);
  if (from < 0 || targetIndex < 0 || targetIndex >= savedIds.length)
    return savedIds;
  const next = savedIds.filter((id) => id !== draggedId);
  next.splice(targetIndex, 0, draggedId);
  return next;
}

export function compareTodoBySavedOrder(a: TodoItem, b: TodoItem): number {
  const aOrder = a.sort_order ?? Number.MAX_SAFE_INTEGER;
  const bOrder = b.sort_order ?? Number.MAX_SAFE_INTEGER;
  return aOrder - bOrder;
}

export type TodoInsertPosition = "before" | "after";

/**
 * Move `draggedId` directly before or after `targetId` in one sibling order.
 * Moving across hidden siblings keeps them in place: the dragged row is placed
 * next to the target and every other row keeps its relative slot. Returns the
 * input unchanged when either id is missing, they match, or the order is the
 * same (the caller can compare references).
 */
export function reorderIdsByPosition(
  ids: string[],
  draggedId: string,
  targetId: string,
  position: TodoInsertPosition,
): string[] {
  if (draggedId === targetId) return ids;
  if (!ids.includes(draggedId) || !ids.includes(targetId)) return ids;
  const next = ids.filter((id) => id !== draggedId);
  const targetIndex = next.indexOf(targetId);
  next.splice(
    position === "after" ? targetIndex + 1 : targetIndex,
    0,
    draggedId,
  );
  return next.every((id, index) => id === ids[index]) ? ids : next;
}

export type TodoRowDropZone = "before" | "child" | "after";

/** Fraction of a row's height at the top and bottom that reorders siblings
 *  instead of nesting under the row. */
export const TODO_REORDER_EDGE_RATIO = 0.3;

/**
 * Where a pointer at `clientY` sits inside a row. The top and bottom edges
 * insert the dragged row before/after this sibling; the middle nests it under
 * this row. A degenerate rect falls back to the nest zone.
 */
export function todoRowDropZone(
  clientY: number,
  top: number,
  height: number,
): TodoRowDropZone {
  if (!(height > 0)) return "child";
  const ratio = (clientY - top) / height;
  if (ratio < TODO_REORDER_EDGE_RATIO) return "before";
  if (ratio > 1 - TODO_REORDER_EDGE_RATIO) return "after";
  return "child";
}

/** Parse the stored view preference; anything unknown falls back to "collapsed". */
export function parseChildView(raw: string | null): TodoChildView {
  if (!raw) return { mode: "collapsed" };
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object") return { mode: "collapsed" };
    const mode = (parsed as { mode?: unknown }).mode;
    if (mode === "collapsed" || mode === "hidden" || mode === "all") {
      return { mode };
    }
    if (mode === "first") {
      const value = (parsed as { limit?: unknown }).limit;
      const limit =
        typeof value === "number" && Number.isFinite(value)
          ? Math.max(1, Math.floor(value))
          : DEFAULT_CHILD_PREVIEW_LIMIT;
      return { mode, limit };
    }
  } catch {
    // A malformed preference is a view bug, not a reason to fail startup.
  }
  return { mode: "collapsed" };
}

/** Serialize a view preference for localStorage. */
export function formatChildView(view: TodoChildView): string {
  return JSON.stringify(view);
}

/**
 * Children inline under a parent for a given view preference. This is purely a
 * display rule: the underlying todo tree and the detail panel always keep all
 * children.
 */
export function visibleTodoChildren<T>(
  children: T[],
  view: TodoChildView,
  expanded: boolean,
): T[] {
  switch (view.mode) {
    case "hidden":
      return [];
    case "collapsed":
      return expanded ? children : [];
    case "first":
      return expanded ? children : children.slice(0, view.limit);
    default:
      return children;
  }
}

/**
 * Whether a row has children whose inline visibility can be toggled. Hidden /
 * all modes never react to expansion; rows without children (including the
 * finished archive rows, which pass none) have nothing to toggle. A finished
 * nested row keeps its done subtree inspectable, and the global view is a
 * preference rather than per-row state — all cases stay in sync with the
 * chevron and double-click.
 */
export function canToggleTodoChildren(
  _item: TodoItem,
  children: TodoItem[],
  view: TodoChildView,
): boolean {
  return (
    children.length > 0 && (view.mode === "collapsed" || view.mode === "first")
  );
}

const TODO_ROW_CONTROL_SELECTOR =
  "button, input, select, textarea, a, form, [contenteditable], [role='button']";

/** Controls and action strips inside a list row own their presses; everything
 *  else is the row's blank area, which starts a drag. */
const TODO_ROW_DRAG_BLOCK_SELECTOR =
  "button, input, select, textarea, a, form, label, [contenteditable], [role='button'], .todo-actions, .todo-edit";

/**
 * Double-clicking a control inside a row belongs to that control (two clicks
 * on the checkbox, expander or edit field must not also expand the row).
 * Anything without `closest` (including non-Element targets) is treated as
 * row background.
 */
export function isTodoRowDoubleClickTarget(
  target: EventTarget | null,
): boolean {
  const element = target as Element | null;
  // Vitest runs in Node without a DOM global, so duck-type instead of
  // `instanceof Element`; real DOM elements all expose `closest`.
  return (
    typeof element?.closest !== "function" ||
    !element.closest(TODO_ROW_CONTROL_SELECTOR)
  );
}

/**
 * Dragging starts from the row's blank area: the title/body and padding, but
 * never a button, input, link or action strip. Mirrors the double-click rule
 * with the same duck-typed `closest` guard for DOM-less tests.
 */
export function isTodoRowDragTarget(target: EventTarget | null): boolean {
  const element = target as Element | null;
  return (
    typeof element?.closest !== "function" ||
    !element.closest(TODO_ROW_DRAG_BLOCK_SELECTOR)
  );
}

export type TodoTree = { parent: TodoItem; children: TodoItem[] };

export type TodoNode = {
  item: TodoItem;
  /** 1-based level: a top-level item is level 1. */
  depth: number;
  /** Direct children in saved sibling order, nested recursively. */
  children: TodoNode[];
};

/**
 * Recursive view of the flat parent_id table: roots in input order, siblings
 * in saved order at every level. A row whose parent is missing, points at
 * itself or sits in a parent loop is promoted to a root, and each row appears
 * exactly once, so a hand-edited file can never loop the renderer.
 */
export function buildTodoTreeNested(items: TodoItem[]): TodoNode[] {
  const byId = new Map(items.map((item) => [item.id, item]));
  const childrenOf = new Map<string, TodoItem[]>();
  const roots: TodoItem[] = [];
  for (const item of items) {
    const parentId = item.parent_id;
    if (parentId && parentId !== item.id && byId.has(parentId)) {
      const bucket = childrenOf.get(parentId);
      if (bucket) bucket.push(item);
      else childrenOf.set(parentId, [item]);
    } else {
      roots.push(item);
    }
  }
  for (const bucket of childrenOf.values())
    bucket.sort(compareTodoBySavedOrder);
  const placed = new Set<string>();
  const forest: TodoNode[] = [];
  const build = (root: TodoItem) => {
    const node: TodoNode = { item: root, depth: 1, children: [] };
    placed.add(root.id);
    forest.push(node);
    // Iterative descent: a hand-edited file may be far deeper than the UI limit.
    const stack: { node: TodoNode; next: number }[] = [{ node, next: 0 }];
    while (stack.length > 0) {
      const top = stack[stack.length - 1];
      const kids = childrenOf.get(top.node.item.id) ?? [];
      if (top.next >= kids.length) {
        stack.pop();
        continue;
      }
      const kid = kids[top.next++];
      if (placed.has(kid.id)) continue; // repeated id: break the parent loop
      const child: TodoNode = {
        item: kid,
        depth: top.node.depth + 1,
        children: [],
      };
      placed.add(kid.id);
      top.node.children.push(child);
      stack.push({ node: child, next: 0 });
    }
  };
  for (const root of roots) if (!placed.has(root.id)) build(root);
  // Anything still unplaced sits only inside a parent loop: promote its first
  // remaining member to a root so no row is hidden.
  for (const item of items) if (!placed.has(item.id)) build(item);
  return forest;
}

/** Find one node by id inside a built forest. */
export function findTodoNode(nodes: TodoNode[], id: string): TodoNode | null {
  const stack = [...nodes];
  while (stack.length > 0) {
    const node = stack.pop()!;
    if (node.item.id === id) return node;
    stack.push(...node.children);
  }
  return null;
}

/** The nested subtree rooted at `id`, or null when the row is not in `items`. */
export function todoSubtree(items: TodoItem[], id: string): TodoNode | null {
  return findTodoNode(buildTodoTreeNested(items), id);
}

/** 1-based level of a row in the nested tree; null when it is not in `items`. */
export function todoDepthOf(items: TodoItem[], id: string): number | null {
  return todoSubtree(items, id)?.depth ?? null;
}

/** Map every parent id to its direct children ids in one pass. */
function todoChildrenIndex(items: TodoItem[]): Map<string, string[]> {
  const childrenOf = new Map<string, string[]>();
  for (const item of items) {
    if (!item.parent_id) continue;
    const bucket = childrenOf.get(item.parent_id);
    if (bucket) bucket.push(item.id);
    else childrenOf.set(item.parent_id, [item.id]);
  }
  return childrenOf;
}

/** Deepest level inside the subtree rooted at `id`, counting `id` as 1.
 *  Cycle-safe, mirroring the Rust store's `subtree_height`. */
export function todoSubtreeHeight(items: TodoItem[], id: string): number {
  if (!items.some((item) => item.id === id)) return 0;
  const childrenOf = todoChildrenIndex(items);
  let height = 0;
  const seen = new Set<string>();
  const stack: { id: string; depth: number }[] = [{ id, depth: 1 }];
  while (stack.length > 0) {
    const { id: current, depth } = stack.pop()!;
    if (seen.has(current)) continue;
    seen.add(current);
    if (depth > height) height = depth;
    for (const child of childrenOf.get(current) ?? [])
      stack.push({ id: child, depth: depth + 1 });
  }
  return height;
}

/** Whether `candidateId` sits anywhere below `ancestorId` in the parent
 *  chain. Cycle-safe and never treats an id as its own descendant. */
export function isTodoDescendant(
  items: TodoItem[],
  ancestorId: string,
  candidateId: string,
): boolean {
  if (candidateId === ancestorId) return false;
  const byId = new Map(items.map((item) => [item.id, item]));
  const seen = new Set<string>();
  let current = byId.get(candidateId)?.parent_id ?? null;
  while (current && !seen.has(current)) {
    if (current === ancestorId) return true;
    seen.add(current);
    current = byId.get(current)?.parent_id ?? null;
  }
  return false;
}

/** Validate moving `itemId` under `parentId` (`null` = top level). Mirrors the
 *  Rust store's structural rules so the editor can reject before the IPC call.
 *  Completed/archived filtering is a display concern handled by callers. */
export function reparentTodoError(
  items: TodoItem[],
  itemId: string,
  parentId: string | null,
  repeatRule?: string | null,
  counts?: TodoParentCounts | null,
): string | null {
  const item = items.find((entry) => entry.id === itemId);
  if (!item) return "待办不存在";
  const currentParent = item.parent_id ?? null;
  if (parentId === null) {
    if (currentParent === null) return null;
    return todoParentTopBlockedReason(item, counts);
  }
  if (parentId === currentParent) return null;
  if (parentId === itemId) return TODO_PARENT_LOOP_ERROR;
  if (!items.some((entry) => entry.id === parentId))
    return TODO_PARENT_MISSING_ERROR;
  const effectiveRepeat =
    repeatRule === undefined ? item.repeat_rule : repeatRule;
  if (effectiveRepeat) return TODO_REPEAT_CHILD_ERROR;
  if (isTodoDescendant(items, itemId, parentId)) return TODO_PARENT_LOOP_ERROR;
  const byId = new Map(items.map((entry) => [entry.id, entry]));
  if (todoHasParentCycle(byId, parentId)) return TODO_CYCLE_ERROR;
  const parentDepth = todoDepthOf(items, parentId) ?? 1;
  if (parentDepth + todoSubtreeHeight(items, itemId) > TODO_MAX_DEPTH)
    return TODO_DEPTH_ERROR;
  const siblings = items.filter(
    (entry) => entry.parent_id === parentId && entry.id !== itemId,
  ).length;
  const totalChildren = Math.max(
    siblings,
    counts?.childTotals?.[parentId]?.total ?? 0,
  );
  if (totalChildren >= TODO_MAX_CHILDREN) return TODO_TOO_MANY_CHILDREN_ERROR;
  return null;
}

/** Whether following raw parent links from `id` reaches a repeated id. */
function todoHasParentCycle(
  byId: ReadonlyMap<string, TodoItem>,
  id: string,
): boolean {
  const seen = new Set<string>();
  let current: string | null | undefined = id;
  while (current && byId.has(current)) {
    if (seen.has(current)) return true;
    seen.add(current);
    current = byId.get(current)?.parent_id;
  }
  return false;
}

export type TodoParentOption = {
  id: string;
  title: string;
  /** 1-based level of the candidate itself. */
  depth: number;
  /** Titles from the root down to the candidate. */
  path: string[];
};

/**
 * One parent picker row. Ineligible ancestors with eligible descendants are
 * kept as non-selectable group rows so deeper levels stay reachable.
 */
export type TodoParentNode = {
  id: string;
  title: string;
  /** 1-based level of the candidate itself. */
  depth: number;
  /** Titles from the root down to the candidate. */
  path: string[];
  /** Whether this row itself can become the new parent. */
  selectable: boolean;
  /** Why an ineligible group row cannot be chosen. */
  reason?: string;
  /** Search state: false for an ancestor kept only as path context. */
  matched?: boolean;
  children: TodoParentNode[];
};

/** Active todos that can become the parent of `itemId`, as a tree. */
export function todoParentTree(
  items: TodoItem[],
  itemId: string,
  repeatRule?: string | null,
  counts?: TodoParentCounts | null,
): TodoParentNode[] {
  const item = items.find((entry) => entry.id === itemId);
  if (!item || item.done || item.archived) return [];
  const effectiveRepeat =
    repeatRule === undefined ? item.repeat_rule : repeatRule;
  if (effectiveRepeat) return [];
  const byId = new Map(items.map((entry) => [entry.id, entry]));
  const active = items.filter((entry) => !entry.done && !entry.archived);
  const forest = buildTodoTreeNested(active);
  // Block this item and its whole subtree; raw parent links match the store.
  const blocked = new Set<string>([itemId]);
  const childrenOf = todoChildrenIndex(items);
  const stack = [itemId];
  while (stack.length > 0) {
    const current = stack.pop()!;
    for (const child of childrenOf.get(current) ?? []) {
      if (!blocked.has(child)) {
        blocked.add(child);
        stack.push(child);
      }
    }
  }
  const itemHeight = todoSubtreeHeight(items, itemId);
  const childCount = new Map<string, number>();
  for (const entry of items) {
    if (!entry.parent_id) continue;
    childCount.set(entry.parent_id, (childCount.get(entry.parent_id) ?? 0) + 1);
  }
  const depthMemo = new Map<string, number>();
  const depthOf = (id: string): number => {
    const cached = depthMemo.get(id);
    if (cached !== undefined) return cached;
    const chain: string[] = [];
    const seen = new Set<string>();
    let current: string | null | undefined = id;
    while (current && !seen.has(current) && !depthMemo.has(current)) {
      const entry = byId.get(current);
      if (!entry) break;
      seen.add(current);
      chain.push(current);
      current = entry.parent_id;
    }
    let depth = current ? (depthMemo.get(current) ?? 0) : 0;
    for (let i = chain.length - 1; i >= 0; i--) {
      depth += 1;
      depthMemo.set(chain[i], depth);
    }
    return depthMemo.get(id) ?? 1;
  };
  const currentParentId = item.parent_id;
  // Resolve depths in the same pre-order the old flat walk used. For
  // hand-edited parent loops, depthOf memoizes along the walk order, so this
  // keeps the tree and flat options consistent with the previous behavior.
  const cycleMemo = new Map<string, boolean>();
  const hasRawCycle = (id: string): boolean => {
    const cached = cycleMemo.get(id);
    if (cached !== undefined) return cached;
    const chain: string[] = [];
    const positions = new Set<string>();
    let current: string | null | undefined = id;
    let cyclic = false;
    while (current) {
      const known = cycleMemo.get(current);
      if (known !== undefined) {
        cyclic = known;
        break;
      }
      if (positions.has(current)) {
        cyclic = true;
        break;
      }
      const entry = byId.get(current);
      if (!entry) break;
      positions.add(current);
      chain.push(current);
      current = entry.parent_id;
    }
    for (const node of chain) cycleMemo.set(node, cyclic);
    return cyclic;
  };
  const depthByNode = new Map<string, number>();
  const depthStack: TodoNode[] = [];
  for (let i = forest.length - 1; i >= 0; i--) depthStack.push(forest[i]);
  while (depthStack.length > 0) {
    const node = depthStack.pop()!;
    depthByNode.set(node.item.id, depthOf(node.item.id));
    for (let i = node.children.length - 1; i >= 0; i--)
      depthStack.push(node.children[i]);
  }
  const roots: TodoParentNode[] = [];
  type Frame = {
    node: TodoNode;
    parent: Frame | null;
    children: TodoParentNode[];
    next: number;
  };
  for (const root of forest) {
    const rootId = root.item.id;
    if (blocked.has(rootId)) continue;
    const rootDepth = depthByNode.get(rootId) ?? depthOf(rootId);
    if (
      !hasRawCycle(rootId) &&
      rootDepth + itemHeight > TODO_MAX_DEPTH
    ) {
      continue;
    }
    const frames: Frame[] = [
      { node: root, parent: null, children: [], next: 0 },
    ];
    while (frames.length > 0) {
      const frame = frames[frames.length - 1];
      if (frame.next < frame.node.children.length) {
        const child = frame.node.children[frame.next++];
        const childId = child.item.id;
        if (!blocked.has(childId)) {
          const childDepth = depthByNode.get(childId) ?? depthOf(childId);
          // In an acyclic tree raw depth only grows downwards, so a branch
          // that already exceeds the limit can never yield a candidate.
          if (
            !hasRawCycle(childId) &&
            childDepth + itemHeight > TODO_MAX_DEPTH
          ) {
            continue;
          }
          frames.push({
            node: child,
            parent: frame,
            children: [],
            next: 0,
          });
        }
        continue;
      }
      frames.pop();
      const id = frame.node.item.id;
      const parentDepth = depthByNode.get(id) ?? depthOf(id);
      const loadedChildren = childCount.get(id) ?? 0;
      const totalChildren = Math.max(
        loadedChildren,
        counts?.childTotals?.[id]?.total ?? 0,
      );
      const otherChildren =
        totalChildren - (currentParentId === id ? 1 : 0);
      const fitsChildren =
        currentParentId === id || otherChildren < TODO_MAX_CHILDREN;
      const cyclic = hasRawCycle(id);
      const fitsDepth = !cyclic && parentDepth + itemHeight <= TODO_MAX_DEPTH;
      const selectable = fitsChildren && fitsDepth;
      if (!selectable && frame.children.length === 0) continue;
      const path: string[] = [];
      for (let cursor: Frame | null = frame; cursor; cursor = cursor.parent)
        path.push(cursor.node.item.title);
      path.reverse();
      const result: TodoParentNode = {
        id,
        title: frame.node.item.title,
        depth: frame.node.depth,
        path,
        selectable,
        ...(selectable
          ? {}
          : {
              reason: cyclic
                ? TODO_CYCLE_ERROR
                : !fitsDepth
                  ? TODO_DEPTH_ERROR
                  : TODO_TOO_MANY_CHILDREN_ERROR,
            }),
        children: frame.children,
      };
      const parent = frames[frames.length - 1];
      if (parent) parent.children.push(result);
      else roots.push(result);
    }
  }
  return roots;
}

/** Active todos that can become the parent of `itemId`, in tree order. */
export function todoParentOptions(
  items: TodoItem[],
  itemId: string,
  repeatRule?: string | null,
): TodoParentOption[] {
  const options: TodoParentOption[] = [];
  const stack = [...todoParentTree(items, itemId, repeatRule)].reverse();
  while (stack.length > 0) {
    const node = stack.pop()!;
    if (node.selectable) {
      options.push({
        id: node.id,
        title: node.title,
        depth: node.depth,
        path: node.path,
      });
    }
    for (let i = node.children.length - 1; i >= 0; i--)
      stack.push(node.children[i]);
  }
  return options;
}

/** Narrow a parent tree to matches plus the ancestor path needed to reach
 *  them. A blank query returns the original tree. */
export function filterTodoParentTree(
  nodes: TodoParentNode[],
  query: string,
): TodoParentNode[] {
  const needle = query.trim().toLowerCase();
  if (!needle) return nodes;
  const matches = (node: TodoParentNode) =>
    node.title.toLowerCase().includes(needle) ||
    node.id.toLowerCase().includes(needle);
  const asContext = (node: TodoParentNode): TodoParentNode => ({
    ...node,
    matched: false,
    children: node.children.map(asContext),
  });
  const walk = (node: TodoParentNode): TodoParentNode | null => {
    const children = node.children
      .map(walk)
      .filter((child): child is TodoParentNode => child !== null);
    const matched = matches(node);
    if (!matched && children.length === 0) return null;
    // A non-selectable group cannot be chosen itself, so a query that only
    // matches its title still needs its branches to reach selectable children.
    if (matched && !node.selectable && children.length === 0) {
      return {
        ...node,
        matched,
        children: node.children.map(asContext),
      };
    }
    return { ...node, matched, children };
  };
  return nodes
    .map(walk)
    .filter((node): node is TodoParentNode => node !== null);
}

/** Find one node by id inside a parent tree. */
export function findTodoParentNode(
  nodes: TodoParentNode[],
  id: string,
): TodoParentNode | null {
  if (!id) return null;
  const stack = [...nodes];
  while (stack.length > 0) {
    const node = stack.pop()!;
    if (node.id === id) return node;
    for (let i = node.children.length - 1; i >= 0; i--)
      stack.push(node.children[i]);
  }
  return null;
}

/** Ids of every ancestor of `id` in a parent tree, root first. */
export function todoParentAncestorIds(
  nodes: TodoParentNode[],
  id: string,
): string[] {
  if (!id) return [];
  const stack: { node: TodoParentNode; ancestors: string[] }[] = [];
  for (let i = nodes.length - 1; i >= 0; i--)
    stack.push({ node: nodes[i], ancestors: [] });
  while (stack.length > 0) {
    const { node, ancestors } = stack.pop()!;
    if (node.id === id) return ancestors;
    const nextAncestors = [...ancestors, node.id];
    for (let i = node.children.length - 1; i >= 0; i--)
      stack.push({ node: node.children[i], ancestors: nextAncestors });
  }
  return [];
}

export type TodoParentRow = {
  node: TodoParentNode;
  expanded: boolean;
  hasChildren: boolean;
};

/** Flatten a parent tree to the rows currently visible: children appear only
 *  under an expanded ancestor, one level at a time. */
export function flattenTodoParentRows(
  nodes: TodoParentNode[],
  isExpanded: (id: string) => boolean,
): TodoParentRow[] {
  const rows: TodoParentRow[] = [];
  const stack: TodoParentNode[] = [];
  for (let i = nodes.length - 1; i >= 0; i--) stack.push(nodes[i]);
  while (stack.length > 0) {
    const node = stack.pop()!;
    const hasChildren = node.children.length > 0;
    const expanded = hasChildren && isExpanded(node.id);
    rows.push({ node, expanded, hasChildren });
    if (expanded) {
      for (let i = node.children.length - 1; i >= 0; i--)
        stack.push(node.children[i]);
    }
  }
  return rows;
}

export type TodoParentDrop = { itemId: string; parentId: string | null };

/** Resolve a drag-to-reparent drop. `targetId` null means the root drop zone;
 *  null result means a no-op or an invalid target. */
export function resolveTodoParentDrop(
  items: TodoItem[],
  draggedId: string,
  targetId: string | null,
  counts?: TodoParentCounts | null,
): TodoParentDrop | null {
  const item = items.find((entry) => entry.id === draggedId);
  if (!item) return null;
  if (targetId === null) {
    if (item.parent_id == null) return null;
    return todoParentTopBlockedReason(item, counts) === null
      ? { itemId: draggedId, parentId: null }
      : null;
  }
  if (item.parent_id === targetId) return null;
  if (reparentTodoError(items, draggedId, targetId, undefined, counts) !== null)
    return null;
  return { itemId: draggedId, parentId: targetId };
}

/** Every row below `node` across all levels, excluding `node` itself. */
export function descendantStats(node: TodoNode): {
  total: number;
  done: number;
} {
  let total = 0;
  let done = 0;
  const stack = [...node.children];
  while (stack.length > 0) {
    const current = stack.pop()!;
    total += 1;
    if (current.item.done) done += 1;
    stack.push(...current.children);
  }
  return { total, done };
}

/**
 * Top-level rows with their direct children (one grouping level). Recursive
 * views use `buildTodoTreeNested`; this keeps the shape used by the workbench
 * and the list/archive grouping.
 */
export function buildTodoTree(items: TodoItem[]): TodoTree[] {
  return buildTodoTreeNested(items).map(({ item, children }) => ({
    parent: item,
    children: children.map((child) => child.item),
  }));
}

/** One row of the four-quadrant view: a top-level task is still placed in its
 *  quadrant by its own due date and priority, but the row names the deepest
 *  open item underneath it. */
export type TodoQuadrantRow = {
  /** Top-level item that chose the quadrant. */
  root: TodoItem;
  /** Deepest open item this row stands for; opening the row opens it. */
  item: TodoItem;
  /** Titles from `root` down to `item`, joined with "-" for display. */
  path: string[];
};

/**
 * Flatten one top-level tree into quadrant rows. A leaf row shows its full
 * path (`a-b-d`); a branch with open children is replaced by the rows of its
 * open children, and completed children are left out. When every child of a
 * node is completed the branch collapses to that parent alone (`a-b`), which
 * is the "子项全部完成只显示父项" rule at any depth. A completed node hides its
 * whole subtree, matching the backend's completion cascade: normally the last
 * child also completes the parent, so the branch disappears; a parent left
 * open (for example after deleting its last open child) collapses to itself.
 */
export function quadrantRowsForRoot(root: TodoNode): TodoQuadrantRow[] {
  const rows: TodoQuadrantRow[] = [];
  // Iterative descent: a hand-edited file may be far deeper than the UI limit.
  const stack: { node: TodoNode; path: string[] }[] = [
    { node: root, path: [] },
  ];
  while (stack.length > 0) {
    const { node, path } = stack.pop()!;
    if (node.item.done) continue;
    const next = [...path, node.item.title];
    const open = node.children.filter((child) => !child.item.done);
    if (open.length === 0) {
      rows.push({ root: root.item, item: node.item, path: next });
      continue;
    }
    // Push in reverse so the first saved sibling is visited first.
    for (let i = open.length - 1; i >= 0; i--) {
      stack.push({ node: open[i], path: next });
    }
  }
  return rows;
}

export function splitTodos(items: TodoItem[]): {
  active: TodoItem[];
  done: TodoItem[];
} {
  const active: TodoItem[] = [];
  const done: TodoItem[] = [];
  for (const item of items) (item.done ? done : active).push(item);
  return { active, done };
}

export type TodoStats = {
  active: number;
  done: number;
  doneToday: number;
  overdue: number;
  dueToday: number;
  progressToday: number;
};

export function todoStats(
  items: TodoItem[],
  now: Date = new Date(),
): TodoStats {
  const today = todayKey(now);
  let active = 0;
  let doneToday = 0;
  let overdue = 0;
  let dueToday = 0;
  let progressToday = 0;
  for (const item of items) {
    for (const entry of item.progress) {
      const at = new Date(entry.at);
      if (!Number.isNaN(at.getTime()) && todayKey(at) === today)
        progressToday++;
    }
    if (item.done) {
      const at = item.done_at ? new Date(item.done_at) : null;
      if (at && !Number.isNaN(at.getTime()) && todayKey(at) === today)
        doneToday++;
      continue;
    }
    active++;
    const state = dueState(item, now);
    if (state === "overdue") overdue++;
    if (state === "today") dueToday++;
  }
  return {
    active,
    done: items.length - active,
    doneToday,
    overdue,
    dueToday,
    progressToday,
  };
}

/** Local-time stamp for a row: today collapses to the clock, the current year
 * drops the year, older entries keep it. Empty string when the stamp is
 * missing or unparsable — rows never render "Invalid Date". */
export function formatTodoTime(
  iso: string | null,
  now: Date = new Date(),
): string {
  if (!iso) return "";
  const at = new Date(iso);
  if (Number.isNaN(at.getTime())) return "";
  const clock = `${pad(at.getHours())}:${pad(at.getMinutes())}`;
  if (todayKey(at) === todayKey(now)) return `今天 ${clock}`;
  const day = `${pad(at.getMonth() + 1)}-${pad(at.getDate())}`;
  return at.getFullYear() === now.getFullYear()
    ? `${day} ${clock}`
    : `${at.getFullYear()}-${day} ${clock}`;
}

/** `2026-12-10` → `12-10`; adds the year only when it is not the current one. */
export function formatDueLabel(item: TodoItem, now: Date = new Date()): string {
  if (!item.due_date) return "";
  const [, m, d] = item.due_date.split("-");
  const short = `${m}-${d}`;
  const time = item.due_time ? item.due_time.slice(0, 5) : "";
  const withTime = time ? `${short} ${time}` : short;
  const yearPrefix =
    item.due_date.slice(0, 4) === String(now.getFullYear())
      ? ""
      : `${item.due_date.slice(0, 4)}-`;
  const today = todayKey(now);
  if (item.due_date === today) return time ? `今天 ${time}` : "今天";
  const tomorrow = new Date(now);
  tomorrow.setDate(tomorrow.getDate() + 1);
  if (item.due_date === todayKey(tomorrow))
    return time ? `明天 ${time}` : "明天";
  return `${yearPrefix}${withTime}`;
}

/** Completion ratio of a parent, 0 when it has no children. */
export function childProgress(children: TodoItem[]): number {
  if (children.length === 0) return 0;
  return children.filter((child) => child.done).length / children.length;
}

// ---- Calendar bucketing ----------------------------------------------------

export type CalendarScale = "day" | "week" | "month";

export const CALENDAR_SCALES: { value: CalendarScale; label: string }[] = [
  { value: "day", label: "日" },
  { value: "week", label: "周" },
  { value: "month", label: "月" },
];

/** Monday-based week start, matching the app's other date math. */
export function weekStart(date: string): string {
  const d = new Date(date + "T12:00:00");
  const weekday = (d.getDay() + 6) % 7;
  d.setDate(d.getDate() - weekday);
  return todayKey(d);
}

export function shiftDay(date: string, days: number): string {
  const d = new Date(date + "T12:00:00");
  d.setDate(d.getDate() + days);
  return todayKey(d);
}

/** Week view column groups: Monday alone, then Tue/Wed, Thu/Fri and Sat/Sun.
 *  `start` is the Monday from `weekStart`; each inner array is one column. */
export const CALENDAR_WEEK_GROUPS = [
  [0],
  [1, 2],
  [3, 4],
  [5, 6],
] as const;

export function calendarWeekColumns(start: string): string[][] {
  return CALENDAR_WEEK_GROUPS.map((offsets) =>
    offsets.map((offset) => shiftDay(start, offset)),
  );
}

/** Inclusive [start, end] window the calendar shows for a scale + anchor. */
export function calendarWindow(
  scale: CalendarScale,
  anchor: string,
): { start: string; end: string } {
  if (scale === "day") return { start: anchor, end: anchor };
  if (scale === "week") {
    const start = weekStart(anchor);
    return { start, end: shiftDay(start, 6) };
  }
  const start = anchor.slice(0, 7) + "-01";
  const d = new Date(start + "T12:00:00");
  d.setMonth(d.getMonth() + 1);
  d.setDate(0);
  return { start, end: todayKey(d) };
}

/** Move the anchor one window forward/backward. */
export function shiftAnchor(
  scale: CalendarScale,
  anchor: string,
  step: number,
): string {
  if (scale === "day") return shiftDay(anchor, step);
  if (scale === "week") return shiftDay(anchor, step * 7);
  // Keep the day-of-month so paging months does not silently reset the
  // anchor to the 1st; a day the target month lacks clamps to its last day.
  const [y, m, day] = anchor.split("-").map(Number);
  const d = new Date(y, m - 1 + step, 1, 12);
  const lastDay = new Date(d.getFullYear(), d.getMonth() + 1, 0).getDate();
  d.setDate(Math.min(day, lastDay));
  return todayKey(d);
}

export function calendarTitle(
  scale: CalendarScale,
  anchor: string,
  now: Date = new Date(),
): string {
  if (scale === "day") {
    const { start } = calendarWindow(scale, anchor);
    return start === todayKey(now)
      ? `今天 · ${start.replaceAll("-", ".")}`
      : start.replaceAll("-", ".");
  }
  const { start, end } = calendarWindow(scale, anchor);
  return `${start.replaceAll("-", ".")} — ${end.replaceAll("-", ".")}`;
}

/**
 * Bucket todos by the day they belong on: the due date when set, otherwise
 * creation day. Items outside the window are dropped, so the caller can render
 * exactly what the range holds. Undated-but-created-inside items stay in, which
 * is what makes "what did I add that week" answerable.
 */
export function bucketByDay(
  items: TodoItem[],
  start: string,
  end: string,
): Map<string, TodoItem[]> {
  const buckets = new Map<string, TodoItem[]>();
  for (const item of items) {
    const day = item.due_date ?? item.created_at.slice(0, 10);
    if (day < start || day > end) continue;
    const bucket = buckets.get(day);
    if (bucket) bucket.push(item);
    else buckets.set(day, [item]);
  }
  return buckets;
}

/** Every cell of a month grid, Monday-first, padded to whole weeks. */
export function monthGrid(anchor: string): string[] {
  const { start, end } = calendarWindow("month", anchor);
  const gridStart = weekStart(start);
  const cells: string[] = [];
  for (
    let day = gridStart;
    day <= end || cells.length % 7 !== 0;
    day = shiftDay(day, 1)
  ) {
    cells.push(day);
    if (cells.length > 42) break;
  }
  return cells;
}

/** Lead-time units for the detail editor; stored value is always seconds. */
export type LeadUnit = "second" | "minute" | "hour" | "day";
export const LEAD_UNIT_SECONDS: Record<LeadUnit, number> = {
  second: 1,
  minute: 60,
  hour: 3600,
  day: 86400,
};
/** Pick the largest whole unit so 7200 -> "2 小时", 90 -> "90 秒". */
export function leadUnitFor(seconds: number): {
  value: string;
  unit: LeadUnit;
} {
  if (seconds > 0 && seconds % 86400 === 0)
    return { value: String(seconds / 86400), unit: "day" };
  if (seconds > 0 && seconds % 3600 === 0)
    return { value: String(seconds / 3600), unit: "hour" };
  if (seconds > 0 && seconds % 60 === 0)
    return { value: String(seconds / 60), unit: "minute" };
  return { value: String(seconds), unit: "second" };
}
/** Three-state editor draft: null/undefined = follow global, 0 = at due time. */
export function leadDraftFor(seconds: number | null | undefined): {
  lead: string;
  lead_unit: LeadUnit;
} {
  if (seconds === null || seconds === undefined)
    return { lead: "", lead_unit: leadUnitFor(0).unit };
  const { value, unit } = leadUnitFor(seconds);
  return { lead: value, lead_unit: unit };
}
/** Convert an editor value+unit to the stored second count. */
export function leadToSeconds(value: string, unit: LeadUnit): number | null {
  if (!value) return null;
  const n = Number(value);
  if (!Number.isFinite(n)) return null;
  return Math.round(n * LEAD_UNIT_SECONDS[unit]);
}

/** Local form state of the todo detail editor (strings as typed). */
export type TodoDetailDraft = {
  title: string;
  /** Parent id, or an empty string for a top-level todo. */
  parent_id: string;
  notes: string;
  due_date: string;
  due_time: string;
  repeat_rule: string;
  duration_minutes: string;
  lead: string;
  lead_unit: LeadUnit;
  priority: number;
  tags: string;
  manual_complete: boolean;
};

/**
 * Sparse patch for one edited todo: only fields whose draft value differs from
 * the stored item are included, so an untouched field (and its done_at /
 * created_at semantics on the Rust side) is never rewritten.
 */
export function buildTodoPatch(
  item: TodoItem,
  draft: TodoDetailDraft,
): TodoPatch {
  const next: TodoPatch = {};
  if (draft.title !== item.title) next.title = draft.title;
  const parent = draft.parent_id || null;
  if (parent !== item.parent_id) next.parent_id = parent;
  if (draft.notes !== item.notes) next.notes = draft.notes;
  const due = draft.due_date || null;
  if (due !== item.due_date) next.due_date = due;
  const time = due ? draft.due_time || null : null;
  if (time !== item.due_time) next.due_time = time;
  const repeat = draft.repeat_rule || null;
  if (repeat !== item.repeat_rule) next.repeat_rule = repeat;
  const duration = draft.duration_minutes
    ? Number(draft.duration_minutes)
    : null;
  if (duration !== item.duration_minutes) next.duration_minutes = duration;
  const lead = leadToSeconds(draft.lead, draft.lead_unit);
  if (lead !== item.reminder_lead_seconds) next.reminder_lead_seconds = lead;
  if (draft.priority !== item.priority) next.priority = draft.priority;
  const tags = parseTags(draft.tags);
  if (tags.join("\u0000") !== item.tags.join("\u0000")) next.tags = tags;
  if (draft.manual_complete !== (item.manual_complete === true)) {
    next.manual_complete = draft.manual_complete;
  }
  return next;
}

// ---- Weekly text export ----------------------------------------------------

/** Clamp a persisted indent preference to the supported 0–8 spaces. */
export function weeklyIndentWidth(value: number): number {
  if (!Number.isFinite(value)) return TODO_INDENT_DEFAULT;
  return Math.max(
    TODO_INDENT_MIN,
    Math.min(TODO_INDENT_MAX, Math.floor(value)),
  );
}

/** `(MM-DD HH:MM)` from either an RFC 3339 stamp or a local date-time string. */
function weeklyStamp(value: string): string {
  const match = value.match(/^(\d{4})-(\d{2})-(\d{2})[T ](\d{2}):(\d{2})/);
  return match ? `(${match[2]}-${match[3]} ${match[4]}:${match[5]})` : "";
}

function localDay(iso: string | null | undefined): string {
  if (!iso) return "";
  const match = iso.match(/^(\d{4})-(\d{1,2})-(\d{1,2})/);
  if (match) {
    return `${match[1]}-${padStamp(Number(match[2]))}-${padStamp(Number(match[3]))}`;
  }
  const at = new Date(iso);
  return Number.isNaN(at.getTime()) ? "" : todayKey(at);
}

/**
 * Done items are selected by completion day; active items have no completion
 * stamp or a due date at/after this week's Monday. When any row in a subtree
 * matches, the whole subtree follows so a parent/child pair is never torn
 * apart. Only notes from the matching week are exported, keeping a long-running
 * item's weekly report focused on that week.
 */
export function selectWeeklyTodos(
  items: TodoItem[],
  kind: WeeklyListKind,
  now: Date,
): TodoItem[] {
  const start = weekStart(todayKey(now));
  const end = shiftDay(start, 6);
  const selfMatches = (item: TodoItem): boolean => {
    if (kind === "done") {
      const stamp = localDay(item.done_at);
      return !!stamp && stamp >= start && stamp <= end;
    }
    return (
      !item.done && !item.done_at && (!item.due_date || item.due_date >= start)
    );
  };
  const subtreeMatches = (node: TodoNode): boolean =>
    selfMatches(node.item) || node.children.some(subtreeMatches);
  const included = new Set<string>();
  const includeSubtree = (node: TodoNode) => {
    included.add(node.item.id);
    for (const child of node.children) includeSubtree(child);
  };
  for (const root of buildTodoTreeNested(items)) {
    if (subtreeMatches(root)) includeSubtree(root);
  }
  return items.filter((item) => included.has(item.id));
}

/** Render the nested forest and this week's notes with one indent step per level. */
export function formatWeeklyList(
  items: TodoItem[],
  kind: WeeklyListKind,
  now: Date = new Date(),
  indent: number = TODO_INDENT_DEFAULT,
): string {
  const width = weeklyIndentWidth(indent);
  const step = " ".repeat(width);
  const start = weekStart(todayKey(now));
  const end = shiftDay(start, 6);
  const lines = [
    `${WEEKLY_STATUS[kind]}（${start} ~ ${end}）`,
    `缩进：主项 0 空格 / 每层子项 ${width} 空格 / 进展在所属项下一层`,
    "",
  ];
  const appendProgress = (item: TodoItem, depth: number) => {
    for (const note of item.progress) {
      const day = localDay(note.at);
      if (day < start || day > end) continue;
      const stamp = weeklyStamp(note.at);
      lines.push(
        `${step.repeat(depth)}${stamp ? stamp + " " : ""}${note.text}`,
      );
    }
  };
  const appendNode = (node: TodoNode) => {
    lines.push(`${step.repeat(node.depth - 1)}- ${node.item.title}`);
    for (const child of node.children) appendNode(child);
    // Progress sits one level below the item it belongs to.
    appendProgress(node.item, node.depth);
  };
  for (const root of buildTodoTreeNested(items)) {
    appendNode(root);
    lines.push("");
  }
  return lines.join("\n").trimEnd() + "\n";
}
