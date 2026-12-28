import type { TodoItem } from "./types";

/**
 * Decide whether the open detail should stay open after a data refresh.
 *
 * Only the refreshed active, completed and archived lists are authoritative:
 * the detail survives only while one of them still contains its id. The
 * legacy `extras` snapshot is accepted for callers but deliberately never
 * validates a detail on its own, so a stale on-demand copy cannot keep a
 * finished or deleted row alive or resurrect it when a cache reloads.
 */
export function decideDetailAfterReload(
  detailId: string | null,
  items: TodoItem[],
  completedItems: TodoItem[] | null,
  archivedItems: TodoItem[] | null,
  extras: TodoItem[],
): string | null {
  void extras;
  if (!detailId) return null;
  const kept =
    items.some((row) => row.id === detailId) ||
    (completedItems ?? []).some((row) => row.id === detailId) ||
    (archivedItems ?? []).some((row) => row.id === detailId);
  return kept ? detailId : null;
}
