import { describe, expect, it } from "vitest";
import {
  MIB,
  bytesToMiBText,
  defaultAppConfig,
  defaultBackupDraft,
  defaultFallbackDraft,
  emptyToNull,
  fromDraft,
  logSizeHint,
  mibToBytes,
  normalizeSyncMode,
  parseHosts,
  parseNumber,
  toDraft,
  validateDbPath,
  validateDraft,
  validateLogPath,
  validateTableName,
  withBackupEnabled,
  withFallbackEnabled,
  type AppConfig,
  type ConfigDraft,
} from "./config";

function fullConfig(): AppConfig {
  return {
    database: {
      backend: "mongodb",
      sqlite: {
        path: "nested/monitor.sqlite",
        table: "daily_stats_v2",
        backup: {
          enable: true,
          target: "mongodb",
          sync_on_start: true,
          sync_mode: "tick",
        },
      },
      mongodb: {
        protocol: "mongodb+srv",
        database: "input_core",
        username: "reader",
        password: "p@ss word",
        authSource: "admin",
        ssl: false,
        replicaSet: "rs0",
        appName: "flowdesk-box",
        hosts: ["cluster0.example.net:27017", "cluster1.example.net:27017"],
        connectTimeoutMs: 15000,
        serverSelectionTimeoutMs: 30000,
        collection: "daily_stats",
        fallback: {
          enable: true,
          sync_mode: "tick",
          path: "fallback.sqlite",
          table: "fallback_stats",
        },
        sync: { passphrase: "sync secret", device_id: "device-1" },
      },
    },
    host: "0.0.0.0",
    port: 5001,
    listener: "native",
    save_interval_secs: 30,
    api_token: "token-123",
    log: {
      level: "debug",
      file: "logs/custom.log",
      rotation: "hourly",
      console: false,
      retention_days: 7,
      max_file_bytes: 2 * MIB,
      max_total_bytes: 3 * MIB + 1,
    },
    activity_archive: { enabled: true, keep_days: 365 },
    foreground_segments: { keep_days: 90 },
    network: { enabled: false },
  };
}

function validDraft(overrides: Partial<ConfigDraft> = {}): ConfigDraft {
  return { ...toDraft(fullConfig()), ...overrides };
}

describe("config 默认值与草稿转换", () => {
  it("默认配置与 Rust Config::default() 一致并能原样往返", () => {
    const config = defaultAppConfig();
    expect(config.database.backend).toBe("sqlite");
    expect(config.database.sqlite).toMatchObject({
      path: "monitor.sqlite",
      table: "daily_stats",
      backup: null,
    });
    expect(config.database.mongodb).toMatchObject({
      protocol: "mongodb",
      database: "input_core",
      username: null,
      password: null,
      authSource: "admin",
      ssl: true,
      replicaSet: null,
      appName: null,
      hosts: null,
      connectTimeoutMs: 3000,
      serverSelectionTimeoutMs: 5000,
      collection: "daily_stats",
      fallback: null,
      sync: null,
    });
    expect(config.host).toBe("127.0.0.1");
    expect(config.port).toBe(5000);
    expect(config.listener).toBe("rawinput");
    expect(config.save_interval_secs).toBe(60);
    expect(config.api_token).toBeNull();
    expect(config.log).toEqual({
      level: "info",
      file: "logs/monitor.log",
      rotation: "daily",
      console: true,
      retention_days: 30,
      max_file_bytes: 10 * MIB,
      max_total_bytes: 50 * MIB,
    });
    expect(config.activity_archive).toEqual({ enabled: false, keep_days: 180 });
    expect(config.foreground_segments).toEqual({ keep_days: 180 });
    expect(config.network).toEqual({ enabled: true });

    expect(fromDraft(toDraft(config))).toEqual(config);
    expect(validateDraft(toDraft(config)).errors).toEqual({});
  });

  it("完整配置（备份、回退、同步、主机列表与可选凭据）无损往返", () => {
    const config = fullConfig();
    const draft = toDraft(config);
    expect(draft.backup).toEqual({
      enable: true,
      target: "mongodb",
      syncOnStart: true,
      syncMode: "tick",
    });
    expect(draft.fallback).toEqual({
      enable: true,
      syncMode: "tick",
      path: "fallback.sqlite",
      table: "fallback_stats",
    });
    expect(draft.mongoHosts).toBe(
      "cluster0.example.net:27017\ncluster1.example.net:27017",
    );
    expect(draft.mongoConnectTimeoutMs).toBe("15000");
    expect(draft.mongoServerSelectionTimeoutMs).toBe("30000");
    expect(draft.mongoUsername).toBe("reader");
    expect(draft.mongoPassword).toBe("p@ss word");
    expect(draft.syncPassphrase).toBe("sync secret");
    expect(draft.syncDeviceId).toBe("device-1");
    expect(draft.apiToken).toBe("token-123");
    expect(draft.logMaxFileMiB).toBe("2");
    expect(draft.logMaxTotalMiB).toBe("3.000001");
    expect(draft.foregroundSegmentsKeepDays).toBe("90");

    const result = validateDraft(draft);
    expect(result.errors).toEqual({});
    expect(result.config).toEqual(config);
  });

  it("空的可选字段在保存时转回 null，未知枚举大小写被规范化", () => {
    const draft = validDraft({
      backend: " MongoDB ",
      listener: " NATIVE ",
      logLevel: "WARN",
      logRotation: "HOURLY",
      sqliteTable: " daily_stats ",
      mongoDatabase: " input_core ",
      mongoCollection: " daily_stats ",
      mongoAuthSource: " admin ",
      mongoUsername: "",
      mongoPassword: "",
      mongoReplicaSet: "  ",
      mongoAppName: " flowdesk ",
      mongoHosts: " a:27017 , b:27017\n\nc:27017 ",
      syncPassphrase: "",
      syncDeviceId: " dev ",
      apiToken: "",
      host: " 127.0.0.1 ",
      backup: null,
      fallback: null,
    });
    expect(validateDraft(draft).errors).toEqual({});
    const config = fromDraft(draft);
    expect(config.database.backend).toBe("mongodb");
    expect(config.listener).toBe("native");
    expect(config.log.level).toBe("warn");
    expect(config.log.rotation).toBe("hourly");
    expect(config.database.sqlite.table).toBe("daily_stats");
    expect(config.database.mongodb.database).toBe("input_core");
    expect(config.database.mongodb.collection).toBe("daily_stats");
    expect(config.database.mongodb.authSource).toBe("admin");
    expect(config.database.mongodb.username).toBeNull();
    expect(config.database.mongodb.password).toBeNull();
    expect(config.database.mongodb.replicaSet).toBeNull();
    expect(config.database.mongodb.appName).toBe("flowdesk");
    expect(config.database.mongodb.hosts).toEqual([
      "a:27017",
      "b:27017",
      "c:27017",
    ]);
    expect(config.database.mongodb.sync).toEqual({
      passphrase: null,
      device_id: "dev",
    });
    expect(config.api_token).toBeNull();
    expect(config.host).toBe("127.0.0.1");
    expect(config.database.sqlite.backup).toBeNull();
    expect(config.database.mongodb.fallback).toBeNull();
  });

  it("同步口令留空且无设备标识时不写出 sync 对象，口令原样保留", () => {
    const empty = fromDraft(
      validDraft({ syncPassphrase: "", syncDeviceId: "" }),
    );
    expect(empty.database.mongodb.sync).toBeNull();

    const passphraseOnly = fromDraft(
      validDraft({ syncPassphrase: " pass phrase ", syncDeviceId: "" }),
    );
    expect(passphraseOnly.database.mongodb.sync).toEqual({
      passphrase: " pass phrase ",
      device_id: null,
    });
  });
});

describe("字节与 MiB 互转", () => {
  it("整数 MiB 显示为整数，小数值能精确往返", () => {
    expect(bytesToMiBText(10 * MIB)).toBe("10");
    expect(bytesToMiBText(MIB / 2)).toBe("0.5");
    expect(bytesToMiBText(MIB + 1)).toBe("1.000001");
    expect(bytesToMiBText(3 * MIB + 1)).toBe("3.000001");
    for (const bytes of [1, 2, 1023, 1024, 1025, MIB, MIB + 7, 50 * MIB]) {
      const text = bytesToMiBText(bytes);
      expect(text, String(bytes)).not.toBe("");
      expect(parseNumber(text), text).not.toBeNaN();
      expect(mibToBytes(parseNumber(text)), text).toBe(bytes);
    }
  });

  it("非正数与非法值返回空文本", () => {
    expect(bytesToMiBText(0)).toBe("");
    expect(bytesToMiBText(-5)).toBe("");
    expect(bytesToMiBText(Number.NaN)).toBe("");
    expect(bytesToMiBText(Number.POSITIVE_INFINITY)).toBe("");
  });

  it("MiB 输入限制为十进制数字并换算为字节", () => {
    expect(parseNumber(" 10 ")).toBe(10);
    expect(parseNumber("0.5")).toBe(0.5);
    expect(parseNumber(".25")).toBe(0.25);
    expect(parseNumber("+3")).toBe(3);
    expect(parseNumber("-1")).toBe(-1);
    expect(parseNumber("1e3")).toBeNaN();
    expect(parseNumber("")).toBeNaN();
    expect(parseNumber("abc")).toBeNaN();
    expect(parseNumber("1,5")).toBeNaN();
    expect(mibToBytes(0.5)).toBe(524288);
    expect(mibToBytes(10)).toBe(10485760);
  });

  it("日志大小提示展示对应的字节数", () => {
    expect(logSizeHint("10")).toContain("10485760 字节");
    expect(logSizeHint("0.5")).toContain("524288 字节");
    expect(logSizeHint("abc")).toContain("字节数");
    expect(logSizeHint("abc")).not.toContain("NaN");
  });
});

describe("路径、表名与辅助解析", () => {
  it("数据库路径只允许 :memory:、绝对路径与留在 db 目录内的相对路径", () => {
    expect(validateDbPath(":memory:")).toBeNull();
    expect(validateDbPath("monitor.sqlite")).toBeNull();
    expect(validateDbPath("sub/dir/monitor.sqlite")).toBeNull();
    expect(validateDbPath("sub\\dir\\monitor.sqlite")).toBeNull();
    expect(validateDbPath("./monitor.sqlite")).toBeNull();
    expect(validateDbPath("C:\\FlowDesk\\db\\monitor.sqlite")).toBeNull();
    expect(validateDbPath("C:/FlowDesk/monitor.sqlite")).toBeNull();
    expect(validateDbPath("\\\\server\\share\\monitor.sqlite")).toBeNull();
    // Windows 的绝对路径也接受正斜杠或混合分隔符的 UNC 路径与 verbatim 前缀。
    expect(validateDbPath("//server/share/monitor.sqlite")).toBeNull();
    expect(validateDbPath("\\\\server/share/monitor.sqlite")).toBeNull();
    expect(validateDbPath("//server\\share/monitor.sqlite")).toBeNull();
    expect(validateDbPath("\\\\?\\C:\\FlowDesk\\monitor.sqlite")).toBeNull();
    // 只要两个分隔符后跟了 server 和 share 两段，Windows 就视为 UNC 绝对路径。
    expect(validateDbPath("//server/monitor.sqlite")).toBeNull();

    expect(validateDbPath("")).not.toBeNull();
    expect(validateDbPath("   ")).not.toBeNull();
    expect(validateDbPath(".\t")).not.toBeNull();
    expect(validateDbPath("bad?.sqlite")).not.toBeNull();
    expect(validateDbPath("sub/bad*.sqlite")).not.toBeNull();
    expect(validateDbPath("sub/a|b.sqlite")).not.toBeNull();
    expect(validateDbPath("sub/a<b>.sqlite")).not.toBeNull();
    expect(validateDbPath('sub/a"b.sqlite')).not.toBeNull();
    expect(validateDbPath(".")).not.toBeNull();
    expect(validateDbPath("./")).not.toBeNull();
    expect(validateDbPath("..")).not.toBeNull();
    expect(validateDbPath("../escape.sqlite")).not.toBeNull();
    expect(validateDbPath("sub/../escape.sqlite")).not.toBeNull();
    expect(validateDbPath("/abs/monitor.sqlite")).not.toBeNull();
    expect(validateDbPath("\\root\\monitor.sqlite")).not.toBeNull();
    expect(validateDbPath("//server/")).not.toBeNull();
    expect(validateDbPath("///share/monitor.sqlite")).not.toBeNull();
    expect(validateDbPath("C:relative.sqlite")).not.toBeNull();
    expect(validateDbPath("sub/C:bad.sqlite")).not.toBeNull();
  });

  it("日志路径相对 logs 目录，兼容开头的 logs/ 但不能用 .. 逃出", () => {
    expect(validateLogPath("monitor.log")).toBeNull();
    expect(validateLogPath("logs/monitor.log")).toBeNull();
    expect(validateLogPath("logs/./sub/monitor.log")).toBeNull();
    expect(validateLogPath("./logs/monitor.log")).toBeNull();
    expect(validateLogPath("sub/monitor.log")).toBeNull();
    expect(validateLogPath("logs/logs/monitor.log")).toBeNull();
    expect(validateLogPath("C:\\FlowDesk\\logs\\monitor.log")).toBeNull();
    expect(validateLogPath("//server/share/logs/monitor.log")).toBeNull();
    expect(validateLogPath("\\\\server/share/monitor.log")).toBeNull();

    expect(validateLogPath("")).not.toBeNull();
    expect(validateLogPath("   ")).not.toBeNull();
    expect(validateLogPath("logs")).not.toBeNull();
    expect(validateLogPath("logs/")).not.toBeNull();
    expect(validateLogPath("logs/.")).not.toBeNull();
    expect(validateLogPath("../monitor.log")).not.toBeNull();
    expect(validateLogPath("logs/../monitor.log")).not.toBeNull();
    expect(validateLogPath("/var/log/monitor.log")).not.toBeNull();
    expect(validateLogPath("C:monitor.log")).not.toBeNull();
  });

  it("SQLite 表名遵循标识符规则并拒绝 CREATE TABLE 保留字与 sqlite_ 前缀", () => {
    expect(validateTableName("daily_stats")).toBeNull();
    expect(validateTableName("_private")).toBeNull();
    expect(validateTableName("Stats2026")).toBeNull();
    expect(validateTableName("a".repeat(64))).toBeNull();
    expect(validateTableName("key")).toBeNull();
    expect(validateTableName("temp")).toBeNull();

    expect(validateTableName("")).not.toBeNull();
    expect(validateTableName("1stats")).not.toBeNull();
    expect(validateTableName("daily-stats")).not.toBeNull();
    expect(validateTableName("daily stats")).not.toBeNull();
    expect(validateTableName("统计")).not.toBeNull();
    expect(validateTableName("stats;drop")).not.toBeNull();
    expect(validateTableName("a".repeat(65))).not.toBeNull();
    for (const keyword of [
      "order",
      "ORDER",
      "select",
      "group",
      "table",
      "returning",
      "primary",
    ]) {
      expect(validateTableName(keyword), keyword).not.toBeNull();
    }
    expect(validateTableName("sqlite_stats")).not.toBeNull();
    expect(validateTableName("SQLITE_stats")).not.toBeNull();
  });

  it("主机列表按行或逗号拆分并去空白，空输入为 null", () => {
    expect(parseHosts("")).toBeNull();
    expect(parseHosts(" \n , \n")).toBeNull();
    expect(parseHosts("a:27017")).toEqual(["a:27017"]);
    expect(parseHosts("a:27017\nb:27017")).toEqual(["a:27017", "b:27017"]);
    expect(parseHosts(" a:27017 , b:27017 \n\n c:27017 ")).toEqual([
      "a:27017",
      "b:27017",
      "c:27017",
    ]);
  });

  it("空字符串转 null，非空值保持原样", () => {
    expect(emptyToNull("")).toBeNull();
    expect(emptyToNull(" value ")).toBe(" value ");
  });

  it("同步模式与可选备份/回退对象的开关语义", () => {
    expect(normalizeSyncMode("tick")).toBe("tick");
    expect(normalizeSyncMode("immediate")).toBe("immediate");
    expect(normalizeSyncMode("other")).toBe("immediate");

    expect(withBackupEnabled(null, false)).toBeNull();
    expect(withBackupEnabled(null, true)).toEqual(defaultBackupDraft());
    expect(withBackupEnabled(defaultBackupDraft(), false)).toEqual({
      ...defaultBackupDraft(),
      enable: false,
    });
    // 原本不存在的配置对象在开启后又关闭时应恢复为 null，而不是留下 enable:false。
    expect(withBackupEnabled(defaultBackupDraft(), false, false)).toBeNull();
    const custom = {
      enable: false,
      target: "mongodb",
      syncOnStart: true,
      syncMode: "tick" as const,
    };
    expect(withBackupEnabled(custom, true)).toEqual({
      ...custom,
      enable: true,
    });

    expect(withFallbackEnabled(null, false)).toBeNull();
    expect(withFallbackEnabled(null, true)).toEqual(defaultFallbackDraft());
    expect(withFallbackEnabled(defaultFallbackDraft(), false)).toEqual({
      ...defaultFallbackDraft(),
      enable: false,
    });
    expect(
      withFallbackEnabled(defaultFallbackDraft(), false, false),
    ).toBeNull();
    expect(
      withFallbackEnabled({ ...defaultFallbackDraft(), enable: false }, true),
    ).toEqual(defaultFallbackDraft());
  });
});

describe("validateDraft 逐项校验", () => {
  it("接受边界的合法值", () => {
    expect(validateDraft(validDraft()).errors).toEqual({});
    expect(
      validateDraft(
        validDraft({
          backend: "mongo",
          port: "1",
          saveIntervalSecs: "300",
          logRetentionDays: "36500",
          archiveKeepDays: "1",
          foregroundSegmentsKeepDays: "1",
          logMaxFileMiB: "0.000001",
          logMaxTotalMiB: "0.000001",
        }),
      ).errors,
    ).toEqual({});
    expect(
      validateDraft(
        validDraft({
          backend: "sqlite",
          listener: "RAWINPUT",
          logLevel: "INFO",
        }),
      ).errors,
    ).toEqual({});
    // 关闭状态的备份不校验 target；MongoDB 主库不校验未启用的 SQLite 备份目标。
    expect(
      validateDraft(
        validDraft({
          backup: { ...defaultBackupDraft(), enable: false, target: "sqlite" },
        }),
      ).errors,
    ).toEqual({});
    expect(
      validateDraft(
        validDraft({
          backend: "mongodb",
          backup: { ...defaultBackupDraft(), enable: true, target: "sqlite" },
        }),
      ).errors,
    ).toEqual({});
    // 未启用的 fallback 表名不校验，路径语法仍始终校验。
    expect(
      validateDraft(
        validDraft({
          fallback: {
            ...defaultFallbackDraft(),
            enable: false,
            table: "1bad",
          },
        }),
      ).errors,
    ).toEqual({});
    expect(
      validateDraft(
        validDraft({
          fallback: {
            ...defaultFallbackDraft(),
            enable: false,
            path: "../escape.sqlite",
          },
        }),
      ).errors.fallbackPath,
    ).toBeTruthy();
  });

  it("非活动拓扑字段不阻塞保存，启用后恢复校验", () => {
    // MongoDB 主库忽略 SQLite 路径/表名（相对路径语法除外）。
    expect(
      validateDraft(
        validDraft({
          backend: "mongodb",
          sqlitePath: "monitor.sqlite",
          sqliteTable: "order",
        }),
      ).errors,
    ).toEqual({});
    expect(
      validateDraft(
        validDraft({
          backend: "mongodb",
          sqlitePath: "../escape.sqlite",
          sqliteTable: "order",
        }),
      ).errors.sqlitePath,
    ).toBeTruthy();
    // SQLite 主库关闭备份时忽略 MongoDB 连接字段。
    expect(
      validateDraft(
        validDraft({
          backend: "sqlite",
          backup: null,
          mongoProtocol: "http",
          mongoDatabase: "bad db",
          mongoCollection: "",
          mongoAuthSource: "admin&ssl=false",
          mongoReplicaSet: "rs extra",
          mongoHosts: "bad host",
        }),
      ).errors,
    ).toEqual({});
    // 开启 MongoDB 备份后这些字段重新参与校验。
    expect(
      validateDraft(
        validDraft({
          backend: "sqlite",
          backup: defaultBackupDraft(),
          mongoDatabase: "bad db",
          mongoHosts: "bad host",
        }),
      ).errors,
    ).toMatchObject({
      mongoDatabase: expect.any(String),
      mongoHosts: expect.any(String),
    });
    // SQLite 主库忽略 fallback 表名；MongoDB 主库启用 fallback 时校验。
    expect(
      validateDraft(
        validDraft({
          backend: "sqlite",
          backup: null,
          fallback: { ...defaultFallbackDraft(), table: "order" },
        }),
      ).errors,
    ).toEqual({});
    expect(
      validateDraft(
        validDraft({
          backend: "mongodb",
          fallback: { ...defaultFallbackDraft(), table: "order" },
        }),
      ).errors.fallbackTable,
    ).toBeTruthy();
  });

  it("一次收集所有字段的错误并定位到对应草稿字段", () => {
    const { errors } = validateDraft({
      backend: "postgres",
      sqlitePath: "../escape.sqlite",
      sqliteTable: "bad-name",
      backup: {
        enable: true,
        target: "sqlite",
        syncOnStart: false,
        syncMode: "immediate",
      },
      mongoProtocol: "http",
      mongoDatabase: "bad db",
      mongoUsername: "",
      mongoPassword: "",
      mongoAuthSource: "admin&ssl=false",
      mongoSsl: true,
      mongoReplicaSet: "rs one",
      mongoAppName: "app?x",
      mongoHosts: "bad host:1",
      mongoConnectTimeoutMs: "-1",
      mongoServerSelectionTimeoutMs: "abc",
      mongoCollection: " ",
      fallback: {
        enable: true,
        syncMode: "immediate",
        path: "../f.sqlite",
        table: "1bad",
      },
      syncPassphrase: "   ",
      syncDeviceId: "",
      host: "bad host",
      port: "0",
      listener: "foo",
      saveIntervalSecs: "301",
      apiToken: "   ",
      logLevel: "verbose",
      logFile: "../monitor.log",
      logRotation: "weekly",
      logConsole: true,
      logRetentionDays: "0",
      logMaxFileMiB: "0",
      logMaxTotalMiB: "abc",
      archiveEnabled: true,
      archiveKeepDays: "36501",
      foregroundSegmentsKeepDays: "0",
      networkEnabled: true,
    });
    expect(Object.keys(errors).sort()).toEqual(
      [
        "apiToken",
        "archiveKeepDays",
        "backend",
        "foregroundSegmentsKeepDays",
        "backupTarget",
        "fallbackPath",
        "fallbackTable",
        "host",
        "listener",
        "logFile",
        "logLevel",
        "logMaxFileMiB",
        "logMaxTotalMiB",
        "logRetentionDays",
        "logRotation",
        "mongoCollection",
        "mongoConnectTimeoutMs",
        "mongoDatabase",
        "mongoHosts",
        "mongoProtocol",
        "mongoServerSelectionTimeoutMs",
        "port",
        "saveIntervalSecs",
        "sqlitePath",
        "sqliteTable",
        "syncPassphrase",
      ].sort(),
    );
    for (const message of Object.values(errors)) {
      expect(message).toBeTruthy();
    }
  });

  it("限制数值范围、日志大小关系及主机/URI 保留字符", () => {
    expect(validateDraft(validDraft({ port: "65536" })).errors.port).toContain(
      "1–65535",
    );
    expect(validateDraft(validDraft({ port: "1.5" })).errors.port).toBeTruthy();
    expect(
      validateDraft(validDraft({ saveIntervalSecs: "0" })).errors
        .saveIntervalSecs,
    ).toBeTruthy();
    expect(
      validateDraft(validDraft({ logRetentionDays: "abc" })).errors
        .logRetentionDays,
    ).toBeTruthy();
    expect(
      validateDraft(validDraft({ archiveKeepDays: "36501" })).errors
        .archiveKeepDays,
    ).toBeTruthy();
    expect(
      validateDraft(validDraft({ foregroundSegmentsKeepDays: "36501" })).errors
        .foregroundSegmentsKeepDays,
    ).toBeTruthy();
    expect(
      validateDraft(validDraft({ foregroundSegmentsKeepDays: "1.5" })).errors
        .foregroundSegmentsKeepDays,
    ).toBeTruthy();

    const biggerFile = validateDraft(
      validDraft({ logMaxFileMiB: "5", logMaxTotalMiB: "4" }),
    ).errors;
    expect(biggerFile.logMaxFileMiB).toContain("不能大于");
    expect(
      validateDraft(validDraft({ logMaxFileMiB: "-1" })).errors.logMaxFileMiB,
    ).toBeTruthy();
    expect(
      validateDraft(validDraft({ logMaxTotalMiB: "x" })).errors.logMaxTotalMiB,
    ).toBeTruthy();
    expect(
      validateDraft(validDraft({ logMaxFileMiB: "99999999999999999999" }))
        .errors.logMaxFileMiB,
    ).toContain("不超过");

    // replicaSet/authSource/appName 在 build_uri 中做 URL 编码，空白与保留字符合法。
    expect(
      validateDraft(
        validDraft({
          mongoReplicaSet: "rs0 extra",
          mongoAppName: "a#b FlowDesk 桌面 & connectTimeoutMS=1",
          mongoAuthSource: "a/b?x y",
        }),
      ).errors,
    ).toEqual({});
    expect(
      validateDraft(validDraft({ mongoHosts: "a:27017\nb?x" })).errors
        .mongoHosts,
    ).toContain("b?x");
    expect(
      validateDraft(validDraft({ mongoHosts: "user@host:27017" })).errors
        .mongoHosts,
    ).toBeTruthy();
    expect(
      validateDraft(validDraft({ mongoHosts: "a:27017,b:27017" })).errors,
    ).toEqual({});

    expect(
      validateDraft(validDraft({ mongoConnectTimeoutMs: "1.5" })).errors
        .mongoConnectTimeoutMs,
    ).toBeTruthy();
    expect(
      validateDraft(validDraft({ mongoServerSelectionTimeoutMs: "-3" })).errors
        .mongoServerSelectionTimeoutMs,
    ).toBeTruthy();
    expect(
      validateDraft(validDraft({ mongoConnectTimeoutMs: "0" })).errors,
    ).toEqual({});
  });

  it("MongoDB 数据库名拒绝 URI 保留字符，编码字段可含保留字符且空 authSource 合法", () => {
    for (const database of [
      "bad db",
      "bad&db",
      "bad?db",
      "bad#db",
      "bad/db",
      "bad\\db",
      "bad.db",
      'bad"db',
      "bad$db",
      "bad:db",
    ]) {
      expect(
        validateDraft(validDraft({ mongoDatabase: database })).errors
          .mongoDatabase,
        database,
      ).toBeTruthy();
    }
    for (const authSource of [
      "admin&ssl=false",
      "admin?x",
      "admin x",
      "admin/db",
      "a.b",
    ]) {
      expect(
        validateDraft(validDraft({ mongoAuthSource: authSource })).errors,
        authSource,
      ).toEqual({});
    }
    const emptyAuth = validateDraft(validDraft({ mongoAuthSource: "   " }));
    expect(emptyAuth.errors).toEqual({});
    expect(emptyAuth.config.database.mongodb.authSource).toBe("");
  });

  it("API 令牌拒绝纯空白但接受留空与真实值", () => {
    expect(
      validateDraft(validDraft({ apiToken: "   " })).errors.apiToken,
    ).toBeTruthy();
    expect(
      validateDraft(validDraft({ apiToken: "\t" })).errors.apiToken,
    ).toBeTruthy();
    expect(validateDraft(validDraft({ apiToken: "" })).errors).toEqual({});
    expect(validateDraft(validDraft({ apiToken: " secret " })).errors).toEqual(
      {},
    );
    expect(fromDraft(validDraft({ apiToken: " secret " })).api_token).toBe(
      " secret ",
    );
  });
});
