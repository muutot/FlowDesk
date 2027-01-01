import {
  dateKey,
  DEMO_DATA_START,
  demoDataEnd,
  effectiveDemoStart,
  isOverOneYear,
  rangeDayCount,
  shiftDate,
} from "./lib";
import { budgetCycleRange } from "./network";
import type {
  NetworkBudgetBasis,
  NetworkBudgetSettings,
  NetworkBudgetStatus,
  NetworkDaily,
  NetworkInterfaceInfo,
  NetworkLive,
  NetworkReport,
  NetworkSelection,
} from "./types";

/** Deterministic pseudo-random for demo fixtures (same date => same data). */
function seedRandom(seed: string): number {
  let h = 2166136261;
  for (let i = 0; i < seed.length; i += 1) {
    h ^= seed.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  h = Math.imul(h ^ (h >>> 15), 2246822507);
  h = Math.imul(h ^ (h >>> 13), 3266489909);
  return ((h ^= h >>> 16) >>> 0) / 4294967296;
}

const MB = 1024 * 1024;

/** One synthetic day of traffic: busier on weekdays, quiet on weekends. */
export function demoNetworkDay(date: string): NetworkDaily {
  const weekday = new Date(date + "T12:00:00").getDay();
  const weekend = weekday === 0 || weekday === 6;
  const scale = weekend ? 0.6 : 1;
  const down = Math.round(
    (320 * MB + seedRandom("net-down-" + date) * 2300 * MB) * scale,
  );
  const up = Math.round(
    (26 * MB + seedRandom("net-up-" + date) * 150 * MB) * scale,
  );
  return { date, up_bytes: up, down_bytes: down };
}

const DEMO_INTERFACES: NetworkInterfaceInfo[] = [
  {
    id: "{demo-wlan}",
    name: "WLAN",
    description: "Intel(R) Wi-Fi 6 AX201 160MHz",
    if_type: 71,
    is_up: true,
    is_hardware: true,
    link_speed_bps: 866_500_000,
    in_octets: 184_320_000_000,
    out_octets: 12_480_000_000,
    down_bytes_per_sec: 1_480_000,
    up_bytes_per_sec: 96_000,
  },
  {
    id: "{demo-eth}",
    name: "以太网",
    description: "Realtek PCIe GbE Family Controller",
    if_type: 6,
    is_up: false,
    is_hardware: true,
    link_speed_bps: 1_000_000_000,
    in_octets: 94_100_000_000,
    out_octets: 6_200_000_000,
    down_bytes_per_sec: 0,
    up_bytes_per_sec: 0,
  },
  {
    id: "{demo-tun}",
    name: "VPN 隧道",
    description: "Demo TUN Virtual Adapter",
    if_type: 53,
    is_up: true,
    is_hardware: false,
    link_speed_bps: 10_000_000_000,
    in_octets: 31_000_000_000,
    out_octets: 4_900_000_000,
    down_bytes_per_sec: 1_120_000,
    up_bytes_per_sec: 144_000,
  },
];

function demoRates(selection: NetworkSelection): {
  down: number;
  up: number;
} {
  if (selection.mode === "all") {
    return DEMO_INTERFACES.filter((item) => item.is_up).reduce(
      (sum, item) => ({
        down: sum.down + item.down_bytes_per_sec,
        up: sum.up + item.up_bytes_per_sec,
      }),
      { down: 0, up: 0 },
    );
  }
  if (selection.mode === "specific" && selection.adapter) {
    const item = DEMO_INTERFACES.find((i) => i.id === selection.adapter);
    return {
      down: item?.down_bytes_per_sec ?? 0,
      up: item?.up_bytes_per_sec ?? 0,
    };
  }
  const wlan = DEMO_INTERFACES[0];
  return { down: wlan.down_bytes_per_sec, up: wlan.up_bytes_per_sec };
}

function demoLive(
  selection: NetworkSelection,
  today: NetworkDaily,
): NetworkLive {
  const rates = demoRates(selection);
  return {
    up_bytes_per_sec: rates.up,
    down_bytes_per_sec: rates.down,
    today_date: today.date,
    today_up_bytes: today.up_bytes,
    today_down_bytes: today.down_bytes,
    at_ms: 0,
    paused: false,
    enabled: true,
    sampling: true,
    error: null,
  };
}

export const DEMO_NETWORK_BUDGET: NetworkBudgetSettings = {
  enabled: true,
  limit_bytes: 500 * 1024 ** 3,
  cycle_start_day: 1,
  basis: "total",
  forecast_mode: "rolling7",
};

function demoBudgetAmount(
  basis: NetworkBudgetBasis,
  day: NetworkDaily,
): number {
  if (basis === "download") return day.down_bytes;
  if (basis === "upload") return day.up_bytes;
  return day.up_bytes + day.down_bytes;
}

/**
 * Demo billing-cycle status mirroring the Rust budget state machine. Demo data
 * is static, so the derived threshold list reflects the current snapshot.
 */
export function demoNetworkBudgetStatus(
  settings: NetworkBudgetSettings,
  todayKey: string = dateKey(new Date()),
): NetworkBudgetStatus {
  const range = budgetCycleRange(settings.cycle_start_day, todayKey);
  const rows: NetworkDaily[] = [];
  for (
    let cursor = range.start, guard = 0;
    cursor <= todayKey && guard < 40;
    cursor = shiftDate(cursor, 1), guard += 1
  ) {
    rows.push(demoNetworkDay(cursor));
  }
  let up = 0;
  let down = 0;
  let used = 0;
  for (const row of rows) {
    up += row.up_bytes;
    down += row.down_bytes;
    used += demoBudgetAmount(settings.basis, row);
  }
  const limit = settings.limit_bytes;
  const remaining = Math.max(0, limit - used);
  const usedPercent = limit > 0 ? Math.floor((used * 100) / limit) : 0;
  const forecastMode = settings.forecast_mode;
  let available = false;
  let projected: number | null = null;
  let overLimit = false;
  let reason: string | null = null;
  if (!settings.enabled) {
    reason = "disabled";
  } else if (forecastMode === "off") {
    reason = "off";
  } else {
    const active = (items: NetworkDaily[]) =>
      items.filter((row) => demoBudgetAmount(settings.basis, row) > 0).length;
    if (forecastMode === "rolling7") {
      const offsetStart = shiftDate(todayKey, -6);
      const windowStart = offsetStart < range.start ? range.start : offsetStart;
      const windowRows = rows.filter(
        (row) => row.date >= windowStart && row.date <= todayKey,
      );
      const windowDays = Math.max(1, rangeDayCount(windowStart, todayKey));
      if (windowDays >= 2 && active(windowRows) >= 2) {
        const windowSum = windowRows.reduce(
          (sum, row) => sum + demoBudgetAmount(settings.basis, row),
          0,
        );
        projected = Math.round((windowSum * range.daysInCycle) / windowDays);
        available = true;
      } else {
        reason = "insufficient_data";
      }
    } else if (range.elapsedDays >= 2 && active(rows) >= 2) {
      projected = Math.round((used * range.daysInCycle) / range.elapsedDays);
      available = true;
    } else {
      reason = "insufficient_data";
    }
    if (projected !== null) overLimit = limit > 0 && projected > limit;
  }
  const triggered: string[] = [];
  if (settings.enabled && limit > 0) {
    if (used * 100 >= limit * 80) triggered.push("80");
    if (used * 100 >= limit * 100) triggered.push("100");
    if (available && overLimit && used < limit) triggered.push("forecast");
  }
  return {
    ...settings,
    cycle_start: range.start,
    cycle_end: range.end,
    days_in_cycle: range.daysInCycle,
    elapsed_days: range.elapsedDays,
    up_bytes: up,
    down_bytes: down,
    used_bytes: used,
    remaining_bytes: remaining,
    used_percent: usedPercent,
    triggered,
    forecast: {
      mode: forecastMode,
      available,
      projected_bytes: projected,
      over_limit: overLimit,
      reason,
    },
  };
}

/**
 * Synthetic network traffic report for the demo preview: ~120 days of
 * deterministic history, a physical WLAN, an offline Ethernet port and a
 * virtual tunnel so the adapter picker and chart are both exercised.
 */
export function demoNetworkReport(
  start: string,
  end: string,
  selection: NetworkSelection = { mode: "auto", adapter: null },
  budget: NetworkBudgetSettings = DEMO_NETWORK_BUDGET,
  resetCycle: string | null = null,
): NetworkReport {
  const todayKey = dateKey(new Date());
  const today = demoNetworkDay(todayKey);
  const reportStart = effectiveDemoStart(start, end);
  const dataStart =
    reportStart < DEMO_DATA_START ? DEMO_DATA_START : reportStart;
  const dataLast = end < demoDataEnd() ? end : demoDataEnd();
  const dataDays: NetworkDaily[] = [];
  let rangeUp = 0;
  let rangeDown = 0;
  if (reportStart <= end && dataStart <= dataLast) {
    let cursor = dataStart;
    while (cursor <= dataLast) {
      const row = demoNetworkDay(cursor);
      dataDays.push(row);
      rangeUp += row.up_bytes;
      rangeDown += row.down_bytes;
      const next = shiftDate(cursor, 1);
      if (next <= cursor) break;
      cursor = next;
    }
  }

  const monthPrefix = todayKey.slice(0, 7);
  let monthUp = 0;
  let monthDown = 0;
  for (
    let cursor = monthPrefix + "-01", guard = 0;
    cursor <= todayKey && guard < 40;
    cursor = shiftDate(cursor, 1), guard += 1
  ) {
    const row = demoNetworkDay(cursor);
    monthUp += row.up_bytes;
    monthDown += row.down_bytes;
  }

  // All-time total: recent history through today plus every day in the
  // selected range. Never synthesize future days past today.
  const totals = new Map<string, NetworkDaily>();
  for (
    let cursor = shiftDate(todayKey, -119), guard = 0;
    cursor <= todayKey && guard < 120;
    cursor = shiftDate(cursor, 1), guard += 1
  ) {
    const row = demoNetworkDay(cursor);
    totals.set(row.date, row);
  }
  for (const row of dataDays) totals.set(row.date, row);
  let totalUp = 0;
  let totalDown = 0;
  for (const row of totals.values()) {
    totalUp += row.up_bytes;
    totalDown += row.down_bytes;
  }

  const budgetStatus = demoNetworkBudgetStatus(budget, todayKey);
  const shownBudget =
    resetCycle && resetCycle === budgetStatus.cycle_start
      ? { ...budgetStatus, triggered: [] }
      : budgetStatus;
  return {
    start: reportStart,
    end,
    // Over one year the report returns aggregate totals only, matching the
    // backend which skips the per-day series for long ranges.
    days: isOverOneYear(reportStart, end) ? [] : dataDays,
    range_up_bytes: rangeUp,
    range_down_bytes: rangeDown,
    today,
    month: { month: monthPrefix, up_bytes: monthUp, down_bytes: monthDown },
    total: { up_bytes: totalUp, down_bytes: totalDown },
    interfaces: DEMO_INTERFACES.map((item) => ({ ...item })),
    selection: {
      mode: selection.mode,
      adapter: selection.mode === "specific" ? selection.adapter : null,
    },
    live: demoLive(selection, today),
    enabled: true,
    sampling: true,
    paused: false,
    budget: shownBudget,
  };
}
