import type { TodoItem } from "../types";
import { compareTodoBySavedOrder } from "./list";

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
export function todoChildrenIndex(items: TodoItem[]): Map<string, string[]> {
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
