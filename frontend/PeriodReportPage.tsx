import { useEffect, useMemo, useRef, useState } from "react";
import {
  ChevronLeft,
  ChevronRight,
  Download,
  FileText,
  Info,
  Printer,
  RefreshCw,
} from "lucide-react";
import {
  WEEKLY_REVIEW_STEP_LABELS,
  periodBounds,
  periodComparisonCaption,
  periodDisplayName,
  periodKindLabel,
  periodMetricRows,
  periodRangeCaption,
  periodReportFilename,
  periodReportMarkdown,
  periodReportPlainText,
  shiftPeriodAnchor,
  type PeriodBounds,
  type PeriodKind,
  type PeriodReportBundle,
  type PeriodReportSnapshot,
} from "./periodReport";
import { formatTaskDuration } from "./taskSessions";
import { formatBytes } from "./network";
import { number } from "./lib";
import * as service from "./service";
import type { WeeklyReviewRecord } from "./weeklyReview";

export type PeriodReportPageProps = {
  today: string;
  demo: boolean;
};

export type PeriodReportToolbarProps = {
  kind: PeriodKind;
  bounds: PeriodBounds;
  today: string;
  loading?: boolean;
  regenerating?: boolean;
  actionsDisabled?: boolean;
  canPrevious?: boolean;
  canNext?: boolean;
  isCurrent?: boolean;
  history?: PeriodReportSnapshot[];
  selectedId?: string | null;
  onKindChange: (kind: PeriodKind) => void;
  onPrevious: () => void;
  onNext: () => void;
  onCurrent: () => void;
  onRegenerate: () => void;
  onSelectSnapshot?: (id: string) => void;
  onPrint: () => void;
  onExportMarkdown: () => void;
  onExportText: () => void;
};

export function PeriodReportToolbar({
  kind,
  bounds,
  today,
  loading = false,
  regenerating = false,
  actionsDisabled = false,
  canPrevious = true,
  canNext = false,
  isCurrent = false,
  history = [],
  selectedId = null,
  onKindChange,
  onPrevious,
  onNext,
  onCurrent,
  onRegenerate,
  onSelectSnapshot,
  onPrint,
  onExportMarkdown,
  onExportText,
}: PeriodReportToolbarProps) {
  const unit = kind === "week" ? "周" : "月";
  const disabled = actionsDisabled || loading || regenerating;
  return (
    <div className="period-report-controls">
      <div className="period-controls-row">
        <div className="period-kind-toggle" role="group" aria-label="报告周期">
          <button
            type="button"
            className={kind === "week" ? "active" : ""}
            aria-pressed={kind === "week"}
            onClick={() => onKindChange("week")}
          >
            周报
          </button>
          <button
            type="button"
            className={kind === "month" ? "active" : ""}
            aria-pressed={kind === "month"}
            onClick={() => onKindChange("month")}
          >
            月报
          </button>
        </div>
        <div
          className="period-nav"
          role="group"
          aria-label={`选择报告${unit}期`}
        >
          <button
            type="button"
            className="secondary-button icon-only"
            aria-label={`上一${unit}`}
            disabled={!canPrevious}
            onClick={onPrevious}
          >
            <ChevronLeft size={16} aria-hidden="true" />
          </button>
          <div className="period-nav-label">
            <b>{periodDisplayName(kind, bounds.key)}</b>
            <small>
              {bounds.start} ~ {bounds.end}
            </small>
          </div>
          <button
            type="button"
            className="secondary-button icon-only"
            aria-label={`下一${unit}`}
            disabled={!canNext}
            onClick={onNext}
          >
            <ChevronRight size={16} aria-hidden="true" />
          </button>
          <button
            type="button"
            className="secondary-button"
            disabled={isCurrent}
            onClick={onCurrent}
          >
            本{unit}
          </button>
        </div>
        <div className="period-actions" role="group" aria-label="报告操作">
          <button
            type="button"
            className="primary-button"
            disabled={disabled}
            onClick={onRegenerate}
          >
            <RefreshCw size={15} aria-hidden="true" />
            {regenerating ? "正在生成…" : "重新生成"}
          </button>
          <button
            type="button"
            className="secondary-button"
            disabled={actionsDisabled}
            onClick={onPrint}
          >
            <Printer size={15} aria-hidden="true" />
            打印视图
          </button>
          <button
            type="button"
            className="secondary-button"
            disabled={actionsDisabled}
            onClick={onExportMarkdown}
          >
            <FileText size={15} aria-hidden="true" />
            导出 Markdown
          </button>
          <button
            type="button"
            className="secondary-button"
            disabled={actionsDisabled}
            onClick={onExportText}
          >
            <Download size={15} aria-hidden="true" />
            导出文本
          </button>
        </div>
      </div>
      {history.length > 1 && onSelectSnapshot && (
        <label className="period-history">
          历史快照（旧快照保留）
          <select
            aria-label="选择历史快照"
            value={selectedId ?? ""}
            onChange={(event) => onSelectSnapshot(event.target.value)}
          >
            {history.map((item, index) => (
              <option key={item.id} value={item.id}>
                {`第 ${item.revision} 版 · ${item.capturedAt}${
                  index === 0 ? "（最新）" : "（历史）"
                }`}
              </option>
            ))}
          </select>
        </label>
      )}
      <p className="period-report-hint">
        打开时按需生成并冻结当时的应用名称、分类与统计口径；不启用后台任务；
        重新生成会保留旧快照。当前日期：{today}。
      </p>
    </div>
  );
}

function AppTable({ snapshot }: { snapshot: PeriodReportSnapshot }) {
  if (snapshot.apps.length === 0) {
    return <p className="report-empty-line">本期没有应用记录。</p>;
  }
  return (
    <div className="report-table-wrap">
      <table className="report-table period-apps-table">
        <thead>
          <tr>
            <th scope="col">应用</th>
            <th scope="col">分类</th>
            <th scope="col">前台时长</th>
            <th scope="col">输入活跃</th>
            <th scope="col">按键</th>
            <th scope="col">点击</th>
            <th scope="col">滚轮</th>
          </tr>
        </thead>
        <tbody>
          {snapshot.apps.map((app) => (
            <tr key={app.app}>
              <th scope="row">{app.app}</th>
              <td>
                <span className="period-category-cell">
                  <i
                    className="period-color-dot"
                    style={{ background: app.color }}
                    aria-hidden="true"
                  />
                  {app.categoryName}
                </span>
              </td>
              <td>{formatTaskDuration(app.foregroundSeconds)}</td>
              <td>{formatTaskDuration(app.activeSeconds)}</td>
              <td>{number(app.keys)}</td>
              <td>{number(app.clicks)}</td>
              <td>{number(app.scrolls)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function CategoryTable({ snapshot }: { snapshot: PeriodReportSnapshot }) {
  if (snapshot.categories.length === 0) {
    return <p className="report-empty-line">本期没有分类记录。</p>;
  }
  const total = snapshot.summary?.foregroundSeconds ?? 0;
  return (
    <div className="report-table-wrap">
      <table className="report-table period-categories-table">
        <thead>
          <tr>
            <th scope="col">分类</th>
            <th scope="col">前台时长</th>
            <th scope="col">占比</th>
          </tr>
        </thead>
        <tbody>
          {snapshot.categories.map((category) => (
            <tr key={category.id}>
              <th scope="row">
                <span className="period-category-cell">
                  <i
                    className="period-color-dot"
                    style={{ background: category.color }}
                    aria-hidden="true"
                  />
                  {category.name}
                </span>
              </th>
              <td>{formatTaskDuration(category.seconds)}</td>
              <td>
                {total > 0
                  ? `${Math.round((category.seconds / total) * 100)}%`
                  : "0%"}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function DailyTable({ snapshot }: { snapshot: PeriodReportSnapshot }) {
  return (
    <div className="report-table-wrap">
      <table className="report-table period-days-table">
        <thead>
          <tr>
            <th scope="col">日期</th>
            <th scope="col">活跃</th>
            <th scope="col">前台时长</th>
            <th scope="col">输入活跃</th>
            <th scope="col">按键</th>
            <th scope="col">点击</th>
            <th scope="col">完成待办</th>
            <th scope="col">会议</th>
            <th scope="col">平均下载</th>
          </tr>
        </thead>
        <tbody>
          {snapshot.days.map((day) => (
            <tr key={day.date}>
              <th scope="row">{day.date}</th>
              <td>
                <span
                  className={"period-day-active" + (day.hasData ? " yes" : "")}
                >
                  {day.hasData ? "是" : "否"}
                </span>
              </td>
              <td>{formatTaskDuration(day.foregroundSeconds)}</td>
              <td>{formatTaskDuration(day.inputActiveSeconds)}</td>
              <td>{number(day.keys)}</td>
              <td>{number(day.clicks)}</td>
              <td>{day.completedTodoCount}</td>
              <td>{day.meetingCount}</td>
              <td>{formatBytes(day.networkDownBytes)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function WeeklyReviewPanel({
  snapshot,
  review,
  loading,
  error,
}: {
  snapshot: PeriodReportSnapshot;
  review: WeeklyReviewRecord | null;
  loading: boolean;
  error: string;
}) {
  return (
    <aside className="period-review-panel" aria-label="周回顾决定">
      <header className="period-review-head">
        <span className="eyebrow">WEEKLY REVIEW</span>
        <h3>周回顾决定</h3>
        <p>
          周起始 {snapshot.periodStart} ·
          与周报数据并排展示；决定仅保存在独立报告存储中，不自动改写待办。
        </p>
      </header>
      {loading && (
        <p className="period-review-state" role="status">
          正在读取本周回顾决定…
        </p>
      )}
      {error && (
        <p className="period-review-state period-review-error" role="alert">
          读取周回顾决定失败：{error}
        </p>
      )}
      {!loading && !error && review && review.decisions.length === 0 && (
        <p className="period-review-empty">
          本周尚未记录回顾决定。可在待办清单的五步周回顾中记录；决定会保存在这里，不会自动改写待办。
        </p>
      )}
      {!loading && !error && review && review.decisions.length > 0 && (
        <ol className="period-review-list">
          {review.decisions.map((decision) => (
            <li key={decision.id} className="period-review-item">
              <span className="period-review-step">
                {WEEKLY_REVIEW_STEP_LABELS[decision.step] ?? decision.step}
              </span>
              <b>{decision.decision}</b>
              <span className="period-review-target">
                {decision.targetTitle ?? decision.targetId ?? "未选择对象"}
              </span>
              {decision.note && <p>{decision.note}</p>}
              <small>{decision.at}</small>
            </li>
          ))}
        </ol>
      )}
      {!loading && !error && review?.updatedAt && (
        <p className="period-review-updated">最近保存：{review.updatedAt}</p>
      )}
    </aside>
  );
}

export function PeriodReportView({
  snapshot,
  review = null,
  reviewLoading = false,
  reviewError = "",
}: {
  snapshot: PeriodReportSnapshot;
  review?: WeeklyReviewRecord | null;
  reviewLoading?: boolean;
  reviewError?: string;
}) {
  const displayName = periodDisplayName(snapshot.kind, snapshot.periodKey);
  const ready = snapshot.status === "ready" && snapshot.summary !== null;
  const rows = ready ? periodMetricRows(snapshot) : [];
  const withReview = snapshot.kind === "week";
  return (
    <div
      className={
        "period-report-layout" + (withReview ? " with-weekly-review" : "")
      }
    >
      <article
        className="period-report-paper"
        aria-label={`${periodKindLabel(snapshot.kind)}：${displayName}`}
      >
        <header className="period-report-head">
          <div>
            <span className="eyebrow">
              LOCAL PERIOD REPORT · 第 {snapshot.revision} 版
            </span>
            <h2>{displayName}</h2>
            <p>
              {snapshot.periodStart} ~ {snapshot.periodEnd} · 生成于{" "}
              {snapshot.capturedAt}
            </p>
          </div>
          <span
            className={
              "period-report-badge " +
              (ready ? "period-report-badge-ready" : "insufficient")
            }
          >
            {ready
              ? snapshot.inProgress
                ? "完整报告 · 进行中"
                : "完整报告 · 已结束"
              : "数据不足 · 短笺"}
          </span>
        </header>
        <div className="period-report-meta">
          <p>{periodRangeCaption(snapshot)}</p>
          <p>{periodComparisonCaption(snapshot)}</p>
          <p>
            活跃日 {snapshot.activeDays} / 门槛 {snapshot.thresholdActiveDays}
            {snapshot.comparison
              ? ` · 对比期 ${snapshot.comparison.rangeStart} ~ ${snapshot.comparison.rangeEnd}`
              : ""}
          </p>
        </div>
        {!ready ? (
          <div className="period-report-note" role="note">
            <b>数据不足，仅保留短笺</b>
            <p>{snapshot.note}</p>
          </div>
        ) : (
          <>
            <section className="period-report-section" aria-label="指标比较">
              <h3>指标比较</h3>
              <div className="report-table-wrap">
                <table className="report-table period-compare-table">
                  <thead>
                    <tr>
                      <th scope="col">指标</th>
                      <th scope="col">本期</th>
                      <th scope="col">对比期</th>
                      <th scope="col">变化</th>
                    </tr>
                  </thead>
                  <tbody>
                    {rows.map((row) => (
                      <tr key={row.key}>
                        <th scope="row">{row.label}</th>
                        <td>{row.currentText}</td>
                        <td>{row.previousText}</td>
                        <td
                          className={`period-delta period-delta-${row.deltaTone}`}
                        >
                          {row.deltaText}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
              <p className="report-note">
                三种时间口径与计数相互独立，不合成单一“生产力”评分。
              </p>
            </section>
            <section className="period-report-section" aria-label="应用分布">
              <h3>应用分布</h3>
              <AppTable snapshot={snapshot} />
            </section>
            <section className="period-report-section" aria-label="分类分布">
              <h3>分类分布</h3>
              <CategoryTable snapshot={snapshot} />
            </section>
            <section className="period-report-section" aria-label="每日摘要">
              <h3>每日摘要</h3>
              <DailyTable snapshot={snapshot} />
            </section>
          </>
        )}
        <details className="period-report-definitions">
          <summary>统计口径 v1（已冻结在快照中）</summary>
          <ul>
            {snapshot.definitions.map((definition) => (
              <li key={definition}>{definition}</li>
            ))}
          </ul>
        </details>
        <footer className="period-report-foot">
          快照冻结生成当时的应用名称、分类与统计口径；旧快照保留。仅本机数据，不包含窗口标题或路径。
        </footer>
      </article>
      {withReview && (
        <WeeklyReviewPanel
          snapshot={snapshot}
          review={review}
          loading={reviewLoading}
          error={reviewError}
        />
      )}
    </div>
  );
}

export default function PeriodReportPage({
  today,
  demo,
}: PeriodReportPageProps) {
  const [kind, setKind] = useState<PeriodKind>("week");
  const [anchor, setAnchor] = useState(today);
  const [bundle, setBundle] = useState<PeriodReportBundle | null>(null);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [regenerating, setRegenerating] = useState(false);
  const [error, setError] = useState("");
  const [message, setMessage] = useState("");
  const [review, setReview] = useState<WeeklyReviewRecord | null>(null);
  const [reviewLoading, setReviewLoading] = useState(false);
  const [reviewError, setReviewError] = useState("");
  const requestSeq = useRef(0);

  const bounds = useMemo(() => {
    try {
      return periodBounds(kind, anchor);
    } catch {
      return periodBounds(kind, today);
    }
  }, [kind, anchor, today]);
  const currentBounds = useMemo(() => {
    try {
      return periodBounds(kind, today);
    } catch {
      return bounds;
    }
  }, [kind, today, bounds]);
  const isCurrent = bounds.start === currentBounds.start;
  let canPrevious = bounds.start > "0001-01-01";
  let canNext = false;
  try {
    canNext =
      periodBounds(kind, shiftPeriodAnchor(kind, anchor, 1)).start <= today;
  } catch {
    canNext = false;
  }
  if (bounds.start <= "0001-01-01") canPrevious = false;

  useEffect(() => {
    const seq = ++requestSeq.current;
    setLoading(true);
    setError("");
    setMessage("");
    service
      .openPeriodReport(kind, anchor, false)
      .then((next) => {
        if (seq !== requestSeq.current) return;
        setBundle(next);
        setSelectedId(next.current.id);
      })
      .catch((err) => {
        if (seq !== requestSeq.current) return;
        setBundle(null);
        setSelectedId(null);
        setError(err instanceof Error ? err.message : String(err));
      })
      .finally(() => {
        if (seq === requestSeq.current) setLoading(false);
      });
  }, [kind, anchor, demo]);

  const snapshot = bundle
    ? (bundle.history.find((item) => item.id === selectedId) ?? bundle.current)
    : null;
  const weekStartForReview =
    snapshot?.kind === "week" ? snapshot.periodStart : "";

  useEffect(() => {
    if (!weekStartForReview) {
      setReview(null);
      setReviewError("");
      setReviewLoading(false);
      return;
    }
    let cancelled = false;
    setReviewLoading(true);
    setReviewError("");
    service
      .getWeeklyReview(weekStartForReview)
      .then((record) => {
        if (!cancelled) setReview(record);
      })
      .catch((err) => {
        if (cancelled) return;
        setReview(null);
        setReviewError(err instanceof Error ? err.message : String(err));
      })
      .finally(() => {
        if (!cancelled) setReviewLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [weekStartForReview, demo]);

  const regenerate = async () => {
    if (regenerating || loading) return;
    const seq = ++requestSeq.current;
    setRegenerating(true);
    setError("");
    setMessage("");
    try {
      const next = await service.openPeriodReport(kind, anchor, true);
      if (seq !== requestSeq.current) return;
      setBundle(next);
      setSelectedId(next.current.id);
      setMessage(
        `已生成第 ${next.current.revision} 版快照，旧快照已保留在历史快照中。`,
      );
    } catch (err) {
      if (seq !== requestSeq.current) return;
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      if (seq === requestSeq.current) setRegenerating(false);
    }
  };

  const exportReport = async (extension: "md" | "txt") => {
    if (!snapshot) return;
    setMessage("");
    try {
      const reportReview = snapshot.kind === "week" ? review : null;
      const text =
        extension === "md"
          ? periodReportMarkdown(snapshot, reportReview)
          : periodReportPlainText(snapshot, reportReview);
      const saved = await service.exportPeriodReportText(
        text,
        periodReportFilename(snapshot, extension),
        extension === "md" ? "Markdown 报告" : "纯文本报告",
        extension,
      );
      setMessage(
        saved
          ? `已导出 ${extension === "md" ? "Markdown" : "文本"}。`
          : "已取消导出。",
      );
    } catch (err) {
      setMessage(
        `导出失败：${err instanceof Error ? err.message : String(err)}`,
      );
    }
  };

  return (
    <div className="period-report-page">
      <PeriodReportToolbar
        kind={kind}
        bounds={bounds}
        today={today}
        loading={loading}
        regenerating={regenerating}
        actionsDisabled={!snapshot}
        canPrevious={canPrevious}
        canNext={canNext}
        isCurrent={isCurrent}
        history={bundle?.history ?? []}
        selectedId={selectedId ?? snapshot?.id ?? null}
        onKindChange={(nextKind) => {
          setKind(nextKind);
          setSelectedId(null);
        }}
        onPrevious={() => {
          try {
            setAnchor(shiftPeriodAnchor(kind, anchor, -1));
            setSelectedId(null);
          } catch {
            // Keep the earliest supported period.
          }
        }}
        onNext={() => {
          try {
            const next = shiftPeriodAnchor(kind, anchor, 1);
            if (periodBounds(kind, next).start <= today) {
              setAnchor(next);
              setSelectedId(null);
            }
          } catch {
            // Ignore future/unsupported periods.
          }
        }}
        onCurrent={() => {
          setAnchor(today);
          setSelectedId(null);
        }}
        onRegenerate={() => void regenerate()}
        onSelectSnapshot={(id) => {
          setSelectedId(id);
          setMessage("");
        }}
        onPrint={() => window.print()}
        onExportMarkdown={() => void exportReport("md")}
        onExportText={() => void exportReport("txt")}
      />
      {message && (
        <p className="period-report-message" role="status">
          {message}
        </p>
      )}
      {error ? (
        <div className="period-report-state" role="alert">
          <Info size={18} aria-hidden="true" />
          <p>{error}</p>
        </div>
      ) : loading && !bundle ? (
        <div className="loading-state">
          <RefreshCw size={24} className="spinning" aria-hidden="true" />
          <p>正在整理本期报告快照…</p>
        </div>
      ) : snapshot ? (
        <PeriodReportView
          snapshot={snapshot}
          review={snapshot.kind === "week" ? review : null}
          reviewLoading={snapshot.kind === "week" && reviewLoading}
          reviewError={snapshot.kind === "week" ? reviewError : ""}
        />
      ) : null}
    </div>
  );
}
