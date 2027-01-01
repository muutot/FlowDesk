import { describe, expect, it } from "vitest";
import fs from "node:fs";
import { readRustModule } from "./rustModule.mjs";
import { appSource } from "./appSource.mjs";
import { todoPageSource } from "./todoPageSource.mjs";
import { todoDetailSource } from "./todoDetailSource.mjs";

const sessions = readRustModule(new URL("../src/sessions.rs", import.meta.url));
const sessionsApi = fs.readFileSync(
  new URL("../src/runtime/sessions_api.rs", import.meta.url),
  "utf8",
);
const archive = readRustModule(
  new URL("../src/runtime/archive.rs", import.meta.url),
);
const commands = fs.readFileSync(
  new URL("../src-tauri/src/commands/sessions.rs", import.meta.url),
  "utf8",
);
const appRs = fs.readFileSync(
  new URL("../src-tauri/src/app.rs", import.meta.url),
  "utf8",
);
const commandsMod = fs.readFileSync(
  new URL("../src-tauri/src/commands/mod.rs", import.meta.url),
  "utf8",
);
const todoRs = fs.readFileSync(
  new URL("../todo/src/todo.rs", import.meta.url),
  "utf8",
);
const service = fs.readFileSync(
  new URL("./service/sessions.ts", import.meta.url),
  "utf8",
);
const serviceIndex = fs.readFileSync(
  new URL("./service.ts", import.meta.url),
  "utf8",
);
const hook = fs.readFileSync(
  new URL("./useTaskSessions.ts", import.meta.url),
  "utf8",
);
const visibleNow = fs.readFileSync(
  new URL("./useVisibleNow.ts", import.meta.url),
  "utf8",
);
const weeklyReview = fs.readFileSync(
  new URL("./weeklyReview.ts", import.meta.url),
  "utf8",
);
const archiveTs = fs.readFileSync(
  new URL("./archive.ts", import.meta.url),
  "utf8",
);
const todoWorkbench = fs.readFileSync(
  new URL("./TodoWorkbench.tsx", import.meta.url),
  "utf8",
);
const store = readRustModule(new URL("../src/sessions.rs", import.meta.url));

describe("任务会话计时接线", () => {
  it("会话使用独立 SQLite，不修改待办 JSON 版本", () => {
    expect(store).toContain("sessions.sqlite");
    expect(store).toContain("CREATE TABLE IF NOT EXISTS task_sessions");
    expect(store).toContain("active_slot INTEGER UNIQUE");
    expect(store).toContain("CREATE TABLE IF NOT EXISTS task_session_segments");
    expect(store).toContain(
      "CREATE TABLE IF NOT EXISTS task_session_idle_segments",
    );
    expect(store).toContain("CREATE TABLE IF NOT EXISTS task_session_settings");
    expect(store).toContain("DEFAULT_IDLE_THRESHOLD_SECONDS: u32 = 300");
    expect(store).toContain("MIN_IDLE_THRESHOLD_SECONDS: u32 = 60");
    expect(store).toContain("MAX_IDLE_THRESHOLD_SECONDS: u32 = 7200");
    expect(store).toContain("SESSIONS_ARCHIVE_VERSION: u32 = 1");
    // Only statuses in the documented set.
    for (const status of ["running", "paused", "interrupted", "completed"]) {
      expect(store).toContain(`"${status}"`);
    }
    // Todos schema version is untouched by N3.
    expect(todoRs).toContain("TODO_SCHEMA_VERSION: u32 = 11");
    expect(store).not.toContain("TODO_SCHEMA_VERSION");
  });

  it("空闲确认复用已有分钟活动，输入活跃不并入确认时长", () => {
    expect(sessionsApi).toContain("pending_in_range");
    expect(sessionsApi).toContain("has_observations");
    expect(store).toContain("detect_idle_gaps");
    expect(store).toContain("confirmed_seconds");
    expect(store).toContain("resolve_idle_segment");
    // A crash recovery never counts shutdown time silently.
    expect(store).toContain("resolve_recovered_session");
    expect(store).toContain("segment_started_at_ms");
    // Input-active is observed separately.
    expect(store).toContain("input_active_seconds");
    expect(weeklyReview).not.toContain("inputActiveSeconds");
    expect(todoWorkbench).toContain("<MyDaySessionBar");
    expect(todoWorkbench).not.toContain("setInterval");
    expect(appSource).not.toContain("setInterval");
    expect(todoPageSource).toContain("<TaskSessionRecoveryNotice");
  });

  it("IPC 命令在后端注册且前端带回退保护", () => {
    const names = [
      "list_task_sessions",
      "get_task_session_settings",
      "set_task_session_settings",
      "start_task_session",
      "pause_task_session",
      "resume_task_session",
      "stop_task_session",
      "resolve_recovered_task_session",
      "add_manual_task_session",
      "update_task_session",
      "resolve_task_session_idle",
      "delete_task_session",
    ];
    for (const name of names) {
      expect(commands).toContain(`pub(crate) async fn ${name}`);
      expect(appRs).toContain(`${name},`);
      expect(service).toContain(`"${name}"`);
      const camel = name.replace(/_([a-z])/g, (_, letter) =>
        letter.toUpperCase(),
      );
      expect(serviceIndex).toContain(camel);
    }
    expect(commandsMod).toContain("pub(crate) mod sessions;");
    expect(service).toContain("任务计时仅桌面版可用");
    expect(service).toContain("DEFAULT_IDLE_THRESHOLD_SECONDS = 300");
    expect(service).toContain("return []");
  });

  it("归档包含任务会话模块并保持旧归档兼容", () => {
    expect(archive).toContain('("task_sessions", 1)');
    expect(archive).toContain("modules/task-sessions.json");
    expect(archive).toContain("parse_task_sessions_module");
    expect(archive).toContain("replace_task_sessions_from_archive");
    expect(archiveTs).toContain('task_sessions: "任务会话"');
    expect(store).toContain("export_archive");
    expect(store).toContain("validate_archive");
    expect(store).toContain("replace_from_archive");
    // Restoring an archived running session must not leave it active.
    expect(store).toContain('"running" | "paused" => "interrupted"');
  });

  it("前端只在可见的计时叶组件中启用时钟，隐藏或卸载即清理", () => {
    expect(visibleNow).toContain("visibilitychange");
    expect(visibleNow).toContain('document.visibilityState !== "hidden"');
    expect(visibleNow).toContain("window.clearInterval(timer)");
    expect(visibleNow).toContain("return () =>");
    expect(hook).not.toContain("setInterval");
    expect(todoDetailSource).toContain("TaskSessionPanel");
    expect(todoDetailSource).toContain("taskSessions?: TaskSessionsController");
    // Weekly review prefers confirmed session time over estimates only when sessions exist.
    expect(weeklyReview).toContain("confirmedSeconds");
    expect(weeklyReview).toContain("actualTodoIds");
  });
});
