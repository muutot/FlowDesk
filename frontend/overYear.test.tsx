import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import AnalyticsPage from "./AnalyticsPage";
import OverviewPage from "./OverviewPage";
import { Metrics, TrendChart } from "./components";
import { demoReport } from "./lib";
import type { Report } from "./types";

const shortReport = () => demoReport("2026-11-22", "2026-11-28");
const longReport = () => demoReport("2024-01-01", "2025-12-31");

function renderOverview(
  report: Report,
  rangePreset: "custom" | "7d" = "custom",
) {
  return renderToStaticMarkup(
    <OverviewPage
      report={report}
      current={report.current}
      rangePreset={rangePreset}
      peakHourIndex={0}
      peakHour={report.current.activity.hourly[0]}
      hasActivity
      networkReport={null}
      networkLoading={false}
      networkError=""
      demo
      appIcons={{}}
      animateInput={false}
      onOpenNetwork={() => {}}
      onNavigate={() => {}}
    />,
  );
}

describe("超过一年的输入时段", () => {
  it("指标卡显示未对比而不编造百分比", () => {
    const long = renderToStaticMarkup(<Metrics report={longReport()} />);
    expect(long).toContain("未对比");
    expect(long).toContain("超过一年");
    expect(long).not.toContain("较上一时段");
    expect(long).not.toContain("NaN");

    const short = renderToStaticMarkup(<Metrics report={shortReport()} />);
    expect(short).toContain("较上一时段");
    expect(short).toContain("%");
    expect(short).not.toContain("未对比");
  });

  it("趋势图组件在没有前一时段时只画本时段", () => {
    const long = renderToStaticMarkup(
      <TrendChart report={longReport()} daily />,
    );
    expect(long).toContain('aria-label="每日输入趋势"');
    expect(long).toContain("仅显示本时段");
    expect(long).not.toContain("上一时段");
    expect(long).not.toContain("等长时段 · 按相对日序比较");

    const short = renderToStaticMarkup(
      <TrendChart report={shortReport()} daily />,
    );
    expect(short).toContain('aria-label="每日输入趋势，与前一等长时段比较"');
    expect(short).toContain("上一时段");
    expect(short).toContain("等长时段 · 按相对日序比较");
  });

  it("趋势分析页隐藏每日趋势图但保留 24 小时分布", () => {
    const report = longReport();
    const long = renderToStaticMarkup(
      <AnalyticsPage report={report} current={report.current} />,
    );
    expect(long).toContain("每日趋势与时段对比");
    expect(long).toContain("超过一年的自定义时段不显示趋势图");
    expect(long).toContain(
      "缩小日期范围到一年以内即可查看每日趋势与时段对比。",
    );
    expect(long).not.toContain('aria-label="每日输入趋势');
    expect(long).toContain('aria-label="24 小时键盘与鼠标活动分布"');
    expect(long).toContain("未对比");
    expect(long).toContain("超过一年");

    const short = renderToStaticMarkup(
      <AnalyticsPage report={shortReport()} current={shortReport().current} />,
    );
    expect(short).not.toContain("超过一年的自定义时段不显示趋势图");
    expect(short).toContain('aria-label="每日输入趋势，与前一等长时段比较"');
  });

  it("总览页隐藏每日输入趋势并标注不比较", () => {
    const long = renderOverview(longReport());
    expect(long).toContain("输入趋势");
    expect(long).toContain("超过一年 · 不比较");
    expect(long).toContain("超过一年的自定义时段不显示趋势图");
    expect(long).not.toContain('aria-label="每日输入趋势');
    expect(long).toContain("未对比");

    const short = renderOverview(shortReport(), "7d");
    expect(short).not.toContain("超过一年的自定义时段不显示趋势图");
    expect(short).toContain("与上一时段比较");
    expect(short).toContain('aria-label="每日输入趋势，与前一等长时段比较"');
  });
});
