import type { TodoItem } from "../types";
import {
  TODO_CYCLE_ERROR,
  TODO_DEPTH_ERROR,
  TODO_MAX_CHILDREN,
  TODO_MAX_DEPTH,
  TODO_PARENT_LOOP_ERROR,
  TODO_PARENT_MISSING_ERROR,
  TODO_REPEAT_CHILD_ERROR,
  TODO_TOO_MANY_CHILDREN_ERROR,
  todoParentTopBlockedReason,
  type TodoParentCounts,
} from "./model";
import {
  buildTodoTreeNested,
  isTodoDescendant,
  todoChildrenIndex,
  todoDepthOf,
  todoSubtreeHeight,
  type TodoNode,
} from "./tree";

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
