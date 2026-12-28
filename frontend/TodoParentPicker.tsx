import { createPortal } from "react-dom";
import { ChevronDown, ChevronRight, Search } from "lucide-react";
import {
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
} from "react";
import { useEscapeDismiss } from "./escapeLayer";
import {
  filterTodoParentTree,
  findTodoParentNode,
  flattenTodoParentRows,
  todoParentAncestorIds,
  type TodoParentNode,
} from "./todos";

const TODO_PARENT_TOP_LABEL = "无（顶层）";
const TODO_PARENT_ITEM_HEIGHT = 30;
const TODO_PARENT_MENU_PADDING = 8;
const TODO_PARENT_SEARCH_HEIGHT = 36;
const TODO_PARENT_MAX_HEIGHT = 320;
const TODO_PARENT_INDENT = 14;

export type TodoParentMenuRow =
  | {
      kind: "top";
      label: string;
      matched: boolean;
      selectable: boolean;
      reason?: string;
    }
  | { kind: "fallback"; id: string; label: string; matched: boolean }
  | {
      kind: "node";
      node: TodoParentNode;
      expanded: boolean;
      hasChildren: boolean;
      matched: boolean;
    };

const matchesParentQuery = (id: string, title: string, needle: string) =>
  !needle ||
  title.toLowerCase().includes(needle) ||
  id.toLowerCase().includes(needle);

/**
 * Build the visible parent menu rows. With no query, children stay hidden
 * until their parent is expanded; with a query, matching branches are shown
 * with their ancestor path expanded so results at any level stay reachable.
 */
export function buildTodoParentMenuRows({
  nodes,
  value,
  fallbackTitle,
  query,
  expandedIds,
  searchOverrides,
  topDisabledReason,
}: {
  nodes: TodoParentNode[];
  value: string;
  fallbackTitle?: string;
  query: string;
  expandedIds: ReadonlySet<string>;
  searchOverrides: ReadonlyMap<string, boolean>;
  /** Why the top-level row cannot take this todo, when the cap is reached. */
  topDisabledReason?: string | null;
}): TodoParentMenuRow[] {
  const needle = query.trim().toLowerCase();
  const searching = needle.length > 0;
  const rows: TodoParentMenuRow[] = [];
  if (matchesParentQuery("", TODO_PARENT_TOP_LABEL, needle)) {
    rows.push({
      kind: "top",
      label: TODO_PARENT_TOP_LABEL,
      matched: true,
      selectable: !topDisabledReason,
      ...(topDisabledReason ? { reason: topDisabledReason } : {}),
    });
  }
  if (value && !findTodoParentNode(nodes, value)) {
    const label = `当前选择：${fallbackTitle ?? "未知父项"}`;
    if (matchesParentQuery(value, label, needle)) {
      rows.push({ kind: "fallback", id: value, label, matched: true });
    }
  }
  const filtered = filterTodoParentTree(nodes, query);
  // During search only branches that lead to a match open automatically.
  // Matched groups without matching descendants (for example a full parent
  // whose subtree is kept as context) still expand one level per click.
  const searchDefaultExpanded = new Set<string>();
  if (searching) {
    const markMatchedBranches = (node: TodoParentNode): boolean => {
      let hasMatchedChild = false;
      for (const child of node.children) {
        const childHasMatch = markMatchedBranches(child);
        if (child.matched === true || childHasMatch) hasMatchedChild = true;
      }
      if (hasMatchedChild) searchDefaultExpanded.add(node.id);
      return node.matched === true || hasMatchedChild;
    };
    for (const node of filtered) markMatchedBranches(node);
  }
  const isExpanded = (id: string) =>
    searching
      ? (searchOverrides.get(id) ?? searchDefaultExpanded.has(id))
      : expandedIds.has(id);
  for (const row of flattenTodoParentRows(filtered, isExpanded)) {
    rows.push({
      kind: "node",
      node: row.node,
      expanded: row.expanded,
      hasChildren: row.hasChildren,
      matched: row.node.matched ?? true,
    });
  }
  return rows;
}

export function todoParentRowValue(row: TodoParentMenuRow): string {
  if (row.kind === "top") return "";
  if (row.kind === "fallback") return row.id;
  return row.node.id;
}

const rowSelectable = (row: TodoParentMenuRow): boolean =>
  row.kind === "node"
    ? row.node.selectable
    : row.kind === "top"
      ? row.selectable
      : true;

/** First genuine search match that can actually be chosen (Enter key).
 *  A blank query chooses nothing: the top row is not a search result. */
export function firstTodoParentMatch(
  rows: TodoParentMenuRow[],
  query: string,
): TodoParentMenuRow | undefined {
  if (!query.trim()) return undefined;
  return rows.find((row) => row.matched && rowSelectable(row));
}

/** Next menu control for ArrowUp/ArrowDown, wrapping at the ends.
 *  `currentIndex` is -1 when focus is outside the menu controls. */
export function nextTodoParentFocusIndex(
  count: number,
  currentIndex: number,
  delta: 1 | -1,
): number {
  if (count <= 0) return -1;
  if (currentIndex < 0) return delta > 0 ? 0 : count - 1;
  return (currentIndex + delta + count) % count;
}

export type TodoParentExpansion = {
  expandedIds: Set<string>;
  searchOverrides: Map<string, boolean>;
};

export function emptyTodoParentExpansion(): TodoParentExpansion {
  return { expandedIds: new Set(), searchOverrides: new Map() };
}

/** Opening expands only the current parent's ancestor path. */
export function openTodoParentExpansion(
  nodes: TodoParentNode[],
  value: string,
): TodoParentExpansion {
  return {
    expandedIds: new Set(todoParentAncestorIds(nodes, value)),
    searchOverrides: new Map(),
  };
}

/** Editing the query drops search-only overrides but keeps normal expansion. */
export function resetTodoParentSearch(
  state: TodoParentExpansion,
): TodoParentExpansion {
  return {
    expandedIds: new Set(state.expandedIds),
    searchOverrides: new Map(),
  };
}

export function toggleTodoParentExpansion(
  state: TodoParentExpansion,
  searching: boolean,
  id: string,
  expanded: boolean,
): TodoParentExpansion {
  if (searching) {
    const searchOverrides = new Map(state.searchOverrides);
    searchOverrides.set(id, !expanded);
    return {
      expandedIds: new Set(state.expandedIds),
      searchOverrides,
    };
  }
  const expandedIds = new Set(state.expandedIds);
  if (expandedIds.has(id)) expandedIds.delete(id);
  else expandedIds.add(id);
  return { expandedIds, searchOverrides: new Map(state.searchOverrides) };
}

/** Presentational tree list, exported so its collapsed/expanded markup can be
 *  rendered in tests without a browser environment. */
export function TodoParentList({
  id,
  ariaLabel,
  rows,
  value,
  onChoose,
  onToggle,
}: {
  id?: string;
  ariaLabel: string;
  rows: TodoParentMenuRow[];
  value: string;
  onChoose: (next: string) => void;
  onToggle: (id: string, expanded: boolean) => void;
}) {
  return (
    <ul
      id={id}
      className="app-sort-list todo-parent-list"
      role="tree"
      aria-label={ariaLabel}
    >
      {rows.length === 0 ? (
        <li className="app-sort-empty" role="none">
          无匹配项
        </li>
      ) : (
        rows.map((row) => {
          if (row.kind === "top" || row.kind === "fallback") {
            const optionValue = row.kind === "top" ? "" : row.id;
            const selected = optionValue === value;
            const choosable = row.kind === "top" ? row.selectable : true;
            const reason = row.kind === "top" ? row.reason : undefined;
            const unselectable = !choosable;
            return (
              <li
                key={row.kind === "top" ? "top" : `fallback:${row.id}`}
                role="none"
              >
                <button
                  type="button"
                  role="treeitem"
                  aria-level={1}
                  aria-selected={selected}
                  aria-label={
                    unselectable
                      ? `${row.label}，不可选：${reason ?? "条件不满足"}`
                      : undefined
                  }
                  aria-disabled={unselectable ? true : undefined}
                  data-tip={reason}
                  className={
                    (selected ? "selected" : "") +
                    (unselectable ? (selected ? " " : "") + "unavailable" : "")
                  }
                  onClick={() => {
                    if (choosable) onChoose(optionValue);
                  }}
                >
                  {row.label}
                </button>
              </li>
            );
          }
          const { node, expanded, hasChildren } = row;
          const selected = node.id === value;
          const indent = 4 + Math.max(0, node.depth - 1) * TODO_PARENT_INDENT;
          const pathLabel = node.depth > 1 ? node.path.join(" / ") : node.title;
          const optionAriaLabel = node.selectable
            ? pathLabel
            : `${pathLabel}，不可选：${node.reason ?? "条件不满足"}`;
          return (
            <li
              key={`node:${node.id}`}
              className="todo-parent-item"
              role="none"
              data-todo-parent-id={node.id}
              data-depth={node.depth}
              data-selectable={node.selectable ? "true" : "false"}
              style={{ paddingLeft: indent }}
            >
              <div className="todo-parent-row">
                {hasChildren ? (
                  <button
                    type="button"
                    tabIndex={-1}
                    aria-hidden="true"
                    className="todo-parent-toggle"
                    onClick={() => onToggle(node.id, expanded)}
                  >
                    {expanded ? (
                      <ChevronDown size={12} aria-hidden="true" />
                    ) : (
                      <ChevronRight size={12} aria-hidden="true" />
                    )}
                  </button>
                ) : (
                  <span
                    className="todo-parent-toggle-spacer"
                    aria-hidden="true"
                  />
                )}
                <button
                  type="button"
                  role="treeitem"
                  aria-level={node.depth}
                  aria-expanded={hasChildren ? expanded : undefined}
                  aria-label={optionAriaLabel}
                  aria-selected={selected}
                  aria-disabled={node.selectable ? undefined : true}
                  data-tip={node.reason}
                  className={
                    "todo-parent-option" +
                    (selected ? " selected" : "") +
                    (node.selectable ? "" : " unavailable")
                  }
                  onClick={() => {
                    if (node.selectable) onChoose(node.id);
                  }}
                >
                  <span className="todo-parent-title">{node.title}</span>
                  {node.selectable ? null : (
                    <span className="todo-parent-reason">不可选</span>
                  )}
                </button>
              </div>
            </li>
          );
        })
      )}
    </ul>
  );
}

/**
 * Hierarchical parent picker for the todo detail editor. The menu opens with
 * only top-level candidates (plus the current selection path), reveals one
 * level per chevron click, and searches every level.
 */
export default function TodoParentPicker({
  value,
  nodes,
  onChange,
  ariaLabel,
  fallbackTitle,
  searchPlaceholder,
  topDisabledReason,
}: {
  value: string;
  nodes: TodoParentNode[];
  onChange: (next: string) => void;
  ariaLabel: string;
  fallbackTitle?: string;
  searchPlaceholder?: string;
  topDisabledReason?: string | null;
}) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [expansion, setExpansion] = useState<TodoParentExpansion>(() =>
    emptyTodoParentExpansion(),
  );
  const rootRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const listId = useId();
  const [menuPos, setMenuPos] = useState<{
    left: number;
    top: number;
    width: number;
    maxHeight: number;
    up: boolean;
  } | null>(null);

  const rows = useMemo(
    () =>
      buildTodoParentMenuRows({
        nodes,
        value,
        fallbackTitle,
        query,
        expandedIds: expansion.expandedIds,
        searchOverrides: expansion.searchOverrides,
        topDisabledReason,
      }),
    [
      nodes,
      value,
      fallbackTitle,
      query,
      expansion.expandedIds,
      expansion.searchOverrides,
      topDisabledReason,
    ],
  );

  const closeMenu = () => {
    setOpen(false);
    setQuery("");
    setExpansion(resetTodoParentSearch);
  };
  const openMenu = () => {
    setExpansion(openTodoParentExpansion(nodes, value));
    setQuery("");
    setOpen(true);
  };
  const choose = (next: string) => {
    onChange(next);
    closeMenu();
    triggerRef.current?.focus();
  };
  const toggle = (id: string, expanded: boolean) => {
    const searching = query.trim().length > 0;
    setExpansion((previous) =>
      toggleTodoParentExpansion(previous, searching, id, expanded),
    );
  };
  useEscapeDismiss(open, () => {
    closeMenu();
    triggerRef.current?.focus();
  });

  const place = useCallback(() => {
    const box = triggerRef.current?.getBoundingClientRect();
    if (!box) return;
    const viewportPad = 8;
    const rowHeight = TODO_PARENT_ITEM_HEIGHT;
    const fullHeight = Math.min(
      Math.max(1, rows.length) * rowHeight +
        TODO_PARENT_MENU_PADDING +
        TODO_PARENT_SEARCH_HEIGHT,
      TODO_PARENT_MAX_HEIGHT,
    );
    const below = window.innerHeight - box.bottom - viewportPad;
    const above = box.top - viewportPad;
    const up = below < Math.min(fullHeight, above);
    const maxHeight = Math.max(
      rowHeight,
      Math.min(fullHeight, up ? above : below),
    );
    const width = Math.max(box.width, 200);
    const left = Math.max(
      viewportPad,
      Math.min(box.left, window.innerWidth - width - viewportPad),
    );
    setMenuPos({
      left,
      top: up ? box.top - viewportPad - maxHeight : box.bottom + 6,
      width,
      maxHeight,
      up,
    });
  }, [rows.length]);

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target as Node;
      if (
        !rootRef.current?.contains(target) &&
        !menuRef.current?.contains(target)
      ) {
        closeMenu();
      }
    };
    document.addEventListener("pointerdown", onPointerDown);
    // TodoDetail navigates between tasks on Up/Down. Stop those keys at the
    // document while the menu is open even if focus left the portal (for
    // example after clicking a disabled row), so the open editor stays put.
    const onDocumentKeyDown = (event: KeyboardEvent) => {
      if (event.key === "ArrowUp" || event.key === "ArrowDown") {
        event.stopPropagation();
      }
    };
    document.addEventListener("keydown", onDocumentKeyDown);
    window.addEventListener("resize", place);
    window.addEventListener("scroll", place, true);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
      document.removeEventListener("keydown", onDocumentKeyDown);
      window.removeEventListener("resize", place);
      window.removeEventListener("scroll", place, true);
    };
  }, [open, place]);
  useEffect(() => {
    if (open) place();
  }, [open, place]);
  useEffect(() => {
    if (open) searchRef.current?.focus();
  }, [open]);

  const selectedNode = findTodoParentNode(nodes, value);
  const triggerLabel =
    value === ""
      ? TODO_PARENT_TOP_LABEL
      : (selectedNode?.title ?? `当前选择：${fallbackTitle ?? "未知父项"}`);
  const menu = open ? (
    <div
      ref={menuRef}
      className="app-sort-menu todo-parent-menu portal"
      style={{
        left: menuPos?.left ?? 0,
        top: menuPos?.top ?? 0,
        width: menuPos?.width,
        maxHeight: menuPos?.maxHeight ?? TODO_PARENT_MAX_HEIGHT,
      }}
      onMouseDown={(event) => {
        const target = event.target as HTMLElement | null;
        if (!target || target === event.currentTarget) return;
        if (
          target.closest(
            "input:not(:disabled), button[role='treeitem']:not(:disabled)",
          )
        ) {
          return;
        }
        // Keep focus inside the menu when clicking labels, whitespace or the
        // non-tabbable chevron so arrow-key navigation continues to work.
        event.preventDefault();
      }}
      onKeyDown={(event) => {
        const focusables = () =>
          Array.from(
            menuRef.current?.querySelectorAll<HTMLElement>(
              "input:not(:disabled), button[role='treeitem']:not(:disabled)",
            ) ?? [],
          );
        if (event.key === "Tab") {
          const items = focusables();
          if (items.length === 0) return;
          event.preventDefault();
          event.stopPropagation();
          const index = items.indexOf(document.activeElement as HTMLElement);
          const next = event.shiftKey
            ? index <= 0
              ? items[items.length - 1]
              : items[index - 1]
            : index < 0 || index === items.length - 1
              ? items[0]
              : items[index + 1];
          next?.focus();
          return;
        }
        if (event.key === "ArrowDown" || event.key === "ArrowUp") {
          event.preventDefault();
          event.stopPropagation();
          const items = focusables();
          const index = items.indexOf(document.activeElement as HTMLElement);
          const nextIndex = nextTodoParentFocusIndex(
            items.length,
            index,
            event.key === "ArrowDown" ? 1 : -1,
          );
          if (nextIndex >= 0) items[nextIndex]?.focus();
          return;
        }
        if (event.key === "ArrowRight" || event.key === "ArrowLeft") {
          const active = document.activeElement as HTMLElement | null;
          const treeitem = active?.closest<HTMLButtonElement>(
            "button[role='treeitem']",
          );
          if (!treeitem || !menuRef.current?.contains(treeitem)) return;
          const expanded = treeitem.getAttribute("aria-expanded");
          const shouldToggle =
            (event.key === "ArrowRight" && expanded === "false") ||
            (event.key === "ArrowLeft" && expanded === "true");
          if (!shouldToggle) return;
          const nodeId = treeitem.closest<HTMLElement>("[data-todo-parent-id]")
            ?.dataset.todoParentId;
          if (!nodeId) return;
          event.preventDefault();
          event.stopPropagation();
          toggle(nodeId, expanded === "true");
        }
      }}
    >
      <div className="app-sort-search">
        <Search size={12} aria-hidden="true" />
        <input
          ref={searchRef}
          aria-label={`搜索${ariaLabel}`}
          aria-controls={open ? listId : undefined}
          placeholder={searchPlaceholder ?? "搜索…"}
          value={query}
          onChange={(event) => {
            setQuery(event.target.value);
            setExpansion(resetTodoParentSearch);
          }}
          onKeyDown={(event) => {
            if (event.key !== "Enter") return;
            if (event.nativeEvent.isComposing) return;
            const first = firstTodoParentMatch(rows, query);
            if (!first) return;
            event.preventDefault();
            choose(todoParentRowValue(first));
          }}
        />
      </div>
      <TodoParentList
        id={listId}
        ariaLabel={ariaLabel}
        rows={rows}
        value={value}
        onChoose={choose}
        onToggle={toggle}
      />
    </div>
  ) : null;
  return (
    <div
      className={"app-sort-box todo-parent-box" + (open ? " open" : "")}
      ref={rootRef}
      data-window-drag-block
    >
      <button
        type="button"
        ref={triggerRef}
        className="app-sort-trigger"
        aria-haspopup="tree"
        aria-controls={open ? listId : undefined}
        aria-expanded={open}
        aria-label={`${ariaLabel}：${triggerLabel}`}
        onClick={() => (open ? closeMenu() : openMenu())}
      >
        <span className="todo-parent-trigger-label">{triggerLabel}</span>
        <ChevronDown size={12} aria-hidden="true" />
      </button>
      {menu && createPortal(menu, document.body)}
    </div>
  );
}
