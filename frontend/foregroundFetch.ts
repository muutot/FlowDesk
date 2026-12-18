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
  /** Delay until an ordinary same-range refresh is allowed again. */
  delayMs: number;
};

export const FOREGROUND_FETCH_THROTTLE_MS = 30_000;

/**
 * Pure foreground fetch gate. Ordinary report/status revision changes stay
 * under the 30s throttle after the last successful fetch; an explicit
 * foreground revision bypasses it. The default foreground data changes on
 * flush/import/category edits, so there is no need to hit SQLite on every live
 * key-count tick.
 */
export function foregroundFetchDecision(
  state: ForegroundFetchState,
  request: ForegroundFetchRequest,
): ForegroundFetchDecision {
  const explicit = state.lastRevision !== request.revision;
  const sameRange = state.lastRangeKey === request.rangeKey;
  const elapsed = request.now - state.lastAt;
  const withinWindow = elapsed < FOREGROUND_FETCH_THROTTLE_MS;
  const proceed = explicit || !sameRange || !withinWindow;
  return {
    explicit,
    proceed,
    delayMs: proceed
      ? 0
      : Math.max(0, FOREGROUND_FETCH_THROTTLE_MS - elapsed),
  };
}

export type ForegroundFetchTarget = {
  rangeKey: string;
  start: string;
  end: string;
  demo: boolean;
  /** Only explicit user actions bump this; ordinary stats ticks leave it. */
  revision: number;
};

export type ForegroundFetchSchedulerOptions<T> = {
  load: (target: ForegroundFetchTarget) => Promise<T>;
  onResult: (result: T, target: ForegroundFetchTarget) => void;
  onError: (error: unknown, target: ForegroundFetchTarget) => void;
  now?: () => number;
  setTimer?: (callback: () => void, ms: number) => ReturnType<typeof setTimeout>;
  clearTimer?: (handle: ReturnType<typeof setTimeout>) => void;
  hidden?: boolean;
};

export type ForegroundFetchScheduler<T> = {
  /** Notify the scheduler of a dependency/ordinary revision change. */
  update: (target: ForegroundFetchTarget) => void;
  /** Hidden windows stop scheduling new work; visible windows resume. */
  setHidden: (hidden: boolean) => void;
  /** Disable fetching and invalidate any in-flight result. */
  cancel: () => void;
  /** Permanently stop (hook unmount). */
  dispose: () => void;
};

/**
 * Coordinates foreground fetches across ordinary stats ticks and explicit
 * refreshes:
 * - the first load, range/demo changes and explicit revisions fetch now;
 * - ordinary ticks inside the 30s window schedule one trailing fetch at the
 *   absolute deadline instead of cancelling/re-fetching on every tick;
 * - a tick during an in-flight request marks it dirty and schedules the
 *   trailing fetch once the current response arrives;
 * - failed requests do not advance the successful-fetch timestamp, so the next
 *   tick or explicit refresh retries.
 */
export function createForegroundFetchScheduler<T>(
  options: ForegroundFetchSchedulerOptions<T>,
): ForegroundFetchScheduler<T> {
  const now = options.now ?? (() => Date.now());
  const setTimer = options.setTimer ?? ((cb, ms) => setTimeout(cb, ms));
  const clearTimer = options.clearTimer ?? ((handle) => clearTimeout(handle));

  let lastAt = 0;
  let lastRangeKey = "";
  let lastRevision = -1;
  let hidden = options.hidden ?? false;
  let timer: ReturnType<typeof setTimeout> | null = null;
  let generation = 0;
  let inFlight = false;
  let activeTarget: ForegroundFetchTarget | null = null;
  let pending = false;
  let latest: ForegroundFetchTarget | null = null;
  let disposed = false;

  const clearPendingTimer = () => {
    if (timer !== null) clearTimer(timer);
    timer = null;
  };

  const start = (target: ForegroundFetchTarget) => {
    clearPendingTimer();
    const myGeneration = ++generation;
    inFlight = true;
    activeTarget = target;
    let request: Promise<T>;
    try {
      request = options.load(target);
    } catch (error) {
      request = Promise.reject(error);
    }
    request.then(
      (result) => {
        if (disposed || myGeneration !== generation) return;
        inFlight = false;
        lastAt = now();
        lastRangeKey = target.rangeKey;
        lastRevision = target.revision;
        options.onResult(result, target);
        if (pending) {
          pending = false;
          if (latest) update(latest);
        }
      },
      (error) => {
        if (disposed || myGeneration !== generation) return;
        inFlight = false;
        options.onError(error, target);
        if (pending) {
          pending = false;
          if (latest) update(latest);
        }
      },
    );
  };

  const update = (target: ForegroundFetchTarget) => {
    latest = target;
    if (disposed || hidden) {
      clearPendingTimer();
      return;
    }
    clearPendingTimer();
    const decision = foregroundFetchDecision(
      { lastAt, lastRangeKey, lastRevision },
      {
        rangeKey: target.rangeKey,
        revision: target.revision,
        now: now(),
      },
    );
    if (inFlight) {
      // A different range or a newer explicit revision must not wait for a
      // stale request. Repeated ordinary ticks (and the tick that carries the
      // already-running explicit revision) only mark a trailing refresh.
      const newRange = activeTarget?.rangeKey !== target.rangeKey;
      const newExplicit = activeTarget?.revision !== target.revision;
      if (newRange || newExplicit) {
        start(target);
      } else {
        pending = true;
      }
      return;
    }
    if (decision.proceed) {
      start(target);
      return;
    }
    timer = setTimer(() => {
      timer = null;
      if (!disposed && !hidden && latest) update(latest);
    }, decision.delayMs);
  };

  return {
    update,
    setHidden(nextHidden) {
      hidden = nextHidden;
      if (hidden) {
        clearPendingTimer();
      } else if (latest) {
        update(latest);
      }
    },
    cancel() {
      clearPendingTimer();
      generation += 1;
      inFlight = false;
      activeTarget = null;
      pending = false;
      latest = null;
      lastAt = 0;
      lastRangeKey = "";
      lastRevision = -1;
    },
    dispose() {
      disposed = true;
      clearPendingTimer();
      generation += 1;
      inFlight = false;
      pending = false;
    },
  };
}
