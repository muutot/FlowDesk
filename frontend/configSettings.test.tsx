import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import ConfigSettings from "./ConfigSettings";
import {
  defaultAppConfig,
  toDraft,
  type AppConfig,
  type ConfigDraft,
} from "./config";
import type { ConfigSettingsState } from "./useConfigSettings";

function fullConfig(): AppConfig {
  const config = defaultAppConfig();
  config.database.sqlite.backup = {
    enable: true,
    target: "mongodb",
    sync_on_start: true,
    sync_mode: "immediate",
  };
  config.database.mongodb.fallback = {
    enable: true,
    sync_mode: "tick",
    path: "fallback.sqlite",
    table: "fallback_stats",
  };
  config.database.mongodb.sync = {
    passphrase: "secret-pass",
    device_id: "device-a",
  };
  config.database.mongodb.username = "user";
  config.database.mongodb.password = "pass";
  config.database.mongodb.replicaSet = "rs0";
  config.database.mongodb.appName = "flowdesk";
  config.database.mongodb.hosts = ["a:27017", "b:27017"];
  config.api_token = "token";
  return config;
}

function stateFromDraft(
  draft: ConfigDraft,
  overrides: Partial<ConfigSettingsState> = {},
): ConfigSettingsState {
  return {
    ready: true,
    path: "C:\\FlowDesk\\config.json",
    draft,
    baseline: draft,
    errors: {},
    errorCount: 0,
    dirty: false,
    saving: false,
    loadError: "",
    saveError: "",
    notice: "",
    browserPreview: false,
    patch: () => {},
    discard: () => {},
    save: () => {},
    ...overrides,
  };
}

function render(overrides: Partial<ConfigSettingsState> = {}) {
  return renderToStaticMarkup(
    <ConfigSettings
      {...stateFromDraft(toDraft(defaultAppConfig()), overrides)}
    />,
  );
}

function buttonTag(html: string, label: string): string {
  const match = html.match(
    new RegExp(`<button[^>]*aria-label="${label}"[^>]*>`),
  );
  if (!match) throw new Error(`button not found: ${label}`);
  return match[0];
}

function primaryButton(html: string): string {
  const match = html.match(
    /<button[^>]*class="primary-button"[^>]*>[\s\S]*?<\/button>/,
  );
  if (!match) throw new Error("primary button not found");
  return match[0];
}

function discardButton(html: string): string {
  const match = html.match(
    /<button[^>]*class="secondary-button"[^>]*>[\s\S]*?<\/button>/,
  );
  if (!match) throw new Error("secondary button not found");
  return match[0];
}

const CONFIG_KEYS = [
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

describe("高级配置编辑器", () => {
  it("加载中只显示加载面板，读取失败时显示错误", () => {
    const loading = renderToStaticMarkup(
      <ConfigSettings
        {...stateFromDraft(toDraft(defaultAppConfig()), {
          ready: false,
          draft: null,
        })}
      />,
    );
    expect(loading).toContain("正在读取 config.json…");
    expect(loading).toContain('role="status"');
    expect(loading).not.toContain("保存配置");
    expect(loading).not.toContain("<input");

    const failed = renderToStaticMarkup(
      <ConfigSettings
        {...stateFromDraft(toDraft(defaultAppConfig()), {
          ready: true,
          draft: null,
          loadError: "config.json 无效: expected value",
        })}
      />,
    );
    expect(failed).toContain('role="alert"');
    expect(failed).toContain(
      "读取 config.json 失败：config.json 无效: expected value",
    );
    expect(failed).not.toContain("正在读取 config.json…");
  });

  it("覆盖 config.json 的全部 41 个叶子配置项且默认无误", () => {
    expect(new Set(CONFIG_KEYS).size).toBe(41);
    const html = renderToStaticMarkup(
      <ConfigSettings {...stateFromDraft(toDraft(fullConfig()))} />,
    );
    for (const key of CONFIG_KEYS) {
      expect(html, key).toContain(`<code class="config-key">${key}</code>`);
    }
    for (const title of [
      "运行与采集",
      "数据库与备份",
      "MongoDB 连接",
      "端到端加密同步",
      "日志",
      "兼容 API 服务",
    ]) {
      expect(html).toContain(`<h2>${title}</h2>`);
    }
    expect(html).not.toMatch(/NaN|undefined|Infinity/);
    expect(html).toContain("重启 FlowDesk 后生效");
    expect(html).toContain("C:\\FlowDesk\\config.json");
  });

  it("默认配置不显示备份/回退的子字段，开启后才展开", () => {
    const bare = render();
    expect(bare).not.toContain("database.sqlite.backup.target");
    expect(bare).not.toContain("database.mongodb.fallback.path");
    expect(buttonTag(bare, "启用 MongoDB 备份")).toContain(
      'aria-checked="false"',
    );
    expect(buttonTag(bare, "启用本地回退")).toContain('aria-checked="false"');

    const enabled = renderToStaticMarkup(
      <ConfigSettings {...stateFromDraft(toDraft(fullConfig()))} />,
    );
    expect(enabled).toContain("database.sqlite.backup.target");
    expect(enabled).toContain("database.mongodb.fallback.path");
    expect(buttonTag(enabled, "启用 MongoDB 备份")).toContain(
      'aria-checked="true"',
    );
    expect(buttonTag(enabled, "启用本地回退")).toContain('aria-checked="true"');
    expect(buttonTag(enabled, "网络流量采样")).toContain('aria-checked="true"');
    expect(buttonTag(enabled, "压缩归档旧活动明细")).toContain(
      'aria-checked="false"',
    );
  });

  it("浏览器预览展示默认配置并禁用所有操作", () => {
    const html = render({ browserPreview: true, path: "" });
    expect(html).toContain('class="config-preview-note"');
    expect(html).toContain("浏览器预览只显示默认配置");
    expect(html).not.toContain("NaN");
    // 预览里没有可操作控件：输入框、文本域、下拉触发器、开关、密钥显示按钮与保存栏全部禁用。
    expect(html.match(/<(?:input|textarea)(?![^>]*\bdisabled="")/g)).toBeNull();
    expect(html.match(/<button(?![^>]*\bdisabled="")/g)).toBeNull();
    expect(primaryButton(html)).toContain("disabled");
    expect(discardButton(html)).toContain("disabled");
    expect(html).toContain('aria-label="键鼠监听方式"');
    expect(html).not.toContain("C:\\FlowDesk\\config.json");
  });

  it("敏感字段默认用密码输入框并提供显示切换按钮", () => {
    const html = renderToStaticMarkup(
      <ConfigSettings {...stateFromDraft(toDraft(fullConfig()))} />,
    );
    expect(html.match(/type="password"/g)).toHaveLength(3);
    for (const label of [
      "显示MongoDB 密码（可选）",
      "显示同步口令 passphrase（可选）",
      "显示API 令牌 api_token（可选）",
    ]) {
      const tag = buttonTag(html, label);
      expect(tag).toContain('aria-pressed="false"');
      expect(tag).not.toContain("disabled");
    }
    expect(html).toContain('value="user"');
    expect(html).toContain('value="pass"');
    expect(html).toContain('value="secret-pass"');
    expect(html).toContain('value="token"');
    expect(html).toContain("a:27017\nb:27017");
    expect(html).toContain('value="rs0"');
    expect(html).toContain('value="flowdesk"');
  });

  it("未知的现有枚举值以「当前值」保留在下拉框中", () => {
    const draft = {
      ...toDraft(defaultAppConfig()),
      listener: "weird",
      logLevel: "verbose",
    };
    const html = renderToStaticMarkup(
      <ConfigSettings {...stateFromDraft(draft)} />,
    );
    expect(html).toContain("weird（当前值）");
    expect(html).toContain("verbose（当前值）");
  });

  it("逐字段错误、ARIA 关联与无效计数禁用保存按钮", () => {
    const html = render({
      dirty: true,
      errorCount: 4,
      errors: {
        backend: "只支持 sqlite、mongodb 或 mongo",
        port: "端口需为 1–65535 的整数",
        logMaxFileMiB: "单个日志文件上限不能大于日志总量上限",
        apiToken: "不能只包含空白字符；留空表示不设置",
      },
    });
    expect(html).toContain("只支持 sqlite、mongodb 或 mongo");
    expect(html).toContain("端口需为 1–65535 的整数");
    expect(html).toContain("单个日志文件上限不能大于日志总量上限");
    expect(html).toContain("不能只包含空白字符；留空表示不设置");
    expect(html.match(/role="alert"/g)).toHaveLength(4);
    expect(html).toContain("有 4 项配置无效，请先修正再保存。");
    expect(primaryButton(html)).toContain("disabled");
    expect(discardButton(html)).not.toContain("disabled");

    const errorIdFor = (message: string) => {
      const match = html.match(
        new RegExp(
          `<small id="([^"]+)" class="config-field-error" role="alert">${message}</small>`,
        ),
      );
      if (!match) throw new Error(`error node not found: ${message}`);
      return match[1];
    };

    const portTag = html.match(/<input[^>]*aria-label="端口 port"[^>]*>/);
    expect(portTag).not.toBeNull();
    expect(portTag![0]).toContain('aria-invalid="true"');
    expect(portTag![0]).toContain(
      `aria-describedby="${errorIdFor("端口需为 1–65535 的整数")}"`,
    );

    const apiTokenTag = html.match(
      /<input[^>]*aria-label="API 令牌 api_token（可选）"[^>]*>/,
    );
    expect(apiTokenTag).not.toBeNull();
    expect(apiTokenTag![0]).toContain('aria-invalid="true"');
    expect(apiTokenTag![0]).toContain(
      `aria-describedby="${errorIdFor("不能只包含空白字符；留空表示不设置")}"`,
    );

    const backendTag = buttonTag(html, "主数据库后端");
    expect(backendTag).toContain('aria-invalid="true"');
    expect(backendTag).toContain(
      `aria-describedby="${errorIdFor("只支持 sqlite、mongodb 或 mongo")}"`,
    );

    // 校验通过的字段不携带 aria-invalid / aria-describedby。
    const hostTag = html.match(/<input[^>]*aria-label="监听地址 host"[^>]*>/);
    expect(hostTag).not.toBeNull();
    expect(hostTag![0]).not.toContain("aria-invalid");
    expect(hostTag![0]).not.toContain("aria-describedby");
  });

  it("有未保存修改且校验通过时可保存，放弃修改同样可用", () => {
    const html = render({ dirty: true });
    expect(html).toContain("有未保存的修改。");
    expect(primaryButton(html)).not.toContain("disabled");
    expect(discardButton(html)).not.toContain("disabled");
    expect(html).not.toContain('role="alert"');

    const clean = render();
    expect(clean).toContain("配置与磁盘一致。");
    expect(primaryButton(clean)).toContain("disabled");
    expect(discardButton(clean)).toContain("disabled");
  });

  it("保存中锁定表单并显示进度，保存结果通过状态区播报", () => {
    const saving = render({ dirty: true, saving: true });
    expect(saving).toContain("正在保存…");
    expect(primaryButton(saving)).toContain("disabled");
    expect(discardButton(saving)).toContain("disabled");
    expect(saving.match(/<button(?![^>]*\bdisabled="")/g)).toBeNull();
    expect(
      saving.match(/<(?:input|textarea)(?![^>]*\bdisabled="")/g),
    ).toBeNull();

    const saved = render({
      dirty: false,
      notice: "已保存到 config.json，重启 FlowDesk 后生效。",
    });
    expect(saved).toContain(
      '<span class="config-save-status" role="status" aria-live="polite">已保存到 config.json，重启 FlowDesk 后生效。</span>',
    );
    expect(primaryButton(saved)).toContain("disabled");

    const failed = render({
      dirty: true,
      saveError: "写入 config.json 失败：磁盘只读",
    });
    expect(failed).toContain("保存失败：写入 config.json 失败：磁盘只读");
    expect(failed).toContain('role="alert"');
  });
});
