import {
  Empty,
  Metrics,
  MinuteCoverageNote,
  Panel,
  TrendChart,
} from "./components";
import { duration, isOverOneYear, minuteCoverage, number } from "./lib";
import type { Period, Report } from "./types";

export default function AnalyticsPage({
  report,
  current,
}: {
  report: Report;
  current: Period;
}) {
  const overYear = isOverOneYear(report.start, report.end);
  const coverage = minuteCoverage(report);
  const composition: [string, number, string][] = [
    ["键盘输入", current.totals.keys, "gold"],
    ["鼠标点击", current.totals.clicks, "mint"],
    ["滚动事件", current.totals.scrolls, "blue"],
  ];
  return (
    <>
      <Metrics report={report} />
      <MinuteCoverageNote report={report} />
      <div className="analytics-grid">
        <Panel
          className="wide-panel"
          title="每日趋势与时段对比"
          eyebrow="THE BIGGER PICTURE"
          hint="与等长前一时段按相对日序比较，零基期不显示增长百分比；超过一年的时段不对比前一时段，也不显示每日趋势图。"
        >
          {overYear ? (
            <Empty
              text="超过一年的自定义时段不显示趋势图"
              detail="缩小日期范围到一年以内即可查看每日趋势与时段对比。"
            />
          ) : (
            <TrendChart report={report} daily />
          )}
        </Panel>
        <Panel title="输入结构" eyebrow="INPUT COMPOSITION">
          <div className="composition">
            <div
              className="donut"
              style={{
                background: current.totals.total
                  ? "conic-gradient(var(--gold) 0 " +
                    (current.totals.keys / current.totals.total) * 100 +
                    "%,var(--mint) " +
                    (current.totals.keys / current.totals.total) * 100 +
                    "% " +
                    ((current.totals.keys + current.totals.clicks) /
                      current.totals.total) *
                      100 +
                    "%,var(--blue) 0)"
                  : "var(--grid)",
              }}
            >
              <div>
                <strong>{number(current.totals.total)}</strong>
                <small>总输入事件</small>
              </div>
            </div>
            <div>
              {composition.map(([label, value, color]) => (
                <div className="composition-row" key={label}>
                  <i
                    className="chart-swatch"
                    style={{ background: `var(--${color})` }}
                    aria-hidden="true"
                  />
                  <span>{label}</span>
                  <b>
                    {current.totals.total
                      ? ((value / current.totals.total) * 100).toFixed(1)
                      : "0"}
                    %
                  </b>
                </div>
              ))}
            </div>
          </div>
        </Panel>
        <Panel
          title="24 小时活动分布"
          eyebrow="FIND YOUR RHYTHM"
          action={
            coverage.kind === "partial" ? (
              <span className="panel-tag">分钟明细 {coverage.from} 起</span>
            ) : undefined
          }
        >
          {coverage.kind === "none" ? (
            <Empty
              text="所选时段没有分钟明细"
              detail={
                coverage.from
                  ? `分钟明细自 ${coverage.from} 起记录，把时段调整到该日期之后即可查看 24 小时分布。`
                  : "产生分钟明细后，这里会按本机小时展示键盘与鼠标活动分布。"
              }
            />
          ) : (
            <TrendChart report={report} />
          )}
        </Panel>
        <Panel
          className="method-panel wide-panel"
          title="统计方法与覆盖"
          eyebrow="NO MAGIC NUMBERS"
          hint="旧数据库没有分钟明细，不能回填历史活跃时长。活跃秒数跨应用去重；速率是输入计数，不能等同于 WPM 或专注时长。"
        >
          <dl className="storage-info">
            <div>
              <dt>分钟明细开始记录</dt>
              <dd>{current.activity.coverage_start ?? "尚未产生输入"}</dd>
            </div>
            <div>
              <dt>有输入的分钟数</dt>
              <dd>{number(current.activity.active_minutes)}</dd>
            </div>
            <div>
              <dt>输入会话数</dt>
              <dd>{number(current.activity.session_count)}</dd>
            </div>
            <div>
              <dt>峰值点击速率</dt>
              <dd>{number(current.peak_cps)} 次 / 秒</dd>
            </div>
            <div>
              <dt>会话内最长活跃时间</dt>
              <dd>{duration(current.activity.longest_session_seconds)}</dd>
            </div>
          </dl>
        </Panel>
      </div>
    </>
  );
}
