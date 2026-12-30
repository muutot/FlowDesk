import { Activity, ChevronRight, Info } from "lucide-react";
import type { ReactNode, Ref } from "react";
import { showTipFor } from "../tip";
import { minuteCoverage } from "../lib";
import type { Report } from "../types";

export function Panel({
  title,
  eyebrow,
  hint,
  action,
  children,
  className = "",
}: {
  title: string;
  eyebrow?: string;
  /** Optional explanation shown in the shared .fg-tip hover popup. */
  hint?: string;
  action?: ReactNode;
  children: ReactNode;
  className?: string;
}) {
  return (
    <section className={"panel " + className}>
      <div className="panel-heading">
        <div>
          {eyebrow && <span className="eyebrow">{eyebrow}</span>}
          <div className="panel-title-row" data-tip={hint || undefined}>
            <h2>{title}</h2>
            {hint && (
              <button
                type="button"
                className="panel-hint"
                aria-label={`${title}说明`}
                onClick={(event) => showTipFor(event.currentTarget)}
              >
                <Info size={13} aria-hidden="true" />
              </button>
            )}
          </div>
        </div>
        {action}
      </div>
      {children}
    </section>
  );
}
/** "低 — 高" heat legend strip; ref receives live-count patching root. */
export function HeatScale({ ref }: { ref?: Ref<HTMLSpanElement> }) {
  return (
    <span className="heat-scale" aria-label="热度从低到高" ref={ref}>
      低 <i /> 高
    </span>
  );
}

export function Empty({
  text = "这个时段还没有记录",
  detail,
}: {
  text?: string;
  detail?: string;
}) {
  return (
    <div className="empty">
      <Activity size={28} />
      <p>{text}</p>
      {detail && <small>{detail}</small>}
    </div>
  );
}
export function Note({ children }: { children: ReactNode }) {
  return (
    <div className="note">
      <Info size={15} />
      <span>{children}</span>
    </div>
  );
}
/**
 * 分钟明细自 `coverage_start` 起才有记录，而键盘/鼠标计数来自覆盖全部历史的
 * 日统计。所选时段早于该日期时，两类数字的范围不同，在页面顶部说明清楚，
 * 避免同一页上的总量与活跃时长被当成同一时段的统计。
 */
export function MinuteCoverageNote({ report }: { report: Report }) {
  const coverage = minuteCoverage(report);
  if (coverage.kind === "full") return null;
  if (coverage.kind === "partial") {
    return (
      <Note>{`分钟明细自 ${coverage.from} 起记录：输入活跃时长与按小时统计只覆盖 ${coverage.from} 至 ${report.end}；键盘输入、鼠标点击、滚动事件与输入结构统计 ${report.start} 至 ${report.end} 内所有有数据的日期。旧数据库只有日统计，无法回填更早的分钟明细。`}</Note>
    );
  }
  if (report.current.totals.total === 0) return null;
  return (
    <Note>
      {coverage.from
        ? `所选时段早于分钟明细开始记录的日期（${coverage.from}）：输入活跃时长与按小时统计没有数据；键盘输入、鼠标点击、滚动事件与输入结构仍按日统计汇总。`
        : "还没有分钟明细记录：输入活跃时长与按小时统计暂无数据；键盘输入、鼠标点击、滚动事件与输入结构仍按日统计汇总。"}
    </Note>
  );
}
export function ViewLink({
  onClick,
  children,
}: {
  onClick: () => void;
  children: ReactNode;
}) {
  return (
    <button className="text-button" onClick={onClick}>
      {children}
      <ChevronRight size={14} />
    </button>
  );
}
