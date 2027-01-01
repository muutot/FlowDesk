import { describe, expect, it } from "vitest";
import fs from "node:fs";
import { readRustModule } from "./rustModule.mjs";
import { readModuleSources } from "./sourceFiles.mjs";
import { appSource as app } from "./appSource.mjs";

const read = (relative) =>
  fs.readFileSync(new URL(relative, import.meta.url), "utf8");

const archiveRs = readRustModule(
  new URL("../src/runtime/archive.rs", import.meta.url),
);
const runtimeRs = readRustModule(new URL("../src/runtime.rs", import.meta.url));
const importRs = read("../src/runtime/import.rs");
const networkRs = read("../src/runtime/network.rs");
const configRs = read("../src/runtime/config.rs");
const desktopArchive = read("../src-tauri/src/commands/archive.rs");
const desktopTodos = read("../src-tauri/src/commands/todos.rs");
const desktopApp = read("../src-tauri/src/app.rs");
const desktopCommands = read("../src-tauri/src/commands/mod.rs");
const service = readModuleSources(new URL("./service.ts", import.meta.url));
const archiveService = read("./service/archive.ts");
const backupSettings = read("./BackupSettings.tsx");
const archiveSettings = read("./ArchiveSettings.tsx");
const archiveDialogs = read("./ArchiveDialogs.tsx");
const appDialogs = read("./AppDialogs.tsx");
const smoke = read("./smokeTest.ts");
const runtimeService = read("./service/runtime.ts");
const todoPageDialogs = read("./TodoPageDialogs.tsx");

describe("完整归档、恢复点与桌面接线", () => {
  it("核心归档模块实现 manifest、校验、维护模式恢复与敏感配置排除", () => {
    expect(archiveRs).toContain(
      'pub const ARCHIVE_FORMAT: &str = "flowdesk-archive"',
    );
    expect(archiveRs).toContain("pub const ARCHIVE_FORMAT_VERSION: u32 = 1");
    expect(archiveRs).toContain("pub const RESTORE_POINTS_KEEP: usize = 3");
    expect(archiveRs).toContain(
      "pub fn export_archive(&self) -> Result<Vec<u8>, String>",
    );
    expect(archiveRs).toContain("pub fn restore_archive_bytes(");
    expect(archiveRs).toContain("pub fn list_restore_points(&self)");
    expect(archiveRs).toContain(
      "pub fn restore_restore_point(&self, id: &str)",
    );
    expect(archiveRs).toContain("pub fn preview_archive(bytes: &[u8])");
    expect(archiveRs).toContain("secrets_included");
    expect(archiveRs).toContain("sha256_hex");
    expect(archiveRs).toContain("write_atomic_file");
    expect(archiveRs).toContain("set_operation_paused(true)");
    expect(archiveRs).toContain('write_restore_point_locked("before-restore")');
    expect(archiveRs).toContain("legacy-todo-snapshot");
    expect(archiveRs).toContain("todos.json.import-snapshot");
    // Secrets must never be collected into archived preferences or modules.
    expect(archiveRs).toContain("ArchivePreferences");
    expect(archiveRs).not.toContain("api_token:");
    expect(archiveRs).not.toContain("sync_password");
    expect(archiveRs).not.toContain("device_id:");
    expect(runtimeRs).toContain("mod archive;");
    expect(runtimeRs).toContain("use archive::*;");
    expect(runtimeRs).toContain("pub use archive::{");
  });

  it("Rust 桌面命令存在、注册，并在恢复后重新加载打开的 JSON 存储", () => {
    for (const name of [
      "export_archive_to",
      "preview_archive_file",
      "restore_archive_file",
      "list_restore_points",
      "restore_restore_point",
    ]) {
      expect(desktopArchive).toContain(`async fn ${name}`);
      expect(desktopApp).toContain(`commands::archive::${name}`);
    }
    expect(desktopCommands).toContain("pub(crate) mod archive;");
    expect(desktopArchive).toContain("reload_desktop_state");
    for (const store of [
      "TodoStore",
      "MeetingStore",
      "TraySettingsState",
      "ReminderState",
      "PanelPlacementState",
    ]) {
      expect(desktopArchive).toContain(store);
    }
    expect(desktopArchive).toContain("reload_from_file()");
    expect(desktopArchive).toContain("spawn_blocking");
    expect(desktopArchive).toContain("MAX_ARCHIVE_BYTES");
    expect(desktopArchive).toContain("legacy-todo-snapshot");
    expect(desktopArchive).toContain("restore_todos_snapshot()");
    expect(desktopArchive).toContain(
      'create_restore_point("todo-restore-snapshot")',
    );
  });

  it("各类覆盖操作在改动前自动创建恢复点", () => {
    for (const reason of [
      "todo-clear-done",
      "todo-clear-archived",
      "todo-import",
      "todo-restore-snapshot",
    ]) {
      expect(desktopTodos).toContain(`create_restore_point("${reason}")`);
    }
    expect(importRs).toContain('"stats-import"');
    expect(networkRs).toContain(
      'create_restore_point_locked("traffic-import")',
    );
    expect(configRs).toContain('"sync-target-switch"');
    expect(archiveRs).toContain("create_restore_point_locked");
    // Merge imports do not create a restore point; only overwrite imports do.
    expect(importRs).toContain("ImportMode::Overwrite");
  });

  it("服务层封装归档 IPC，浏览器预览安全降级", () => {
    for (const call of [
      'invoke("export_archive_to", { path })',
      'invoke<ArchivePreview>("preview_archive_file", { path })',
      'invoke<ArchiveRestoreResult>("restore_archive_file", { path })',
      'invoke<RestorePointInfo[]>("list_restore_points")',
      'invoke<ArchiveRestoreResult>("restore_restore_point", { id })',
    ]) {
      expect(archiveService).toContain(call);
    }
    expect(archiveService).toContain(
      'const DESKTOP_ONLY = "完整归档仅在 FlowDesk 桌面端可用"',
    );
    expect(archiveService).toContain("if (!desktop) return [];");
    expect(archiveService).toContain('extensions: ["zip"]');
    expect(archiveService).toContain("flowdesk-archive-");
    for (const name of [
      "exportArchive,",
      "exportArchiveTo,",
      "previewArchiveFile,",
      "chooseArchivePreview,",
      "restoreArchiveFile,",
      "listRestorePoints,",
      "restoreRestorePoint,",
    ]) {
      expect(service).toContain(name);
    }
  });

  it("数据备份页展示完整归档按钮、敏感内容警告与统一恢复点列表", () => {
    expect(backupSettings).toContain("<ArchiveSettings {...archive} />");
    expect(backupSettings).toContain("archive?: ArchiveSettingsProps;");
    expect(archiveSettings).toContain("完整归档与恢复点");
    expect(archiveSettings).toContain("导出完整归档");
    expect(archiveSettings).toContain("导入完整归档");
    expect(archiveSettings).toContain("刷新恢复点");
    expect(archiveSettings).toContain("待办标题与会议内容等敏感信息");
    expect(archiveSettings).toContain("API Token");
    expect(archiveSettings).toMatch(/MongoDB\s+地址与密码/);
    expect(archiveSettings).toContain("同步端到端密码");
    expect(archiveSettings).toMatch(/设备\s+ID/);
    expect(archiveSettings).toContain("已保存筛选、我的今天、外观");
    expect(archiveSettings).toContain("本地恢复点");
    expect(archiveSettings).toContain("最多保留最近 3 份");
    expect(archiveSettings).toContain("legacy-todo-snapshot");
    expect(archiveSettings).toContain("恢复");
  });

  it("主界面接线：预览归档、恢复、恢复点撤销与设置页懒加载列表", () => {
    expect(app).toContain("service.chooseArchivePreview()");
    expect(app).toContain("service.exportArchive()");
    expect(app).toContain("service.restoreArchiveFile(path)");
    expect(app).toContain("service.restoreRestorePoint(id)");
    expect(app).toContain("service.listRestorePoints()");
    expect(app).toContain('setModal("archive-preview")');
    expect(app).toContain('setModal("archive-result")');
    expect(app).toContain('setModal("restore-point")');
    expect(app).toContain("onRestorePoint: openRestorePoint");
    expect(app).toContain("onChooseArchive: openArchiveImport");
    expect(app).toContain("onExportArchive: exportArchive");
    expect(app).toContain("onRefreshRestorePoints:");
    expect(app).toContain("<ArchiveDialogs");
    expect(app).toContain('settingsTab !== "backup"');
    expect(app).toContain('page !== "settings"');
    expect(app).not.toContain("setInterval");
    expect(backupSettings).toContain("恢复清单快照");
    expect(appDialogs).toContain("service.restoreTodosSnapshot()");
    // Existing browser guard and legacy todo snapshot path remain intact.
    expect(runtimeService).toContain("desktop = isTauri()");
    expect(todoPageDialogs).toContain("恢复清单快照");
  });

  it("预览与恢复报告展示版本、模块状态、失败项、恢复点和重启提示", () => {
    expect(archiveDialogs).toContain("确认恢复完整归档");
    expect(archiveDialogs).toContain("归档格式");
    expect(archiveDialogs).toContain("应用版本");
    expect(archiveDialogs).toContain("数据日期范围");
    expect(archiveDialogs).toContain("模块清单");
    expect(archiveDialogs).toContain("未知模块（将跳过）");
    expect(archiveDialogs).toContain("归档未包含的模块（保持现状）");
    expect(archiveDialogs).toContain("归档恢复结果");
    expect(archiveDialogs).toContain("恢复前状态已保存为恢复点");
    expect(archiveDialogs).toContain("请重启 FlowDesk");
    expect(archiveDialogs).toMatch(
      /有 \{result\.failedCount\}[\s\S]*?个模块恢复失败/,
    );
    expect(archiveDialogs).toContain("旧版待办快照只包含待办清单");
    expect(archiveDialogs).toContain("跨数据库并非单一事务");
    expect(archiveDialogs).toContain("disabled={busy || !preview.compatible}");
  });

  it("桌面冒烟测试覆盖归档导出、预览、恢复与恢复点撤销", () => {
    expect(smoke).toContain("service.exportArchiveTo(archivePath)");
    expect(smoke).toContain("service.previewArchiveFile(archivePath)");
    expect(smoke).toContain("service.restoreArchiveFile(archivePath)");
    expect(smoke).toContain("service.listRestorePoints()");
    expect(smoke).toContain("service.restoreRestorePoint(preRestorePoint.id)");
    expect(smoke).toContain("archiveSmokeOk");
    expect(smoke).toContain('reason === "before-restore"');
    expect(smoke).toContain("archiveSmokeOk &&");
  });
});
