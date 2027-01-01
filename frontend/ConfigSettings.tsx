import { useId, useState } from "react";
import type { ReactNode } from "react";
import { Eye, EyeOff, Info } from "lucide-react";
import { DropdownSelect, Panel } from "./components";
import {
  logSizeHint,
  normalizeSyncMode,
  withBackupEnabled,
  withFallbackEnabled,
} from "./config";
import type { ConfigSettingsState } from "./useConfigSettings";

export type ConfigSettingsProps = ConfigSettingsState;

type Option = { value: string; label: string };

const LISTENER_OPTIONS: Option[] = [
  { value: "rawinput", label: "rawinput（Windows Raw Input，默认）" },
  { value: "native", label: "native（Windows 原生消息）" },
  { value: "rdev", label: "rdev（跨平台）" },
];
const BACKEND_OPTIONS: Option[] = [
  { value: "sqlite", label: "sqlite（本地 SQLite）" },
  { value: "mongodb", label: "mongodb（MongoDB）" },
];
const BACKUP_TARGET_OPTIONS: Option[] = [
  { value: "mongodb", label: "mongodb" },
];
const SYNC_MODE_OPTIONS: Option[] = [
  { value: "immediate", label: "immediate" },
  { value: "tick", label: "tick" },
];
const PROTOCOL_OPTIONS: Option[] = [
  { value: "mongodb", label: "mongodb" },
  { value: "mongodb+srv", label: "mongodb+srv" },
];
const LOG_LEVEL_OPTIONS: Option[] = [
  "trace",
  "debug",
  "info",
  "warn",
  "error",
  "off",
].map((level) => ({ value: level, label: level }));
const LOG_ROTATION_OPTIONS: Option[] = [
  "daily",
  "hourly",
  "minutely",
  "never",
].map((rotation) => ({ value: rotation, label: rotation }));

function FieldLabel({
  label,
  configKey,
}: {
  label: string;
  configKey?: string;
}) {
  return (
    <span className="config-field-label">
      {label}
      {configKey && <code className="config-key">{configKey}</code>}
    </span>
  );
}

function FieldError({ id, error }: { id?: string; error?: string }) {
  if (!error) return null;
  return (
    <small id={id} className="config-field-error" role="alert">
      {error}
    </small>
  );
}

type TextFieldProps = {
  label: string;
  value: string;
  onChange: (value: string) => void;
  disabled: boolean;
  configKey?: string;
  help?: ReactNode;
  error?: string;
  inputMode?: "numeric" | "decimal";
  secret?: boolean;
  multiline?: boolean;
  rows?: number;
  wide?: boolean;
  placeholder?: string;
};

function TextField({
  label,
  value,
  onChange,
  disabled,
  configKey,
  help,
  error,
  inputMode,
  secret = false,
  multiline = false,
  rows = 2,
  wide = false,
  placeholder,
}: TextFieldProps) {
  const [revealed, setRevealed] = useState(false);
  const errorId = useId();
  const aria = label;
  const errorIdAttr = error ? errorId : undefined;
  const input = multiline ? (
    <textarea
      aria-label={aria}
      aria-invalid={error ? true : undefined}
      aria-describedby={errorIdAttr}
      rows={rows}
      value={value}
      placeholder={placeholder}
      spellCheck={false}
      disabled={disabled}
      onChange={(e) => onChange(e.target.value)}
    />
  ) : (
    <input
      type={secret ? (revealed ? "text" : "password") : "text"}
      aria-label={aria}
      aria-invalid={error ? true : undefined}
      aria-describedby={errorIdAttr}
      value={value}
      placeholder={placeholder}
      inputMode={inputMode}
      autoComplete={secret ? "off" : undefined}
      spellCheck={false}
      disabled={disabled}
      onChange={(e) => onChange(e.target.value)}
    />
  );
  return (
    <div className={"todo-field config-field" + (wide ? " config-wide" : "")}>
      <FieldLabel label={label} configKey={configKey} />
      {secret ? (
        <span className="config-secret-row">
          {input}
          <button
            type="button"
            className="config-reveal"
            aria-label={revealed ? `隐藏${label}` : `显示${label}`}
            aria-pressed={revealed}
            aria-describedby={errorIdAttr}
            disabled={disabled}
            onClick={() => setRevealed((open) => !open)}
          >
            {revealed ? (
              <EyeOff size={14} aria-hidden="true" />
            ) : (
              <Eye size={14} aria-hidden="true" />
            )}
          </button>
        </span>
      ) : (
        input
      )}
      {help && <small className="todo-field-hint">{help}</small>}
      <FieldError id={errorIdAttr} error={error} />
    </div>
  );
}

type SelectFieldProps = {
  label: string;
  value: string;
  options: Option[];
  onChange: (value: string) => void;
  disabled: boolean;
  configKey?: string;
  help?: ReactNode;
  error?: string;
  wide?: boolean;
};

function SelectField({
  label,
  value,
  options,
  onChange,
  disabled,
  configKey,
  help,
  error,
  wide = false,
}: SelectFieldProps) {
  const errorId = useId();
  const errorIdAttr = error ? errorId : undefined;
  const withCurrent = options.some((option) => option.value === value)
    ? options
    : [
        ...options,
        {
          value,
          label: value === "" ? "（空）" : `${value}（当前值）`,
        },
      ];
  return (
    <div className={"todo-field config-field" + (wide ? " config-wide" : "")}>
      <FieldLabel label={label} configKey={configKey} />
      {disabled ? (
        <button
          type="button"
          className="app-sort-trigger"
          aria-label={label}
          aria-invalid={error ? true : undefined}
          aria-describedby={errorIdAttr}
          disabled
        >
          {withCurrent.find((option) => option.value === value)?.label ?? value}
        </button>
      ) : (
        <DropdownSelect
          value={value}
          options={withCurrent}
          onChange={onChange}
          ariaLabel={label}
          menuMinWidth={220}
          ariaInvalid={Boolean(error)}
          ariaDescribedBy={errorIdAttr}
        />
      )}
      {help && <small className="todo-field-hint">{help}</small>}
      <FieldError id={errorIdAttr} error={error} />
    </div>
  );
}

function SwitchRow({
  label,
  configKey,
  description,
  checked,
  onChange,
  disabled,
}: {
  label: string;
  configKey?: string;
  description: ReactNode;
  checked: boolean;
  onChange: (next: boolean) => void;
  disabled: boolean;
}) {
  return (
    <div className="setting-row config-switch-row">
      <div>
        <b>
          {label}
          {configKey && <code className="config-key">{configKey}</code>}
        </b>
        <p>{description}</p>
      </div>
      <button
        type="button"
        className={"switch " + (checked ? "on" : "")}
        role="switch"
        aria-label={label}
        aria-checked={checked}
        disabled={disabled}
        onClick={() => onChange(!checked)}
      >
        <i />
      </button>
    </div>
  );
}

function Section({
  title,
  description,
  children,
}: {
  title: string;
  description: string;
  children: ReactNode;
}) {
  return (
    <section className="config-section">
      <h3 className="config-section-title">{title}</h3>
      <p className="config-section-copy">{description}</p>
      {children}
    </section>
  );
}

function Intro({ children }: { children: ReactNode }) {
  return <p className="config-intro">{children}</p>;
}

export default function ConfigSettings({
  ready,
  path,
  draft,
  baseline,
  errors,
  errorCount,
  dirty,
  saving,
  loadError,
  saveError,
  notice,
  browserPreview,
  patch,
  discard,
  save,
}: ConfigSettingsProps) {
  const locked = browserPreview || saving;
  if (!draft) {
    return (
      <Panel title="高级配置" eyebrow="CONFIG.JSON">
        {loadError ? (
          <p className="config-field-error" role="alert">
            读取 config.json 失败：{loadError}
          </p>
        ) : (
          <p className="config-loading" role="status">
            正在读取 config.json…
          </p>
        )}
      </Panel>
    );
  }
  const statusText = notice
    ? notice
    : dirty && errorCount > 0
      ? `有 ${errorCount} 项配置无效，请先修正再保存。`
      : dirty
        ? "有未保存的修改。"
        : ready
          ? "配置与磁盘一致。"
          : "";
  const canSave =
    ready && dirty && !saving && errorCount === 0 && !browserPreview;
  return (
    <>
      {browserPreview && (
        <div className="config-preview-note" role="note">
          <Info size={15} aria-hidden="true" />
          <span>
            浏览器预览只显示默认配置，无法读写 config.json；修改配置请在
            FlowDesk 桌面端进行。
          </span>
        </div>
      )}
      <Panel title="运行与采集" eyebrow="RUNTIME">
        <Intro>
          这里的所有字段都保存在数据目录的 config.json 中；保存后需重启 FlowDesk
          才会生效。
        </Intro>
        <div className="config-grid">
          <SelectField
            label="键鼠监听方式"
            configKey="listener"
            value={draft.listener}
            options={LISTENER_OPTIONS}
            onChange={(v) => patch({ listener: v })}
            error={errors.listener}
            disabled={locked}
            help="rawinput 是 Windows Raw Input（默认）；native 使用窗口消息；rdev 为跨平台实现。保存前只接受这三个值。"
          />
          <TextField
            label="保存周期（秒）"
            configKey="save_interval_secs"
            value={draft.saveIntervalSecs}
            onChange={(v) => patch({ saveIntervalSecs: v })}
            error={errors.saveIntervalSecs}
            disabled={locked}
            inputMode="numeric"
            help="定时把内存统计写入数据库的间隔，1–300 秒；保存前会拒绝超出范围的数值。"
          />
        </div>
        <SwitchRow
          label="网络流量采样"
          configKey="network.enabled"
          description="后台低频采样网卡累计字节数，只保存每日上下行总量。网卡选择在「网络流量」页设置，保存在 network-settings.json，不写入 config.json；此开关重启后生效。"
          checked={draft.networkEnabled}
          onChange={(v) => patch({ networkEnabled: v })}
          disabled={locked}
        />
        <SwitchRow
          label="压缩归档旧活动明细"
          configKey="activity_archive.enabled"
          description="把完整的旧 UTC 日分钟活动明细压缩归档，超过保留天数的归档会被清理；日统计与键鼠计数不受影响。"
          checked={draft.archiveEnabled}
          onChange={(v) => patch({ archiveEnabled: v })}
          disabled={locked}
        />
        <div className="config-grid">
          <TextField
            label="归档保留天数"
            configKey="activity_archive.keep_days"
            value={draft.archiveKeepDays}
            onChange={(v) => patch({ archiveKeepDays: v })}
            error={errors.archiveKeepDays}
            disabled={locked}
            inputMode="numeric"
            help="1–36500 天；仅在启用归档后生效，保存前会拒绝超出范围的数值。"
          />
          <TextField
            label="前台区段保留天数"
            configKey="foreground_segments.keep_days"
            value={draft.foregroundSegmentsKeepDays}
            onChange={(v) => patch({ foregroundSegmentsKeepDays: v })}
            error={errors.foregroundSegmentsKeepDays}
            disabled={locked}
            inputMode="numeric"
            help="1–36500 天；超过天数的精确前台区段会被清理，小时聚合与日统计不受影响；仅新采集写入区段。"
          />
        </div>
      </Panel>
      <Panel title="数据库与备份" eyebrow="DATABASE">
        <Intro>
          数据库的相对路径以 exe 同级的 db
          目录为基准解析（绝对路径保持原样）；子目录需要事先存在，否则启动时会无法打开数据库。
        </Intro>
        <div className="config-grid">
          <SelectField
            label="主数据库后端"
            configKey="database.backend"
            value={draft.backend}
            options={BACKEND_OPTIONS}
            onChange={(v) => patch({ backend: v })}
            error={errors.backend}
            disabled={locked}
            help="sqlite 使用本地数据库（默认）；mongodb 使用下方 MongoDB 连接作为主库，并可启用本地回退。"
          />
          <TextField
            label="SQLite 表名"
            configKey="database.sqlite.table"
            value={draft.sqliteTable}
            onChange={(v) => patch({ sqliteTable: v })}
            error={errors.sqliteTable}
            disabled={locked}
            help="只允许 ASCII 字母、数字与下划线，以字母或下划线开头，最长 64 个字符；不能使用 SQLite 保留字或以 sqlite_ 开头。"
          />
          <TextField
            label="SQLite 数据库路径"
            configKey="database.sqlite.path"
            value={draft.sqlitePath}
            onChange={(v) => patch({ sqlitePath: v })}
            error={errors.sqlitePath}
            disabled={locked}
            wide
            help="相对于 db 目录，例如 monitor.sqlite；也可以填写绝对路径或 :memory:。不能用 .. 跳出 db 目录。"
          />
        </div>
        <Section
          title="SQLite → MongoDB 备份"
          description="主数据库为 SQLite 时，把日统计同步到 MongoDB（database.sqlite.backup）。"
        >
          <SwitchRow
            label="启用 MongoDB 备份"
            configKey="database.sqlite.backup.enable"
            description="关闭后保留已有备份设置但不再同步；未配置过备份时，关闭会移除整个 backup 配置。"
            checked={draft.backup?.enable ?? false}
            onChange={(v) =>
              patch({
                backup: withBackupEnabled(
                  draft.backup,
                  v,
                  baseline?.backup != null,
                ),
              })
            }
            disabled={locked}
          />
          {draft.backup && (
            <>
              <div className="config-grid">
                <SelectField
                  label="备份目标"
                  configKey="database.sqlite.backup.target"
                  value={draft.backup.target}
                  options={BACKUP_TARGET_OPTIONS}
                  onChange={(v) =>
                    patch({
                      backup: draft.backup
                        ? { ...draft.backup, target: v }
                        : draft.backup,
                    })
                  }
                  error={errors.backupTarget}
                  disabled={locked}
                  help="目前只支持 mongodb。"
                />
                <SelectField
                  label="备份同步模式"
                  configKey="database.sqlite.backup.sync_mode"
                  value={draft.backup.syncMode}
                  options={SYNC_MODE_OPTIONS}
                  onChange={(v) =>
                    patch({
                      backup: draft.backup
                        ? { ...draft.backup, syncMode: normalizeSyncMode(v) }
                        : draft.backup,
                    })
                  }
                  disabled={locked}
                  help="immediate 与 tick 目前行为一致：重新连接后都会补传未同步的日期。"
                />
              </div>
              <SwitchRow
                label="启动时全量同步"
                configKey="database.sqlite.backup.sync_on_start"
                description="启动时把所有 SQLite 数据完整同步到备份实例；切换到已有数据的备份库时需要开启一次。"
                checked={draft.backup.syncOnStart}
                onChange={(v) =>
                  patch({
                    backup: draft.backup
                      ? { ...draft.backup, syncOnStart: v }
                      : draft.backup,
                  })
                }
                disabled={locked}
              />
            </>
          )}
        </Section>
        <Section
          title="MongoDB → 本地回退"
          description="主数据库为 MongoDB 时，连接不可用期间把写入暂存到本地 SQLite（database.mongodb.fallback），恢复后重放。"
        >
          <SwitchRow
            label="启用本地回退"
            configKey="database.mongodb.fallback.enable"
            description="关闭后保留已有回退设置但不再使用；未配置过回退时，关闭会移除整个 fallback 配置。"
            checked={draft.fallback?.enable ?? false}
            onChange={(v) =>
              patch({
                fallback: withFallbackEnabled(
                  draft.fallback,
                  v,
                  baseline?.fallback != null,
                ),
              })
            }
            disabled={locked}
          />
          {draft.fallback && (
            <>
              <div className="config-grid">
                <TextField
                  label="回退数据库路径"
                  configKey="database.mongodb.fallback.path"
                  value={draft.fallback.path}
                  onChange={(v) =>
                    patch({
                      fallback: draft.fallback
                        ? { ...draft.fallback, path: v }
                        : draft.fallback,
                    })
                  }
                  error={errors.fallbackPath}
                  disabled={locked}
                  wide
                  help="相对于 db 目录，例如 fallback.sqlite；不能用 .. 跳出 db 目录。"
                />
                <TextField
                  label="回退表名"
                  configKey="database.mongodb.fallback.table"
                  value={draft.fallback.table}
                  onChange={(v) =>
                    patch({
                      fallback: draft.fallback
                        ? { ...draft.fallback, table: v }
                        : draft.fallback,
                    })
                  }
                  error={errors.fallbackTable}
                  disabled={locked}
                  help="规则与 SQLite 表名相同。"
                />
                <SelectField
                  label="回退同步模式"
                  configKey="database.mongodb.fallback.sync_mode"
                  value={draft.fallback.syncMode}
                  options={SYNC_MODE_OPTIONS}
                  onChange={(v) =>
                    patch({
                      fallback: draft.fallback
                        ? {
                            ...draft.fallback,
                            syncMode: normalizeSyncMode(v),
                          }
                        : draft.fallback,
                    })
                  }
                  disabled={locked}
                  help="immediate 与 tick 目前行为一致：重新连接后都会补传。"
                />
              </div>
            </>
          )}
        </Section>
      </Panel>
      <Panel title="MongoDB 连接" eyebrow="MONGODB">
        <Intro>
          仅在主数据库选择 mongodb，或启用了 SQLite → MongoDB
          备份时使用；桌面端未启用这些功能时不会连接这里的 MongoDB。
        </Intro>
        <div className="config-grid">
          <SelectField
            label="连接协议"
            configKey="database.mongodb.protocol"
            value={draft.mongoProtocol}
            options={PROTOCOL_OPTIONS}
            onChange={(v) => patch({ mongoProtocol: v })}
            error={errors.mongoProtocol}
            disabled={locked}
            help="mongodb 用于普通连接串；mongodb+srv 通过 DNS 发现副本集主机。"
          />
          <TextField
            label="认证数据库 authSource"
            configKey="database.mongodb.authSource"
            value={draft.mongoAuthSource}
            onChange={(v) => patch({ mongoAuthSource: v })}
            error={errors.mongoAuthSource}
            disabled={locked}
            help="默认 admin；留空则不附加 authSource；写入连接串时会进行 URL 编码。"
          />
          <TextField
            label="数据库名"
            configKey="database.mongodb.database"
            value={draft.mongoDatabase}
            onChange={(v) => patch({ mongoDatabase: v })}
            error={errors.mongoDatabase}
            disabled={locked}
            help={
              '例如 input_core。不能包含空白字符、URI 保留字符或 MongoDB 名非法字符（/ \\ . " $ * < > : | ? & #）。'
            }
          />
          <TextField
            label="集合名"
            configKey="database.mongodb.collection"
            value={draft.mongoCollection}
            onChange={(v) => patch({ mongoCollection: v })}
            error={errors.mongoCollection}
            disabled={locked}
            help="日统计默认写入 daily_stats 集合。"
          />
          <TextField
            label="用户名（可选）"
            configKey="database.mongodb.username"
            value={draft.mongoUsername}
            onChange={(v) => patch({ mongoUsername: v })}
            disabled={locked}
            help="与密码同时填写才会写入连接串。"
          />
          <TextField
            label="MongoDB 密码（可选）"
            configKey="database.mongodb.password"
            value={draft.mongoPassword}
            onChange={(v) => patch({ mongoPassword: v })}
            disabled={locked}
            secret
            help="保存在本机 config.json 中，保存时会按 URI 规则转义。"
          />
          <TextField
            label="副本集 replicaSet（可选）"
            configKey="database.mongodb.replicaSet"
            value={draft.mongoReplicaSet}
            onChange={(v) => patch({ mongoReplicaSet: v })}
            error={errors.mongoReplicaSet}
            disabled={locked}
            help="不填则不附加 replicaSet 参数；写入连接串时会进行 URL 编码。"
          />
          <TextField
            label="应用名 appName（可选）"
            configKey="database.mongodb.appName"
            value={draft.mongoAppName}
            onChange={(v) => patch({ mongoAppName: v })}
            error={errors.mongoAppName}
            disabled={locked}
            help="写入连接串的 appName（会进行 URL 编码），便于在 MongoDB 端识别来源。"
          />
          <TextField
            label="主机列表（可选）"
            configKey="database.mongodb.hosts"
            value={draft.mongoHosts}
            onChange={(v) => patch({ mongoHosts: v })}
            error={errors.mongoHosts}
            disabled={locked}
            multiline
            rows={2}
            wide
            placeholder="cluster0.example.net:27017"
            help="每行一个 host:port，也可用逗号分隔；留空表示使用驱动默认主机。主机项不能包含空白字符。"
          />
          <TextField
            label="连接超时（毫秒）"
            configKey="database.mongodb.connectTimeoutMs"
            value={draft.mongoConnectTimeoutMs}
            onChange={(v) => patch({ mongoConnectTimeoutMs: v })}
            error={errors.mongoConnectTimeoutMs}
            disabled={locked}
            inputMode="numeric"
            help="附加到连接串的 connectTimeoutMS，默认 3000。"
          />
          <TextField
            label="服务器选择超时（毫秒）"
            configKey="database.mongodb.serverSelectionTimeoutMs"
            value={draft.mongoServerSelectionTimeoutMs}
            onChange={(v) => patch({ mongoServerSelectionTimeoutMs: v })}
            error={errors.mongoServerSelectionTimeoutMs}
            disabled={locked}
            inputMode="numeric"
            help="附加到连接串的 serverSelectionTimeoutMS，默认 5000。"
          />
        </div>
        <SwitchRow
          label="启用 SSL/TLS"
          configKey="database.mongodb.ssl"
          description="向连接串附加 ssl=true。"
          checked={draft.mongoSsl}
          onChange={(v) => patch({ mongoSsl: v })}
          disabled={locked}
        />
      </Panel>
      <Panel title="端到端加密同步" eyebrow="E2E SYNC">
        <Intro>
          设置同步口令后，写入 MongoDB
          备份的按键与应用数据会用口令派生的密钥（AES-256-GCM）加密，其他设备需要相同口令才能读取；留空表示明文存储。
        </Intro>
        <div className="config-grid">
          <TextField
            label="同步口令 passphrase（可选）"
            configKey="database.mongodb.sync.passphrase"
            value={draft.syncPassphrase}
            onChange={(v) => patch({ syncPassphrase: v })}
            error={errors.syncPassphrase}
            disabled={locked}
            secret
            wide
            help="不能只包含空白字符；留空表示不加密。口令会明文保存在本机 config.json 中，不会写入日志。"
          />
          <TextField
            label="设备标识 device_id（可选）"
            configKey="database.mongodb.sync.device_id"
            value={draft.syncDeviceId}
            onChange={(v) => patch({ syncDeviceId: v })}
            disabled={locked}
            wide
            help="多台设备共用同一个集合时用来区分来源；留空会在首次启用加密时自动生成并保存到数据目录的 .device_id。"
          />
        </div>
      </Panel>
      <Panel title="日志" eyebrow="LOGGING">
        <div className="config-grid">
          <SelectField
            label="日志级别"
            configKey="log.level"
            value={draft.logLevel}
            options={LOG_LEVEL_OPTIONS}
            onChange={(v) => patch({ logLevel: v })}
            error={errors.logLevel}
            disabled={locked}
            help="off、error、warn、info、debug 或 trace；trace 会记录全部模块。"
          />
          <SelectField
            label="轮转周期"
            configKey="log.rotation"
            value={draft.logRotation}
            options={LOG_ROTATION_OPTIONS}
            onChange={(v) => patch({ logRotation: v })}
            error={errors.logRotation}
            disabled={locked}
            help="minutely、hourly、daily 或 never；默认按天轮转。"
          />
          <TextField
            label="日志文件路径"
            configKey="log.file"
            value={draft.logFile}
            onChange={(v) => patch({ logFile: v })}
            error={errors.logFile}
            disabled={locked}
            wide
            help="相对于 logs 目录，例如 monitor.log（开头的 logs/ 会被去掉）；也可以填绝对路径，但不能用 .. 跳出 logs 目录。"
          />
          <TextField
            label="日志保留天数"
            configKey="log.retention_days"
            value={draft.logRetentionDays}
            onChange={(v) => patch({ logRetentionDays: v })}
            error={errors.logRetentionDays}
            disabled={locked}
            inputMode="numeric"
            help="1–36500 天；保存前会拒绝超出范围的数值。"
          />
          <TextField
            label="单个日志文件上限（MiB）"
            configKey="log.max_file_bytes"
            value={draft.logMaxFileMiB}
            onChange={(v) => patch({ logMaxFileMiB: v })}
            error={errors.logMaxFileMiB}
            disabled={locked}
            inputMode="decimal"
            help={logSizeHint(draft.logMaxFileMiB)}
          />
          <TextField
            label="日志总量上限（MiB）"
            configKey="log.max_total_bytes"
            value={draft.logMaxTotalMiB}
            onChange={(v) => patch({ logMaxTotalMiB: v })}
            error={errors.logMaxTotalMiB}
            disabled={locked}
            inputMode="decimal"
            help={logSizeHint(draft.logMaxTotalMiB)}
          />
        </div>
        <SwitchRow
          label="同时输出日志到控制台"
          configKey="log.console"
          description="以兼容服务模式（命令行）运行时，把日志同时打印到终端。"
          checked={draft.logConsole}
          onChange={(v) => patch({ logConsole: v })}
          disabled={locked}
        />
      </Panel>
      <Panel title="兼容 API 服务" eyebrow="LOCAL API">
        <Intro>
          桌面端不会启动内置 HTTP API；host、port 与 api_token
          只在以兼容服务模式（命令行 flowdesk）运行时生效。
        </Intro>
        <div className="config-grid">
          <TextField
            label="监听地址 host"
            configKey="host"
            value={draft.host}
            onChange={(v) => patch({ host: v })}
            error={errors.host}
            disabled={locked}
            help="默认 127.0.0.1（仅本机）。绑定非回环地址时请同时设置 API 令牌。"
          />
          <TextField
            label="端口 port"
            configKey="port"
            value={draft.port}
            onChange={(v) => patch({ port: v })}
            error={errors.port}
            disabled={locked}
            inputMode="numeric"
            help="1–65535。"
          />
          <TextField
            label="API 令牌 api_token（可选）"
            configKey="api_token"
            value={draft.apiToken}
            onChange={(v) => patch({ apiToken: v })}
            error={errors.apiToken}
            disabled={locked}
            secret
            wide
            help="设置后，导入、导出、键位计数、历史与实时事件等敏感接口需要携带该令牌；留空表示只接受本机 / 同源请求，不能只包含空白字符。"
          />
        </div>
      </Panel>
      <div className="config-save-bar">
        <div className="config-save-info">
          <b>config.json</b>
          <span className="config-save-note">
            保存只写入 config.json，所有配置项都需要重启 FlowDesk 后生效。
          </span>
          {path && <span className="config-save-path">{path}</span>}
          <span className="config-save-status" role="status" aria-live="polite">
            {statusText}
          </span>
          {saveError && (
            <span className="config-field-error" role="alert">
              保存失败：{saveError}
            </span>
          )}
        </div>
        <div className="config-save-actions">
          <button
            type="button"
            className="secondary-button"
            disabled={!dirty || saving || browserPreview}
            onClick={discard}
          >
            放弃修改
          </button>
          <button
            type="button"
            className="primary-button"
            disabled={!canSave}
            onClick={save}
          >
            {saving ? "正在保存…" : "保存配置"}
          </button>
        </div>
      </div>
    </>
  );
}
