import { describe, expect, it } from "vitest";
import {
  evaluateSmokeResult,
  parseRegQueryValue,
} from "./smoke-desktop.mjs";

function smokeResult(overrides = {}) {
  return {
    ok: true,
    desktop: true,
    tray_webviews_released: true,
    main_recreated: true,
    interactions: {
      ok: true,
      tray_registered: true,
      tray_visible: true,
    },
    status: { integrity: { desktop_access: true } },
    ...overrides,
  };
}

describe("smoke-desktop evaluation", () => {
  it("passes a clean result with no warnings", () => {
    const evaluation = evaluateSmokeResult(smokeResult());
    expect(evaluation).toEqual({ ok: true, failures: [], warnings: [] });
  });

  it("treats tray_visible=false as a warning by default", () => {
    const result = smokeResult();
    result.interactions.tray_visible = false;
    const evaluation = evaluateSmokeResult(result);
    expect(evaluation.ok).toBe(true);
    expect(evaluation.failures).toEqual([]);
    expect(evaluation.warnings.some((w) => w.includes("tray_visible"))).toBe(
      true,
    );
  });

  it("fails when tray_visible=false and the strict gate is enabled", () => {
    const result = smokeResult();
    result.interactions.tray_visible = false;
    const evaluation = evaluateSmokeResult(result, {
      requireTrayVisible: true,
    });
    expect(evaluation.ok).toBe(false);
    expect(evaluation.failures.some((f) => f.includes("tray_visible"))).toBe(
      true,
    );
  });

  it("always fails when tray_registered=false", () => {
    for (const requireTrayVisible of [false, true]) {
      const result = smokeResult();
      result.interactions.tray_registered = false;
      const evaluation = evaluateSmokeResult(result, { requireTrayVisible });
      expect(evaluation.ok).toBe(false);
      expect(
        evaluation.failures.some((f) => f.includes("tray_registered")),
      ).toBe(true);
    }
  });

  it("fails on non-zero exit codes and deterministic mismatches", () => {
    const exit = evaluateSmokeResult(smokeResult(), { exitCode: 1 });
    expect(exit.ok).toBe(false);
    expect(exit.failures.some((f) => f.includes("exited with code 1"))).toBe(
      true,
    );

    const missingAccess = smokeResult({
      status: { integrity: { desktop_access: false } },
    });
    expect(evaluateSmokeResult(missingAccess).ok).toBe(false);

    const missingRecreation = smokeResult({ main_recreated: false });
    expect(evaluateSmokeResult(missingRecreation).ok).toBe(false);
  });

  it("parses REG_SZ values from reg query output", () => {
    const output = [
      "",
      "HKEY_CURRENT_USER\\Software\\Classes\\AppUserModelId\\dev.input.desktop",
      "    DisplayName    REG_SZ    FlowDesk",
      "",
    ].join("\r\n");
    expect(parseRegQueryValue(output, "DisplayName")).toBe("FlowDesk");
    expect(parseRegQueryValue(output, "IconUri")).toBeUndefined();
    const withIcon = `${output}\r\n    IconUri    REG_SZ    C:\\Program Files\\FlowDesk\\flowdesk-desktop.exe\r\n`;
    expect(parseRegQueryValue(withIcon, "IconUri")).toBe(
      "C:\\Program Files\\FlowDesk\\flowdesk-desktop.exe",
    );
  });
});
