import { Activity, ShieldCheck } from "lucide-react";
import {
  AppList,
  Empty,
  HeatScale,
  KeyboardMap,
  Metrics,
  Panel,
  TrendChart,
  ViewLink,
} from "./components";
import { NetworkOverviewCard } from "./NetworkPage";
import { keyCapCount } from "./compactCount";
import { isOverOneYear, number, type RangePreset } from "./lib";
import type { NetworkReport, Page, Period, Report } from "./types";

export default function OverviewPage({
  report,
  current,
  rangePreset,
  peakHourIndex,
  peakHour,
  hasActivity,
  networkReport,
  networkLoading,
  networkError,
  demo,
  appIcons,
  animateInput,
  onOpenNetwork,
  onNavigate,
}: {
  report: Report;
  current: Period;
  rangePreset: RangePreset;
  peakHourIndex: number;
  peakHour: Period["activity"]["hourly"][number] | undefined;
  hasActivity: boolean;
  networkReport: NetworkReport | null;
  networkLoading: boolean;
  networkError: string;
  demo: boolean;
  appIcons: Record<string, string>;
  animateInput: boolean;
  onOpenNetwork: () => void;
  onNavigate: (page: Page) => void;
}) {
  const overYear = isOverOneYear(report.start, report.end);
  return (
    <>
      <Metrics report={report} />
      <NetworkOverviewCard
        report={networkReport}
        loading={networkLoading}
        error={networkError}
        demo={demo}
        onOpen={onOpenNetwork}
      />
      <div className="overview-grid">
        <Panel
          className="trend-panel"
          title={
            rangePreset === "day" ? "一天中的输入节奏" : "输入趋势"
          }
          eyebrow="ACTIVITY OVER TIME"
          action={
            <span className="panel-tag">
              {rangePreset === "day"
                ? "24 小时分布"
                : overYear
                  ? "超过一年 · 不比较"
                  : "与上一时段比较"}
            </span>
          }
        >
          <div className="trend-summary">
            <strong>{number(current.totals.total)}</strong>
            <span>次输入事件</span>
            <small>键盘 · 点击 · 滚动</small>
          </div>
          {rangePreset !== "day" && overYear ? (
            <Empty
              text="超过一年的自定义时段不显示趋势图"
              detail="缩小日期范围到一年以内即可查看每日趋势。"
            />
          ) : (
            <TrendChart report={report} daily={rangePreset !== "day"} />
          )}
        </Panel>
        <Panel
          className="insight-panel"
          title="节奏洞察"
          eyebrow="A LITTLE MORE CONTEXT"
        >
          <div className="insight-main">
            <span className="insight-orbit">
              <Activity size={28} />
            </span>
            <h3>
              {hasActivity ? "你的活跃时段" : "等待第一份活动记录"}
            </h3>
            <strong>
              {hasActivity && peakHour
                ? `${peakHour.label} — ${String((peakHourIndex + 1) % 24).padStart(2, "0")}:00`
                : "—"}
            </strong>
            <p>
              所选时段内，输入事件最多的小时。
              <br />
              不是生产力评分，只是你的节奏。
            </p>
          </div>
          <div className="insight-stats">
            <div>
              <b>{number(current.active_days)}</b>
              <span>有记录天数</span>
            </div>
            <div>
              <b>
                {current.activity.keys_per_active_minute.toFixed(1)}
              </b>
              <span>键 / 活跃分钟</span>
            </div>
          </div>
          <ViewLink onClick={() => onNavigate("analytics")}>
            探索更多趋势
          </ViewLink>
        </Panel>
        <Panel
          className="keyboard-panel wide-panel"
          title="键位热力"
          eyebrow="KEYBOARD HEATMAP"
          action={
            <div className="keyboard-panel-tools">
              <HeatScale />
              <ViewLink onClick={() => onNavigate("keyboard")}>
                完整热力图
              </ViewLink>
            </div>
          }
        >
          <KeyboardMap
            counts={current.counts}
            liveCounts={current.live_counts}
            liveStart={report.start}
            liveEnd={report.end}
            animateInput={animateInput}
            mainOnly
            hideFunctionRow
            showMouseButtons
            formatCount={keyCapCount}
          />
        </Panel>
        <Panel
          className="apps-panel wide-panel"
          title="输入发生在哪里"
          eyebrow="TOP APPLICATIONS"
          action={
            <ViewLink onClick={() => onNavigate("apps")}>
              全部
            </ViewLink>
          }
        >
          <AppList period={current} icons={appIcons} />
          <div className="panel-footnote">
            按键与点击总量排行 · 不含滚动
          </div>
        </Panel>
      </div>
      <div className="footer-note">
        <ShieldCheck size={13} />
        <span>数据保留在你的设备 · 无文本内容采集</span>
        <span>
          统计截至{" "}
          {new Date().toLocaleTimeString("zh-CN", {
            hour: "2-digit",
            minute: "2-digit",
          })}
        </span>
      </div>
    </>
  );
}
