import { describe, expect, it } from "vitest";
import {
  FOREGROUND_FETCH_THROTTLE_MS,
  foregroundFetchDecision,
} from "./foregroundFetch";

describe("foreground fetch scheduling", () => {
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
      }).proceed,
    ).toBe(false);
    expect(
      foregroundFetchDecision(state, {
        rangeKey: state.lastRangeKey,
        revision: 0,
        now: 1_000 + FOREGROUND_FETCH_THROTTLE_MS,
      }).proceed,
    ).toBe(true);
  });

  it("lets an explicit foreground revision bypass in-flight ordinary refreshes", () => {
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
});
