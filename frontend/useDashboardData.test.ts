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

  it("foreground errors keep last-good data and expose error/loading state", () => {
    expect(hook).toContain(
      'const [foregroundError, setForegroundError] = useState("");',
    );
    expect(hook).toContain(
      "const [foregroundLoading, setForegroundLoading] = useState(!skipForeground);",
    );
    const onResultStart = hook.indexOf("onResult: (r) => {");
    const onErrorStart = hook.indexOf("onError: (error) => {");
    expect(onResultStart).toBeGreaterThan(-1);
    expect(onErrorStart).toBeGreaterThan(onResultStart);
    const onResult = hook.slice(onResultStart, onErrorStart);
    expect(onResult).toContain('setForegroundError("");');
    expect(onResult).toContain("setForegroundLoading(false);");
    const onError = hook.slice(onErrorStart, onErrorStart + 420);
    expect(onError).toContain("setForegroundError(String(error));");
    expect(onError).toContain("setForegroundLoading(false);");
    expect(onError).not.toContain("setForeground(null)");
    expect(hook).toContain("foregroundRangeRef.current !== foregroundRangeKey");
    expect(hook).toContain(
      "return {\n    report,\n    foreground,\n    foregroundError,\n    foregroundLoading,",
    );
    expect(app).toContain("foregroundError,");
    expect(app).toContain("foregroundLoading,");
    expect(app).toContain("error={foregroundError}");
    expect(app).toContain("loading={foregroundLoading}");
    expect(app).toContain("onRefresh={refreshData}");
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
