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

describe("分钟明细覆盖与输入结构图例", () => {
  it("输入结构图例使用与环形图一致的色点", () => {
    const report = shortReport();
    const html = renderToStaticMarkup(
      <AnalyticsPage report={report} current={report.current} />,
    );
    expect(html).toContain(
      'class="chart-swatch" style="background:var(--gold)"',
    );
    expect(html).toContain(
      'class="chart-swatch" style="background:var(--mint)"',
    );
    expect(html).toContain(
      'class="chart-swatch" style="background:var(--blue)"',
    );
    expect(html).not.toContain("gold-dot");
    expect(html).not.toContain("mint-dot");
    expect(html).not.toContain("blue-dot");
  });

  it("所选时段早于分钟明细开始日期时说明两类数字的覆盖范围", () => {
    const report = longReport();
    const html = renderToStaticMarkup(
      <AnalyticsPage report={report} current={report.current} />,
    );
    expect(html).toContain(
      "分钟明细自 2025-10-02 起记录：输入活跃时长与按小时统计只覆盖 2025-10-02 至 2025-12-31；键盘输入、鼠标点击、滚动事件与输入结构统计 2024-01-01 至 2025-12-31 内所有有数据的日期。",
    );
    expect(html).toContain("分钟明细 2025-10-02 起");
    expect(html).toContain("分钟明细 2025-10-02 起 · 按本机小时汇总");
    expect(html).not.toContain("本时段按本机小时汇总");
    // 24 小时分布仍展示分钟明细覆盖到的部分
    expect(html).toContain('aria-label="24 小时键盘与鼠标活动分布"');
    expect(html).toContain(
      "仅累加有输入的秒 · 非使用时长 · 分钟明细自 2025-10-02 起",
    );
  });

  it("完整覆盖时不显示覆盖说明", () => {
    const report = shortReport();
    const html = renderToStaticMarkup(
      <AnalyticsPage report={report} current={report.current} />,
    );
    expect(html).not.toContain("分钟明细自");
    expect(html).toContain("本时段按本机小时汇总");
  });

  it("所选时段早于分钟明细时用占位说明替代 24 小时图表", () => {
    const base = shortReport();
    const before = {
      ...base,
      start: "2026-01-01",
      end: "2026-06-30",
      current: {
        ...base.current,
        activity: { ...base.current.activity, coverage_start: "2026-11-30" },
      },
    };
    const html = renderToStaticMarkup(
      <AnalyticsPage report={before} current={before.current} />,
    );
    expect(html).not.toContain('aria-label="24 小时键盘与鼠标活动分布"');
    expect(html).toContain("所选时段没有分钟明细");
    expect(html).toContain(
      "分钟明细自 2026-11-30 起记录，把时段调整到该日期之后即可查看 24 小时分布。",
    );
    expect(html).toContain(
      "所选时段早于分钟明细开始记录的日期（2026-11-30）：输入活跃时长与按小时统计没有数据；键盘输入、鼠标点击、滚动事件与输入结构仍按日统计汇总。",
    );
    expect(html).toContain("所选时段早于分钟明细记录（2026-11-30）");
  });

  it("还没有分钟明细记录时说明活跃统计暂无数据", () => {
    const base = shortReport();
    const none = {
      ...base,
      current: {
        ...base.current,
        activity: { ...base.current.activity, coverage_start: null },
      },
    };
    const html = renderToStaticMarkup(
      <AnalyticsPage report={none} current={none.current} />,
    );
    expect(html).not.toContain('aria-label="24 小时键盘与鼠标活动分布"');
    expect(html).toContain(
      "产生分钟明细后，这里会按本机小时展示键盘与鼠标活动分布。",
    );
    expect(html).toContain(
      "还没有分钟明细记录：输入活跃时长与按小时统计暂无数据；键盘输入、鼠标点击、滚动事件与输入结构仍按日统计汇总。",
    );
  });

  it("总览页同样说明分钟明细覆盖范围", () => {
    expect(renderOverview(longReport())).toContain(
      "分钟明细自 2025-10-02 起记录",
    );
    expect(renderOverview(shortReport(), "7d")).not.toContain("分钟明细自");
  });
});
