export type ForegroundFetchState = {
  lastAt: number;
  lastRangeKey: string;
  lastRevision: number;
};

export type ForegroundFetchRequest = {
  rangeKey: string;
  revision: number;
  now: number;
};

export type ForegroundFetchDecision = {
  /** Explicit revision changes bypass the time throttle. */
  explicit: boolean;
  /** Whether the caller should start a fetch now. */
  proceed: boolean;
};

export const FOREGROUND_FETCH_THROTTLE_MS = 30_000;

/**
 * Pure foreground fetch gate. Ordinary report/status revision changes never
 * reach this function: the hook passes only the dedicated foreground revision,
 * so stats-changed/focus events stay under the 30s throttle. An explicit
 * foreground revision bypasses it. In-flight requests are cancelled by the
 * effect cleanup and guarded by a request sequence in the hook, so a newer
 * explicit request is not swallowed by the old one.
 */
export function foregroundFetchDecision(
  state: ForegroundFetchState,
  request: ForegroundFetchRequest,
): ForegroundFetchDecision {
  const explicit = state.lastRevision !== request.revision;
  const sameRange = state.lastRangeKey === request.rangeKey;
  const withinWindow =
    request.now - state.lastAt < FOREGROUND_FETCH_THROTTLE_MS;
  return {
    explicit,
    proceed: explicit || !sameRange || !withinWindow,
  };
}
