import { Archive, Download, RefreshCw, Upload } from "lucide-react";
import {
  archiveReasonLabel,
  formatArchiveDateRange,
  formatRestorePointTime,
} from "./archive";
import { formatBytes } from "./network";
import type { RestorePointInfo } from "./types";

export type ArchiveSettingsProps = {
  desktop?: boolean;
  busy?: boolean;
  restorePoints?: RestorePointInfo[];
  restorePointsLoading?: boolean;
  restorePointsError?: string;
  onExportArchive?: () => void;
  onChooseArchive?: () => void;
  onRestorePoint?: (point: RestorePointInfo) => void;
  onRefreshRestorePoints?: () => void;
};

export default function ArchiveSettings({
  desktop = false,
  busy = false,
  restorePoints = [],
  restorePointsLoading = false,
  restorePointsError = "",
  onExportArchive,
  onChooseArchive,
  onRestorePoint,
  onRefreshRestorePoints,
}: ArchiveSettingsProps) {
  const disabled = !desktop || busy;
  return (
    <div className="archive-settings">
      <h3 className="backup-card-title">
        <Archive size={16} aria-hidden="true" />
        完整归档与恢复点
      </h3>
      <p className="backup-card-copy">
        把键鼠统计、分钟活动明细、前台时长、待办、会议、提醒、托盘与悬浮窗设置、隐私排除、网络接口选择和基础偏好打包为一个
        .flowdesk-archive.zip。不会导出 API Token、MongoDB
        地址与密码、同步端到端密码、设备 ID 或同步日志。
      </p>
      <p className="archive-sensitive-warning" role="note">
        归档包含待办标题与会议内容等敏感信息，请妥善保管；WebView
        本地偏好（已保存筛选、我的今天、外观）不会随归档迁移。
      </p>
      <div className="backup-card-actions">
        <button
          className="secondary-button"
          disabled={disabled}
          onClick={() => onExportArchive?.()}
        >
          <Download size={15} />
          导出完整归档
        </button>
        <button
          className="secondary-button"
          disabled={disabled}
          onClick={() => onChooseArchive?.()}
        >
          <Upload size={15} />
          导入完整归档
        </button>
        <button
          className="secondary-button"
          disabled={!desktop || restorePointsLoading}
          onClick={() => onRefreshRestorePoints?.()}
        >
          <RefreshCw size={15} />
          刷新恢复点
        </button>
      </div>
      <div
        className="archive-restore-points"
        role="region"
        aria-label="本地恢复点"
      >
        <div className="archive-restore-head">
          <b>本地恢复点</b>
          <span>覆盖与恢复前自动保存，最多保留最近 3 份</span>
        </div>
        {!desktop ? (
          <p className="archive-empty">恢复点仅在桌面端可用。</p>
        ) : restorePointsError ? (
          <p className="archive-error" role="alert">
            {restorePointsError}
          </p>
        ) : restorePointsLoading ? (
          <p className="archive-empty">正在读取恢复点…</p>
        ) : restorePoints.length === 0 ? (
          <p className="archive-empty">
            暂无恢复点。覆盖导入或恢复归档前会自动保存一份。
          </p>
        ) : (
          <ul className="archive-point-list">
            {restorePoints.map((point) => (
              <li key={point.id}>
                <div className="archive-point-main">
                  <span className="archive-point-reason">
                    {archiveReasonLabel(point.reason)}
                    {point.kind === "legacy-todo-snapshot" && (
                      <span className="archive-point-tag">旧版待办快照</span>
                    )}
                  </span>
                  <small>
                    {formatRestorePointTime(point)} ·{" "}
                    {formatArchiveDateRange(point.dateRange)} ·{" "}
                    {formatBytes(point.sizeBytes)}
                  </small>
                </div>
                <button
                  className="secondary-button"
                  disabled={disabled}
                  aria-label={`恢复恢复点：${archiveReasonLabel(point.reason)}`}
                  onClick={() => onRestorePoint?.(point)}
                >
                  恢复
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>
      {!desktop && (
        <p className="archive-browser-note">
          完整归档与恢复点仅在桌面端可用；浏览器预览不会读取或写入本地数据。
        </p>
      )}
    </div>
  );
}
