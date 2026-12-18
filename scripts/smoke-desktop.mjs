// Exercises the real WebView2 -> Tauri IPC -> Rust -> SQLite path.
// Uses an isolated temporary database; native input listening is disabled.
import { spawn } from "node:child_process";
import { readFile, mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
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
  if (
    code !== 0 ||
    !result.ok ||
    !result.desktop ||
    !result.tray_webviews_released ||
    !result.main_recreated ||
    !result.interactions?.tray_registered ||
    !result.interactions?.tray_visible ||
    !result.status?.integrity?.desktop_access
  )
    throw Error("Native IPC verification failed: " + JSON.stringify(result));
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
}
