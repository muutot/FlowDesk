import { ArrowUpRight, Download } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import Dialog from "./Dialog";
import { DateField } from "./DateField";
import { Note } from "./components";
import { isValidDateKey } from "./lib";
import * as service from "./service";
import { TrafficMonitorImportDialog } from "./TrafficMonitorImportDialog";
import type { Report, TrafficMonitorImportSummary } from "./types";

export type AppModal =
  | "date"
  | "export"
  | "todos-export"
  | "todos-import"
  | "todos-restore"
  | "traffic-import"
  | "import"
  | "quit";

export default function AppDialogs({
  modal,
  onClose,
  today,
  custom,
  range,
  onApplyCustomRange,
  onToast,
  busy,
  setBusy,
  act,
  demo,
  report,
  todoExportRange,
  setTodoExportRange,
  todoImportDraft,
  setTodoImportDraft,
  trafficImportDraft,
  setTrafficImportDraft,
  onTrafficImported,
  importText,
}: {
  modal: AppModal | null;
  onClose: () => void;
  today: string;
  custom: { start: string; end: string };
  range: { start: string; end: string };
  onApplyCustomRange: (start: string, end: string) => void;
  onToast: (message: string) => void;
  busy: boolean;
  setBusy: (busy: boolean) => void;
  act: (fn: () => Promise<unknown>, success?: string) => Promise<void>;
  demo: boolean;
  report: Report | null;
  todoExportRange: { start: string; end: string };
  setTodoExportRange: (r: { start: string; end: string }) => void;
  todoImportDraft: {
    text: string;
    preview: service.TodoImportPreview;
  } | null;
  setTodoImportDraft: (
    d: { text: string; preview: service.TodoImportPreview } | null,
  ) => void;
  trafficImportDraft: {
    text: string;
    preview: TrafficMonitorImportSummary;
  } | null;
  setTrafficImportDraft: (
    d: { text: string; preview: TrafficMonitorImportSummary } | null,
  ) => void;
  onTrafficImported: (summary: TrafficMonitorImportSummary) => void;
  importText: string;
}) {
  return (
    <>
      {modal === "date" && (
        <Dialog title="选择统计时段" onClose={onClose}>
          <p>最多查询 366 天，与前一等长时段自动比较。</p>
          <form
            onSubmit={(e) => {
              e.preventDefault();
              const data = new FormData(e.currentTarget);
              const start = String(data.get("start")),
                end = String(data.get("end"));
              if (
                !isValidDateKey(start) ||
                !isValidDateKey(end) ||
                start > end ||
                end > today ||
                (new Date(end).getTime() - new Date(start).getTime()) /
                  86400000 >
                  365
              ) {
                onToast("请选择有效日期范围，且不要超过 366 天。");
                return;
              }
              onApplyCustomRange(start, end);
              onClose();
            }}
          >
            <div className="date-fields">
              <label>
                开始日期
                <DateField
                  ariaLabel="开始日期"
                  name="start"
                  value={custom.start}
                  max={today}
                />
              </label>
              <label>
                结束日期
                <DateField
                  ariaLabel="结束日期"
                  name="end"
                  value={custom.end}
                  max={today}
                />
              </label>
            </div>
            <button type="submit" className="primary-button">
              应用时段
            </button>
          </form>
        </Dialog>
      )}
      {modal === "todos-export" && (
        <Dialog title="导出待办清单" onClose={onClose}>
          <p>
            每行一项，仅保留完成时间；子项与进展按层级缩进。选择时间范围后只导出有活动的项目。
          </p>
          <form
            onSubmit={(e) => {
              e.preventDefault();
              const data = new FormData(e.currentTarget);
              const start = String(data.get("start"));
              const end = String(data.get("end"));
              if (
                !isValidDateKey(start) ||
                !isValidDateKey(end) ||
                start > end
              ) {
                onToast("请选择有效的日期范围。");
                return;
              }
              setTodoExportRange({ start, end });
              setBusy(true);
              void service
                .exportTodosMarkdown({ start, end })
                .then((ok) => {
                  if (ok) {
                    onToast("待办清单已导出为 Markdown");
                    onClose();
                  }
                })
                .catch((e) => onToast("导出失败：" + String(e)))
                .finally(() => setBusy(false));
            }}
          >
            <div className="date-fields">
              <label>
                开始日期
                <DateField
                  ariaLabel="待办导出开始日期"
                  name="start"
                  value={todoExportRange.start}
                  max={today}
                />
              </label>
              <label>
                结束日期
                <DateField
                  ariaLabel="待办导出结束日期"
                  name="end"
                  value={todoExportRange.end}
                  max={today}
                />
              </label>
            </div>
            <div className="button-row">
              <button type="submit" className="primary-button" disabled={busy}>
                <Download size={15} />
                导出 Markdown
              </button>
              <button
                type="button"
                className="secondary-button"
                disabled={busy}
                onClick={async () => {
                  setBusy(true);
                  try {
                    const ok = await service.exportTodosMarkdown(null);
                    if (ok) {
                      onToast("待办清单已导出为 Markdown");
                      onClose();
                    }
                  } catch (e) {
                    onToast("导出失败：" + String(e));
                  } finally {
                    setBusy(false);
                  }
                }}
              >
                导出全部
              </button>
            </div>
          </form>
        </Dialog>
      )}
      {modal === "todos-import" && todoImportDraft && (
        <Dialog title="确认导入待办" onClose={onClose}>
          <p>
            文件版本 {todoImportDraft.preview.version} · 顶层{" "}
            {todoImportDraft.preview.top_level} / 子项{" "}
            {todoImportDraft.preview.children} / 共{" "}
            {todoImportDraft.preview.total} 条
          </p>
          <Note>
            导入会用文件内容整体替换当前清单。导入前会自动保存一份本地快照；如果结果不对，可以用“恢复清单快照”撤销。浏览器演示只预览数量，不会写入本地数据。
          </Note>
          <div className="button-row">
            <button className="secondary-button" onClick={() => onClose()}>
              取消
            </button>
            <button
              className="primary-button"
              disabled={busy}
              onClick={() =>
                void act(async () => {
                  await service.commitTodosImport(todoImportDraft.text);
                  setTodoImportDraft(null);
                  onClose();
                  return true;
                }, "待办已导入")
              }
            >
              确认导入
            </button>
          </div>
        </Dialog>
      )}
      {modal === "todos-restore" && (
        <Dialog title="恢复待办清单快照？" onClose={onClose}>
          <Note>
            这会用上一次导入或“清空已完成”前的待办清单覆盖当前清单。快照只有一份，之后的操作会覆盖它；如果那之后又添加了待办，先导出一份当前清单再继续。
          </Note>
          <div className="button-row">
            <button className="secondary-button" onClick={() => onClose()}>
              取消
            </button>
            <button
              className="primary-button"
              disabled={busy}
              onClick={() =>
                void act(async () => {
                  await service.restoreTodosSnapshot();
                  onClose();
                }, "已恢复待办清单快照")
              }
            >
              确认恢复
            </button>
          </div>
        </Dialog>
      )}
      {modal === "traffic-import" && trafficImportDraft && (
        <TrafficMonitorImportDialog
          draft={trafficImportDraft}
          onCancel={() => {
            setTrafficImportDraft(null);
            onClose();
          }}
          onImported={onTrafficImported}
        />
      )}
      {modal === "export" && (
        <Dialog title="导出你的数据" onClose={onClose}>
          <p>选择适合你的格式。导出文件可能包含应用活动统计，请妥善保存。</p>
          <button
            className="export-option"
            disabled={busy}
            onClick={() =>
              void act(async () => {
                const ok = await service.exportFile(report!, demo, "json");
                if (ok) onClose();
                return ok;
              }, "JSON 备份已导出")
            }
          >
            <span className="file-icon">JSON</span>
            <div>
              <b>{demo ? "演示数据快照" : "键鼠统计备份"}</b>
              <small>
                {demo
                  ? "仅示例数据，不可导入真实数据库"
                  : "历史日统计 + 分钟活动明细 + 前台时长 + 网络流量 + 未保存数据，可恢复"}
              </small>
            </div>
            <ArrowUpRight size={18} />
          </button>
          <button
            className="export-option"
            disabled={busy}
            onClick={() =>
              void act(async () => {
                const ok = await service.exportFile(report!, demo, "csv");
                if (ok) onClose();
                return ok;
              }, "CSV 统计报表已导出")
            }
          >
            <span className="file-icon">CSV</span>
            <div>
              <b>当前时段统计报表</b>
              <small>
                {range.start} — {range.end} · 日总量与键位计数
              </small>
            </div>
            <ArrowUpRight size={18} />
          </button>
        </Dialog>
      )}
      {modal === "import" && (
        <Dialog title="确认恢复备份" onClose={onClose}>
          <Note>
            导入将替换文件中所含日期的日统计、每日网络流量、分钟活动明细与前台应用时长。文件以外的记录不会删除。请先导出一份当前的键鼠统计备份。
          </Note>
          <p>
            重复恢复同一备份不会叠加计数。旧格式备份没有分钟活动记录，不会凭空补齐活跃时长。
          </p>
          <div className="button-row">
            <button className="secondary-button" onClick={() => onClose()}>
              取消
            </button>
            <button
              className="primary-button"
              disabled={busy}
              onClick={() =>
                void act(async () => {
                  await invoke("import_data", { text: importText });
                  onClose();
                }, "备份已恢复")
              }
            >
              确认恢复
            </button>
          </div>
        </Dialog>
      )}
      {modal === "quit" && (
        <Dialog title="保存并退出 FlowDesk？" onClose={onClose}>
          <p>
            退出将停止键鼠采集，并将尚未保存的数据写入数据库。只关闭窗口则会收起到托盘，继续在后台统计。
          </p>
          <div className="button-row">
            <button className="secondary-button" onClick={() => onClose()}>
              留在工作台
            </button>
            <button
              className="primary-button"
              onClick={() => void invoke("quit_app")}
            >
              保存并退出
            </button>
          </div>
        </Dialog>
      )}
    </>
  );
}
