import { describe, expect, it } from "vitest";
import hook from "./useDashboardData.ts?raw";
import { appSource as app } from "./appSource.mjs";

describe("dashboard foreground refresh wiring", () => {
  // Scheduling behavior is covered by foregroundFetch.test.ts with fake
  // timers; this guard only ensures the hook feeds both ordinary stats ticks
  // and explicit refreshes into that scheduler.
  it("feeds ordinary and explicit revisions into the foreground scheduler", () => {
    expect(hook).toContain("createForegroundFetchScheduler<");
    expect(hook).toContain("scheduler.update({");
    expect(hook).toContain("fgRange.start");
    expect(hook).toContain("skipForeground");
    expect(hook).toContain("setForegroundRevision((r) => r + 1)");
  });

  it("browser previews load while hidden and refresh when visible", () => {
    expect(hook).toContain(
      "if (service.desktop && !demo && document.hidden) return;",
    );
    expect(hook).toContain("if (service.desktop && document.hidden) return;");
    expect(hook).toContain("if (!service.desktop) setReport(null);");
    const browserVisibility =
      hook.match(/if \(service\.desktop\) return;[\s\S]*?\}, \[\]\);/)?.[0] ??
      "";
    expect(browserVisibility).toContain(
      'document.addEventListener("visibilitychange", onVisibility)',
    );
    expect(browserVisibility).toContain("setRevision((value) => value + 1)");
    expect(browserVisibility).toContain(
      "setStatusRevision((value) => value + 1)",
    );
  });

  it("skips foreground scheduling for panel mode", () => {
    expect(hook).toMatch(
      /if \(skipForeground\) \{\s*setForeground\(null\);\s*return;\s*\}/,
    );
    expect(hook).toContain("scheduler?.cancel();");
    expect(app).toContain(
      "useDashboardData(range, demo, fgRange, setAppIcons, panelMode)",
    );
  });
});
