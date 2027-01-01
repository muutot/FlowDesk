/**
 * Types and pure helpers for the `config.json` editor in Preferences.
 *
 * Field names match the serde JSON produced by Rust (`authSource`,
 * `connectTimeoutMs`, `passphrase`, ...), so a config object can be sent to
 * `save_config` / received from `get_config` unchanged. The form edits a flat
 * string-based draft so empty/invalid numeric input never reaches the backend
 * as `NaN`; `validateDraft` mirrors the Rust validation in
 * `src/runtime/config.rs` for instant feedback.
 */

export type FallbackSyncMode = "immediate" | "tick";

export interface BackupConfig {
  enable: boolean;
  target: string;
  sync_on_start: boolean;
  sync_mode: FallbackSyncMode;
}

export interface FallbackConfig {
  enable: boolean;
  sync_mode: FallbackSyncMode;
  path: string;
  table: string;
}

export interface SqliteConfig {
  path: string;
  table: string;
  backup: BackupConfig | null;
}

export interface MongoSyncConfig {
  passphrase: string | null;
  device_id: string | null;
}

export interface MongoConfig {
  protocol: string;
  database: string;
  username: string | null;
  password: string | null;
  authSource: string;
  ssl: boolean;
  replicaSet: string | null;
  appName: string | null;
  hosts: string[] | null;
  connectTimeoutMs: number;
  serverSelectionTimeoutMs: number;
  collection: string;
  fallback: FallbackConfig | null;
  sync: MongoSyncConfig | null;
}

export interface DatabaseConfig {
  backend: string;
  sqlite: SqliteConfig;
  mongodb: MongoConfig;
}

export interface LogConfig {
  level: string;
  file: string;
  rotation: string;
  console: boolean;
  retention_days: number;
  max_file_bytes: number;
  max_total_bytes: number;
}

export interface ActivityArchiveConfig {
  enabled: boolean;
  keep_days: number;
}

export interface NetworkConfig {
  enabled: boolean;
}

export interface ForegroundSegmentsConfig {
  keep_days: number;
}

export interface AppConfig {
  database: DatabaseConfig;
  host: string;
  port: number;
  listener: string;
  save_interval_secs: number;
  api_token: string | null;
  log: LogConfig;
  activity_archive: ActivityArchiveConfig;
  foreground_segments: ForegroundSegmentsConfig;
  network: NetworkConfig;
}

export interface ConfigSnapshot {
  path: string;
  config: AppConfig;
}

export interface BackupDraft {
  enable: boolean;
  target: string;
  syncOnStart: boolean;
  syncMode: FallbackSyncMode;
}

export interface FallbackDraft {
  enable: boolean;
  syncMode: FallbackSyncMode;
  path: string;
  table: string;
}

export interface ConfigDraft {
  backend: string;
  sqlitePath: string;
  sqliteTable: string;
  backup: BackupDraft | null;
  mongoProtocol: string;
  mongoDatabase: string;
  mongoUsername: string;
  mongoPassword: string;
  mongoAuthSource: string;
  mongoSsl: boolean;
  mongoReplicaSet: string;
  mongoAppName: string;
  mongoHosts: string;
  mongoConnectTimeoutMs: string;
  mongoServerSelectionTimeoutMs: string;
  mongoCollection: string;
  fallback: FallbackDraft | null;
  syncPassphrase: string;
  syncDeviceId: string;
  host: string;
  port: string;
  listener: string;
  saveIntervalSecs: string;
  apiToken: string;
  logLevel: string;
  logFile: string;
  logRotation: string;
  logConsole: boolean;
  logRetentionDays: string;
  logMaxFileMiB: string;
  logMaxTotalMiB: string;
  archiveEnabled: boolean;
  archiveKeepDays: string;
  foregroundSegmentsKeepDays: string;
  networkEnabled: boolean;
}

export type ConfigErrorKey =
  | "backend"
  | "sqlitePath"
  | "sqliteTable"
  | "backupTarget"
  | "mongoProtocol"
  | "mongoDatabase"
  | "mongoAuthSource"
  | "mongoReplicaSet"
  | "mongoAppName"
  | "mongoHosts"
  | "mongoCollection"
  | "mongoConnectTimeoutMs"
  | "mongoServerSelectionTimeoutMs"
  | "fallbackPath"
  | "fallbackTable"
  | "syncPassphrase"
  | "host"
  | "port"
  | "listener"
  | "saveIntervalSecs"
  | "apiToken"
  | "logFile"
  | "logLevel"
  | "logRotation"
  | "logRetentionDays"
  | "logMaxFileMiB"
  | "logMaxTotalMiB"
  | "archiveKeepDays"
  | "foregroundSegmentsKeepDays";

export type ConfigErrors = Partial<Record<ConfigErrorKey, string>>;

export const MIB = 1024 * 1024;

/** Largest MiB value whose byte equivalent stays a safe JS integer (u64 JSON
 * numbers are sent exactly below 2^53). */
const MAX_LOG_MIB = Math.floor(Number.MAX_SAFE_INTEGER / MIB);

/** Defaults matching `Config::default()` on Windows. */
export function defaultAppConfig(): AppConfig {
  return {
    database: {
      backend: "sqlite",
      sqlite: { path: "monitor.sqlite", table: "daily_stats", backup: null },
      mongodb: {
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
      },
    },
    host: "127.0.0.1",
    port: 5000,
    listener: "rawinput",
    save_interval_secs: 60,
    api_token: null,
    log: {
      level: "info",
      file: "logs/monitor.log",
      rotation: "daily",
      console: true,
      retention_days: 30,
      max_file_bytes: 10 * MIB,
      max_total_bytes: 50 * MIB,
    },
    activity_archive: { enabled: false, keep_days: 180 },
    foreground_segments: { keep_days: 180 },
    network: { enabled: true },
  };
}

export function defaultBackupDraft(): BackupDraft {
  return {
    enable: true,
    target: "mongodb",
    syncOnStart: false,
    syncMode: "immediate",
  };
}

export function defaultFallbackDraft(): FallbackDraft {
  return {
    enable: true,
    syncMode: "immediate",
    path: "fallback.sqlite",
    table: "daily_stats",
  };
}

export function normalizeSyncMode(value: string): FallbackSyncMode {
  return value === "tick" ? "tick" : "immediate";
}

/** Toggle the optional `sqlite.backup` object: turning it on creates defaults
 * (or re-enables an existing object); turning it off keeps an object that
 * existed in the loaded config with `enable: false` so its fields survive,
 * while an object that was absent and only created for this edit is removed
 * again. */
export function withBackupEnabled(
  backup: BackupDraft | null,
  enabled: boolean,
  existed = backup !== null,
): BackupDraft | null {
  if (enabled)
    return backup ? { ...backup, enable: true } : defaultBackupDraft();
  if (backup && existed) return { ...backup, enable: false };
  return null;
}

/** Same presence/`enable` handling for the optional `mongodb.fallback`. */
export function withFallbackEnabled(
  fallback: FallbackDraft | null,
  enabled: boolean,
  existed = fallback !== null,
): FallbackDraft | null {
  if (enabled)
    return fallback ? { ...fallback, enable: true } : defaultFallbackDraft();
  if (fallback && existed) return { ...fallback, enable: false };
  return null;
}

/** Format a byte count as an editable MiB string. Short decimals are used
 * when they round-trip to the exact byte count (the common MiB-aligned case);
 * otherwise the full dyadic expansion (up to 20 decimals for 2^20) is used so
 * untouched configs keep their exact byte budgets. */
export function bytesToMiBText(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "";
  const mib = bytes / MIB;
  if (Number.isInteger(mib)) return String(mib);
  const trim = (text: string) => text.replace(/0+$/, "").replace(/\.$/, "");
  const short = trim(mib.toFixed(6));
  if (Math.round(Number(short) * MIB) === bytes) return short;
  return trim(mib.toFixed(20));
}

export function parseNumber(text: string): number {
  const trimmed = text.trim();
  if (!/^[+-]?(?:\d+\.?\d*|\.\d+)$/.test(trimmed)) return NaN;
  return Number(trimmed);
}

export function mibToBytes(mib: number): number {
  return Math.round(mib * MIB);
}

function mibHint(text: string): string {
  const bytes = mibToBytes(parseNumber(text));
  return Number.isFinite(bytes) && bytes >= 0
    ? `对应 config.json 中的 ${bytes} 字节（1 MiB = 1048576 字节）。`
    : "对应 config.json 中的字节数（1 MiB = 1048576 字节）。";
}

/** Hint text for the two MiB log-size fields, showing the byte value stored. */
export function logSizeHint(text: string): string {
  return `${mibHint(text)}单个文件上限不能超过日志总量上限。`;
}

export function emptyToNull(value: string): string | null {
  return value === "" ? null : value;
}

export function parseHosts(text: string): string[] | null {
  const hosts = text
    .split(/[\n,]/)
    .map((entry) => entry.trim())
    .filter((entry) => entry !== "");
  return hosts.length > 0 ? hosts : null;
}

export function toDraft(config: AppConfig): ConfigDraft {
  const db = config.database;
  const mongo = db.mongodb;
  const backup = db.sqlite.backup;
  const fallback = mongo.fallback;
  return {
    backend: db.backend,
    sqlitePath: db.sqlite.path,
    sqliteTable: db.sqlite.table,
    backup: backup
      ? {
          enable: backup.enable,
          target: backup.target,
          syncOnStart: backup.sync_on_start,
          syncMode: normalizeSyncMode(backup.sync_mode),
        }
      : null,
    mongoProtocol: mongo.protocol,
    mongoDatabase: mongo.database,
    mongoUsername: mongo.username ?? "",
    mongoPassword: mongo.password ?? "",
    mongoAuthSource: mongo.authSource,
    mongoSsl: mongo.ssl,
    mongoReplicaSet: mongo.replicaSet ?? "",
    mongoAppName: mongo.appName ?? "",
    mongoHosts: (mongo.hosts ?? []).join("\n"),
    mongoConnectTimeoutMs: String(mongo.connectTimeoutMs),
    mongoServerSelectionTimeoutMs: String(mongo.serverSelectionTimeoutMs),
    mongoCollection: mongo.collection,
    fallback: fallback
      ? {
          enable: fallback.enable,
          syncMode: normalizeSyncMode(fallback.sync_mode),
          path: fallback.path,
          table: fallback.table,
        }
      : null,
    syncPassphrase: mongo.sync?.passphrase ?? "",
    syncDeviceId: mongo.sync?.device_id ?? "",
    host: config.host,
    port: String(config.port),
    listener: config.listener,
    saveIntervalSecs: String(config.save_interval_secs),
    apiToken: config.api_token ?? "",
    logLevel: config.log.level,
    logFile: config.log.file,
    logRotation: config.log.rotation,
    logConsole: config.log.console,
    logRetentionDays: String(config.log.retention_days),
    logMaxFileMiB: bytesToMiBText(config.log.max_file_bytes),
    logMaxTotalMiB: bytesToMiBText(config.log.max_total_bytes),
    archiveEnabled: config.activity_archive.enabled,
    archiveKeepDays: String(config.activity_archive.keep_days),
    foregroundSegmentsKeepDays: String(config.foreground_segments.keep_days),
    networkEnabled: config.network.enabled,
  };
}

export function fromDraft(draft: ConfigDraft): AppConfig {
  const backup = draft.backup;
  const fallback = draft.fallback;
  const deviceId = draft.syncDeviceId.trim();
  const sync: MongoSyncConfig | null =
    draft.syncPassphrase !== "" || deviceId !== ""
      ? {
          passphrase: draft.syncPassphrase === "" ? null : draft.syncPassphrase,
          device_id: deviceId === "" ? null : deviceId,
        }
      : null;
  return {
    database: {
      backend: draft.backend.trim().toLowerCase(),
      sqlite: {
        path: draft.sqlitePath,
        table: draft.sqliteTable.trim(),
        backup: backup
          ? {
              enable: backup.enable,
              target: backup.target.trim(),
              sync_on_start: backup.syncOnStart,
              sync_mode: normalizeSyncMode(backup.syncMode),
            }
          : null,
      },
      mongodb: {
        protocol: draft.mongoProtocol,
        database: draft.mongoDatabase.trim(),
        username: emptyToNull(draft.mongoUsername),
        password: emptyToNull(draft.mongoPassword),
        authSource: draft.mongoAuthSource.trim(),
        ssl: draft.mongoSsl,
        replicaSet: emptyToNull(draft.mongoReplicaSet.trim()),
        appName: emptyToNull(draft.mongoAppName.trim()),
        hosts: parseHosts(draft.mongoHosts),
        connectTimeoutMs: parseNumber(draft.mongoConnectTimeoutMs),
        serverSelectionTimeoutMs: parseNumber(
          draft.mongoServerSelectionTimeoutMs,
        ),
        collection: draft.mongoCollection.trim(),
        fallback: fallback
          ? {
              enable: fallback.enable,
              sync_mode: normalizeSyncMode(fallback.syncMode),
              path: fallback.path,
              table: fallback.table.trim(),
            }
          : null,
        sync,
      },
    },
    host: draft.host.trim(),
    port: parseNumber(draft.port),
    listener: draft.listener.trim().toLowerCase(),
    save_interval_secs: parseNumber(draft.saveIntervalSecs),
    api_token: draft.apiToken === "" ? null : draft.apiToken,
    log: {
      level: draft.logLevel.trim().toLowerCase(),
      file: draft.logFile,
      rotation: draft.logRotation.trim().toLowerCase(),
      console: draft.logConsole,
      retention_days: parseNumber(draft.logRetentionDays),
      max_file_bytes: mibToBytes(parseNumber(draft.logMaxFileMiB)),
      max_total_bytes: mibToBytes(parseNumber(draft.logMaxTotalMiB)),
    },
    activity_archive: {
      enabled: draft.archiveEnabled,
      keep_days: parseNumber(draft.archiveKeepDays),
    },
    foreground_segments: {
      keep_days: parseNumber(draft.foregroundSegmentsKeepDays),
    },
    network: { enabled: draft.networkEnabled },
  };
}

// Mirrors Windows `Path::is_absolute`: a drive-rooted path (`C:\`, `C:/`) or
// two leading separators (either slash direction or mixed) followed by a
// server/device name, one separator and a share/name (`\\server\share`,
// `//server/share`, `\\?\C:\...`). A single leading `/` or `\` or a bare
// `//server` is root-relative, not absolute, and is rejected as relative.
function isWindowsAbsolute(value: string): boolean {
  return (
    /^[A-Za-z]:[\\/]/.test(value) || /^[\\/]{2}[^\\/]+[\\/][^\\/]+/.test(value)
  );
}

/** Database path rules: `:memory:` and absolute paths are explicit operator
 * choices; relative paths must stay inside the `db` directory. */
export function validateDbPath(value: string): string | null {
  if (value === ":memory:") return null;
  if (value.trim() === "") return "数据库路径不能为空";
  if (isWindowsAbsolute(value)) return null;
  if (value.startsWith("/") || value.startsWith("\\")) return "数据库路径无效";
  const parts = value.split(/[\\/]/);
  if (parts.includes(".."))
    return "数据库相对路径不能包含 ..（不能逃出 db 目录）";
  if (parts.some((part) => /[<>"|?*:\u0000-\u001f\u007f]/.test(part)))
    return "数据库路径包含不允许的文件名字符";
  const normalized = parts.filter((part) => part !== "" && part !== ".");
  if (normalized.length === 0) return "数据库路径无效";
  return null;
}

/** Log file rules mirroring `log_path_parts` in the Rust runtime. */
export function validateLogPath(value: string): string | null {
  if (value.trim() === "") return "日志路径不能为空";
  if (isWindowsAbsolute(value)) return null;
  if (value.startsWith("/") || value.startsWith("\\")) return "日志路径无效";
  const parts = value.split(/[\\/]/);
  if (parts.includes(".."))
    return "日志相对路径不能包含 ..（不能逃出 logs 目录）";
  if (parts.some((part) => part.includes(":"))) return "日志路径无效";
  const normalized = parts.filter((part) => part !== "" && part !== ".");
  if (normalized[0] === "logs") normalized.shift();
  if (normalized.length === 0) return "日志路径无效";
  return null;
}

/** SQLite keywords rejected in unquoted `CREATE TABLE <name>` position.
 * Mirrors the in-memory CREATE TABLE probe in `validate_table_name`. */
const SQLITE_RESERVED_TABLE_KEYWORDS = new Set([
  "add",
  "all",
  "alter",
  "and",
  "as",
  "autoincrement",
  "between",
  "case",
  "check",
  "collate",
  "commit",
  "constraint",
  "create",
  "default",
  "deferrable",
  "delete",
  "distinct",
  "drop",
  "else",
  "escape",
  "except",
  "exists",
  "foreign",
  "from",
  "group",
  "having",
  "if",
  "in",
  "index",
  "insert",
  "intersect",
  "into",
  "is",
  "isnull",
  "join",
  "limit",
  "not",
  "nothing",
  "notnull",
  "null",
  "on",
  "or",
  "order",
  "primary",
  "references",
  "returning",
  "select",
  "set",
  "table",
  "then",
  "to",
  "transaction",
  "union",
  "unique",
  "update",
  "using",
  "values",
  "when",
  "where",
]);

/** SQLite table name rules enforced by `validate_table_name` in the db crate. */
export function validateTableName(value: string): string | null {
  if (value === "") return "表名不能为空";
  if (value.length > 64) return "表名不能超过 64 个字符";
  if (!/^[A-Za-z_]/.test(value)) return "表名必须以字母或下划线开头";
  if (!/^[A-Za-z0-9_]+$/.test(value)) return "表名只能包含字母、数字和下划线";
  const lower = value.toLowerCase();
  if (lower.startsWith("sqlite_"))
    return "表名不能以 sqlite_ 开头（SQLite 保留前缀）";
  if (SQLITE_RESERVED_TABLE_KEYWORDS.has(lower))
    return "表名不能使用 SQLite 保留字";
  return null;
}

function integerInRange(text: string, min: number, max: number): boolean {
  const value = parseNumber(text);
  return Number.isSafeInteger(value) && value >= min && value <= max;
}

function requiredTokenError(value: string): string | null {
  if (value.trim() === "") return "不能为空";
  if (/\s/.test(value.trim())) return "不能包含空白字符";
  return null;
}

function normalizedBackend(draft: ConfigDraft): string {
  return draft.backend.trim().toLowerCase();
}

/** Whether startup constructs a MongoDB client for this draft: a MongoDB
 * primary always does; a SQLite primary only when backup is enabled with the
 * MongoDB target. Unknown backends validate both sides so every error shows. */
function mongoBackendActive(draft: ConfigDraft): boolean {
  const backend = normalizedBackend(draft);
  if (backend === "mongodb" || backend === "mongo") return true;
  if (backend === "sqlite")
    return (
      draft.backup?.enable === true &&
      draft.backup.target.trim().toLowerCase() === "mongodb"
    );
  return true;
}

function sqlitePrimaryActive(draft: ConfigDraft): boolean {
  const backend = normalizedBackend(draft);
  return backend === "sqlite" || (backend !== "mongodb" && backend !== "mongo");
}

function fallbackTableActive(draft: ConfigDraft): boolean {
  return (
    draft.fallback !== null &&
    draft.fallback.enable &&
    normalizedBackend(draft) !== "sqlite"
  );
}

const MONGO_NAME_FORBIDDEN = /[\s\u0000-\u001f\u007f\/\\.$*<>:|?&#"]/;

function mongoNameInvalidError(value: string): string | null {
  if (!MONGO_NAME_FORBIDDEN.test(value)) return null;
  return '不能包含空白字符、URI 保留字符或 MongoDB 名非法字符（/ \\ . " $ * < > : | ? & #）';
}

export interface DraftValidation {
  config: AppConfig;
  errors: ConfigErrors;
}

/** Validate every draft field and build the config to save. Collects all
 * field errors at once (keyed by draft field name) instead of stopping at the
 * first, so the form can show every problem inline. Inactive topology fields
 * are skipped like startup skips them, except relative path syntax and the
 * sync passphrase, which config loading always validates. */
export function validateDraft(draft: ConfigDraft): DraftValidation {
  const errors: ConfigErrors = {};
  const sqlitePrimary = sqlitePrimaryActive(draft);
  const mongoActive = mongoBackendActive(draft);

  if (
    !["sqlite", "mongodb", "mongo"].includes(draft.backend.trim().toLowerCase())
  )
    errors.backend = "只支持 sqlite、mongodb 或 mongo";
  const dbPathError = validateDbPath(draft.sqlitePath);
  if (dbPathError) errors.sqlitePath = dbPathError;
  if (sqlitePrimary) {
    const tableError = validateTableName(draft.sqliteTable.trim());
    if (tableError) errors.sqliteTable = tableError;
    if (
      draft.backup &&
      draft.backup.enable &&
      draft.backup.target.trim().toLowerCase() !== "mongodb"
    )
      errors.backupTarget = "目前只支持 mongodb";
  }

  if (mongoActive) {
    if (!["mongodb", "mongodb+srv"].includes(draft.mongoProtocol))
      errors.mongoProtocol = "只支持 mongodb 或 mongodb+srv";
    const database = draft.mongoDatabase.trim();
    if (database === "") errors.mongoDatabase = "不能为空";
    else {
      const invalid = mongoNameInvalidError(database);
      if (invalid) errors.mongoDatabase = invalid;
    }
    const collectionError = requiredTokenError(draft.mongoCollection);
    if (collectionError) errors.mongoCollection = collectionError;
    // replicaSet, authSource and appName are percent-encoded by build_uri, so
    // spaces, non-ASCII and URI punctuation there are valid; hosts are spliced
    // into the authority verbatim and still need character checks.
    const hosts = parseHosts(draft.mongoHosts);
    if (hosts) {
      const bad = hosts.find((host) => /[\s/?@#,]/.test(host));
      if (bad !== undefined)
        errors.mongoHosts = `主机项不能包含空白、逗号或 URI 保留字符：${bad}`;
    }
  }
  const connectTimeout = parseNumber(draft.mongoConnectTimeoutMs);
  if (!Number.isSafeInteger(connectTimeout) || connectTimeout < 0)
    errors.mongoConnectTimeoutMs = "需为不小于 0 的整数（毫秒）";
  const selectionTimeout = parseNumber(draft.mongoServerSelectionTimeoutMs);
  if (!Number.isSafeInteger(selectionTimeout) || selectionTimeout < 0)
    errors.mongoServerSelectionTimeoutMs = "需为不小于 0 的整数（毫秒）";
  if (draft.fallback) {
    const fallbackPathError = validateDbPath(draft.fallback.path);
    if (fallbackPathError) errors.fallbackPath = fallbackPathError;
    if (fallbackTableActive(draft)) {
      const fallbackTableError = validateTableName(draft.fallback.table.trim());
      if (fallbackTableError) errors.fallbackTable = fallbackTableError;
    }
  }
  if (draft.syncPassphrase !== "" && draft.syncPassphrase.trim() === "")
    errors.syncPassphrase = "不能只包含空白字符；留空表示明文存储（不加密）";

  const host = draft.host.trim();
  if (host === "") errors.host = "不能为空";
  else if (/\s/.test(host)) errors.host = "不能包含空白字符";
  if (!integerInRange(draft.port, 1, 65535))
    errors.port = "端口需为 1–65535 的整数";
  if (
    !["rawinput", "native", "rdev"].includes(
      draft.listener.trim().toLowerCase(),
    )
  )
    errors.listener = "只支持 rawinput、native 或 rdev";
  if (!integerInRange(draft.saveIntervalSecs, 1, 300))
    errors.saveIntervalSecs = "保存周期需为 1–300 的整数";
  if (draft.apiToken !== "" && draft.apiToken.trim() === "")
    errors.apiToken = "不能只包含空白字符；留空表示不设置";

  const logFileError = validateLogPath(draft.logFile);
  if (logFileError) errors.logFile = logFileError;
  if (
    !["off", "error", "warn", "info", "debug", "trace"].includes(
      draft.logLevel.trim().toLowerCase(),
    )
  )
    errors.logLevel = "只支持 off、error、warn、info、debug 或 trace";
  if (
    !["minutely", "hourly", "daily", "never"].includes(
      draft.logRotation.trim().toLowerCase(),
    )
  )
    errors.logRotation = "只支持 minutely、hourly、daily 或 never";
  if (!integerInRange(draft.logRetentionDays, 1, 36500))
    errors.logRetentionDays = "日志保留天数需为 1–36500 的整数";
  const fileMib = parseNumber(draft.logMaxFileMiB);
  const totalMib = parseNumber(draft.logMaxTotalMiB);
  const fileBytes = mibToBytes(fileMib);
  const totalBytes = mibToBytes(totalMib);
  const fileValid =
    Number.isFinite(fileMib) &&
    fileMib > 0 &&
    fileBytes >= 1 &&
    fileMib <= MAX_LOG_MIB;
  const totalValid =
    Number.isFinite(totalMib) &&
    totalMib > 0 &&
    totalBytes >= 1 &&
    totalMib <= MAX_LOG_MIB;
  if (!fileValid)
    errors.logMaxFileMiB = `须为大于 0 且不超过 ${MAX_LOG_MIB} 的数字（单位 MiB）`;
  if (!totalValid)
    errors.logMaxTotalMiB = `须为大于 0 且不超过 ${MAX_LOG_MIB} 的数字（单位 MiB）`;
  if (fileValid && totalValid && fileBytes > totalBytes)
    errors.logMaxFileMiB = "单个日志文件上限不能大于日志总量上限";
  if (!integerInRange(draft.archiveKeepDays, 1, 36500))
    errors.archiveKeepDays = "归档保留天数需为 1–36500 的整数";
  if (!integerInRange(draft.foregroundSegmentsKeepDays, 1, 36500))
    errors.foregroundSegmentsKeepDays = "前台区段保留天数需为 1–36500 的整数";

  return { config: fromDraft(draft), errors };
}
