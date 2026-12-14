import { describe, expect, it } from "vitest";
import hook from "./useDashboardData.ts?raw";

describe("dashboard foreground refresh wiring", () => {
  it("uses a dedicated foreground revision instead of report revision", () => {
    expect(hook).toContain("const [foregroundRevision, setForegroundRevision]");
    expect(hook).toContain("revision: foregroundRevision");
    expect(hook).toMatch(
      /\}, \[fgRange\.start, fgRange\.end, demo, foregroundRevision\]\);/,
    );
    expect(hook).not.toMatch(
      /\}, \[fgRange\.start, fgRange\.end, demo, revision\]\);/,
    );
    expect(hook).toContain("setForegroundRevision((r) => r + 1)");
  });

  it("drops stale foreground responses and ignores std listener races", () => {
    expect(hook).toContain("requestSeq !== seqRef.current");
    expect(hook).toContain("offs.forEach((off) => off())");
  });
});
