import {
  dateKey,
  DEMO_DATA_START,
  demoDataEnd,
  effectiveDemoStart,
  isOverOneYear,
  shiftDate,
} from "./lib";
import type {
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

/**
 * Synthetic network traffic report for the demo preview: ~120 days of
 * deterministic history, a physical WLAN, an offline Ethernet port and a
 * virtual tunnel so the adapter picker and chart are both exercised.
 */
export function demoNetworkReport(
  start: string,
  end: string,
  selection: NetworkSelection = { mode: "auto", adapter: null },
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
  };
}
