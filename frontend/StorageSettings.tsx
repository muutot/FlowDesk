import { HardDrive } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import * as service from "./service";
import { Panel } from "./components";
import { pauseSummary } from "./pauseStatus";
import type { Status } from "./types";

export type StorageSettingsProps = {
  status: Status | null;
  demo: boolean;
  busy: boolean;
  act: (fn: () => Promise<unknown>, success?: string) => Promise<void>;
};

export default function StorageSettings({
  status,
  demo,
  busy,
  act,
}: StorageSettingsProps) {
  const pause = pauseSummary(status);
  return (
    <Panel title="采集与存储" eyebrow="LOCAL FIRST">
      <dl className="storage-info">
        <div>
          <dt>采集状态</dt>
          <dd>
            {!status
              ? "未连接"
              : status.paused
                ? pause.statusLabel
                : demo
                  ? "演示模式"
                  : "正在采集"}
          </dd>
        </div>
        <div>
          <dt>监听方式</dt>
          <dd>{status?.listener ?? "Tauri 原生采集器未连接"}</dd>
        </div>
        <div>
          <dt>进程权限</dt>
          <dd>{status?.integrity?.label ?? "—"}</dd>
        </div>
        <div>
          <dt>日统计数据库</dt>
          <dd>{status?.backend ?? "—"}</dd>
        </div>
        <div>
          <dt>活动明细</dt>
          <dd>本地 SQLite · 分钟粒度</dd>
        </div>
        <div>
          <dt>保存周期</dt>
          <dd>{status?.save_interval_secs ?? 60} 秒</dd>
        </div>
        <div>
          <dt>最近保存</dt>
          <dd>
            {status?.last_saved
              ? new Date(status.last_saved).toLocaleTimeString("zh-CN")
              : "暂无保存记录"}
          </dd>
        </div>
      </dl>
      <div className="path-box">
        {status?.data_dir ?? "桌面端数据保存在 exe 同级目录"}
      </div>
      <button
        className="secondary-button"
        disabled={!service.desktop || busy}
        onClick={() =>
          void act(() => invoke("flush_data"), "已保存到本地数据库")
        }
      >
        <HardDrive size={15} />
        立即保存
      </button>
    </Panel>
  );
}
