import type { TodoProgress } from "./types";

/** Identity of the progress entry being edited; resolving it against the
 *  current list keeps the editor attached when earlier entries are deleted. */
export type ProgressEditTarget = Pick<TodoProgress, "at" | "text">;

export function resolveProgressEditIndex(
  progress: readonly TodoProgress[],
  target: ProgressEditTarget | null,
): number | null {
  if (!target) return null;
  const index = progress.findIndex(
    (entry) => entry.at === target.at && entry.text === target.text,
  );
  return index >= 0 ? index : null;
}
