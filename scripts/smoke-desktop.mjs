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

function regQueryValue(appId, name) {
  const run = spawnSync("reg", ["query", regKeyPath(appId), "/v", name], {
    encoding: "utf8",
    windowsHide: true,
  });
  if (run.status !== 0) return undefined;
  return parseRegQueryValue(run.stdout, name);
}

function snapshotToastRegistration(appId, backupPath) {
  if (process.platform !== "win32") return { supported: false };
  const key = regKeyPath(appId);
  const query = spawnSync("reg", ["query", key], {
    encoding: "utf8",
    windowsHide: true,
  });
  if (query.error) return { supported: false };
  if (query.status !== 0) {
    return { supported: true, keyExisted: false, backupPath: undefined };
  }
  const exported = spawnSync("reg", ["export", key, backupPath, "/y"], {
    encoding: "utf8",
    windowsHide: true,
  });
  if (exported.status !== 0) {
    // An existing key we could not snapshot is left untouched after the run.
    return { supported: false };
  }
  return { supported: true, keyExisted: true, backupPath };
}

function restoreToastRegistration(appId, snapshot) {
  if (!snapshot?.supported) return;
  const key = regKeyPath(appId);
  if (snapshot.keyExisted) {
    // Deleting first makes the imported backup an exact restore rather than a
    // merge that would keep a value the smoke run added.
    spawnSync("reg", ["delete", key, "/f"], {
      encoding: "utf8",
      windowsHide: true,
    });
    spawnSync("reg", ["import", snapshot.backupPath], {
      encoding: "utf8",
      windowsHide: true,
    });
    rmSync(snapshot.backupPath, { force: true });
  } else {
    spawnSync("reg", ["delete", key, "/f"], {
      encoding: "utf8",
      windowsHide: true,
    });
  }
}

function verifyToastRegistration(appId) {
  if (process.platform !== "win32") return { ok: true, failures: [] };
  const failures = [];
  const key = spawnSync("reg", ["query", regKeyPath(appId)], {
    encoding: "utf8",
    windowsHide: true,
  });
  if (key.status !== 0) {
    failures.push(`HKCU AppUserModelId key is missing: ${regKeyPath(appId)}`);
  }
  const displayName = regQueryValue(appId, "DisplayName");
  const iconUri = regQueryValue(appId, "IconUri");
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

async function runSmoke() {
  const exe = path.resolve(
    process.argv[2] ?? "target/debug/flowdesk-desktop.exe",
  );
  const tempDir = path.resolve("build/smoke-tmp");
  await mkdir(tempDir, { recursive: true });
  // Verification must never inherit real config/data/profile overrides.
  const isolatedEnv = Object.fromEntries(
    Object.entries(process.env).filter(
      ([key]) => !/^(FLOWDESK|INPUT|KEYMOUSE)_/i.test(key),
    ),
  );
  const appId = toastAppId();
  const registrySnapshot = snapshotToastRegistration(
    appId,
    path.join(tempDir, "aumid-backup.reg"),
  );
  const child = spawn(exe, ["--smoke-test"], {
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
    const toast = verifyToastRegistration(appId);
    evaluation.failures.push(...toast.failures);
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
    process.exitCode = 1;
  } finally {
    restoreToastRegistration(appId, registrySnapshot);
  }
}

if (
  process.argv[1] &&
  path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url))
) {
  await runSmoke();
}
