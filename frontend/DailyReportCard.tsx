import { useEffect, useMemo, useState } from "react";
import { Copy, Download, Eye, EyeOff, FileText } from "lucide-react";
import { Panel } from "./components";
import {
  buildDailyReportLayout,
  dailyReportMarkdown,
  dailyReportPlainText,
  reportHideItems,
  type DailyReportLayout,
  type ReportSection,
} from "./dailyReport";
import { renderReportPngBytes } from "./dailyReportPng";
import { copyText, exportReportPng } from "./service";
import type { DailyReportData } from "./types";

function ReportSectionView({ section }: { section: ReportSection }) {
  return (
    <section className={`report-section report-section-${section.kind}`}>
      <h4>{section.title}</h4>
      {section.kind === "metrics" ? (
        <dl className="report-metrics">
          {section.metrics.map((metric) => (
            <div key={metric.label} className="report-metric">
              <dt>{metric.label}</dt>
              <dd>{metric.value}</dd>
            </div>
          ))}
        </dl>
      ) : section.kind === "list" ? (
        section.items.length > 0 ? (
          <ul className="report-list">
            {section.items.map((item, index) => (
              <li key={`${item}-${index}`}>{item}</li>
            ))}
          </ul>
        ) : (
          <p className="report-empty-line">{section.emptyText ?? "无记录。"}</p>
        )
      ) : (
        <div className="report-table-wrap">
          <table className="report-table">
            <thead>
              <tr>
                <th scope="col">指标</th>
                <th scope="col">当日</th>
                <th scope="col">近 7 日均值</th>
                <th scope="col">上周同日</th>
              </tr>
            </thead>
            <tbody>
              {section.rows.map((row) => (
                <tr key={row.key}>
                  <th scope="row">{row.label}</th>
                  <td>{row.current}</td>
                  <td
                    className={
                      row.sevenDayInsufficient ? "report-insufficient" : ""
                    }
                  >
                    {row.sevenDay}
                  </td>
                  <td
                    className={
                      row.lastWeekInsufficient ? "report-insufficient" : ""
                    }
                  >
                    {row.lastWeek}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {section.note && <p className="report-note">{section.note}</p>}
    </section>
  );
}

/** Static preview of a deterministic report layout (also used in tests). */
export function DailyReportPreview({ layout }: { layout: DailyReportLayout }) {
  if (layout.empty) {
    return (
      <div className="report-preview report-preview-empty" role="note">
        <p className="report-empty-title">数据不足</p>
        <p className="report-empty-copy">{layout.emptyText}</p>
      </div>
    );
  }
  return (
    <article
      className="report-preview"
      aria-label={`本地日报预览：${layout.date}`}
    >
      <header className="report-preview-head">
        <span className="eyebrow">LOCAL DAILY REPORT</span>
        <h3>{layout.title}</h3>
        <p>{layout.subtitle}</p>
      </header>
      {layout.sections.map((section) => (
        <ReportSectionView key={section.id} section={section} />
      ))}
      <footer className="report-preview-foot">
        仅包含当前可见项；不包含窗口标题或路径。
      </footer>
    </article>
  );
}

export type DailyReportCardProps = {
  report: DailyReportData;
};

/**
 * Local daily report card: deterministic Chinese preview, per-item hiding,
 * quick app-name hiding, Markdown/text copy and 1080px PNG export.
 */
export default function DailyReportCard({ report }: DailyReportCardProps) {
  const [hidden, setHidden] = useState<Set<string>>(() => new Set());
  const [hideAppNames, setHideAppNames] = useState(false);
  const [exporting, setExporting] = useState(false);
  const [message, setMessage] = useState("");

  useEffect(() => {
    setHidden(new Set());
    setHideAppNames(false);
    setExporting(false);
    setMessage("");
  }, [report.date]);

  const hideItems = useMemo(() => reportHideItems(report), [report]);
  const layout = useMemo(
    () => buildDailyReportLayout(report, { hidden, hideAppNames }),
    [report, hidden, hideAppNames],
  );
  const hiddenCount = hidden.size;
  const hasHiding = hiddenCount > 0 || hideAppNames;

  const toggleHidden = (key: string) => {
    setHidden((previous) => {
      const next = new Set(previous);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  };

  const clearHiding = () => {
    setHidden(new Set());
    setHideAppNames(false);
    setMessage("");
  };

  const copy = async (kind: "markdown" | "text") => {
    try {
      const value =
        kind === "markdown"
          ? dailyReportMarkdown(layout)
          : dailyReportPlainText(layout);
      const ok = await copyText(value);
      setMessage(ok ? "已复制到剪贴板" : "复制失败，请检查剪贴板权限。");
    } catch (error) {
      setMessage(`复制失败：${String(error)}`);
    }
  };

  const exportPng = async () => {
    if (exporting) return;
    setExporting(true);
    setMessage("");
    try {
      const bytes = await renderReportPngBytes(layout);
      const saved = await exportReportPng(
        bytes,
        `flowdesk-daily-report-${report.date}.png`,
      );
      setMessage(saved ? "已导出 1080px PNG" : "已取消导出。");
    } catch (error) {
      setMessage(`导出 PNG 失败：${String(error)}`);
    } finally {
      setExporting(false);
    }
  };

  return (
    <Panel
      title="本地日报卡"
      eyebrow="LOCAL DAILY REPORT"
      className="report-card"
      action={
        <div className="report-actions">
          <button
            type="button"
            className="secondary-button"
            onClick={() => void copy("markdown")}
          >
            <Copy size={15} aria-hidden="true" />
            复制 Markdown
          </button>
          <button
            type="button"
            className="secondary-button"
            onClick={() => void copy("text")}
          >
            <FileText size={15} aria-hidden="true" />
            复制文本
          </button>
          <button
            type="button"
            className="primary-button"
            disabled={exporting}
            onClick={() => void exportPng()}
          >
            <Download size={15} aria-hidden="true" />
            {exporting ? "正在生成 PNG…" : "导出 1080px PNG"}
          </button>
        </div>
      }
    >
      <p className="report-intro">
        确定性本地中文模板：无
        AI、无网络请求，只读取本机数据；不合成单一“生产力”数字。
        导出与复制只包含当前可见项。
      </p>
      {!layout.empty && (
        <div className="report-controls">
          <label className="report-toggle">
            <input
              type="checkbox"
              checked={hideAppNames}
              onChange={(event) => setHideAppNames(event.target.checked)}
            />
            {hideAppNames ? (
              <EyeOff size={15} aria-hidden="true" />
            ) : (
              <Eye size={15} aria-hidden="true" />
            )}
            <span>隐藏应用名称</span>
          </label>
          {hideItems.length > 0 ? (
            <details className="report-hide-panel">
              <summary>
                逐项隐藏（{hiddenCount}/{hideItems.length}）
              </summary>
              <fieldset className="report-hide-list">
                <legend>勾选的条目不会出现在预览、复制文本与 PNG 中</legend>
                {hideItems.map((item) => (
                  <label key={item.key} className="report-hide-item">
                    <input
                      type="checkbox"
                      checked={hidden.has(item.key)}
                      onChange={() => toggleHidden(item.key)}
                    />
                    <span>
                      <small>{item.group}</small>
                      {item.label}
                    </span>
                  </label>
                ))}
              </fieldset>
            </details>
          ) : (
            <span className="report-no-hide-items">当日没有可隐藏的条目。</span>
          )}
          {hasHiding && (
            <button
              type="button"
              className="secondary-button report-clear-hide"
              onClick={clearHiding}
            >
              恢复全部显示
            </button>
          )}
        </div>
      )}
      {message && (
        <p className="report-message" role="status">
          {message}
        </p>
      )}
      <DailyReportPreview layout={layout} />
    </Panel>
  );
}
