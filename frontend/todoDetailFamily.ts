import type { TodoItem, TodoSummary } from "./types";

/**
 * Rows the detail panel receives: the active list wins over the on-demand
 * family rows, and the opened detail row itself is always the current copy.
 * Whole-table completed/archived caches are deliberately not merged here: they
 * can be stale after a write elsewhere, while the family rows are refreshed for
 * the open detail. Keeping this merge here (instead of inline in the page)
 * makes the override rules explicit and testable.
 */
export function mergeTodoDetailRows(
  active: TodoItem[],
  extras: TodoItem[],
  detail?: TodoItem | null,
): TodoItem[] {
  const map = new Map<string, TodoItem>();
  for (const item of extras) map.set(item.id, item);
  for (const item of active) map.set(item.id, item);
  if (detail) map.set(detail.id, detail);
  return [...map.values()];
}

/**
 * Whether the detail panel for `id` still needs its on-demand family load.
 *
 * `active` is the authoritative active list and `extras` are the family rows
 * previously fetched for this same detail; active rows win over them. Normal
 * list views only carry active rows, so a parent with completed or archived
 * children arrives with gaps (or, right after a write, with stale finished rows
 * in `extras`). `summary.children` counts every direct child of every parent,
 * finished rows included, so comparing the loaded children of each row in the
 * opened subtree with the summary tells us whether anything is missing or
 * stale:
 *
 * - the detail row is not in the active list (finished, archived, deleted or
 *   only a stale cached copy), so only the on-demand fetch holds the current
 *   copy and every write (title, progress, done state) needs a fresh one;
 * - the detail row or one of its ancestors is not loaded (for example a
 *   completed/archived row linked from a meeting);
 * - a row in the subtree has a different number of loaded children than the
 *   summary reports (hidden finished children, or a deleted row still cached);
 * - a row in the subtree has finished direct children, so its cached state may
 *   be stale after a write and should be refreshed from the store.
 *
 * When the root is active, every row already matches the summary and none is
 * finished, no fetch is needed. Cycle-safe: a hand-edited parent loop stops as
 * soon as an id repeats.
 */
export function todoDetailNeedsFamily(
  id: string,
  active: TodoItem[],
  extras: TodoItem[],
  summary: TodoSummary | null,
): boolean {
  const byId = new Map<string, TodoItem>();
  for (const row of extras) byId.set(row.id, row);
  for (const row of active) byId.set(row.id, row);
  const root = byId.get(id);
  if (!root) return true;
  // Finished rows never appear in the active list, and a row that dropped out
  // of it (completed, archived, deleted) must not be served from a stale
  // extras copy. Refetch unless the root is still active.
  if (!active.some((row) => row.id === id)) return true;
  if (root.done || root.archived) return true;
  const seenAncestors = new Set<string>([id]);
  let ancestorId = root.parent_id;
  while (ancestorId && !seenAncestors.has(ancestorId)) {
    seenAncestors.add(ancestorId);
    const ancestor = byId.get(ancestorId);
    if (!ancestor) return true;
    ancestorId = ancestor.parent_id;
  }
  if (!summary) return true;
  const childrenOf = new Map<string, TodoItem[]>();
  for (const row of byId.values()) {
    if (!row.parent_id) continue;
    const bucket = childrenOf.get(row.parent_id);
    if (bucket) bucket.push(row);
    else childrenOf.set(row.parent_id, [row]);
  }
  const seen = new Set<string>();
  const stack = [id];
  while (stack.length > 0) {
    const current = stack.pop()!;
    if (seen.has(current)) continue;
    seen.add(current);
    const stat = summary.children[current];
    const loaded = childrenOf.get(current) ?? [];
    if ((stat?.total ?? 0) !== loaded.length) return true;
    if ((stat?.done ?? 0) > 0) return true;
    for (const child of loaded) stack.push(child.id);
  }
  return false;
}
