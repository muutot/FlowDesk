import {
  archiveModuleLabel,
  archiveModuleStatusLabel,
  archiveReasonLabel,
  archiveRestoreSummary,
  formatArchiveDateRange,
  formatRestorePointTime,
} from "./archive";
import Dialog from "./Dialog";
import { Note } from "./components";
import { formatBytes } from "./network";
import type { AppModal } from "./AppDialogs";
import type {
  ArchivePreview,
  ArchiveRestoreModuleResult,
  ArchiveRestoreResult,
  RestorePointInfo,
} from "./types";

function ArchiveModuleMeta({
  module,
}: {
  module: ArchivePreview["modules"][number];
}) {
  const parts: string[] = [];
  if (module.schemaVersion !== null) {
    parts.push(
      module.supportedSchemaVersion !== null
        ? `结构 v${module.schemaVersion}（本程序支持 v${module.supportedSchemaVersion}）`
        : `结构 v${module.schemaVersion}`,
    );
  }
  if (module.count !== null) parts.push(`数量 ${module.count}`);
  if (module.dateRange) {
    parts.push(`范围 ${formatArchiveDateRange(module.dateRange)}`);
  }
  if (module.detail) parts.push(module.detail);
  return <small>{parts.length > 0 ? parts.join(" · ") : "—"}</small>;
}

function ModuleResultRow({ module }: { module: ArchiveRestoreModuleResult }) {
  const failed = module.status === "failed";
  return (
    <li className={failed ? "archive-result-failed" : "archive-result-ok"}>
      <div>
        <b>{archiveModuleLabel(module.name)}</b>
        <code>{module.name}</code>
        <span>{failed ? "失败" : "已恢复"}</span>
      </div>
      {module.detail && <small>{module.detail}</small>}
      {module.error && (
        <small className="archive-error" role="alert">
          {module.error}
        </small>
      )}
    </li>
  );
}

export function ArchivePreviewDialog({
  draft,
  busy,
  error,
  onCancel,
  onConfirm,
}: {
  draft: { path: string; preview: ArchivePreview };
  busy: boolean;
  error: string;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  const { preview } = draft;
  return (
    <Dialog
      title="确认恢复完整归档"
      onClose={onCancel}
      className="archive-dialog"
    >
      <p>
        请核对归档版本、数据范围与模块清单。确认后会进入维护模式：暂停采集、保存待写数据、自动创建恢复点，再逐模块校验并原子写入。
      </p>
      <dl className="archive-meta">
        <div>
          <dt>归档文件</dt>
          <dd>
            <code>{draft.path}</code>
          </dd>
        </div>
        <div>
          <dt>归档格式</dt>
          <dd>
            {preview.format} v{preview.formatVersion}
          </dd>
        </div>
        <div>
          <dt>应用版本</dt>
          <dd>{preview.appVersion || "未知"}</dd>
        </div>
        <div>
          <dt>生成时间</dt>
          <dd>{preview.generatedAt || "未知"}</dd>
        </div>
        <div>
          <dt>数据日期范围</dt>
          <dd>{formatArchiveDateRange(preview.dataDateRange)}</dd>
        </div>
        <div>
          <dt>归档大小</dt>
          <dd>{formatBytes(preview.archiveBytes)}</dd>
        </div>
        <div>
          <dt>密钥与设备标识</dt>
          <dd>
            {preview.secretsIncluded
              ? "声明包含密钥，已拒绝读取"
              : "不包含 Token、密码、设备 ID 与同步日志"}
          </dd>
        </div>
      </dl>
      {preview.warnings.length > 0 && (
        <div className="archive-warning-list" role="note">
          <b>恢复前须知</b>
          <ul>
            {preview.warnings.map((warning, index) => (
              <li key={index}>{warning}</li>
            ))}
          </ul>
        </div>
      )}
      {!preview.compatible && (
        <p className="archive-blocked" role="alert">
          无法恢复：
          {preview.blockedReason ?? "归档版本与本程序不兼容"}
        </p>
      )}
      <div className="archive-module-list">
        <h3>模块清单</h3>
        <ul aria-label="归档模块">
          {preview.modules.map((module) => (
            <li key={module.name} className={`archive-module-${module.status}`}>
              <div className="archive-module-line">
                <span>
                  <b>{archiveModuleLabel(module.name)}</b>
                  <code>{module.name}</code>
                </span>
                <span className="archive-module-status">
                  {archiveModuleStatusLabel(module.status)}
                </span>
              </div>
              <ArchiveModuleMeta module={module} />
            </li>
          ))}
        </ul>
        {preview.unknownModules.length > 0 && (
          <p className="archive-extra-modules">
            未知模块（将跳过）：
            {preview.unknownModules.map(archiveModuleLabel).join("、")}
          </p>
        )}
        {preview.missingModules.length > 0 && (
          <p className="archive-extra-modules">
            归档未包含的模块（保持现状）：
            {preview.missingModules.map(archiveModuleLabel).join("、")}
          </p>
        )}
      </div>
      <Note>
        恢复不会与已打开的 SQLite/JSON
        文件并发写入；各模块分别原子写入，跨数据库并非单一事务。若个别模块失败，报告会列出失败项并保留恢复点，之后可从本地恢复点撤销。
      </Note>
      {error && (
        <p className="archive-error" role="alert">
          {error}
        </p>
      )}
      <div className="button-row">
        <button className="secondary-button" disabled={busy} onClick={onCancel}>
          取消
        </button>
        <button
          className="primary-button"
          disabled={busy || !preview.compatible}
          onClick={onConfirm}
        >
          {busy ? "正在恢复…" : "确认恢复"}
        </button>
      </div>
    </Dialog>
  );
}

export function ArchiveRestoreReportDialog({
  result,
  onClose,
}: {
  result: ArchiveRestoreResult;
  onClose: () => void;
}) {
  return (
    <Dialog title="归档恢复结果" onClose={onClose} className="archive-dialog">
      <p role="status">{archiveRestoreSummary(result)}</p>
      {result.restorePoint ? (
        <div className="archive-point-summary" role="note">
          <b>恢复前状态已保存为恢复点</b>
          <small>
            {archiveReasonLabel(result.restorePoint.reason)} ·{" "}
            {formatRestorePointTime(result.restorePoint)} ·{" "}
            {formatBytes(result.restorePoint.sizeBytes)}
          </small>
          <small>
            可在“偏好设置 → 数据备份 → 本地恢复点”中恢复，恢复错文件也能撤销。
          </small>
        </div>
      ) : (
        <p className="archive-blocked" role="alert">
          本次没有生成恢复点，请谨慎继续使用当前数据。
        </p>
      )}
      {result.restartRequired && (
        <Note>
          基础偏好已变更，请重启 FlowDesk 使采集、存档或网络设置完全生效。
        </Note>
      )}
      {result.modules.length > 0 && (
        <ul className="archive-result-list" aria-label="模块恢复结果">
          {result.modules.map((module) => (
            <ModuleResultRow key={module.name} module={module} />
          ))}
        </ul>
      )}
      {result.failedCount > 0 && (
        <p className="archive-error" role="alert">
          有 {result.failedCount}{" "}
          个模块恢复失败；其余模块已写入，恢复前状态仍保留在恢复点中。
        </p>
      )}
      {result.skippedUnknown.length > 0 && (
        <p className="archive-extra-modules">
          已跳过未知模块：
          {result.skippedUnknown.map(archiveModuleLabel).join("、")}
        </p>
      )}
      {result.skippedMissing.length > 0 && (
        <p className="archive-extra-modules">
          归档未包含的模块（保持现状）：
          {result.skippedMissing.map(archiveModuleLabel).join("、")}
        </p>
      )}
      {result.warnings.length > 0 && (
        <div className="archive-warning-list" role="note">
          <b>注意事项</b>
          <ul>
            {result.warnings.map((warning, index) => (
              <li key={index}>{warning}</li>
            ))}
          </ul>
        </div>
      )}
      <div className="button-row">
        <button className="primary-button" onClick={onClose}>
          完成
        </button>
      </div>
    </Dialog>
  );
}

export function RestorePointConfirmDialog({
  point,
  busy,
  error,
  onCancel,
  onConfirm,
}: {
  point: RestorePointInfo;
  busy: boolean;
  error: string;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  const legacy = point.kind === "legacy-todo-snapshot";
  return (
    <Dialog
      title="恢复这个恢复点？"
      onClose={onCancel}
      className="archive-dialog"
    >
      <p>
        {legacy
          ? "这会用旧版待办快照替换当前待办清单。"
          : "这会用恢复点中的完整模块替换当前数据。"}
        恢复前会自动再保存当前状态为新的恢复点，因此恢复错版本也可撤销。
      </p>
      <dl className="archive-meta">
        <div>
          <dt>保存时间</dt>
          <dd>{formatRestorePointTime(point)}</dd>
        </div>
        <div>
          <dt>来源</dt>
          <dd>{archiveReasonLabel(point.reason)}</dd>
        </div>
        <div>
          <dt>数据日期范围</dt>
          <dd>{formatArchiveDateRange(point.dateRange)}</dd>
        </div>
        <div>
          <dt>大小</dt>
          <dd>{formatBytes(point.sizeBytes)}</dd>
        </div>
      </dl>
      {legacy && (
        <Note>
          旧版待办快照只包含待办清单，不包含统计、会议或设置；原文件仍保留在数据目录中。
        </Note>
      )}
      {error && (
        <p className="archive-error" role="alert">
          {error}
        </p>
      )}
      <div className="button-row">
        <button className="secondary-button" disabled={busy} onClick={onCancel}>
          取消
        </button>
        <button className="primary-button" disabled={busy} onClick={onConfirm}>
          {busy ? "正在恢复…" : "确认恢复"}
        </button>
      </div>
    </Dialog>
  );
}

export default function ArchiveDialogs({
  modal,
  draft,
  result,
  pendingRestorePoint,
  busy,
  previewError,
  restorePointError,
  onClose,
  onConfirmRestore,
  onConfirmRestorePoint,
}: {
  modal: AppModal | null;
  draft: { path: string; preview: ArchivePreview } | null;
  result: ArchiveRestoreResult | null;
  pendingRestorePoint: RestorePointInfo | null;
  busy: boolean;
  previewError: string;
  restorePointError: string;
  onClose: () => void;
  onConfirmRestore: () => void;
  onConfirmRestorePoint: () => void;
}) {
  return (
    <>
      {modal === "archive-preview" && draft && (
        <ArchivePreviewDialog
          draft={draft}
          busy={busy}
          error={previewError}
          onCancel={onClose}
          onConfirm={onConfirmRestore}
        />
      )}
      {modal === "archive-result" && result && (
        <ArchiveRestoreReportDialog result={result} onClose={onClose} />
      )}
      {modal === "restore-point" && pendingRestorePoint && (
        <RestorePointConfirmDialog
          point={pendingRestorePoint}
          busy={busy}
          error={restorePointError}
          onCancel={onClose}
          onConfirm={onConfirmRestorePoint}
        />
      )}
    </>
  );
}
