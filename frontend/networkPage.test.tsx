import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import NetworkPage, { NetworkOverviewCard } from "./NetworkPage";
import FloatingOverview from "./FloatingOverview";
import { formatBytes } from "./network";
import { demoNetworkReport } from "./networkDemo";
import type { NetworkReport, Period, Report } from "./types";

const START = "2026-12-20";
const END = "2026-12-26";

function demoReport(): NetworkReport {
  return demoNetworkReport(START, END);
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
    expect(html).toContain("今日（");
    expect(html).toContain(report.today.date);
    expect(html).toContain("今日");
    expect(html).toContain("所选时段");
    expect(html).toContain("本月（" + report.month.month + "）");
    expect(html).toContain("累计");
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

  it("指定网卡策略回显到下拉选项并标记已选", () => {
    const base = demoReport();
    const report: NetworkReport = {
      ...base,
      selection: { mode: "specific", adapter: "{demo-tun}" },
    };
    const html = renderPage(report);
    expect(html).toContain("当前策略：<b>VPN 隧道 · Demo TUN Virtual Adapter</b>");
    expect(html).toContain("已选");
  });

  it("空数据时给出空状态与说明", () => {
    const html = renderPage(emptyReport());
    expect(html).toContain("这个时段还没有网络流量记录");
    expect(html).toContain("尚未读取到网卡列表");
    expect(html).toContain("所选时段暂无每日明细");
    expect(html).not.toContain('aria-label="每日下载与上传流量趋势"');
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
    const html = renderPage(report);
    expect(html).toContain("每日流量趋势");
    expect(html).toContain("超过一年的自定义时段不显示每日流量趋势图");
    expect(html).toContain("缩小日期范围到一年以内即可查看每日流量趋势。");
    expect(html).not.toContain('aria-label="每日下载与上传流量趋势"');
    expect(html).not.toContain("下载（接收）");
    // Panel tag uses the effective range.
    expect(html).toContain("2024.01.01 — 2026.01.01");
    // Aggregate cards still show range totals, but no daily detail rows.
    expect(html).toContain('aria-label="流量汇总"');
    expect(html).toContain("超过一年的自定义时段仅显示汇总数据");
    expect(html).toContain("缩小日期范围到一年以内即可查看每日明细。");
    expect(html).not.toContain("所选时段暂无每日明细");
    expect(html).not.toContain('<table class="net-table">');
    expect(html).toContain("10.0 KB");
    expect(html).toContain("5.00 KB");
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
      <NetworkOverviewCard
        report={null}
        loading
        error=""
        onOpen={() => {}}
      />,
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
