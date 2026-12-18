import { describe, expect, it } from "vitest";
import hook from "./useDashboardData.ts?raw";

describe("dashboard foreground refresh wiring", () => {
  // Scheduling behavior is covered by foregroundFetch.test.ts with fake
  // timers; this guard only ensures the hook feeds both ordinary stats ticks
  // and explicit refreshes into that scheduler.
  it("feeds ordinary and explicit revisions into the foreground scheduler", () => {
    expect(hook).toContain("createForegroundFetchScheduler<");
    expect(hook).toContain("scheduler.update({");
    expect(hook).toContain(
      "[fgRange.start, fgRange.end, demo, revision, foregroundRevision]",
    );
    expect(hook).toContain("setForegroundRevision((r) => r + 1)");
  });
});
