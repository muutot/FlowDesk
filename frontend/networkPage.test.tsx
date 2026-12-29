import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import NetworkPage, {
  NetworkOverviewCard,
  TrafficMonitorImportDialog,
} from "./NetworkPage";
import FloatingOverview from "./FloatingOverview";
import { formatBytes } from "./network";
import { demoNetworkReport } from "./networkDemo";
import type {
  NetworkReport,
  Period,
  Report,
  TrafficMonitorImportSummary,
} from "./types";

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
    expect(html).toContain("导入 TrafficMonitor");
    // 演示/浏览器环境不能导入本地 TrafficMonitor 文件。
    const importButton = html.match(
      /<button[^>]*net-import-button[^>]*>[\s\S]*?<\/button>/,
    )?.[0];
    expect(importButton).toContain("disabled");
    expect(importButton).toContain("导入 TrafficMonitor");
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

describe("TrafficMonitor 历史流量导入对话框", () => {
  const preview: TrafficMonitorImportSummary = {
    days: 392,
    first_date: "2025-09-23",
    last_date: "2026-12-29",
    up_bytes: 1_219_926_728_704,
    down_bytes: 2_753_566_929_920,
    existing_days: 2,
  };
  const renderDialog = (
    overrides: Partial<Parameters<typeof TrafficMonitorImportDialog>[0]> = {},
  ) =>
    renderToStaticMarkup(
      <TrafficMonitorImportDialog
        preview={preview}
        busy={false}
        error=""
        onCancel={() => {}}
        onConfirm={() => {}}
        {...overrides}
      />,
    );

  it("显示天数、日期范围、上下行合计与覆盖提示", () => {
    const html = renderDialog();
    expect(html).toContain("导入 TrafficMonitor 历史流量");
    expect(html).toContain("<b>392</b>");
    expect(html).toContain("2025-09-23");
    expect(html).toContain("2026-12-29");
    expect(html).toContain(formatBytes(preview.down_bytes));
    expect(html).toContain(formatBytes(preview.up_bytes));
    expect(html).toContain("FlowDesk 已记录其中 2 天");
    expect(html).toContain("晚于今天的记录会被忽略");
    expect(html).toContain("确认导入");
    expect(html).toContain("取消");
    expect(html).not.toContain("NaN");
    expect(html).not.toContain("undefined");
  });

  it("没有重叠日期时改为直接写入提示", () => {
    const html = renderDialog({ preview: { ...preview, existing_days: 0 } });
    expect(html).toContain("FlowDesk 尚未记录这些日期");
    expect(html).not.toContain("已记录其中");
  });

  it("导入中禁用按钮并展示错误信息", () => {
    const html = renderDialog({ busy: true, error: "导入失败示例" });
    expect(html).toContain("正在导入…");
    expect(html).toContain('role="alert"');
    expect(html).toContain("导入失败示例");
    const buttons = html.match(/<button[^>]*class="(?:secondary|primary)-button"[^>]*>/g);
    expect(buttons?.length).toBe(2);
    for (const button of buttons ?? []) expect(button).toContain("disabled");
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

function inputReport(): Report {
  return {
    start: START,
    end: END,
    previous_start: "2026-12-13",
    previous_end: "2026-12-19",
    current: emptyPeriod(),
    previous: emptyPeriod(),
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
