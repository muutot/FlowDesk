import { describe, expect, it } from "vitest";
import fs from "node:fs";
import { readModuleSources } from "./sourceFiles.mjs";

const read = (path) => fs.readFileSync(new URL(path, import.meta.url), "utf8");

const appTsx = read("./App.tsx");
const settingsPage = read("./SettingsPage.tsx");
const configTsx = read("./ConfigSettings.tsx");
const configTs = read("./config.ts");
const hook = read("./useConfigSettings.ts");
const dropdownTsx = read("./components/DropdownSelect.tsx");
const configSettingsTest = read("./configSettings.test.tsx");
const service = readModuleSources(new URL("./service.ts", import.meta.url));
const commandsRs = read("../src-tauri/src/commands/settings.rs");
const appRs = read("../src-tauri/src/app.rs");
const runtimeRs = read("../src/runtime.rs");
const startupRs = read("../src/runtime/startup.rs");
const configRs = read("../src/runtime/config.rs");
const sqliteRs = read("../db/src/sqlite.rs");
const dbLibRs = read("../db/src/lib.rs");

describe("高级配置接线", () => {
  it("偏好设置新增「高级配置」页签并在主界面挂载", () => {
    expect(settingsPage).toContain('{ key: "advanced", label: "高级配置" }');
    expect(settingsPage).toContain(
      'import ConfigSettings, { type ConfigSettingsProps } from "./ConfigSettings";',
    );
    expect(settingsPage).toContain('{settingsTab === "advanced" && (');
    expect(settingsPage).toContain("<ConfigSettings {...config} />");
    expect(settingsPage).toContain("config: ConfigSettingsProps;");
    expect(settingsPage).toContain("config,");

    expect(appTsx).toContain(
      'import { useConfigSettings } from "./useConfigSettings";',
    );
    expect(appTsx).toContain(
      "const configSettings = useConfigSettings(!panelMode);",
    );
    expect(appTsx).toContain("config={configSettings}");
    // 悬浮总览不挂载设置页，配置只在主窗口且未处于 panel 模式时加载。
    expect(
      appTsx.indexOf("const configSettings = useConfigSettings(!panelMode);"),
    ).toBeLessThan(appTsx.indexOf("<FloatingOverview"));
  });

  it("hook 通过 service 读取与保存，浏览器预览安全且不调用 Tauri", () => {
    expect(hook).toContain("if (!service.desktop) {");
    expect(hook).toContain("service\n      .getConfig()");
    expect(hook).toContain("toDraft(snapshot.config)");
    expect(hook).toContain("setPath(snapshot.path)");
    expect(hook).toContain("service\n      .saveConfig(config)");
    expect(hook).toContain("已保存到 config.json，重启 FlowDesk 后生效。");
    expect(hook).toContain("if (!enabled) return;");
    expect(hook).toContain(
      "JSON.stringify(draft) !== JSON.stringify(baseline)",
    );
    expect(hook).toContain(
      "if (!draft || !dirty || errorCount > 0 || saving || !service.desktop)",
    );
    expect(hook).not.toContain("setInterval");
    expect(service).toContain("if (!desktop) return null;");
    expect(service).toContain('return invoke<ConfigSnapshot>("get_config");');
    expect(service).toContain(
      'if (!desktop) throw new Error("请在 FlowDesk 桌面端保存 config.json");',
    );
    expect(service).toContain(
      'return invoke<AppConfig>("save_config", { config });',
    );
    expect(service).toContain("getConfig,");
    expect(service).toContain("saveConfig,");
    expect(service).toContain(
      'export type { AppConfig, ConfigSnapshot } from "./config";',
    );
  });

  it("界面展示 config.json 的全部叶子字段且不新增 hint/Note", () => {
    const keys = [
      "database.backend",
      "database.sqlite.path",
      "database.sqlite.table",
      "database.sqlite.backup.enable",
      "database.sqlite.backup.target",
      "database.sqlite.backup.sync_on_start",
      "database.sqlite.backup.sync_mode",
      "database.mongodb.protocol",
      "database.mongodb.database",
      "database.mongodb.username",
      "database.mongodb.password",
      "database.mongodb.authSource",
      "database.mongodb.ssl",
      "database.mongodb.replicaSet",
      "database.mongodb.appName",
      "database.mongodb.hosts",
      "database.mongodb.connectTimeoutMs",
      "database.mongodb.serverSelectionTimeoutMs",
      "database.mongodb.collection",
      "database.mongodb.fallback.enable",
      "database.mongodb.fallback.sync_mode",
      "database.mongodb.fallback.path",
      "database.mongodb.fallback.table",
      "database.mongodb.sync.passphrase",
      "database.mongodb.sync.device_id",
      "host",
      "port",
      "listener",
      "save_interval_secs",
      "api_token",
      "log.level",
      "log.file",
      "log.rotation",
      "log.console",
      "log.retention_days",
      "log.max_file_bytes",
      "log.max_total_bytes",
      "activity_archive.enabled",
      "activity_archive.keep_days",
      "foreground_segments.keep_days",
      "network.enabled",
    ];
    expect(keys).toHaveLength(41);
    expect(new Set(keys).size).toBe(41);
    for (const key of keys) {
      expect(configTsx, key).toContain(`configKey="${key}"`);
    }
    // 常显说明写在字段下方，不占用 Panel 的 hint 悬浮说明计数。
    expect(configTsx).not.toContain("hint=");
    expect(configTsx).not.toContain("<Note>");
    expect(configTs).toContain("export function defaultAppConfig(): AppConfig");
    expect(configTs).toContain(
      "export function validateDraft(draft: ConfigDraft)",
    );
    // 可选 backup/fallback 开关根据加载时的基线判断对象原本是否存在，
    // 避免“开启后再关闭”留下 enable:false 的残留对象。
    expect(hook).toContain("baseline,");
    expect(configTsx).toContain("baseline?.backup != null");
    expect(configTsx).toContain("baseline?.fallback != null");
    // 字段级错误通过 aria-invalid / aria-describedby 关联到输入控件与错误节点，
    // 包括禁用态与启用态的下拉框；API 令牌错误也绑定到对应字段。
    expect(configTsx).toContain("useId");
    expect(configTsx).toContain("aria-invalid={error ? true : undefined}");
    expect(configTsx).toContain("aria-describedby={errorIdAttr}");
    expect(configTsx).toContain("error={errors.apiToken}");
    expect(configTsx).toContain("ariaInvalid={Boolean(error)}");
    expect(configTsx).toContain("ariaDescribedBy={errorIdAttr}");
    expect(dropdownTsx).toContain("ariaInvalid?: boolean;");
    expect(dropdownTsx).toContain("ariaDescribedBy?: string;");
    expect(dropdownTsx).toContain(
      "aria-invalid={ariaInvalid ? true : undefined}",
    );
    expect(dropdownTsx).toContain("aria-describedby={ariaDescribedBy}");
    expect(configSettingsTest).toContain('aria-invalid="true"');
    expect(configSettingsTest).toContain("aria-describedby");
  });

  it("前后端校验对表名保留字、路径空白、数据库名与 API 令牌保持一致", () => {
    expect(configTs).toContain("SQLITE_RESERVED_TABLE_KEYWORDS");
    expect(configTs).toContain('lower.startsWith("sqlite_")');
    expect(configTs).toContain("表名不能使用 SQLite 保留字");
    expect(configTs).toContain("表名不能以 sqlite_ 开头");
    expect(configTs).toContain("MONGO_NAME_FORBIDDEN");
    expect(configTs).toContain("mongoBackendActive");
    expect(configTs).toContain("sqlitePrimaryActive");
    expect(configTs).toContain("fallbackTableActive");
    expect(configTs).toContain(
      'if (value.trim() === "") return "数据库路径不能为空"',
    );
    expect(configTs).toContain("数据库路径包含不允许的文件名字符");
    expect(configTs).toContain(
      'errors.apiToken = "不能只包含空白字符；留空表示不设置"',
    );
    expect(configRs).toContain("fn mongo_backend_active");
    expect(configRs).toContain('let sqlite_primary = backend == "sqlite";');
  });

  it("Tauri 命令读取原始 config.json 并通过 Runtime 校验保存", () => {
    expect(commandsRs).toContain("pub(crate) async fn get_config(");
    expect(commandsRs).toContain("pub(crate) async fn save_config(");
    expect(commandsRs).toContain("rt.persisted_config()?");
    expect(commandsRs).toContain("rt.config_file()");
    expect(commandsRs).toContain('"path": rt.config_file().to_string_lossy()');
    expect(commandsRs).toContain("rt.save_persisted_config(&config)");
    expect(commandsRs).toContain("tauri::async_runtime::spawn_blocking");
    expect(appRs).toContain("commands::settings::get_config,");
    expect(appRs).toContain("commands::settings::save_config,");

    expect(configRs).toContain("pub fn config_file(&self) -> PathBuf");
    expect(configRs).toContain(
      "pub fn persisted_config(&self) -> Result<Config, String>",
    );
    expect(configRs).toContain(
      "pub fn save_persisted_config(&self, cfg: &Config) -> Result<Config, String>",
    );
    expect(configRs).toContain("let _guard = self.config_save.lock();");
    expect(runtimeRs).toContain("config_save: Mutex<()>");
  });

  it("Rust 保存前按启动规则校验、原子替换、收紧权限并保护待处理同步日志", () => {
    expect(configRs).toContain(
      "pub(super) fn validate_config(dir: &Path, cfg: &Config)",
    );
    expect(configRs).toContain("pub(super) fn write_persisted_config(");
    expect(configRs).toContain("validate_config(dir, cfg)?;");
    expect(configRs).toContain('dir.join("sync_journal.json").exists()');
    expect(configRs).toContain("read_journal_identity(dir)");
    expect(configRs).toContain("matches_journal(&journal_identity)");
    expect(configRs).toContain("target_identity(dir, &current)");
    expect(configRs).toContain("存在尚未完成的同步记录（sync_journal.json）");
    expect(configRs).toContain("找不到当前 config.json");
    expect(configRs).toContain("无法读取当前 config.json");
    expect(configRs).toContain('dir.join(".device_id")');
    expect(configRs).toContain('dir.join("config.json.tmp")');
    expect(configRs).toContain("file.sync_all()");
    expect(configRs).toContain("std::fs::rename(&tmp, &target)");
    expect(configRs).toContain("harden_private_path(&tmp)");
    expect(configRs).toContain("harden_private_path(&target)");
    // 精确目标身份与旧目标同步日志协调，避免新配置启动时被旧目标的日志拒绝。
    for (const needle of [
      "struct TargetIdentity",
      "fn target_identity(dir: &Path, cfg: &Config)",
      "fn read_journal_identity",
      '".config-target-running.json"',
      "write_running_target_marker",
      "sync_journal.previous-target.json",
      "fn reconcile_pending_target_change",
    ]) {
      expect(configRs, needle).toContain(needle);
    }
    expect(startupRs).toContain(
      "reconcile_pending_target_change(&dir, &config);",
    );
    // 校验覆盖会导致启动 panic 或静默回退的字段。
    for (const needle of [
      "database.backend 无效",
      "validate_table_name_field(&db.sqlite.table",
      "validate_table_name_field(&fallback.table",
      "database.sqlite.backup.target 目前只支持 mongodb",
      "database.mongodb.protocol 无效",
      "database.mongodb.database 不能包含空白字符、URI 保留字符",
      "database.mongodb.hosts 第 {} 项",
      "api_token 不能只包含空白字符；留空表示不设置",
      "sync.validate_passphrase()",
      "save_interval_secs 必须在 1–300 秒之间",
      "log.level 无效",
      "log.rotation 无效",
      "log.retention_days 必须在 1–36500 天之间",
      "log.max_file_bytes 不能大于 log.max_total_bytes",
      "activity_archive.keep_days 必须在 1–36500 天之间",
      "foreground_segments.keep_days 必须在 1–36500 天之间",
      "数据库路径不能为空",
      "数据库路径包含不允许的文件名字符",
      "validate_db_path_chars",
      "数据库目录不存在",
      "数据库目录无效",
      "数据库路径指向目录",
      "日志相对路径不能逃出 logs 目录",
    ]) {
      expect(configRs, needle).toContain(needle);
    }

    expect(sqliteRs).toContain(
      "pub fn validate_table_name(name: &str) -> Result<(), String>",
    );
    for (const needle of [
      'eq_ignore_ascii_case("sqlite_")',
      "CREATE TABLE IF NOT EXISTS {name}",
      "Connection::open_in_memory()",
    ]) {
      expect(sqliteRs, needle).toContain(needle);
    }
    expect(dbLibRs).toContain("pub use sqlite::validate_table_name;");
  });

  it("Rust 测试覆盖往返保存、校验失败保持旧文件、sync 日志保护与便携权限", () => {
    const tests = read("../src/runtime/config/tests.rs");
    for (const name of [
      "persisted_config_round_trips_relative_paths_and_writes_atomically",
      "persisted_config_save_keeps_old_file_when_validation_fails",
      "config_validation_rejects_invalid_values",
      "persisted_config_save_is_blocked_when_sync_journal_target_changes",
      "persisted_config_save_blocks_enabling_e2e_sync_while_journal_pending",
      "persisted_config_journal_guard_uses_stored_identity_and_ignores_inactive_fields",
      "target_identity_mirrors_database_journal_identity_shape",
      "runtime_save_marker_and_startup_reconcile_preserve_late_old_target_journal",
      "startup_reconcile_keeps_matching_or_unrelated_journals_and_clears_stale_markers",
      "runtime_config_editor_methods_read_and_save_the_persisted_file",
    ]) {
      expect(tests, name).toContain(`fn ${name}()`);
    }
  });
});
