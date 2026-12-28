import type { TodoItem } from "./types";

export type TodoDetailNavState = {
  ids: string[];
  index: number;
  canPrev: boolean;
  canNext: boolean;
};

/**
 * Which collection the detail's previous/next buttons step through: archived
 * details follow archived roots, completed details follow completed roots and
 * active details follow the filtered active roots shown in the list. When the
 * detail is not part of that collection (a sub-item, or a row filtered out by
 * search/saved filter/today), `index` is -1 and both directions are disabled so
 * navigation is a no-op instead of jumping to an unrelated first row.
 */
export function detailNavState(
  detail: Pick<TodoItem, "id" | "done" | "archived"> | null,
  activeRootIds: string[],
  completedRootIds: string[],
  archiveRootIds: string[],
): TodoDetailNavState {
  if (!detail) return { ids: [], index: -1, canPrev: false, canNext: false };
  const ids = detail.archived
    ? archiveRootIds
    : detail.done
      ? completedRootIds
      : activeRootIds;
  const index = ids.indexOf(detail.id);
  return {
    ids,
    index,
    canPrev: index > 0,
    canNext: index >= 0 && index < ids.length - 1,
  };
}
