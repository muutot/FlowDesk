import { useState } from "react";
import { Info } from "lucide-react";
import Dialog from "./Dialog";
import { Note } from "./components";
import { formatBytes } from "./network";
import * as service from "./service";
import type { TrafficMonitorImportSummary } from "./types";

/** Preview and confirmation view for a picked TrafficMonitor history file. */
export function TrafficMonitorImportConfirm({
  preview,
  busy,
  error,
  onCancel,
  onConfirm,
}: {
  preview: TrafficMonitorImportSummary;
  busy: boolean;
  error: string;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  return (
    <Dialog
      title="导入 TrafficMonitor 历史流量"
      onClose={() => {
        if (!busy) onCancel();
      }}
    >
      <p>
        文件包含 <b>{preview.days}</b> 天记录（{preview.first_date} —{" "}
        {preview.last_date}）
      </p>
      <ul className="net-import-summary">
        <li>
          <span>下载合计</span>
          <b>{formatBytes(preview.down_bytes)}</b>
        </li>
        <li>
          <span>上传合计</span>
          <b>{formatBytes(preview.up_bytes)}</b>
        </li>
      </ul>
      <Note>
        {preview.existing_days > 0
          ? `FlowDesk 已记录其中 ${preview.existing_days} 天，导入后这些日期会改用文件中的数值。`
          : "FlowDesk 尚未记录这些日期，导入后直接写入。"}
        文件中没有的日期保持不变；晚于今天的记录会被忽略。数值按 TrafficMonitor
        的 KB（1024 字节）换算为字节。
      </Note>
      {error && (
        <div className="net-warning" role="alert">
          <Info size={15} />
          <span>{error}</span>
        </div>
      )}
      <div className="button-row">
        <button
          type="button"
          className="secondary-button"
          disabled={busy}
          onClick={onCancel}
        >
          取消
        </button>
        <button
          type="button"
          className="primary-button"
          disabled={busy}
          onClick={onConfirm}
        >
          {busy ? "正在导入…" : "确认导入"}
        </button>
      </div>
    </Dialog>
  );
}

/** Stateful wrapper used by Settings: commits the picked file and keeps
 *  failures inside the modal (the global toast renders behind the backdrop). */
export function TrafficMonitorImportDialog({
  draft,
  onCancel,
  onImported,
}: {
  draft: { text: string; preview: TrafficMonitorImportSummary };
  onCancel: () => void;
  onImported: (summary: TrafficMonitorImportSummary) => void;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  async function confirm() {
    if (busy) return;
    setBusy(true);
    setError("");
    try {
      const summary = await service.importTrafficMonitorHistory(draft.text);
      onImported(summary);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <TrafficMonitorImportConfirm
      preview={draft.preview}
      busy={busy}
      error={error}
      onCancel={onCancel}
      onConfirm={() => void confirm()}
    />
  );
}
