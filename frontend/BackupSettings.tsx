import {
  Download,
  HardDrive,
  ListTodo,
  Network,
  RefreshCw,
  Upload,
} from "lucide-react";
import * as service from "./service";
import { Panel } from "./components";
import ArchiveSettings, { type ArchiveSettingsProps } from "./ArchiveSettings";
import type { NetworkTrafficExportFormat, Report } from "./types";

export type BackupSettingsProps = {
  report: Report | null;
  busy: boolean;
  demo: boolean;
  onOpenExportBackup: () => void;
  onChooseImport: () => void;
  onOpenTodoExport: () => void;
  onExportTodoJson: () => void;
  onOpenTodoImport: () => void;
  onOpenTodoRestore: () => void;
  onOpenTrafficImport: () => void;
  onExportNetworkTraffic: (format: NetworkTrafficExportFormat) => void;
  archive?: ArchiveSettingsProps;
};

export default function BackupSettings({
  report,
  busy,
  demo,
  onOpenExportBackup,
  onChooseImport,
  onOpenTodoExport,
  onExportTodoJson,
  onOpenTodoImport,
  onOpenTodoRestore,
  onOpenTrafficImport,
  onExportNetworkTraffic,
  archive,
}: BackupSettingsProps) {
  return (
    <Panel
      title="数据备份"
      eyebrow="YOUR DATA, YOUR CONTROL"
      hint="分钟活动明细保存在 activity.sqlite，仅本机存储，暂不参与原有 MongoDB 同步。恢复前会再次确认覆盖范围。"
      className="backup-panel"
    >
      <div className="backup-cards">
        <div>
          <h3 className="backup-card-title">
            <HardDrive size={16} aria-hidden="true" />
            键鼠统计备份
          </h3>
          <p className="backup-card-copy">
            JSON
            备份包含日统计、应用统计、分钟活动明细、前台时长、每日网络流量与尚未保存的内存数据，数据库保存失败时仍可导出；不包含待办清单、应用分类与偏好设置。CSV
            导出当前所选时段的日总量与键位计数。
          </p>
          <div className="backup-card-actions">
            <button
              className="secondary-button"
              disabled={!report || busy || (!service.desktop && !demo)}
              onClick={onOpenExportBackup}
            >
              <Download size={15} />
              导出备份
            </button>
            <button
              className="secondary-button"
              disabled={!service.desktop || busy}
              onClick={onChooseImport}
            >
              <Upload size={15} />
              导入 JSON
            </button>
          </div>
        </div>
        <div>
          <h3 className="backup-card-title">
            <ListTodo size={16} aria-hidden="true" />
            待办清单
          </h3>
          <p className="backup-card-copy">
            Markdown 按时间范围导出为可读清单；JSON
            导出完整待办数据，导入前先预览条数，确认后整体替换。桌面端导入或“清空已完成”前会保存同一份本地快照，可用“恢复清单快照”撤销最后一次操作；覆盖前也会在下方本地恢复点中自动保存完整状态。
          </p>
          <div className="backup-card-actions">
            <button className="secondary-button" onClick={onOpenTodoExport}>
              <Download size={15} />
              导出 Markdown
            </button>
            <button className="secondary-button" onClick={onExportTodoJson}>
              <Download size={15} />
              导出 JSON
            </button>
            <button
              className="secondary-button"
              disabled={busy}
              onClick={onOpenTodoImport}
            >
              <Upload size={15} />
              导入 JSON
            </button>
            <button
              className="secondary-button"
              disabled={!service.desktop || busy}
              onClick={onOpenTodoRestore}
            >
              <RefreshCw size={15} />
              恢复清单快照
            </button>
          </div>
        </div>
        <div>
          <h3 className="backup-card-title">
            <Network size={16} aria-hidden="true" />
            网络流量
          </h3>
          <p className="backup-card-copy">
            导入 TrafficMonitor 的 history_traffic.dat
            前先预览天数、日期范围与上下行合计，确认后只替换文件中出现日期的每日流量。导出为
            TrafficMonitor 兼容的 history_traffic.dat（KB 向下取整，不含不足 1
            KB 的日期），或导出包含精确字节数的 CSV 表格。
          </p>
          <div className="backup-card-actions">
            <button
              className="secondary-button"
              disabled={!service.desktop || busy}
              onClick={onOpenTrafficImport}
            >
              <Upload size={15} />
              导入 TrafficMonitor
            </button>
            <button
              className="secondary-button"
              disabled={!service.desktop || busy}
              onClick={() => onExportNetworkTraffic("trafficmonitor")}
            >
              <Download size={15} />
              导出 TrafficMonitor
            </button>
            <button
              className="secondary-button"
              disabled={!service.desktop || busy}
              onClick={() => onExportNetworkTraffic("csv")}
            >
              <Download size={15} />
              导出 CSV
            </button>
          </div>
        </div>
        <ArchiveSettings {...archive} />
      </div>
    </Panel>
  );
}
