import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import NetworkPage, { NetworkOverviewCard } from "./NetworkPage";
import FloatingOverview from "./FloatingOverview";
import {
  budgetProgressPercent,
  budgetRemainingLabel,
  formatBytes,
} from "./network";
import { demoNetworkReport } from "./networkDemo";
import type { RangePreset } from "./lib";
import type {
  NetworkBudgetStatus,
  NetworkReport,
  Period,
  Report,
} from "./types";

const START = "2026-12-20";
const END = "2026-12-26";

function demoReport(): NetworkReport {
  return demoNetworkReport(START, END);
}

function budgetStatus(
  overrides: Partial<NetworkBudgetStatus> = {},
): NetworkBudgetStatus {
  return {
    enabled: false,
    limit_bytes: 0,
    cycle_start_day: 1,
    basis: "total",
    forecast_mode: "off",
    cycle_start: "2026-12-01",
    cycle_end: "2026-12-31",
    days_in_cycle: 31,
    elapsed_days: 26,
    up_bytes: 0,
    down_bytes: 0,
    used_bytes: 0,
    remaining_bytes: 0,
    used_percent: 0,
    triggered: [],
    forecast: {
      mode: "off",
      available: false,
      projected_bytes: null,
      over_limit: false,
      reason: "disabled",
    },
    ...overrides,
  };
}

function emptyReport(overrides: Partial<NetworkReport> = {}): NetworkReport {
  return {
    start: START,
    end: END,
    days: [],
    range_up_bytes: 0,
    range_down_bytes: 0,
    today: { date: "2026-12-26", up_bytes: 0, down_bytes: 0 },
    month: { month: "2026-12", up_bytes: 0, down_bytes: 0 },
    total: { up_bytes: 0, down_bytes: 0 },
    interfaces: [],
    selection: { mode: "auto", adapter: null },
    live: {
      up_bytes_per_sec: 0,
      down_bytes_per_sec: 0,
      today_date: "2026-12-26",
      today_up_bytes: 0,
      today_down_bytes: 0,
      at_ms: 0,
      paused: false,
      enabled: true,
      sampling: true,
      error: null,
    },
    enabled: true,
    sampling: true,
    paused: false,
    budget: budgetStatus(),
    ...overrides,
  };
}

function renderPage(
  report: NetworkReport | null,
  overrides: Partial<Parameters<typeof NetworkPage>[0]> = {},
) {
  return renderToStaticMarkup(
    <NetworkPage
      report={report}
      rangePreset="7d"
      error={error}
      loading={false}
      demo
      onRefresh={() => {}}
      onToast={() => {}}
      {...overrides}
    />,
  );
}

const error = "";

/** 从 start 处的 `<div` 起按嵌套深度截取到配对的 `</div>`。 */
function divAt(html: string, start: number): string {
  let depth = 0;
  const tag = /<div\b|<\/div>/g;
  tag.lastIndex = start;
  for (let match = tag.exec(html); match; match = tag.exec(html)) {
    depth += match[0] === "</div>" ? -1 : 1;
    if (depth === 0) return html.slice(start, tag.lastIndex);
  }
  throw new Error("unclosed <div>");
}

/** 取出页面中所有指定类名的 `<div>` 完整标记。 */
function divsByClass(html: string, className: string): string[] {
  const token = `<div class="${className}">`;
  const out: string[] = [];
  let from = 0;
  while (true) {
    const start = html.indexOf(token, from);
    if (start === -1) return out;
    const element = divAt(html, start);
    out.push(element);
    from = start + element.length;
  }
}

/** 第一排实时网速与流量汇总所在的网格。 */
function liveGrid(html: string): string {
  const start = html.indexOf('<div class="net-live-grid">');
  expect(start).toBeGreaterThan(-1);
  return divAt(html, start);
}

function summaryCards(html: string): string[] {
  return divsByClass(liveGrid(html), "net-summary-card");
}

describe("网卡选择面板标题行", () => {
  it("当前策略与切换网卡放在面板头部 action，与标题共行", () => {
    const html = renderPage(demoReport());
    const panelStart = html.indexOf(
      '<section class="panel net-adapter-panel">',
    );
    expect(panelStart).toBeGreaterThan(-1);
    const headingStart = html.indexOf(
      '<div class="panel-heading">',
      panelStart,
    );
    expect(headingStart).toBeGreaterThan(panelStart);
    const heading = divAt(html, headingStart);
    expect(heading).toContain("<h2>网卡选择</h2>");
    expect(heading).toContain("当前策略：<b>自动选择</b>");
    expect(heading).toContain('aria-label="网络网卡选择"');
    expect(heading).not.toContain("net-adapter-list");
    // 原先单独占一行的控件不再出现在正文里，正文直接从网卡列表开始。
    const body = html.slice(
      headingStart + heading.length,
      html.indexOf("</section>", headingStart),
    );
    expect(body).not.toContain("net-adapter-control");
    expect(body).not.toContain("当前策略");
    expect(body).toContain('class="net-adapter-list"');
  });

  it("尚未读取到数据时标题行不渲染空的网卡控件", () => {
    const html = renderPage(null, { demo: false, error: "读取失败" });
    expect(html).not.toContain("net-adapter-control");
    expect(html).not.toContain("当前策略");
  });
});

describe("网络流量页面", () => {
  it("演示数据渲染实时速度、汇总、图例、网卡列表与每日明细", () => {
    const report = demoReport();
    const html = renderPage(report);
    expect(html).toContain("实时网速");
    expect(html).toContain("演示数据");
    expect(html).toContain("下载速度");
    expect(html).toContain("上传速度");
    expect(html).toContain("1.41 MB/s");
    expect(html).toContain("93.8 KB/s");
    expect(html).not.toContain("今日（");
    expect(html).not.toContain("本月（");
    expect(html).not.toContain("net-stat-grid");
    expect(html).not.toContain("net-stat-card");
    const grid = liveGrid(html);
    const cards = summaryCards(html);
    expect(cards).toHaveLength(2);
    expect(grid).toContain("下载速度");
    expect(grid).toContain("上传速度");
    expect(cards[0]).toContain('<span class="net-speed-label">近 7 天</span>');
    expect(cards[0]).toContain(formatBytes(report.range_down_bytes));
    expect(cards[0]).toContain(formatBytes(report.range_up_bytes));
    expect(cards[1]).toContain('<span class="net-speed-label">累计</span>');
    expect(cards[1]).toContain(formatBytes(report.total.down_bytes));
    expect(cards[1]).toContain(formatBytes(report.total.up_bytes));
    const downAt = grid.indexOf("net-speed-card down");
    const upAt = grid.indexOf("net-speed-card up");
    const rangeAt = grid.indexOf(cards[0]);
    const totalAt = grid.indexOf(cards[1]);
    expect(downAt).toBeGreaterThan(-1);
    expect(upAt).toBeGreaterThan(downAt);
    expect(rangeAt).toBeGreaterThan(upAt);
    expect(totalAt).toBeGreaterThan(rangeAt);
    expect(html).toContain("每日流量趋势");
    expect(html).toContain('aria-label="每日下载与上传流量趋势"');
    expect(html).toContain("下载（接收）");
    expect(html).toContain("上传（发送）");
    expect(html).toContain("按本机日期汇总 · 1 KB = 1024 B");

    expect(html).toContain("网卡选择");
    expect(html).toContain("当前策略：<b>自动选择</b>");
    expect(html).toContain('aria-label="网络网卡选择"');
    for (const label of ["WLAN", "以太网", "VPN 隧道"]) {
      expect(html).toContain(label);
    }
    expect(html).toContain("物理");
    expect(html).toContain("虚拟");
    expect(html).toContain("已连接");
    expect(html).toContain("未连接");
    expect(html).toContain("链路 867 Mbps");
    expect(html).toContain("链路 10 Gbps");
    expect(html).toContain("每日明细");
    // 导入与导出已移到偏好设置的「数据备份」，网络页只保留每日明细表。
    expect(html).not.toContain("导入 TrafficMonitor");
    expect(html).not.toContain("net-import-button");
    expect(html).toContain("偏好设置 → 数据备份");
    expect(html).toContain("2026-12-26");
    expect(html).toContain("2026-12-20");
    // 倒序表格：较晚的日期先出现。
    expect(html.indexOf(">2026-12-26</th>")).toBeLessThan(
      html.indexOf(">2026-12-20</th>"),
    );
    expect(html).toContain("隐私：网络流量只保存每天的上下行字节总量");
    expect(html).not.toContain("NaN");
    expect(html).not.toContain("undefined");
  });

  it("第一排所选时段卡片标题跟随日期预设", () => {
    const labels: [RangePreset, string][] = [
      ["day", "今天"],
      ["week", "本周"],
      ["month", "本月"],
      ["7d", "近 7 天"],
      ["30d", "近 30 天"],
      ["custom", "自定义"],
    ];
    for (const [rangePreset, label] of labels) {
      const cards = summaryCards(renderPage(demoReport(), { rangePreset }));
      expect(cards).toHaveLength(2);
      expect(cards[0]).toContain(
        `<span class="net-speed-label">${label}</span>`,
      );
      expect(cards[1]).toContain('<span class="net-speed-label">累计</span>');
    }
  });

  it("所选时段与累计卡片分别显示区间合计和累计总量，并计入实时今日流量", () => {
    const base = emptyReport();
    const report = emptyReport({
      start: "2026-12-24",
      end: "2026-12-26",
      days: [
        { date: "2026-12-24", down_bytes: 1024, up_bytes: 512 },
        { date: "2026-12-25", down_bytes: 1024, up_bytes: 512 },
        { date: "2026-12-26", down_bytes: 1024, up_bytes: 512 },
      ],
      range_down_bytes: 3072,
      range_up_bytes: 1536,
      today: { date: "2026-12-26", down_bytes: 1024, up_bytes: 512 },
      total: { down_bytes: 10240, up_bytes: 5120 },
      live: { ...base.live, today_down_bytes: 2048, today_up_bytes: 1024 },
    });
    const html = renderPage(report, { rangePreset: "week" });
    const cards = summaryCards(html);
    expect(cards).toHaveLength(2);
    expect(cards[0]).toContain('<span class="net-speed-label">本周</span>');
    expect(cards[0]).toContain(formatBytes(4096));
    expect(cards[0]).toContain(formatBytes(2048));
    expect(cards[1]).toContain('<span class="net-speed-label">累计</span>');
    expect(cards[1]).toContain(formatBytes(11264));
    expect(cards[1]).toContain(formatBytes(5632));
    expect(html).not.toContain("今日");
    expect(html).not.toContain("本月");
    expect(html).not.toContain("net-stat-grid");
  });

  it("超过一年的请求收缩到一年以内时不汇总空日序列，仍显示所选时段合计", () => {
    const report = emptyReport({
      start: "2026-12-01",
      end: "2026-12-26",
      days: [],
      range_down_bytes: 2048,
      range_up_bytes: 1024,
    });
    const html = renderPage(report, { rangePreset: "custom" });
    const cards = summaryCards(html);
    expect(cards[0]).toContain(formatBytes(2048));
    expect(cards[0]).toContain(formatBytes(1024));
  });

  it("生效起点收缩到一年以内并返回每日行时展示趋势图、每日明细与区间合计", () => {
    const base = emptyReport();
    const report = emptyReport({
      start: "2026-12-01",
      end: "2026-12-26",
      days: [
        { date: "2026-12-24", down_bytes: 1024, up_bytes: 512 },
        { date: "2026-12-25", down_bytes: 2048, up_bytes: 1024 },
      ],
      range_down_bytes: 3072,
      range_up_bytes: 1536,
      live: {
        ...base.live,
        today_date: "2026-12-26",
        today_down_bytes: 0,
        today_up_bytes: 0,
      },
    });
    const html = renderPage(report, { rangePreset: "custom" });
    expect(html).toContain('aria-label="每日下载与上传流量趋势"');
    expect(html).toContain(">2026-12-25</th>");
    expect(html).toContain(">2026-12-24</th>");
    expect(html).not.toContain("超过一年的自定义时段不显示每日流量趋势图");
    const cards = summaryCards(html);
    expect(cards).toHaveLength(2);
    expect(cards[0]).toContain('<span class="net-speed-label">自定义</span>');
    expect(cards[0]).toContain(formatBytes(3072));
    expect(cards[0]).toContain(formatBytes(1536));
  });

  it("指定网卡策略回显到下拉选项并标记已选", () => {
    const base = demoReport();
    const report: NetworkReport = {
      ...base,
      selection: { mode: "specific", adapter: "{demo-tun}" },
    };
    const html = renderPage(report);
    expect(html).toContain(
      "当前策略：<b>VPN 隧道 · Demo TUN Virtual Adapter</b>",
    );
    expect(html).toContain("已选");
  });

  it("空数据时给出空状态与说明", () => {
    const html = renderPage(emptyReport());
    expect(html).toContain("这个时段还没有网络流量记录");
    expect(html).toContain("尚未读取到网卡列表");
    expect(html).toContain("所选时段暂无每日明细");
    expect(html).not.toContain('aria-label="每日下载与上传流量趋势"');
    expect(html).toContain("月度预算未启用：不会累计阈值提醒");
    expect(html).not.toContain('aria-label="月度预算使用进度"');
  });

  it("启用月度预算时显示进度、剩余/预测与已触发提醒", () => {
    const base = demoReport();
    const GiB = 1024 ** 3;
    const html = renderPage({
      ...base,
      budget: budgetStatus({
        enabled: true,
        limit_bytes: 10 * GiB,
        cycle_start_day: 1,
        basis: "download",
        forecast_mode: "rolling7",
        up_bytes: 2 * GiB,
        down_bytes: 9 * GiB,
        used_bytes: 9 * GiB,
        remaining_bytes: GiB,
        used_percent: 90,
        triggered: ["80"],
        forecast: {
          mode: "rolling7",
          available: true,
          projected_bytes: 12 * GiB,
          over_limit: true,
          reason: null,
        },
      }),
    });
    const panelStart = html.indexOf("net-budget-panel");
    expect(panelStart).toBeGreaterThan(-1);
    expect(html).toContain("月度预算");
    expect(html).toContain("2026.12.01 — 2026.12.31");
    expect(html).toContain('role="progressbar"');
    expect(html).toContain('aria-label="月度预算使用进度"');
    expect(html).toContain('aria-valuenow="90"');
    expect(html).toContain("<span>本周期已用</span><strong>90%</strong>");
    expect(html).toContain("第 26 / 31 天");
    expect(html).toContain(`已用 <b>${formatBytes(9 * GiB)}</b>`);
    expect(html).toContain(`/ ${formatBytes(10 * GiB)}`);
    expect(html).toContain("剩余 1.00 GB");
    expect(html).toContain("统计口径：仅下载");
    expect(html).toContain(
      `超限预测：预计本周期约 ${formatBytes(12 * GiB)}，超出预算 ${formatBytes(2 * GiB)}`,
    );
    expect(html).toContain("预计超限");
    expect(html).toContain("本周期已提醒：");
    expect(html).toContain("已用 80%");
    expect(html).toContain("重置周期提醒");
  });

  it("预算超出额度、稀疏数据与关闭预测给出对应提示", () => {
    const GiB = 1024 ** 3;
    const over = renderPage({
      ...demoReport(),
      budget: budgetStatus({
        enabled: true,
        limit_bytes: 5 * GiB,
        used_bytes: 6 * GiB,
        remaining_bytes: 0,
        used_percent: 120,
        forecast_mode: "off",
        forecast: {
          mode: "off",
          available: false,
          projected_bytes: null,
          over_limit: false,
          reason: "off",
        },
      }),
    });
    expect(over).toContain('aria-valuenow="100"');
    expect(over).toContain('aria-valuetext="120%"');
    expect(over).toContain("已超出 1.00 GB");
    expect(over).toContain("超限预测：未开启超限预测");
    expect(over).toContain("net-budget-status over");
    // No triggered thresholds: reset stays disabled.
    expect(over).toMatch(/<button[^>]*disabled=""[^>]*>重置周期提醒<\/button>/);

    const sparse = renderPage({
      ...demoReport(),
      budget: budgetStatus({
        enabled: true,
        limit_bytes: 500 * GiB,
        forecast_mode: "rolling7",
        forecast: {
          mode: "rolling7",
          available: false,
          projected_bytes: null,
          over_limit: false,
          reason: "insufficient_data",
        },
      }),
    });
    expect(sparse).toContain(
      "超限预测：数据不足，至少需要 2 个有流量的日子才能预测",
    );
    expect(sparse).not.toContain("预计超限");
  });

  it("预算表单提供可访问控件与起始日/预测规则说明", () => {
    const html = renderPage(emptyReport());
    expect(html).toContain('role="switch"');
    expect(html).toContain('aria-label="启用月度预算"');
    expect(html).toContain('aria-label="预算额度"');
    expect(html).toContain('aria-label="预算额度单位"');
    expect(html).toContain('aria-label="计费周期起始日"');
    expect(html).toContain('aria-label="预算统计口径"');
    expect(html).toContain('aria-label="超限预测方式"');
    expect(html).toContain("保存预算");
    expect(html).toContain("重置周期提醒");
    expect(html).toContain("计费周期起始日限制在 1–28");
    expect(html).toContain("预测至少需要");
  });

  it("超过一年的自定义时段只显示汇总，不渲染趋势图与每日明细", () => {
    const base = emptyReport();
    const report = emptyReport({
      start: "2024-01-01",
      end: "2026-01-01",
      days: [],
      range_up_bytes: 5120,
      range_down_bytes: 10240,
      today: { date: "2026-01-01", up_bytes: 0, down_bytes: 0 },
      live: { ...base.live, today_date: "2026-01-01" },
    });
    const html = renderPage(report, { rangePreset: "custom" });
    expect(html).toContain("每日流量趋势");
    expect(html).toContain("超过一年的自定义时段不显示每日流量趋势图");
    expect(html).toContain("缩小日期范围到一年以内即可查看每日流量趋势。");
    expect(html).not.toContain('aria-label="每日下载与上传流量趋势"');
    expect(html).not.toContain("下载（接收）");
    // Panel tag uses the effective range.
    expect(html).toContain("2024.01.01 — 2026.01.01");
    // Aggregate range card still shows range totals, but no daily detail rows.
    const cards = summaryCards(html);
    expect(cards).toHaveLength(2);
    expect(cards[0]).toContain('<span class="net-speed-label">自定义</span>');
    expect(cards[0]).toContain("10.0 KB");
    expect(cards[0]).toContain("5.00 KB");
    expect(cards[1]).toContain('<span class="net-speed-label">累计</span>');
    expect(html).toContain("超过一年的自定义时段仅显示汇总数据");
    expect(html).toContain("缩小日期范围到一年以内即可查看每日明细。");
    expect(html).not.toContain("所选时段暂无每日明细");
    expect(html).not.toContain('<table class="net-table">');
    expect(html).not.toContain("net-stat-grid");
    expect(html).not.toContain("NaN");
    expect(html).not.toContain("undefined");
  });

  it("读取失败时显示重试警告", () => {
    const html = renderPage(null, { error: "网卡读取失败", demo: false });
    expect(html).toContain('role="alert"');
    expect(html).toContain("网卡读取失败");
    expect(html).toContain("重试");
    expect(html).toContain("暂时无法读取网络流量");
  });

  it("关闭采集、暂停与实时读取错误分别给出提示", () => {
    const disabled = renderPage(emptyReport({ enabled: false }));
    expect(disabled).toContain(
      "网络流量采集已在配置中关闭（config.json 的 network.enabled = false）。",
    );
    expect(disabled).toContain("网络流量采集已在配置中关闭");

    const paused = renderPage(emptyReport({ paused: true }));
    expect(paused).toContain("采集已暂停：暂停期间不读取网卡计数器");

    const base = emptyReport();
    const failed = renderPage({
      ...base,
      live: { ...base.live, error: "GetIfTable2 failed" },
    });
    expect(failed).toContain("网卡计数器读取失败：GetIfTable2 failed");
  });

  it("实时读取失败且无数据时不再伪装成空历史", () => {
    const html = renderPage(emptyReport(), { demo: false, error: "连接失败" });
    expect(html).toContain("连接失败");
    expect(html).toContain("重试");
  });

  it("存在旧报告但读取失败时隐藏实时状态、网卡控件与旧历史", () => {
    const html = renderPage(demoReport(), { demo: false, error: "读取失败" });
    expect(html).toContain("读取失败");
    expect(html).toContain("重试");
    expect(html).toContain("暂时无法读取网络流量");
    expect(html).not.toContain("正在采集");
    expect(html).not.toContain("切换网卡");
    expect(html).not.toContain("当前策略");
    expect(html).not.toContain("net-adapter-list");
    expect(html).not.toContain("Demo TUN");
    expect(html).not.toContain(">2026-12-26</th>");
    expect(html).not.toContain("1.41 MB/s");
  });
});

describe("总览网络流量卡片", () => {
  it("显示今日与实时上下行四项指标", () => {
    const report = demoReport();
    const html = renderToStaticMarkup(
      <NetworkOverviewCard
        report={report}
        loading={false}
        error=""
        onOpen={() => {}}
      />,
    );
    expect(html).toContain("网络流量");
    expect(html).toContain("NETWORK TRAFFIC");
    expect(html).toContain("今日下载");
    expect(html).toContain("今日上传");
    expect(html).toContain("实时下载");
    expect(html).toContain("实时上传");
    expect(html).toContain("1.41 MB/s");
    expect(html).toContain("93.8 KB/s");
    expect(html).toContain("查看网络流量");
  });

  it("无数据时显示加载或错误占位", () => {
    const loadingHtml = renderToStaticMarkup(
      <NetworkOverviewCard report={null} loading error="" onOpen={() => {}} />,
    );
    expect(loadingHtml).toContain("正在读取网络流量…");
    const errorHtml = renderToStaticMarkup(
      <NetworkOverviewCard
        report={null}
        loading={false}
        error="读取失败"
        onOpen={() => {}}
      />,
    );
    expect(errorHtml).toContain("读取失败");
  });

  it("存在旧报告但读取失败时显示错误而不是旧数据", () => {
    const html = renderToStaticMarkup(
      <NetworkOverviewCard
        report={demoReport()}
        loading={false}
        error="读取失败"
        onOpen={() => {}}
      />,
    );
    expect(html).toContain("读取失败");
    expect(html).not.toContain("今日下载");
    expect(html).not.toContain("1.41 MB/s");
  });
});

it("启用月度预算时在总览卡片显示紧凑进度与预测", () => {
  const GiB = 1024 ** 3;
  const budget = budgetStatus({
    enabled: true,
    limit_bytes: 10 * GiB,
    used_bytes: 6 * GiB,
    remaining_bytes: 4 * GiB,
    used_percent: 60,
    forecast_mode: "rolling7",
    forecast: {
      mode: "rolling7",
      available: true,
      projected_bytes: 8 * GiB,
      over_limit: false,
      reason: null,
    },
  });
  const html = renderToStaticMarkup(
    <NetworkOverviewCard
      report={{ ...demoReport(), budget }}
      loading={false}
      error=""
      onOpen={() => {}}
    />,
  );
  expect(html).toContain("net-overview-budget");
  expect(html).toContain('aria-label="月度预算使用进度（总览）"');
  expect(html).toContain(`aria-valuenow="${budgetProgressPercent(budget)}"`);
  expect(html).toContain("月度预算");
  expect(html).toContain("60");
  expect(html).toContain(budgetRemainingLabel(budget));
  expect(html).toContain(`预计本周期约 ${formatBytes(8 * GiB)}，未超出预算`);
  const disabled = renderToStaticMarkup(
    <NetworkOverviewCard
      report={{ ...demoReport(), budget: budgetStatus() }}
      loading={false}
      error=""
      onOpen={() => {}}
    />,
  );
  expect(disabled).not.toContain("net-overview-budget");
});

function emptyPeriod(): Period {
  return {
    totals: { keys: 0, clicks: 0, scrolls: 0, total: 0 },
    counts: {},
    daily: [],
    apps: [],
    peak_kps: 0,
    peak_cps: 0,
    active_days: 1,
    activity: {
      active_seconds: 0,
      active_minutes: 0,
      keys_per_active_minute: 0,
      hourly: [],
      daily: [],
      apps: [],
      sessions: [],
      session_count: 0,
      longest_session_seconds: 0,
      coverage_start: null,
    },
  };
}

function inputReport(overrides: Partial<Report> = {}): Report {
  return {
    start: START,
    end: END,
    compare: true,
    previous_start: "2026-12-13",
    previous_end: "2026-12-19",
    current: emptyPeriod(),
    previous: emptyPeriod(),
    ...overrides,
  };
}

describe("悬浮总览网络流量区块", () => {
  it("传入网络报表后显示实时速度与所选时段流量合计", () => {
    const report = demoReport();
    const html = renderToStaticMarkup(
      <FloatingOverview
        report={inputReport()}
        status={null}
        loading={false}
        error=""
        demo
        rangePreset="7d"
        onRangeChange={() => {}}
        onClose={() => {}}
        onOpenMain={() => {}}
        networkReport={report}
      />,
    );
    expect(html).toContain("floating-net-section");
    expect(html).toContain("NETWORK TRAFFIC");
    expect(html).toContain("网络流量");
    expect(html).toContain("1.41 MB/s");
    expect(html).toContain("93.8 KB/s");
    const totals = html.match(
      /<div class="floating-net-totals">([\s\S]*?)<\/div>/,
    )?.[1];
    expect(totals).toContain("近 7 天下载");
    expect(totals).toContain(formatBytes(report.range_down_bytes));
    expect(totals).toContain("近 7 天上传");
    expect(totals).toContain(formatBytes(report.range_up_bytes));
    expect(totals).toContain("近 7 天合计");
    expect(totals).toContain(
      formatBytes(report.range_down_bytes + report.range_up_bytes),
    );
    expect(totals).not.toContain("今日下载");
    expect(totals).not.toContain("本月");
  });

  it("切换时段后网络流量合计改用对应区间统计与标签", () => {
    const render = (preset: "day" | "week") =>
      renderToStaticMarkup(
        <FloatingOverview
          report={inputReport()}
          status={null}
          loading={false}
          error=""
          demo
          rangePreset={preset}
          onRangeChange={() => {}}
          onClose={() => {}}
          onOpenMain={() => {}}
          networkReport={emptyReport({
            start: preset === "day" ? "2026-12-26" : "2026-12-20",
            end: "2026-12-26",
            range_down_bytes: preset === "day" ? 1024 : 4096,
            range_up_bytes: preset === "day" ? 512 : 2048,
            today: { date: "2026-12-26", up_bytes: 0, down_bytes: 0 },
            month: { month: "2026-12", up_bytes: 3, down_bytes: 4 },
          })}
        />,
      );
    const day = render("day");
    expect(day).toContain("今日下载");
    expect(day).toContain("1.00 KB");
    expect(day).toContain("今日上传");
    expect(day).toContain("512 B");
    expect(day).toContain("今日合计");
    expect(day).toContain("1.50 KB");

    const week = render("week");
    expect(week).toContain("本周下载");
    expect(week).toContain("4.00 KB");
    expect(week).toContain("本周上传");
    expect(week).toContain("2.00 KB");
    expect(week).toContain("本周合计");
    expect(week).toContain("6.00 KB");
  });

  it("超过一年的输入时段在悬浮总览隐藏趋势图", () => {
    const longReport = inputReport({
      start: "2024-01-01",
      end: "2026-01-01",
      compare: false,
      previous_start: null,
      previous_end: null,
      previous: null,
    });
    const html = renderToStaticMarkup(
      <FloatingOverview
        report={longReport}
        status={null}
        loading={false}
        error=""
        demo
        rangePreset="custom"
        onRangeChange={() => {}}
        onClose={() => {}}
        onOpenMain={() => {}}
      />,
    );
    expect(html).toContain("近期输入趋势");
    expect(html).toContain("超过一年的自定义时段不显示趋势图");
    expect(html).not.toContain('aria-label="每日输入趋势');
    expect(html).not.toContain("上一时段");
  });

  it("悬浮总览显示月度预算进度与剩余，关闭预算时不占位", () => {
    const GiB = 1024 ** 3;
    const budget = budgetStatus({
      enabled: true,
      limit_bytes: 10 * GiB,
      used_bytes: 7 * GiB,
      remaining_bytes: 3 * GiB,
      used_percent: 70,
      forecast_mode: "rolling7",
      forecast: {
        mode: "rolling7",
        available: true,
        projected_bytes: 12 * GiB,
        over_limit: true,
        reason: null,
      },
    });
    const html = renderToStaticMarkup(
      <FloatingOverview
        report={inputReport()}
        status={null}
        loading={false}
        error=""
        demo
        rangePreset="7d"
        onRangeChange={() => {}}
        onClose={() => {}}
        onOpenMain={() => {}}
        networkReport={{ ...demoReport(), budget }}
      />,
    );
    expect(html).toContain("floating-net-budget");
    expect(html).toContain('aria-label="月度预算使用进度（悬浮总览）"');
    expect(html).toContain('aria-valuenow="70"');
    expect(html).toContain("月度预算");
    expect(html).toContain(budgetRemainingLabel(budget));
    expect(html).toContain(
      `预计本周期约 ${formatBytes(12 * GiB)}，超出预算 ${formatBytes(2 * GiB)}`,
    );

    const disabled = renderToStaticMarkup(
      <FloatingOverview
        report={inputReport()}
        status={null}
        loading={false}
        error=""
        demo
        rangePreset="7d"
        onRangeChange={() => {}}
        onClose={() => {}}
        onOpenMain={() => {}}
        networkReport={{ ...demoReport(), budget: budgetStatus() }}
      />,
    );
    expect(disabled).toContain("floating-net-section");
    expect(disabled).not.toContain("floating-net-budget");
  });

  it("没有网络数据且不在加载时不占位", () => {
    const html = renderToStaticMarkup(
      <FloatingOverview
        report={null}
        status={null}
        loading={false}
        error=""
        demo
        rangePreset="7d"
        onRangeChange={() => {}}
        onClose={() => {}}
        onOpenMain={() => {}}
      />,
    );
    expect(html).not.toContain("floating-net-section");
  });
});
