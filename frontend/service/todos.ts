import { invoke } from "@tauri-apps/api/core";
import type {
  TodoDoneResult,
  TodoInput,
  TodoItem,
  TodoPatch,
  TodoSummary,
} from "../types";
import { desktop, todosDemoNow } from "./runtime";
import {
  demoAddTodoProgress,
  demoArchiveCompletedTodos,
  demoClearArchivedTodos,
  demoClearDoneTodos,
  demoCreateTodo,
  demoDeleteTodo,
  demoDeleteTodoProgress,
  demoGetTodoSubtrees,
  demoGetTodoSummary,
  demoListAllTodos,
  demoListArchivedTodos,
  demoListCompletedTodos,
  demoListPlannedTodos,
  demoListTodos,
  demoReorderTodoChildren,
  demoReorderTopLevelTodos,
  demoSetTodoArchived,
  demoSetTodoDone,
  demoUpdateTodo,
  demoUpdateTodoProgress,
} from "./demo/todos";

/** Open todos only. Normal views never load finished rows; the completed view
 *  and archive fetch their rows on demand through `listCompletedTodos` and
 *  `listArchivedTodos`. */
export async function listTodos(): Promise<TodoItem[]> {
  if (!desktop) return todosDemoNow() ? demoListTodos() : [];
  return invoke<TodoItem[]>("list_todos");
}
/** Completed but not yet archived todos, loaded on demand by the completed
 *  view. */
export async function listCompletedTodos(): Promise<TodoItem[]> {
  if (!desktop) return todosDemoNow() ? demoListCompletedTodos() : [];
  return invoke<TodoItem[]>("list_completed_todos");
}
/** Explicitly archived todos only, loaded on demand by the archive view. */
export async function listArchivedTodos(): Promise<TodoItem[]> {
  if (!desktop) return todosDemoNow() ? demoListArchivedTodos() : [];
  return invoke<TodoItem[]>("list_archived_todos");
}
/** Non-archived rows carrying a planned calendar day (active and completed),
 *  backing 我的今天, 昨日待整理 and the calendar's planned-day overlays. */
export async function listPlannedTodos(): Promise<TodoItem[]> {
  if (!desktop) return todosDemoNow() ? demoListPlannedTodos() : [];
  return invoke<TodoItem[]>("list_planned_todos");
}
/** Active + completed + archived rows for whole-list exports and backups. Not
 *  used by normal views: loading finished rows stays an explicit action. */
export async function listAllTodos(): Promise<TodoItem[]> {
  if (!desktop) return todosDemoNow() ? demoListAllTodos() : [];
  const [active, completed, archived] = await Promise.all([
    listTodos(),
    listCompletedTodos(),
    listArchivedTodos(),
  ]);
  return [...active, ...completed, ...archived];
}
/** Counts for normal views without loading completed or archived rows. */
export async function getTodoSummary(): Promise<TodoSummary> {
  if (!desktop)
    return todosDemoNow()
      ? demoGetTodoSummary()
      : {
          active: 0,
          completed: 0,
          archived: 0,
          done_today: 0,
          top_level: 0,
          children: {},
        };
  return invoke<TodoSummary>("get_todo_summary");
}
/** Resolve specific rows (e.g. completed todos linked from a meeting) without
 *  loading the whole archive. Mirrors the backend's family closure. */
export async function getTodoSubtrees(ids: string[]): Promise<TodoItem[]> {
  if (ids.length === 0) return [];
  if (!desktop) return todosDemoNow() ? demoGetTodoSubtrees(ids) : [];
  return invoke<TodoItem[]>("get_todo_subtrees", { ids });
}
export async function createTodo(input: TodoInput): Promise<TodoItem> {
  if (todosDemoNow()) return demoCreateTodo(input);
  return invoke<TodoItem>("create_todo", { input });
}
export async function updateTodo(
  id: string,
  patch: TodoPatch,
): Promise<TodoItem> {
  if (todosDemoNow()) return demoUpdateTodo(id, patch);
  return invoke<TodoItem>("update_todo", { id, patch });
}
export async function setTodoDone(
  id: string,
  done: boolean,
): Promise<TodoDoneResult> {
  if (todosDemoNow()) return demoSetTodoDone(id, done);
  return invoke<TodoDoneResult>("set_todo_done", { id, done });
}
/** Move every completed, not-yet-archived row into the archive. Returns how
 *  many rows moved; active and already archived rows are untouched. */
export async function archiveCompletedTodos(): Promise<number> {
  if (todosDemoNow()) return demoArchiveCompletedTodos();
  if (!desktop) return 0;
  return invoke<number>("archive_completed_todos");
}
/** Archive or unarchive one completed row. */
export async function setTodoArchived(
  id: string,
  archived: boolean,
): Promise<TodoItem> {
  if (todosDemoNow()) return demoSetTodoArchived(id, archived);
  return invoke<TodoItem>("set_todo_archived", { id, archived });
}
/** Returns how many rows went away with it (an item takes its whole subtree). */
export async function deleteTodo(id: string): Promise<number> {
  if (todosDemoNow()) return demoDeleteTodo(id);
  return invoke<number>("delete_todo", { id });
}
export async function clearDoneTodos(): Promise<number> {
  if (todosDemoNow()) return demoClearDoneTodos();
  if (!desktop) return 0;
  return invoke<number>("clear_done_todos");
}
/** Clear completed (not archived) todos after saving the recovery snapshot
 *  used by imports. Returns how many rows were removed, including finished
 *  children. Browser demo removes them from memory only. */
export async function clearDoneTodosWithSnapshot(): Promise<number> {
  if (todosDemoNow()) return demoClearDoneTodos();
  if (!desktop) return 0;
  return invoke<number>("clear_done_todos_with_snapshot");
}
export async function clearArchivedTodos(): Promise<number> {
  if (todosDemoNow()) return demoClearArchivedTodos();
  if (!desktop) return 0;
  return invoke<number>("clear_archived_todos");
}
/** Clear archived todos after saving the same recovery snapshot used before
 *  imports and clear-completed. */
export async function clearArchivedTodosWithSnapshot(): Promise<number> {
  if (todosDemoNow()) return demoClearArchivedTodos();
  if (!desktop) return 0;
  return invoke<number>("clear_archived_todos_with_snapshot");
}
/** Persist the complete child order for one parent. */
export async function reorderTodoChildren(
  parentId: string,
  orderedIds: string[],
): Promise<TodoItem[]> {
  if (todosDemoNow()) return demoReorderTodoChildren(parentId, orderedIds);
  return invoke<TodoItem[]>("reorder_todo_children", { parentId, orderedIds });
}
/** Persist the complete manual order of the active top-level todos. Finished
 *  and archived roots stay outside the list, matching the Rust store. */
export async function reorderTopLevelTodos(
  orderedIds: string[],
): Promise<TodoItem[]> {
  if (todosDemoNow()) return demoReorderTopLevelTodos(orderedIds);
  return invoke<TodoItem[]>("reorder_todo_roots", { orderedIds });
}
export async function addTodoProgress(
  id: string,
  text: string,
): Promise<TodoItem> {
  if (todosDemoNow()) return demoAddTodoProgress(id, text);
  return invoke<TodoItem>("add_todo_progress", { id, text });
}
export async function updateTodoProgress(
  id: string,
  index: number,
  text: string,
): Promise<TodoItem> {
  if (todosDemoNow()) return demoUpdateTodoProgress(id, index, text);
  return invoke<TodoItem>("update_todo_progress", { id, index, text });
}
export async function deleteTodoProgress(
  id: string,
  index: number,
): Promise<TodoItem> {
  if (todosDemoNow()) return demoDeleteTodoProgress(id, index);
  return invoke<TodoItem>("delete_todo_progress", { id, index });
}
