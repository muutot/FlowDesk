import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  FOREGROUND_FETCH_THROTTLE_MS,
  createForegroundFetchScheduler,
  foregroundFetchDecision,
  type ForegroundFetchTarget,
} from "./foregroundFetch";

function target(
  revision = 0,
  start = "2026-01-01",
  end = "2026-01-01",
  demo = false,
): ForegroundFetchTarget {
  return {
    rangeKey: `${start}|${end}|${demo ? "demo" : "live"}`,
    start,
    end,
    demo,
    revision,
  };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

describe("foreground fetch scheduling", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(1_700_000_000_000);
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("keeps ordinary same-range refresh inside the 30s throttle", () => {
    const state = {
      lastAt: 1_000,
      lastRangeKey: "2026-01-01|2026-01-01",
      lastRevision: 0,
    };
    expect(
      foregroundFetchDecision(state, {
        rangeKey: state.lastRangeKey,
        revision: 0,
        now: 1_000 + FOREGROUND_FETCH_THROTTLE_MS - 1,
      }),
    ).toMatchObject({ explicit: false, proceed: false, delayMs: 1 });
    expect(
      foregroundFetchDecision(state, {
        rangeKey: state.lastRangeKey,
        revision: 0,
        now: 1_000 + FOREGROUND_FETCH_THROTTLE_MS,
      }).proceed,
    ).toBe(true);
  });

  it("lets an explicit foreground revision bypass the throttle", () => {
    const decision = foregroundFetchDecision(
      {
        lastAt: 1_000,
        lastRangeKey: "2026-01-01|2026-01-01",
        lastRevision: 0,
      },
      {
        rangeKey: "2026-01-01|2026-01-01",
        revision: 1,
        now: 2_000,
      },
    );
    expect(decision.explicit).toBe(true);
    expect(decision.proceed).toBe(true);
  });

  it("trailing-refreshes ordinary stats ticks once per 30s without cancelling the deadline", async () => {
    const loads: ForegroundFetchTarget[] = [];
    const scheduler = createForegroundFetchScheduler<number>({
      load: (request) => {
        loads.push(request);
        return Promise.resolve(loads.length);
      },
      onResult: vi.fn(),
      onError: vi.fn(),
    });

    scheduler.update(target(0));
    await vi.advanceTimersByTimeAsync(0);
    expect(loads).toHaveLength(1);

    // Live key-count ticks every 1.2s must not fetch again immediately.
    await vi.advanceTimersByTimeAsync(1_200);
    scheduler.update(target(0));
    await vi.advanceTimersByTimeAsync(1_200);
    scheduler.update(target(0));
    expect(loads).toHaveLength(1);

    await vi.advanceTimersByTimeAsync(FOREGROUND_FETCH_THROTTLE_MS - 2_400 - 1);
    expect(loads).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(loads).toHaveLength(2);
  });

  it("retries on the next stats tick after an initial failure", async () => {
    let attempts = 0;
    const results: number[] = [];
    const errors: unknown[] = [];
    const scheduler = createForegroundFetchScheduler<number>({
      load: () => {
        attempts += 1;
        return attempts === 1
          ? Promise.reject(new Error("database busy"))
          : Promise.resolve(42);
      },
      onResult: (value) => results.push(value),
      onError: (error) => errors.push(error),
    });

    scheduler.update(target(0));
    await vi.advanceTimersByTimeAsync(0);
    expect(attempts).toBe(1);
    expect(errors).toHaveLength(1);

    await vi.advanceTimersByTimeAsync(1_200);
    scheduler.update(target(0));
    await vi.advanceTimersByTimeAsync(0);
    expect(attempts).toBe(2);
    expect(results).toEqual([42]);
  });

  it("keeps reporting errors after a previous success and retries cleanly", async () => {
    let attempts = 0;
    const results: number[] = [];
    const errors: string[] = [];
    const scheduler = createForegroundFetchScheduler<number>({
      load: () => {
        attempts += 1;
        if (attempts === 1) return Promise.resolve(42);
        if (attempts === 2) return Promise.reject(new Error("busy"));
        return Promise.resolve(43);
      },
      onResult: (value) => results.push(value),
      onError: (error) => errors.push(String(error)),
    });

    scheduler.update(target(0));
    await vi.advanceTimersByTimeAsync(0);
    expect(results).toEqual([42]);

    await vi.advanceTimersByTimeAsync(FOREGROUND_FETCH_THROTTLE_MS);
    scheduler.update(target(0));
    await vi.advanceTimersByTimeAsync(0);
    expect(errors).toEqual(["Error: busy"]);
    // The hook decides whether to keep the last-good result; the scheduler
    // must retry on the next tick after failure instead of throttling it.
    expect(results).toEqual([42]);

    await vi.advanceTimersByTimeAsync(1_200);
    scheduler.update(target(0));
    await vi.advanceTimersByTimeAsync(0);
    expect(results).toEqual([42, 43]);
    expect(errors).toHaveLength(1);
  });

  it("fetches immediately when an explicit refresh arrives inside the throttle", async () => {
    const loads: ForegroundFetchTarget[] = [];
    const scheduler = createForegroundFetchScheduler<number>({
      load: (request) => {
        loads.push(request);
        return Promise.resolve(loads.length);
      },
      onResult: vi.fn(),
      onError: vi.fn(),
    });

    scheduler.update(target(0));
    await vi.advanceTimersByTimeAsync(0);
    await vi.advanceTimersByTimeAsync(5_000);
    scheduler.update(target(0));
    expect(loads).toHaveLength(1);
    scheduler.update(target(1));
    await vi.advanceTimersByTimeAsync(0);
    expect(loads).toHaveLength(2);
    expect(loads[1].revision).toBe(1);
  });

  it("marks a trailing refresh while a fetch is in flight", async () => {
    const requests: ReturnType<typeof deferred<number>>[] = [];
    const results: number[] = [];
    const scheduler = createForegroundFetchScheduler<number>({
      load: () => {
        const request = deferred<number>();
        requests.push(request);
        return request.promise;
      },
      onResult: (value) => results.push(value),
      onError: vi.fn(),
    });

    scheduler.update(target(0));
    scheduler.update(target(0));
    expect(requests).toHaveLength(1);

    requests[0].resolve(1);
    await vi.advanceTimersByTimeAsync(0);
    expect(results).toEqual([1]);

    await vi.advanceTimersByTimeAsync(FOREGROUND_FETCH_THROTTLE_MS - 1);
    expect(requests).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(requests).toHaveLength(2);
  });

  it("supersedes an in-flight fetch for an explicit revision or range change", async () => {
    const requests: ReturnType<typeof deferred<string>>[] = [];
    const results: string[] = [];
    const scheduler = createForegroundFetchScheduler<string>({
      load: (request) => {
        const pending = deferred<string>();
        requests.push(pending);
        return pending.promise;
      },
      onResult: (value) => results.push(value),
      onError: vi.fn(),
    });

    scheduler.update(target(0));
    scheduler.update(target(1));
    // The tick carrying the already-running explicit revision must not
    // supersede it again.
    scheduler.update(target(1));
    expect(requests).toHaveLength(2);

    requests[1].resolve("explicit");
    requests[0].resolve("stale");
    await vi.advanceTimersByTimeAsync(0);
    expect(results).toEqual(["explicit"]);

    scheduler.update(target(1, "2026-02-01", "2026-02-01"));
    expect(requests).toHaveLength(3);
  });

  it("stops scheduling while hidden and resumes when visible", async () => {
    const loads: ForegroundFetchTarget[] = [];
    const scheduler = createForegroundFetchScheduler<number>({
      load: (request) => {
        loads.push(request);
        return Promise.resolve(loads.length);
      },
      onResult: vi.fn(),
      onError: vi.fn(),
    });

    scheduler.update(target(0));
    await vi.advanceTimersByTimeAsync(0);
    expect(loads).toHaveLength(1);

    scheduler.setHidden(true);
    scheduler.update(target(0));
    await vi.advanceTimersByTimeAsync(FOREGROUND_FETCH_THROTTLE_MS * 2);
    expect(loads).toHaveLength(1);

    scheduler.setHidden(false);
    await vi.advanceTimersByTimeAsync(0);
    expect(loads).toHaveLength(2);
  });
});
