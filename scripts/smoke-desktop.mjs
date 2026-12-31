// Exercises the real WebView2 -> Tauri IPC -> Rust -> SQLite path.
// Uses an isolated temporary database; native input listening is disabled.
import { spawn, spawnSync } from "node:child_process";
import { readFileSync, rmSync } from "node:fs";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const REPO_ROOT = path.resolve(
  path.dirname(fileURLToPath(import.meta.url)),
  "..",
);
const TOAST_DISPLAY_NAME = "FlowDesk";

/**
 * Decide whether a smoke result passes.
 *
 * `tray_visible` depends on the OS tray overflow area (Windows 11 hides new
 * tray icons by default), so it is only a warning unless the caller explicitly
 * requires it (`FLOWDESK_REQUIRE_TRAY_VISIBLE=1`, used by CI). Every other
 * field is deterministic and always fails when wrong.
 */
export function evaluateSmokeResult(
  result,
  { requireTrayVisible = false, exitCode = 0 } = {},
) {
  const failures = [];
  const warnings = [];
  const expectTrue = (value, message) => {
    if (value !== true) failures.push(message);
  };
  if (exitCode !== 0) failures.push(`exe exited with code ${exitCode}`);
  expectTrue(result?.ok, "result.ok is not true");
  expectTrue(result?.desktop, "desktop mode was not reported");
  expectTrue(
    result?.tray_webviews_released,
    "tray mode did not release every WebView",
  );
  expectTrue(result?.main_recreated, "main window was not recreated");
  expectTrue(
    result?.interactions?.tray_registered,
    "interactions.tray_registered is not true",
  );
  expectTrue(
    result?.status?.integrity?.desktop_access,
    "desktop access check failed",
  );
  if (result?.interactions?.tray_visible !== true) {
    if (requireTrayVisible) {
      failures.push("tray_visible is false (FLOWDESK_REQUIRE_TRAY_VISIBLE=1)");
    } else {
      warnings.push(
        "tray_visible is false (Windows 11 tray overflow? Set FLOWDESK_REQUIRE_TRAY_VISIBLE=1 to enforce)",
      );
    }
  }
  return { ok: failures.length === 0, failures, warnings };
}

/** Extract one REG_SZ value from `reg query` output. */
export function parseRegQueryValue(output, name) {
  for (const line of String(output).split(/\r?\n/)) {
    const match = line.match(/^\s*(\S+)\s+REG_SZ(?:\s+(.*))?$/);
    if (match && match[1].toLowerCase() === name.toLowerCase()) {
      return match[2] ?? "";
    }
  }
  return undefined;
}

function regKeyPath(appId) {
  return `HKCU\\Software\\Classes\\AppUserModelId\\${appId}`;
}

/** Default `reg` runner; injectable for tests without touching the registry. */
const defaultRunReg = (args) =>
  spawnSync("reg", args, {
    encoding: "utf8",
    windowsHide: true,
  });

function describeRegFailure(run) {
  const status = run?.error ? run.error.message : `exit ${run?.status}`;
  const detail = [run?.stderr, run?.stdout].filter(Boolean).join(" ").trim();
  return detail ? `${status}: ${detail}` : status;
}

function regQueryValue(appId, name, runReg = defaultRunReg) {
  const run = runReg(["query", regKeyPath(appId), "/v", name]);
  if (run.error || run.status !== 0) return undefined;
  return parseRegQueryValue(run.stdout, name);
}

/**
 * Snapshot the existing toast AppUserModelId key before the smoke child runs.
 * An existing key that cannot be exported is fatal: launching anyway would let
 * the child overwrite it with the debug exe path and leave no way to restore.
 */
export function snapshotToastRegistration(
  appId,
  backupPath,
  { platform = process.platform, runReg = defaultRunReg } = {},
) {
  if (platform !== "win32") return { supported: false };
  const key = regKeyPath(appId);
  const query = runReg(["query", key]);
  if (query.error) return { supported: false };
  if (query.status !== 0) {
    return { supported: true, keyExisted: false, backupPath: undefined };
  }
  const exported = runReg(["export", key, backupPath, "/y"]);
  if (exported.error || exported.status !== 0) {
    throw new Error(
      `cannot export existing toast registry key ${key} to ${backupPath} ` +
        `(${describeRegFailure(exported)}); aborting smoke test before launch`,
    );
  }
  return { supported: true, keyExisted: true, backupPath };
}

/**
 * Undo the smoke child's toast registration changes. A failed restore keeps
 * the exported backup and reports its path instead of deleting the only copy.
 */
export function restoreToastRegistration(
  appId,
  snapshot,
  { runReg = defaultRunReg } = {},
) {
  if (!snapshot?.supported) return { ok: true, failures: [] };
  const key = regKeyPath(appId);
  const failures = [];
  if (snapshot.keyExisted) {
    // Deleting first makes the imported backup an exact restore rather than a
    // merge that would keep a value the smoke run added.
    const deleted = runReg(["delete", key, "/f"]);
    if (deleted.error || deleted.status !== 0) {
      failures.push(
        `could not delete ${key} before restoring the toast registration: ` +
          describeRegFailure(deleted),
      );
    }
    const imported = runReg(["import", snapshot.backupPath]);
    if (imported.error || imported.status !== 0) {
      failures.push(
        `could not import toast registry backup ${snapshot.backupPath}: ` +
          `${describeRegFailure(imported)}; backup preserved at ${snapshot.backupPath}`,
      );
    } else if (failures.length === 0) {
      rmSync(snapshot.backupPath, { force: true });
    }
  } else {
    const deleted = runReg(["delete", key, "/f"]);
    if (deleted.error || deleted.status !== 0) {
      failures.push(
        `could not remove ${key} created by the smoke run: ` +
          describeRegFailure(deleted),
      );
    }
  }
  return { ok: failures.length === 0, failures };
}

function verifyToastRegistration(
  appId,
  { platform = process.platform, runReg = defaultRunReg } = {},
) {
  if (platform !== "win32") return { ok: true, failures: [] };
  const failures = [];
  const key = runReg(["query", regKeyPath(appId)]);
  if (key.error || key.status !== 0) {
    failures.push(`HKCU AppUserModelId key is missing: ${regKeyPath(appId)}`);
  }
  const displayName = regQueryValue(appId, "DisplayName", runReg);
  const iconUri = regQueryValue(appId, "IconUri", runReg);
  if (displayName !== TOAST_DISPLAY_NAME) {
    failures.push(
      `DisplayName is ${JSON.stringify(displayName)}, expected ${JSON.stringify(TOAST_DISPLAY_NAME)}`,
    );
  }
  if (!iconUri) failures.push("IconUri is missing");
  return { ok: failures.length === 0, failures };
}

function toastAppId() {
  const config = JSON.parse(
    readFileSync(path.join(REPO_ROOT, "src-tauri", "tauri.conf.json"), "utf8"),
  );
  return config.identifier;
}

export async function runSmoke({
  argv = process.argv,
  platform = process.platform,
  runReg = defaultRunReg,
  spawnChild = spawn,
  tempDir: tempDirOption = "build/smoke-tmp",
  setExitCode = (code) => {
    process.exitCode = code;
  },
} = {}) {
  const exe = path.resolve(argv[2] ?? "target/debug/flowdesk-desktop.exe");
  const tempDir = path.resolve(tempDirOption);
  await mkdir(tempDir, { recursive: true });
  // Verification must never inherit real config/data/profile overrides.
  const isolatedEnv = Object.fromEntries(
    Object.entries(process.env).filter(
      ([key]) => !/^(FLOWDESK|INPUT|KEYMOUSE)_/i.test(key),
    ),
  );
  const appId = toastAppId();
  let registrySnapshot;
  try {
    registrySnapshot = snapshotToastRegistration(
      appId,
      path.join(tempDir, "aumid-backup.reg"),
      { platform, runReg },
    );
  } catch (error) {
    console.error(String(error));
    setExitCode(1);
    return;
  }
  const child = spawnChild(exe, ["--smoke-test"], {
    windowsHide: true,
    env: { ...isolatedEnv, TEMP: tempDir, TMP: tempDir },
    stdio: ["ignore", "pipe", "pipe"],
  });
  let output = "";
  child.stdout.on("data", (d) => (output += d));
  child.stderr.on("data", (d) => (output += d));
  const resultPath = path.join(
    tempDir,
    "flowdesk-smoke-" + child.pid,
    "result.json",
  );
  const timer = setTimeout(() => {
    child.kill();
  }, 45000);
  try {
    const code = await new Promise((resolve, reject) => {
      child.on("error", reject);
      child.on("exit", resolve);
    });
    clearTimeout(timer);
    const result = JSON.parse(await readFile(resultPath, "utf8"));
    const evaluation = evaluateSmokeResult(result, {
      requireTrayVisible: process.env.FLOWDESK_REQUIRE_TRAY_VISIBLE === "1",
      exitCode: code,
    });
    const toast = verifyToastRegistration(appId, { platform, runReg });
    evaluation.failures.push(...toast.failures);
    const restored = restoreToastRegistration(appId, registrySnapshot, {
      runReg,
    });
    registrySnapshot = null;
    evaluation.failures.push(...restored.failures);
    evaluation.ok = evaluation.failures.length === 0;
    for (const warning of evaluation.warnings) {
      console.warn("WARN: " + warning);
    }
    if (!evaluation.ok) {
      throw Error(
        "Native IPC verification failed: " +
          evaluation.failures.join("; ") +
          " :: " +
          JSON.stringify(result),
      );
    }
    await mkdir("build", { recursive: true });
    await writeFile(
      "build/desktop-smoke-result.json",
      JSON.stringify(result, null, 2),
    );
    console.log(
      "PASS: native WebView2 IPC, 7 keys + 3 clicks, pause/resume, persistent save, live/database de-duplication, full backup/restore, actual Shell tray registration, tray action queue, rapid panel reopen, main window restore, zero-WebView tray release and main recreation.",
    );
    console.log("Evidence: build/desktop-smoke-result.json");
  } catch (error) {
    clearTimeout(timer);
    console.error(String(error));
    console.error(output);
    setExitCode(1);
  } finally {
    if (registrySnapshot) {
      const restored = restoreToastRegistration(appId, registrySnapshot, {
        runReg,
      });
      if (!restored.ok) {
        console.error(
          "Failed to restore toast registration: " +
            restored.failures.join("; "),
        );
        setExitCode(1);
      }
    }
  }
}

if (
  process.argv[1] &&
  path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url))
) {
  await runSmoke();
}
