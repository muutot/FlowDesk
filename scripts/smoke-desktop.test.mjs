import { afterEach, describe, expect, it, vi } from "vitest";
import { existsSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import {
  evaluateSmokeResult,
  parseRegQueryValue,
  restoreToastRegistration,
  runSmoke,
  snapshotToastRegistration,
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

describe("smoke-desktop toast registration guard", () => {
  const tempDirs = [];
  const tempDir = () => {
    const dir = mkdtempSync(path.join(os.tmpdir(), "flowdesk-smoke-test-"));
    tempDirs.push(dir);
    return dir;
  };
  afterEach(() => {
    vi.restoreAllMocks();
    for (const dir of tempDirs.splice(0)) {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  const appKey = "HKCU\\Software\\Classes\\AppUserModelId\\dev.test.app";

  it("aborts before spawning when an existing key cannot be exported", async () => {
    const calls = [];
    const runReg = (args) => {
      calls.push(args);
      if (args[0] === "query") return { status: 0, stdout: "", stderr: "" };
      if (args[0] === "export") return { status: 1, stderr: "access denied" };
      return { status: 0 };
    };
    const spawned = [];
    const exitCodes = [];
    const errors = [];
    vi.spyOn(console, "error").mockImplementation((...args) => {
      errors.push(args.join(" "));
    });
    await runSmoke({
      argv: ["node", "smoke-desktop.mjs"],
      platform: "win32",
      runReg,
      spawnChild: (...args) => {
        spawned.push(args);
        throw new Error("must not spawn after snapshot failure");
      },
      tempDir: tempDir(),
      setExitCode: (code) => exitCodes.push(code),
    });
    expect(spawned).toEqual([]);
    expect(exitCodes).toEqual([1]);
    expect(calls.some((args) => args[0] === "export")).toBe(true);
    expect(errors.join("\n")).toContain("access denied");
    expect(errors.join("\n")).toContain("aborting smoke test before launch");
  });

  it("snapshot records an existing key only after a successful export", () => {
    const backup = path.join(tempDir(), "aumid-backup.reg");
    const calls = [];
    const snapshot = snapshotToastRegistration("dev.test.app", backup, {
      platform: "win32",
      runReg: (args) => {
        calls.push(args);
        return { status: 0, stdout: "", stderr: "" };
      },
    });
    expect(snapshot).toEqual({
      supported: true,
      keyExisted: true,
      backupPath: backup,
    });
    expect(calls.map((args) => args[0])).toEqual(["query", "export"]);

    const absentCalls = [];
    const absent = snapshotToastRegistration("dev.test.app", backup, {
      platform: "win32",
      runReg: (args) => {
        absentCalls.push(args);
        return { status: 1, stdout: "", stderr: "" };
      },
    });
    expect(absent).toEqual({
      supported: true,
      keyExisted: false,
      backupPath: undefined,
    });
    expect(absentCalls.map((args) => args[0])).toEqual(["query"]);
  });

  it("restore removes the backup only after a successful import", () => {
    const backup = path.join(tempDir(), "aumid-backup.reg");
    writeFileSync(backup, "backup");
    const calls = [];
    const result = restoreToastRegistration(
      "dev.test.app",
      { supported: true, keyExisted: true, backupPath: backup },
      {
        runReg: (args) => {
          calls.push(args);
          return { status: 0, stdout: "", stderr: "" };
        },
      },
    );
    expect(result).toEqual({ ok: true, failures: [] });
    expect(calls).toEqual([
      ["delete", appKey, "/f"],
      ["import", backup],
    ]);
    expect(existsSync(backup)).toBe(false);
  });

  it("delete failure keeps the backup and reports failure", () => {
    const backup = path.join(tempDir(), "aumid-backup.reg");
    writeFileSync(backup, "backup");
    const result = restoreToastRegistration(
      "dev.test.app",
      { supported: true, keyExisted: true, backupPath: backup },
      {
        runReg: (args) =>
          args[0] === "delete"
            ? { status: 1, stderr: "denied" }
            : { status: 0 },
      },
    );
    expect(result.ok).toBe(false);
    expect(result.failures.join(" ")).toContain("could not delete");
    expect(result.failures.join(" ")).toContain("denied");
    expect(existsSync(backup)).toBe(true);
  });

  it("import failure keeps the backup and surfaces its preserved path", () => {
    const backup = path.join(tempDir(), "aumid-backup.reg");
    writeFileSync(backup, "backup");
    const result = restoreToastRegistration(
      "dev.test.app",
      { supported: true, keyExisted: true, backupPath: backup },
      {
        runReg: (args) =>
          args[0] === "import"
            ? { status: 1, stderr: "invalid file" }
            : { status: 0 },
      },
    );
    expect(result.ok).toBe(false);
    expect(result.failures.join(" ")).toContain("invalid file");
    expect(result.failures.join(" ")).toContain(
      `backup preserved at ${backup}`,
    );
    expect(existsSync(backup)).toBe(true);
  });

  it("key-absent snapshot deletes the key created by the smoke run", () => {
    const calls = [];
    const result = restoreToastRegistration(
      "dev.test.app",
      { supported: true, keyExisted: false, backupPath: undefined },
      {
        runReg: (args) => {
          calls.push(args);
          return { status: 0, stdout: "", stderr: "" };
        },
      },
    );
    expect(result).toEqual({ ok: true, failures: [] });
    expect(calls).toEqual([["delete", appKey, "/f"]]);
  });
});
