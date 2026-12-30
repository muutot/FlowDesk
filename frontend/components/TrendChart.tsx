import { memo, useId } from "react";
import type { CSSProperties } from "react";
import {
  Area,
  AreaChart,
  CartesianGrid,
  Line,
  LineChart,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from "recharts";
import type { Report } from "../types";
import { minuteCoverage } from "../lib";

// Recharts' default tooltip card is styled inline, so it mirrors the shared
// .fg-tip surface (see styles.css): the wrapperClassName adds the class-only
// properties (radius, shadow, typography, wrapping) and these inline values
// replace Recharts' own theme defaults for everything else.
const chartTooltipContentStyle: CSSProperties = {
  background: "var(--tooltip)",
  border: "1px solid rgb(var(--glass-edge-rgb) / var(--glass-edge-alpha))",
  padding: "8px 10px",
  margin: 0,
  whiteSpace: "normal",
  maxWidth: 300,
};
const chartTooltipLabelStyle: CSSProperties = {
  margin: 0,
  marginBottom: 5,
  color: "var(--text)",
  fontWeight: 500,
};
const chartTooltipItemStyle: CSSProperties = {
  paddingTop: 2,
  paddingBottom: 2,
};
function TrendChartImpl({
  report,
  daily = false,
}: {
  report: Report;
  daily?: boolean;
}) {
  const id = useId().replaceAll(":", "");
  const hasPrevious = report.previous !== null;
  // Hourly buckets come from the minute journal, which may start after the
  // chosen range; say so instead of calling it "this period".
  const coverage = daily ? null : minuteCoverage(report);
  const hourlyNote =
    coverage?.kind === "partial"
      ? `分钟明细 ${coverage.from} 起 · 按本机小时汇总`
      : "本时段按本机小时汇总";
  const firstDate = report.current.daily[0]?.date ?? "";
  const lastDate =
    report.current.daily[report.current.daily.length - 1]?.date ?? "";
  // Multi-year ranges need the year in ticks; tooltips always show the full date.
  const multiYear = firstDate.slice(0, 4) !== lastDate.slice(0, 4);
  const data: {
    date?: string;
    label: string;
    current?: number;
    previous?: number;
    keys?: number;
    clicks?: number;
  }[] = daily
    ? report.current.daily.map((d, i) => ({
        date: d.date,
        label: multiYear
          ? d.date.slice(0, 7)
          : d.date.slice(5).replace("-", "/"),
        current: d.total,
        previous: report.previous?.daily[i]?.total ?? 0,
      }))
    : report.current.activity.hourly.map((p) => ({
        label: p.label,
        keys: p.keys,
        clicks: p.clicks,
      }));
  return (
    <>
      <div
        className="chart"
        role="img"
        aria-label={
          daily
            ? hasPrevious
              ? "每日输入趋势，与前一等长时段比较"
              : "每日输入趋势"
            : "24 小时键盘与鼠标活动分布"
        }
      >
        <ResponsiveContainer width="100%" height="100%">
          {daily ? (
            <LineChart
              data={data}
              margin={{ top: 12, right: 10, bottom: 2, left: -20 }}
            >
              <CartesianGrid stroke="var(--grid)" vertical={false} />
              <XAxis
                dataKey="label"
                tick={{ fill: "var(--muted)", fontSize: 12 }}
                axisLine={false}
                tickLine={false}
                minTickGap={30}
              />
              <YAxis
                tick={{ fill: "var(--muted)", fontSize: 12 }}
                axisLine={false}
                tickLine={false}
                tickFormatter={(n) => (n >= 1000 ? n / 1000 + "k" : n)}
              />
              <Tooltip
                wrapperClassName="fg-tip-card"
                contentStyle={chartTooltipContentStyle}
                labelStyle={chartTooltipLabelStyle}
                itemStyle={chartTooltipItemStyle}
                labelFormatter={(label, payload) =>
                  payload?.[0]?.payload?.date ?? String(label)
                }
              />
              <Line
                name="本时段"
                type="monotone"
                dataKey="current"
                stroke="var(--gold)"
                strokeWidth={2.5}
                dot={false}
                activeDot={{ r: 5 }}
                isAnimationActive={false}
              />
              {hasPrevious && (
                <Line
                  name="上一时段"
                  type="monotone"
                  dataKey="previous"
                  stroke="var(--accent-lavender)"
                  strokeWidth={1.5}
                  strokeDasharray="5 5"
                  dot={false}
                  isAnimationActive={false}
                />
              )}
            </LineChart>
          ) : (
            <AreaChart
              data={data}
              margin={{ top: 12, right: 10, bottom: 2, left: -20 }}
            >
              <defs>
                <linearGradient id={id} x1="0" y1="0" x2="0" y2="1">
                  <stop
                    offset="0%"
                    stopColor="var(--gold)"
                    stopOpacity={0.22}
                  />
                  <stop offset="100%" stopColor="var(--gold)" stopOpacity={0} />
                </linearGradient>
              </defs>
              <CartesianGrid stroke="var(--grid)" vertical={false} />
              <XAxis
                dataKey="label"
                tick={{ fill: "var(--muted)", fontSize: 12 }}
                axisLine={false}
                tickLine={false}
                interval={3}
              />
              <YAxis
                tick={{ fill: "var(--muted)", fontSize: 12 }}
                axisLine={false}
                tickLine={false}
                tickFormatter={(n) => (n >= 1000 ? n / 1000 + "k" : n)}
              />
              <Tooltip
                wrapperClassName="fg-tip-card"
                contentStyle={chartTooltipContentStyle}
                labelStyle={chartTooltipLabelStyle}
                itemStyle={chartTooltipItemStyle}
              />
              <Area
                name="键盘输入"
                type="monotone"
                dataKey="keys"
                stroke="var(--gold)"
                strokeWidth={2.5}
                fill={"url(#" + id + ")"}
                isAnimationActive={false}
              />
              <Area
                name="鼠标点击"
                type="monotone"
                dataKey="clicks"
                stroke="var(--mint)"
                strokeWidth={1.6}
                fill="transparent"
                isAnimationActive={false}
              />
            </AreaChart>
          )}
        </ResponsiveContainer>
      </div>
      <div className="chart-legend">
        <span>
          <i
            className="chart-swatch"
            style={{ background: "var(--gold)" }}
            aria-hidden="true"
          />
          {daily ? "本时段" : "键盘输入"}
        </span>
        {(!daily || hasPrevious) && (
          <span>
            <i
              className="chart-swatch"
              style={{
                background: daily ? "var(--accent-lavender)" : "var(--mint)",
              }}
              aria-hidden="true"
            />
            {daily ? "上一时段" : "鼠标点击"}
          </span>
        )}
        <small className="chart-legend-note">
          {daily
            ? hasPrevious
              ? "等长时段 · 按相对日序比较"
              : "仅显示本时段"
            : hourlyNote}
        </small>
      </div>
    </>
  );
}
// Recharts recomputes layout and scales on every render; the report object is
// stable between data changes, so skip all of that on unrelated state ticks.
export const TrendChart = memo(TrendChartImpl);
