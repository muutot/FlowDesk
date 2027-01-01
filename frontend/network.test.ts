import { describe, expect, it } from "vitest";
import {
  adapterLabel,
  ALL_OPTION,
  AUTO_OPTION,
  BUDGET_MAX_LIMIT_BYTES,
  budgetBasisLabel,
  budgetBasisOptions,
  budgetCycleRange,
  budgetForecastModeLabel,
  budgetForecastOptions,
  budgetForecastSummary,
  budgetLimitDraft,
  budgetLimitToBytes,
  budgetProgressPercent,
  budgetRemainingLabel,
  budgetTriggeredLabel,
  fillNetworkDays,
  formatBytes,
  formatLinkSpeed,
  formatRate,
  GB_BYTES,
  networkAdapterOptions,
  networkChartDays,
  networkLiveTotals,
  networkStatusLabel,
  networkTableDays,
  optionSelection,
  overlayNetworkChartToday,
  overlayNetworkTableToday,
  selectionLabel,
  selectionOption,
  SPECIFIC_PREFIX,
  sumTraffic,
  TB_BYTES,
  withLiveToday,
} from "./network";
import {
  DEMO_NETWORK_BUDGET,
  demoNetworkBudgetStatus,
  demoNetworkDay,
  demoNetworkReport,
} from "./networkDemo";
import { dateKey, shiftDate } from "./lib";
import type {
  NetworkBudgetSettings,
  NetworkBudgetStatus,
  NetworkDaily,
  NetworkInterfaceInfo,
  NetworkLive,
  NetworkReport,
  NetworkSelection,
} from "./types";

const IFACE_WLAN: NetworkInterfaceInfo = {
  id: "{wlan}",
  name: "WLAN",
  description: "Intel Wi-Fi",
  if_type: 71,
  is_up: true,
  is_hardware: true,
  link_speed_bps: 866_500_000,
  in_octets: 1000,
  out_octets: 500,
  down_bytes_per_sec: 2048,
  up_bytes_per_sec: 512,
};

const IFACE_ETH: NetworkInterfaceInfo = {
  id: "{eth}",
  name: "以太网",
  description: "Realtek GbE",
  if_type: 6,
  is_up: false,
  is_hardware: true,
  link_speed_bps: 1_000_000_000,
  in_octets: 0,
  out_octets: 0,
  down_bytes_per_sec: 0,
  up_bytes_per_sec: 0,
};

const IFACE_TUN: NetworkInterfaceInfo = {
  id: "{tun}",
  name: "",
  description: "Demo TUN",
  if_type: 53,
  is_up: true,
  is_hardware: false,
  link_speed_bps: 10_000_000_000,
  in_octets: 100,
  out_octets: 50,
  down_bytes_per_sec: 1024,
  up_bytes_per_sec: 256,
};

function makeLive(overrides: Partial<NetworkLive> = {}): NetworkLive {
  return {
    up_bytes_per_sec: 512,
    down_bytes_per_sec: 2048,
    today_date: "2026-12-27",
    today_up_bytes: 50,
    today_down_bytes: 60,
    at_ms: 1,
    paused: false,
    enabled: true,
    sampling: true,
    error: null,
    ...overrides,
  };
}

function makeBudgetStatus(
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
    elapsed_days: 27,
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

function makeReport(overrides: Partial<NetworkReport> = {}): NetworkReport {
  const days: NetworkDaily[] = [
    { date: "2026-12-25", up_bytes: 10, down_bytes: 20 },
    { date: "2026-12-26", up_bytes: 30, down_bytes: 40 },
    { date: "2026-12-27", up_bytes: 50, down_bytes: 60 },
  ];
  return {
    start: "2026-12-25",
    end: "2026-12-27",
    days,
    range_up_bytes: 90,
    range_down_bytes: 120,
    today: { date: "2026-12-27", up_bytes: 50, down_bytes: 60 },
    month: { month: "2026-12", up_bytes: 90, down_bytes: 120 },
    total: { up_bytes: 1000, down_bytes: 2000 },
    interfaces: [IFACE_WLAN, IFACE_ETH, IFACE_TUN],
    selection: { mode: "auto", adapter: null },
    live: makeLive(),
    enabled: true,
    sampling: true,
    paused: false,
    budget: makeBudgetStatus(),
    ...overrides,
  };
}

describe("网络流量格式化", () => {
  it("按 1024 进制格式化字节，非法与负数归零", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(-10)).toBe("0 B");
    expect(formatBytes(Number.NaN)).toBe("0 B");
    expect(formatBytes(Number.POSITIVE_INFINITY)).toBe("0 B");
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(1023)).toBe("1023 B");
    expect(formatBytes(1024)).toBe("1.00 KB");
    expect(formatBytes(1536)).toBe("1.50 KB");
    expect(formatBytes(10 * 1024)).toBe("10.0 KB");
    expect(formatBytes(150 * 1024)).toBe("150 KB");
    expect(formatBytes(5 * 1024 ** 3)).toBe("5.00 GB");
    expect(formatBytes(1024 ** 4)).toBe("1.00 TB");
    expect(formatBytes(2048 * 1024 ** 5)).toBe("2048 PB");
  });

  it("速率带 /s，链路速率用十进制 bps", () => {
    expect(formatRate(0)).toBe("0 B/s");
    expect(formatRate(-1)).toBe("0 B/s");
    expect(formatRate(2048)).toBe("2.00 KB/s");
    expect(formatRate(1_500_000)).toBe("1.43 MB/s");
    expect(formatLinkSpeed(0)).toBe("—");
    expect(formatLinkSpeed(-1)).toBe("—");
    expect(formatLinkSpeed(100)).toBe("100 bps");
    expect(formatLinkSpeed(100_000)).toBe("100 Kbps");
    expect(formatLinkSpeed(1_000_000)).toBe("1.0 Mbps");
    expect(formatLinkSpeed(100_000_000)).toBe("100 Mbps");
    expect(formatLinkSpeed(1_000_000_000)).toBe("1.0 Gbps");
    expect(formatLinkSpeed(10_000_000_000)).toBe("10 Gbps");
  });
});

describe("网络流量日期序列", () => {
  it("补齐缺失日期并保留已有记录，跨月连续", () => {
    const filled = fillNetworkDays("2026-02-27", "2026-03-02", [
      { date: "2026-02-28", up_bytes: 5, down_bytes: 7 },
    ]);
    expect(filled.map((row) => row.date)).toEqual([
      "2026-02-27",
      "2026-02-28",
      "2026-03-01",
      "2026-03-02",
    ]);
    expect(filled[0]).toEqual({
      date: "2026-02-27",
      up_bytes: 0,
      down_bytes: 0,
    });
    expect(filled[1]).toEqual({
      date: "2026-02-28",
      up_bytes: 5,
      down_bytes: 7,
    });
    expect(filled[3].down_bytes).toBe(0);
  });

  it("起止倒置返回空数组，单日返回一行", () => {
    expect(fillNetworkDays("2026-12-27", "2026-12-25", [])).toEqual([]);
    expect(fillNetworkDays("2026-12-27", "2026-12-27", [])).toEqual([
      { date: "2026-12-27", up_bytes: 0, down_bytes: 0 },
    ]);
  });

  it("不限跨度：超过 4000 天仍逐日补齐，非法日期返回空数组", () => {
    const filled = fillNetworkDays("2010-01-01", "2025-12-31", []);
    expect(filled).toHaveLength(5844);
    expect(filled[0].date).toBe("2010-01-01");
    expect(filled[filled.length - 1].date).toBe("2025-12-31");
    expect(fillNetworkDays("bad", "2025-12-31", [])).toEqual([]);
    expect(fillNetworkDays("2025-12-31", "bad", [])).toEqual([]);
  });

  it("汇总上传与下载字节数", () => {
    expect(
      sumTraffic([
        { date: "2026-12-26", up_bytes: 1, down_bytes: 2 },
        { date: "2026-12-27", up_bytes: 3, down_bytes: 4 },
      ]),
    ).toEqual({ up_bytes: 4, down_bytes: 6 });
    expect(sumTraffic([])).toEqual({ up_bytes: 0, down_bytes: 0 });
  });
});

describe("网卡选择映射", () => {
  it("自动、全部、指定网卡双向转换", () => {
    expect(selectionOption({ mode: "auto", adapter: "ignored" })).toBe(
      AUTO_OPTION,
    );
    expect(selectionOption({ mode: "all", adapter: "{wlan}" })).toBe(
      ALL_OPTION,
    );
    expect(selectionOption({ mode: "specific", adapter: "{wlan}" })).toBe(
      SPECIFIC_PREFIX + "{wlan}",
    );
    expect(selectionOption({ mode: "specific", adapter: "" })).toBe(
      AUTO_OPTION,
    );

    expect(optionSelection(AUTO_OPTION)).toEqual({
      mode: "auto",
      adapter: null,
    });
    expect(optionSelection(ALL_OPTION)).toEqual({ mode: "all", adapter: null });
    expect(optionSelection(SPECIFIC_PREFIX + "{wlan}")).toEqual({
      mode: "specific",
      adapter: "{wlan}",
    });
    expect(optionSelection(SPECIFIC_PREFIX)).toEqual({
      mode: "auto",
      adapter: null,
    });
    expect(optionSelection("unknown")).toEqual({ mode: "auto", adapter: null });
  });

  it("列表选项包含自动、全部与每个网卡，断开网卡有标注", () => {
    expect(adapterLabel(IFACE_WLAN)).toBe("WLAN · Intel Wi-Fi");
    expect(adapterLabel(IFACE_ETH)).toBe("以太网 · Realtek GbE（未连接）");
    expect(adapterLabel(IFACE_TUN)).toBe("Demo TUN");
    const options = networkAdapterOptions([IFACE_WLAN, IFACE_ETH]);
    expect(options).toEqual([
      { value: AUTO_OPTION, label: "自动选择（优先物理网卡）" },
      { value: ALL_OPTION, label: "全部已连接网卡" },
      { value: SPECIFIC_PREFIX + "{wlan}", label: "WLAN · Intel Wi-Fi" },
      {
        value: SPECIFIC_PREFIX + "{eth}",
        label: "以太网 · Realtek GbE（未连接）",
      },
    ]);
  });

  it("当前策略文字区分自动、全部、指定与不可用网卡", () => {
    const interfaces = [IFACE_WLAN, IFACE_ETH];
    expect(selectionLabel({ mode: "auto", adapter: null }, interfaces)).toBe(
      "自动选择",
    );
    expect(selectionLabel({ mode: "all", adapter: null }, interfaces)).toBe(
      "全部已连接网卡",
    );
    expect(
      selectionLabel({ mode: "specific", adapter: "{wlan}" }, interfaces),
    ).toBe("WLAN · Intel Wi-Fi");
    expect(
      selectionLabel({ mode: "specific", adapter: "{missing}" }, interfaces),
    ).toBe("所选网卡当前不可用");
  });
});

describe("实时数据叠加", () => {
  it("今日在时段内时同步更新当日行、时段/本月/累计合计与实时块", () => {
    const report = makeReport();
    const live = makeLive({
      today_up_bytes: 65,
      today_down_bytes: 90,
      up_bytes_per_sec: 4096,
      down_bytes_per_sec: 8192,
    });
    const shown = withLiveToday(report, live);
    expect(shown).not.toBe(report);
    expect(shown.today).toEqual({
      date: "2026-12-27",
      up_bytes: 65,
      down_bytes: 90,
    });
    expect(shown.days[2]).toEqual(shown.today);
    expect(shown.days[0]).toEqual(report.days[0]);
    expect(shown.range_up_bytes).toBe(105);
    expect(shown.range_down_bytes).toBe(150);
    expect(shown.month).toEqual({
      month: "2026-12",
      up_bytes: 105,
      down_bytes: 150,
    });
    expect(shown.total).toEqual({
      up_bytes: 1015,
      down_bytes: 2030,
    });
    expect(shown.live).toBe(live);
    expect(shown.start).toBe(report.start);
  });

  it("今日在时段内但尚未落库时，实时流量仍计入时段合计", () => {
    const report = makeReport({
      start: "2026-12-27",
      end: "2026-12-27",
      days: [],
      range_up_bytes: 0,
      range_down_bytes: 0,
      today: { date: "2026-12-27", up_bytes: 0, down_bytes: 0 },
      month: { month: "2026-12", up_bytes: 0, down_bytes: 0 },
    });
    const live = makeLive({ today_up_bytes: 65, today_down_bytes: 90 });
    const shown = withLiveToday(report, live);
    expect(shown.days).toBe(report.days);
    expect(shown.today).toEqual({
      date: "2026-12-27",
      up_bytes: 65,
      down_bytes: 90,
    });
    expect(shown.range_up_bytes).toBe(65);
    expect(shown.range_down_bytes).toBe(90);
    expect(shown.month).toEqual({
      month: "2026-12",
      up_bytes: 65,
      down_bytes: 90,
    });
  });

  it("时段不包含今天时只更新本月/累计，不改动 days 与时段合计", () => {
    const report = makeReport({
      start: "2026-12-25",
      end: "2026-12-26",
      days: [
        { date: "2026-12-25", up_bytes: 10, down_bytes: 20 },
        { date: "2026-12-26", up_bytes: 30, down_bytes: 40 },
      ],
      range_up_bytes: 40,
      range_down_bytes: 60,
      month: { month: "2026-12", up_bytes: 90, down_bytes: 120 },
    });
    const live = makeLive({ today_up_bytes: 65, today_down_bytes: 90 });
    const shown = withLiveToday(report, live);
    expect(shown.days).toBe(report.days);
    expect(shown.range_up_bytes).toBe(40);
    expect(shown.range_down_bytes).toBe(60);
    expect(shown.month.up_bytes).toBe(105);
    expect(shown.month.down_bytes).toBe(150);
    expect(shown.total).toEqual({ up_bytes: 1015, down_bytes: 2030 });
  });

  it("实时日期跨天时只替换 live，避免把新一天写进旧报表", () => {
    const report = makeReport();
    const live = makeLive({
      today_date: "2026-12-28",
      today_up_bytes: 1,
      today_down_bytes: 2,
    });
    const shown = withLiveToday(report, live);
    expect(shown.live).toBe(live);
    expect(shown.today).toBe(report.today);
    expect(shown.days).toBe(report.days);
    expect(shown.total).toBe(report.total);
  });

  it("没有实时数据时原样返回", () => {
    const report = makeReport();
    expect(withLiveToday(report, null)).toBe(report);
    expect(withLiveToday(report, undefined)).toBe(report);
  });

  it("图表行补齐整个时段并折叠进今日实时总量", () => {
    const report = makeReport({
      start: "2026-12-24",
      end: "2026-12-27",
      days: [
        { date: "2026-12-26", up_bytes: 30, down_bytes: 40 },
        { date: "2026-12-27", up_bytes: 50, down_bytes: 60 },
      ],
    });
    const rows = networkChartDays(
      report,
      makeLive({ today_up_bytes: 70, today_down_bytes: 80 }),
    );
    expect(rows.map((row) => row.date)).toEqual([
      "2026-12-24",
      "2026-12-25",
      "2026-12-26",
      "2026-12-27",
    ]);
    expect(rows[0]).toEqual({
      date: "2026-12-24",
      up_bytes: 0,
      down_bytes: 0,
    });
    expect(rows[2]).toEqual({
      date: "2026-12-26",
      up_bytes: 30,
      down_bytes: 40,
    });
    expect(rows[3]).toEqual({
      date: "2026-12-27",
      up_bytes: 70,
      down_bytes: 80,
    });
  });

  it("实时标量合计与 withLiveToday 一致且无需重建日序列", () => {
    const report = makeReport();
    const live = makeLive({ today_up_bytes: 65, today_down_bytes: 90 });
    const shown = withLiveToday(report, live);
    expect(networkLiveTotals(report, live)).toEqual({
      range_up_bytes: shown.range_up_bytes,
      range_down_bytes: shown.range_down_bytes,
      total_up_bytes: shown.total.up_bytes,
      total_down_bytes: shown.total.down_bytes,
    });
    const unchanged = makeLive();
    expect(networkLiveTotals(report, unchanged)).toEqual({
      range_up_bytes: report.range_up_bytes,
      range_down_bytes: report.range_down_bytes,
      total_up_bytes: report.total.up_bytes,
      total_down_bytes: report.total.down_bytes,
    });
  });

  it("仅替换今日图表点，未变化时复用基准数组", () => {
    const report = makeReport({
      start: "2026-12-24",
      end: "2026-12-27",
      days: [
        { date: "2026-12-26", up_bytes: 30, down_bytes: 40 },
        { date: "2026-12-27", up_bytes: 50, down_bytes: 60 },
      ],
    });
    const baseDays = networkChartDays(report, null);
    const base = baseDays.map((row) => ({
      date: row.date,
      label: row.date.slice(5).replace("-", "/"),
      down: row.down_bytes,
      up: row.up_bytes,
    }));
    expect(overlayNetworkChartToday(base, report.today, makeLive())).toBe(base);

    const changed = overlayNetworkChartToday(
      base,
      report.today,
      makeLive({ today_up_bytes: 70, today_down_bytes: 80 }),
    );
    expect(changed).not.toBe(base);
    expect(changed).toEqual([
      base[0],
      base[1],
      base[2],
      { ...base[3], down: 80, up: 70 },
    ]);
    expect(changed[0]).toBe(base[0]);
    expect(changed[3]).not.toBe(base[3]);
  });
});

describe("每日明细行", () => {
  it("只返回有流量日期并按日期倒序折叠今日实时值", () => {
    const report = makeReport({
      start: "2026-12-20",
      end: "2026-12-27",
      days: [
        { date: "2026-12-20", up_bytes: 0, down_bytes: 0 },
        { date: "2026-12-22", up_bytes: 10, down_bytes: 20 },
        { date: "2026-12-25", up_bytes: 30, down_bytes: 40 },
      ],
    });
    const rows = networkTableDays(
      report,
      makeLive({ today_up_bytes: 70, today_down_bytes: 80 }),
    );
    expect(rows.map((row) => row.date)).toEqual([
      "2026-12-27",
      "2026-12-25",
      "2026-12-22",
    ]);
    expect(rows[0]).toEqual({
      date: "2026-12-27",
      up_bytes: 70,
      down_bytes: 80,
    });
    expect(rows.some((row) => row.date === "2026-12-20")).toBe(false);
  });

  it("实时叠加只替换今日明细行，按可见性插入或移除并复用其他行", () => {
    const report = makeReport({
      start: "2026-12-20",
      end: "2026-12-27",
      days: [
        { date: "2026-12-22", up_bytes: 10, down_bytes: 20 },
        { date: "2026-12-25", up_bytes: 30, down_bytes: 40 },
      ],
    });
    const base = networkTableDays(report, null);
    expect(overlayNetworkTableToday(base, report, makeLive())).toBe(base);

    const changed = overlayNetworkTableToday(
      base,
      report,
      makeLive({ today_up_bytes: 70, today_down_bytes: 80 }),
    );
    expect(changed).not.toBe(base);
    expect(changed).toEqual([
      { date: "2026-12-27", up_bytes: 70, down_bytes: 80 },
      base[1],
      base[2],
    ]);
    expect(changed[1]).toBe(base[1]);
    expect(changed[2]).toBe(base[2]);

    // Today disappears when live totals roll back to zero.
    const removed = overlayNetworkTableToday(
      base,
      report,
      makeLive({ today_up_bytes: 0, today_down_bytes: 0 }),
    );
    expect(removed).toEqual(base.slice(1));
    expect(removed[0]).toBe(base[1]);

    // Today is inserted when the report snapshot had no visible row yet.
    const fresh = makeReport({
      start: "2026-12-20",
      end: "2026-12-27",
      today: { date: "2026-12-27", up_bytes: 0, down_bytes: 0 },
      days: [{ date: "2026-12-25", up_bytes: 30, down_bytes: 40 }],
    });
    const freshBase = networkTableDays(fresh, null);
    expect(freshBase).toEqual([
      { date: "2026-12-25", up_bytes: 30, down_bytes: 40 },
    ]);
    const inserted = overlayNetworkTableToday(
      freshBase,
      fresh,
      makeLive({ today_up_bytes: 70, today_down_bytes: 80 }),
    );
    expect(inserted).toEqual([
      { date: "2026-12-27", up_bytes: 70, down_bytes: 80 },
      { date: "2026-12-25", up_bytes: 30, down_bytes: 40 },
    ]);
    expect(inserted[1]).toBe(freshBase[0]);
  });

  it("今日不在时段内时不追加今日行，超长空时段不发散", () => {
    const report = makeReport({
      start: "2026-12-20",
      end: "2026-12-26",
      days: [{ date: "2026-12-22", up_bytes: 10, down_bytes: 20 }],
    });
    const rows = networkTableDays(
      report,
      makeLive({ today_up_bytes: 70, today_down_bytes: 80 }),
    );
    expect(rows.map((row) => row.date)).toEqual(["2026-12-22"]);

    const empty = networkTableDays(
      makeReport({
        start: "0001-01-01",
        end: "9999-12-31",
        days: [],
        today: { date: "0001-01-01", up_bytes: 0, down_bytes: 0 },
      }),
      makeLive({
        today_date: "0001-01-01",
        today_up_bytes: 1,
        today_down_bytes: 1,
      }),
    );
    expect(empty.map((row) => row.date)).toEqual(["0001-01-01"]);
  });
});

describe("网络状态文案", () => {
  it("按配置关闭、验证模式、暂停、未运行、正在采集依次判断", () => {
    expect(
      networkStatusLabel({
        enabled: false,
        sampling: true,
        paused: false,
        captureEnabled: false,
      }),
    ).toBe("网络流量采集已在配置中关闭");
    expect(
      networkStatusLabel({
        enabled: true,
        sampling: true,
        paused: true,
        captureEnabled: false,
      }),
    ).toBe("隔离验证模式 · 未启动网络采样");
    expect(
      networkStatusLabel({
        enabled: true,
        sampling: true,
        paused: true,
        captureEnabled: true,
      }),
    ).toBe("采集已暂停");
    expect(
      networkStatusLabel({
        enabled: true,
        sampling: false,
        paused: false,
        captureEnabled: true,
      }),
    ).toBe("网络采样器未运行");
    expect(
      networkStatusLabel({
        enabled: true,
        sampling: true,
        paused: false,
        captureEnabled: true,
      }),
    ).toBe("正在采集");
    expect(
      networkStatusLabel({ enabled: true, sampling: true, paused: false }),
    ).toBe("正在采集");
  });
});

describe("月度预算辅助", () => {
  it("计费周期边界与 Rust 状态机一致，覆盖跨年、闰年与起始日钳制", () => {
    expect(budgetCycleRange(1, "2026-12-15")).toEqual({
      start: "2026-12-01",
      end: "2026-12-31",
      daysInCycle: 31,
      elapsedDays: 15,
    });
    expect(budgetCycleRange(5, "2026-12-04")).toEqual({
      start: "2026-11-05",
      end: "2026-12-04",
      daysInCycle: 30,
      elapsedDays: 30,
    });
    expect(budgetCycleRange(5, "2026-12-05")).toEqual({
      start: "2026-12-05",
      end: "2027-01-04",
      daysInCycle: 31,
      elapsedDays: 1,
    });
    expect(budgetCycleRange(28, "2027-02-27")).toEqual({
      start: "2027-01-28",
      end: "2027-02-27",
      daysInCycle: 31,
      elapsedDays: 31,
    });
    expect(budgetCycleRange(28, "2027-02-28")).toEqual({
      start: "2027-02-28",
      end: "2027-03-27",
      daysInCycle: 28,
      elapsedDays: 1,
    });
    expect(budgetCycleRange(28, "2028-02-29")).toEqual({
      start: "2028-02-28",
      end: "2028-03-27",
      daysInCycle: 29,
      elapsedDays: 2,
    });
    expect(budgetCycleRange(0, "2026-12-15")).toEqual(
      budgetCycleRange(1, "2026-12-15"),
    );
    expect(budgetCycleRange(99, "2026-12-27")).toEqual(
      budgetCycleRange(28, "2026-12-27"),
    );
  });

  it("预算额度草稿与字节转换处理 GB/TB 上限与非法输入", () => {
    expect(budgetLimitDraft(0)).toEqual({ value: "", unit: "gb" });
    expect(budgetLimitDraft(500 * GB_BYTES)).toEqual({
      value: "500",
      unit: "gb",
    });
    expect(budgetLimitDraft(TB_BYTES)).toEqual({ value: "1", unit: "tb" });
    expect(budgetLimitDraft(1.5 * TB_BYTES)).toEqual({
      value: "1.5",
      unit: "tb",
    });
    expect(budgetLimitDraft(BUDGET_MAX_LIMIT_BYTES)).toEqual({
      value: "1024",
      unit: "tb",
    });
    expect(budgetLimitToBytes("", "gb")).toBe(0);
    expect(budgetLimitToBytes("0", "tb")).toBe(0);
    expect(budgetLimitToBytes("500", "gb")).toBe(500 * GB_BYTES);
    expect(budgetLimitToBytes("1.5", "tb")).toBe(1.5 * TB_BYTES);
    expect(budgetLimitToBytes("1024", "tb")).toBe(BUDGET_MAX_LIMIT_BYTES);
    expect(budgetLimitToBytes("1025", "tb")).toBeNull();
    expect(budgetLimitToBytes("-1", "gb")).toBeNull();
    expect(budgetLimitToBytes("abc", "gb")).toBeNull();
    for (const bytes of [GB_BYTES, 500 * GB_BYTES, TB_BYTES, 1.5 * TB_BYTES]) {
      const draft = budgetLimitDraft(bytes);
      expect(budgetLimitToBytes(draft.value, draft.unit)).toBe(bytes);
    }
  });

  it("剩余、超限、预测与阈值文案区分各状态", () => {
    const base = makeBudgetStatus({
      enabled: true,
      limit_bytes: 10 * GB_BYTES,
      used_bytes: 6 * GB_BYTES,
      remaining_bytes: 4 * GB_BYTES,
      used_percent: 60,
    });
    expect(budgetRemainingLabel(base)).toBe("剩余 4.00 GB");
    expect(
      budgetRemainingLabel({
        ...base,
        used_bytes: 12 * GB_BYTES,
        remaining_bytes: 0,
        used_percent: 120,
      }),
    ).toBe("已超出 2.00 GB");
    expect(
      budgetForecastSummary({
        ...base,
        forecast: {
          mode: "rolling7",
          available: false,
          projected_bytes: null,
          over_limit: false,
          reason: "insufficient_data",
        },
      }),
    ).toContain("至少需要 2 个有流量的日子");
    expect(
      budgetForecastSummary({
        ...base,
        forecast: {
          mode: "off",
          available: false,
          projected_bytes: null,
          over_limit: false,
          reason: "off",
        },
      }),
    ).toBe("未开启超限预测");
    expect(
      budgetForecastSummary({
        ...base,
        forecast: {
          mode: "off",
          available: false,
          projected_bytes: null,
          over_limit: false,
          reason: "disabled",
        },
      }),
    ).toBe("月度预算未启用");
    expect(
      budgetForecastSummary({
        ...base,
        forecast: {
          mode: "rolling7",
          available: true,
          projected_bytes: 8 * GB_BYTES,
          over_limit: false,
          reason: null,
        },
      }),
    ).toBe(`预计本周期约 ${formatBytes(8 * GB_BYTES)}，未超出预算`);
    expect(
      budgetForecastSummary({
        ...base,
        forecast: {
          mode: "rolling7",
          available: true,
          projected_bytes: 12 * GB_BYTES,
          over_limit: true,
          reason: null,
        },
      }),
    ).toBe(
      `预计本周期约 ${formatBytes(12 * GB_BYTES)}，超出预算 ${formatBytes(2 * GB_BYTES)}`,
    );
    expect(budgetProgressPercent(base)).toBe(60);
    expect(budgetProgressPercent({ ...base, used_percent: 150 })).toBe(100);
    expect(budgetProgressPercent({ ...base, used_percent: -10 })).toBe(0);
    expect(budgetProgressPercent({ ...base, used_percent: Number.NaN })).toBe(
      0,
    );
    expect(budgetTriggeredLabel("80")).toBe("已用 80%");
    expect(budgetTriggeredLabel("100")).toBe("已用 100%");
    expect(budgetTriggeredLabel("forecast")).toBe("预测超限");
    expect(budgetTriggeredLabel("other")).toBe("other");
    expect(budgetBasisLabel("total")).toBe("合计（上传 + 下载）");
    expect(budgetBasisOptions().map((option) => option.value)).toEqual([
      "total",
      "download",
      "upload",
    ]);
    expect(budgetForecastModeLabel("current_rate")).toBe("按当前周期速率估算");
    expect(budgetForecastOptions().map((option) => option.value)).toEqual([
      "off",
      "rolling7",
      "current_rate",
    ]);
  });
});

describe("演示月度预算", () => {
  const settings = (
    overrides: Partial<NetworkBudgetSettings> = {},
  ): NetworkBudgetSettings => ({ ...DEMO_NETWORK_BUDGET, ...overrides });

  it("周期汇总与统计口径、预测模式保持自洽", () => {
    const total = demoNetworkBudgetStatus(
      settings({ limit_bytes: 1000 * GB_BYTES, forecast_mode: "rolling7" }),
      "2026-12-15",
    );
    expect(total.enabled).toBe(true);
    expect(total.cycle_start).toBe("2026-12-01");
    expect(total.cycle_end).toBe("2026-12-31");
    expect(total.days_in_cycle).toBe(31);
    expect(total.elapsed_days).toBe(15);
    let up = 0;
    let down = 0;
    for (
      let cursor = "2026-12-01", guard = 0;
      cursor <= "2026-12-15" && guard < 40;
      cursor = shiftDate(cursor, 1), guard += 1
    ) {
      const row = demoNetworkDay(cursor);
      up += row.up_bytes;
      down += row.down_bytes;
    }
    const totalUsed = up + down;
    expect(total.up_bytes).toBe(up);
    expect(total.down_bytes).toBe(down);
    expect(total.used_bytes).toBe(totalUsed);
    expect(total.remaining_bytes).toBe(1000 * GB_BYTES - totalUsed);
    expect(total.used_percent).toBe(
      Math.floor((totalUsed * 100) / (1000 * GB_BYTES)),
    );
    expect(total.forecast.available).toBe(true);
    expect(total.forecast.projected_bytes).toBeGreaterThan(0);
    expect(total.forecast.over_limit).toBe(false);
    expect(total.triggered).toEqual([]);

    const download = demoNetworkBudgetStatus(
      settings({
        limit_bytes: 1000 * GB_BYTES,
        basis: "download",
        forecast_mode: "off",
      }),
      "2026-12-15",
    );
    expect(download.used_bytes).toBe(down);
    expect(download.forecast).toEqual({
      mode: "off",
      available: false,
      projected_bytes: null,
      over_limit: false,
      reason: "off",
    });
    const upload = demoNetworkBudgetStatus(
      settings({
        limit_bytes: 1000 * GB_BYTES,
        basis: "upload",
        forecast_mode: "off",
      }),
      "2026-12-15",
    );
    expect(upload.used_bytes).toBe(up);
    expect(upload.triggered).toEqual([]);
  });

  it("阈值提醒、预测触发与重置周期可演示", () => {
    const low = demoNetworkBudgetStatus(
      settings({
        limit_bytes: Math.ceil(GB_BYTES / 1024),
        forecast_mode: "off",
      }),
      "2026-12-15",
    );
    expect(low.triggered).toEqual(["80", "100"]);
    const lowBudget = settings({
      limit_bytes: Math.ceil(GB_BYTES / 1024),
      forecast_mode: "off",
    });
    const baseReport = demoNetworkReport(
      "2026-12-01",
      "2026-12-15",
      { mode: "auto", adapter: null },
      lowBudget,
    );
    expect(baseReport.budget.triggered).toEqual(["80", "100"]);
    const resetReport = demoNetworkReport(
      "2026-12-01",
      "2026-12-15",
      { mode: "auto", adapter: null },
      lowBudget,
      baseReport.budget.cycle_start,
    );
    expect(resetReport.budget.triggered).toEqual([]);
    const otherCycle = demoNetworkReport(
      "2026-12-01",
      "2026-12-15",
      { mode: "auto", adapter: null },
      lowBudget,
      "1999-01-01",
    );
    expect(otherCycle.budget.triggered).toEqual(["80", "100"]);

    const base = demoNetworkBudgetStatus(
      settings({ limit_bytes: 1000 * GB_BYTES, forecast_mode: "current_rate" }),
      "2026-12-15",
    );
    expect(base.forecast.available).toBe(true);
    const projected = base.forecast.projected_bytes;
    expect(projected).not.toBeNull();
    const limit = Math.floor(base.used_bytes * 1.5);
    expect(limit).toBeGreaterThan(base.used_bytes);
    expect(projected!).toBeGreaterThan(limit);
    const forecastStatus = demoNetworkBudgetStatus(
      settings({ limit_bytes: limit, forecast_mode: "current_rate" }),
      "2026-12-15",
    );
    expect(forecastStatus.used_percent).toBeLessThan(80);
    expect(forecastStatus.forecast.over_limit).toBe(true);
    expect(forecastStatus.triggered).toEqual(["forecast"]);
  });

  it("稀疏数据不预测，关闭预算不触发", () => {
    const dayOne = demoNetworkBudgetStatus(
      settings({ limit_bytes: 1000 * GB_BYTES, forecast_mode: "rolling7" }),
      "2026-12-01",
    );
    expect(dayOne.elapsed_days).toBe(1);
    expect(dayOne.forecast.available).toBe(false);
    expect(dayOne.forecast.projected_bytes).toBeNull();
    expect(dayOne.forecast.reason).toBe("insufficient_data");
    expect(dayOne.triggered).toEqual([]);

    const rateDayOne = demoNetworkBudgetStatus(
      settings({ limit_bytes: 1000 * GB_BYTES, forecast_mode: "current_rate" }),
      "2026-12-01",
    );
    expect(rateDayOne.forecast.available).toBe(false);
    expect(rateDayOne.forecast.reason).toBe("insufficient_data");

    const disabled = demoNetworkBudgetStatus(
      settings({ enabled: false, limit_bytes: 1, forecast_mode: "rolling7" }),
      "2026-12-15",
    );
    expect(disabled.triggered).toEqual([]);
    expect(disabled.forecast.available).toBe(false);
    expect(disabled.forecast.reason).toBe("disabled");
    expect(disabled.forecast.projected_bytes).toBeNull();
  });

  it("演示报告携带默认月度预算状态", () => {
    const report = demoNetworkReport("2026-12-21", "2026-12-27");
    expect(report.budget.enabled).toBe(true);
    expect(report.budget.limit_bytes).toBe(DEMO_NETWORK_BUDGET.limit_bytes);
    expect(report.budget.forecast_mode).toBe("rolling7");
    expect(report.budget.cycle_start_day).toBe(1);
    expect(report.budget.forecast.available).toBe(true);
    expect(demoNetworkReport("2026-12-21", "2026-12-27")).toEqual(report);
  });
});

describe("网络演示数据", () => {
  it("同一天生成确定且正数的上下行流量", () => {
    const a = demoNetworkDay("2026-12-23");
    const b = demoNetworkDay("2026-12-23");
    expect(a).toEqual(b);
    expect(a.date).toBe("2026-12-23");
    expect(a.down_bytes).toBeGreaterThan(a.up_bytes);
    expect(a.up_bytes).toBeGreaterThan(0);
    expect(demoNetworkDay("2026-12-24")).not.toEqual(a);
  });

  it("演示报表按所选时段逐日生成并保持合计自洽", () => {
    const start = "2026-12-21";
    const end = "2026-12-27";
    const report = demoNetworkReport(start, end);
    expect(report.start).toBe(start);
    expect(report.end).toBe(end);
    expect(report.days).toHaveLength(7);
    expect(report.days[0].date).toBe(start);
    expect(report.days[6].date).toBe(end);
    const sums = sumTraffic(report.days);
    expect(report.range_up_bytes).toBe(sums.up_bytes);
    expect(report.range_down_bytes).toBe(sums.down_bytes);
    expect(report.today.date).toBe(dateKey(new Date()));
    expect(report.month.month).toBe(report.today.date.slice(0, 7));
    expect(report.month.up_bytes).toBeGreaterThan(0);
    expect(report.month.down_bytes).toBeGreaterThan(0);
    expect(report.total.up_bytes).toBeGreaterThanOrEqual(sums.up_bytes);
    expect(report.total.down_bytes).toBeGreaterThanOrEqual(sums.down_bytes);
    expect(report.enabled).toBe(true);
    expect(report.sampling).toBe(true);
    expect(report.paused).toBe(false);
    expect(report.live.today_date).toBe(report.today.date);
    expect(report.live.today_up_bytes).toBe(report.today.up_bytes);
    expect(report.live.today_down_bytes).toBe(report.today.down_bytes);
    expect(report.interfaces.map((item) => item.name)).toEqual([
      "WLAN",
      "以太网",
      "VPN 隧道",
    ]);
    expect(report.interfaces.some((item) => !item.is_up)).toBe(true);
    expect(report.interfaces.some((item) => !item.is_hardware)).toBe(true);
    expect(demoNetworkReport(start, end)).toEqual(report);
  });

  it("演示报表累计只统计到今天的最近 120 天，不包含未来日期", () => {
    const today = dateKey(new Date());
    const report = demoNetworkReport(shiftDate(today, -3), today);
    let expectedUp = 0;
    let expectedDown = 0;
    for (
      let cursor = shiftDate(today, -119), guard = 0;
      cursor <= today && guard < 120;
      cursor = shiftDate(cursor, 1), guard += 1
    ) {
      const row = demoNetworkDay(cursor);
      expectedUp += row.up_bytes;
      expectedDown += row.down_bytes;
    }
    expect(report.total.up_bytes).toBe(expectedUp);
    expect(report.total.down_bytes).toBe(expectedDown);
  });

  it("演示报表 366 天保留每日序列，超过一年只返回汇总数据", () => {
    const year = demoNetworkReport("2024-01-01", "2024-12-31");
    expect(year.start).toBe("2024-01-01");
    expect(year.days).toHaveLength(366);
    const sums = sumTraffic(year.days);
    expect(year.range_up_bytes).toBe(sums.up_bytes);
    expect(year.range_down_bytes).toBe(sums.down_bytes);

    const report = demoNetworkReport("2010-01-01", "2025-12-31");
    expect(report.start).toBe("2024-01-01");
    expect(report.end).toBe("2025-12-31");
    expect(report.days).toEqual([]);
    // Range totals still cover 2024-01-01 through 2025-12-31 (731 days).
    let expectedUp = 0;
    let expectedDown = 0;
    let cursor = "2024-01-01";
    while (cursor <= "2025-12-31") {
      const row = demoNetworkDay(cursor);
      expectedUp += row.up_bytes;
      expectedDown += row.down_bytes;
      const next = shiftDate(cursor, 1);
      if (next <= cursor) break;
      cursor = next;
    }
    expect(report.range_up_bytes).toBe(expectedUp);
    expect(report.range_down_bytes).toBe(expectedDown);
    expect(report.total.up_bytes).toBeGreaterThanOrEqual(expectedUp);
    expect(report.total.down_bytes).toBeGreaterThanOrEqual(expectedDown);
  });

  it("演示报表在数据窗口之前返回空时段并保留所选开始日", () => {
    const report = demoNetworkReport("2010-01-01", "2010-12-31");
    expect(report.start).toBe("2010-01-01");
    expect(report.end).toBe("2010-12-31");
    expect(report.days).toEqual([]);
    expect(report.range_up_bytes).toBe(0);
    expect(report.range_down_bytes).toBe(0);
  });

  it("演示网卡选择改变实时速率与回显策略", () => {
    const start = "2026-12-21";
    const end = "2026-12-27";
    const auto = demoNetworkReport(start, end);
    expect(auto.selection).toEqual({ mode: "auto", adapter: null });
    expect(auto.live.down_bytes_per_sec).toBe(1_480_000);
    expect(auto.live.up_bytes_per_sec).toBe(96_000);

    const all = demoNetworkReport(start, end, { mode: "all", adapter: null });
    expect(all.selection).toEqual({ mode: "all", adapter: null });
    expect(all.live.down_bytes_per_sec).toBe(1_480_000 + 1_120_000);
    expect(all.live.up_bytes_per_sec).toBe(96_000 + 144_000);

    const offline = demoNetworkReport(start, end, {
      mode: "specific",
      adapter: "{demo-eth}",
    } satisfies NetworkSelection);
    expect(offline.selection).toEqual({
      mode: "specific",
      adapter: "{demo-eth}",
    });
    expect(offline.live.down_bytes_per_sec).toBe(0);
    expect(offline.live.up_bytes_per_sec).toBe(0);

    const tunnel = demoNetworkReport(start, end, {
      mode: "specific",
      adapter: "{demo-tun}",
    });
    expect(tunnel.live.down_bytes_per_sec).toBe(1_120_000);
    expect(tunnel.live.up_bytes_per_sec).toBe(144_000);
  });
});
