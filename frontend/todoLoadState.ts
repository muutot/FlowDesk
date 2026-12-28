export type TodoListLoadState = "loading" | "error" | "empty" | "list";

/**
 * Classify an on-demand list view (completed or archive). A failed load must
 * win over the empty state so the UI never claims "nothing here" when the
 * fetch failed, and a successful empty load stays distinct from a populated
 * list. While the first load is in flight (no rows loaded yet) the view stays
 * in its loading state.
 */
export function resolveListLoadState(input: {
  loading: boolean;
  loaded: boolean;
  error: string;
  count: number;
}): TodoListLoadState {
  if (input.error) return "error";
  if (input.loading && !input.loaded) return "loading";
  if (!input.loaded) return "loading";
  if (input.count === 0) return "empty";
  return "list";
}
