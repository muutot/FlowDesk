import { isValidDateKey, shiftDate } from "./lib";
import type {
  NetworkDaily,
  NetworkInterfaceInfo,
  NetworkLive,
  NetworkReport,
  NetworkSelection,
} from "./types";

const BYTE_UNITS = ["B", "KB", "MB", "GB", "TB", "PB"] as const;

/** Binary (1024-based) byte size, matching how Windows reports traffic. */
export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < BYTE_UNITS.length - 1) {
    value /= 1024;
    unit += 1;
  }
  if (unit === 0) return `${Math.round(value)} B`;
  const digits = value >= 100 ? 0 : value >= 10 ? 1 : 2;
  return `${value.toFixed(digits)} ${BYTE_UNITS[unit]}`;
}

export function formatRate(bytesPerSec: number): string {
  if (!Number.isFinite(bytesPerSec) || bytesPerSec <= 0) return "0 B/s";
  return `${formatBytes(bytesPerSec)}/s`;
}

/** Link speed is advertised in bits per second with decimal prefixes. */
export function formatLinkSpeed(bitsPerSec: number): string {
  if (!Number.isFinite(bitsPerSec) || bitsPerSec <= 0) return "—";
  if (bitsPerSec >= 1_000_000_000) {
    const gbps = bitsPerSec / 1_000_000_000;
    return `${gbps >= 10 ? gbps.toFixed(0) : gbps.toFixed(1)} Gbps`;
  }
  if (bitsPerSec >= 1_000_000) {
    const mbps = bitsPerSec / 1_000_000;
    return `${mbps >= 100 ? mbps.toFixed(0) : mbps.toFixed(1)} Mbps`;
  }
  if (bitsPerSec >= 1_000) {
    return `${(bitsPerSec / 1_000).toFixed(0)} Kbps`;
  }
  return `${Math.round(bitsPerSec)} bps`;
}

/** One row per calendar day in `[start, end]`, filling missing days with 0. */
export function fillNetworkDays(
  start: string,
  end: string,
  days: NetworkDaily[],
): NetworkDaily[] {
  if (!isValidDateKey(start) || !isValidDateKey(end) || start > end) return [];
  const byDate = new Map(days.map((row) => [row.date, row]));
  const out: NetworkDaily[] = [];
  let cursor = start;
  // Ranges are unbounded; stop if a malformed date or the 9999-12-31
  // boundary would make `shiftDate` stop advancing.
  while (cursor <= end) {
    const row = byDate.get(cursor);
    out.push(row ? { ...row } : { date: cursor, up_bytes: 0, down_bytes: 0 });
    if (cursor >= end) break;
    const next = shiftDate(cursor, 1);
    if (next <= cursor) break;
    cursor = next;
  }
  return out;
}

export function sumTraffic(days: NetworkDaily[]): {
  up_bytes: number;
  down_bytes: number;
} {
  let up = 0;
  let down = 0;
  for (const row of days) {
    up += row.up_bytes;
    down += row.down_bytes;
  }
  return { up_bytes: up, down_bytes: down };
}

export const AUTO_OPTION = "auto";
export const ALL_OPTION = "all";
export const SPECIFIC_PREFIX = "if:";

export function selectionOption(selection: NetworkSelection): string {
  if (selection.mode === "specific" && selection.adapter) {
    return SPECIFIC_PREFIX + selection.adapter;
  }
  return selection.mode === "all" ? ALL_OPTION : AUTO_OPTION;
}

export function optionSelection(value: string): NetworkSelection {
  if (value === ALL_OPTION) return { mode: "all", adapter: null };
  if (value.startsWith(SPECIFIC_PREFIX)) {
    const adapter = value.slice(SPECIFIC_PREFIX.length);
    if (adapter) return { mode: "specific", adapter };
  }
  return { mode: "auto", adapter: null };
}

export function adapterLabel(item: NetworkInterfaceInfo): string {
  const name = item.name || item.description || item.id;
  const desc =
    item.description && item.description !== name
      ? ` · ${item.description}`
      : "";
  const state = item.is_up ? "" : "（未连接）";
  return `${name}${desc}${state}`;
}

export function networkAdapterOptions(
  interfaces: NetworkInterfaceInfo[],
): { value: string; label: string }[] {
  return [
    { value: AUTO_OPTION, label: "自动选择（优先物理网卡）" },
    { value: ALL_OPTION, label: "全部已连接网卡" },
    ...interfaces.map((item) => ({
      value: SPECIFIC_PREFIX + item.id,
      label: adapterLabel(item),
    })),
  ];
}

export function selectionLabel(
  selection: NetworkSelection,
  interfaces: NetworkInterfaceInfo[],
): string {
  if (selection.mode === "all") return "全部已连接网卡";
  if (selection.mode === "specific" && selection.adapter) {
    const item = interfaces.find((i) => i.id === selection.adapter);
    return item ? adapterLabel(item) : "所选网卡当前不可用";
  }
  return "自动选择";
}

/**
 * Overlay live today totals/speeds onto the last fetched report so the current
 * day updates every second while historical days only change on refetch.
 * When the live tick belongs to a different date (midnight rollover before the
 * report is refetched) only the live block is replaced.
 */
export function withLiveToday(
  report: NetworkReport,
  live: NetworkLive | null | undefined,
): NetworkReport {
  if (!live) return report;
  if (live.today_date !== report.today.date) {
    return { ...report, live };
  }
  const old = report.today;
  const today: NetworkDaily = {
    date: live.today_date,
    up_bytes: live.today_up_bytes,
    down_bytes: live.today_down_bytes,
  };
  const deltaUp = today.up_bytes - old.up_bytes;
  const deltaDown = today.down_bytes - old.down_bytes;
  const hasRow = report.days.some((row) => row.date === today.date);
  const inRange = today.date >= report.start && today.date <= report.end;
  const days = hasRow
    ? report.days.map((row) => (row.date === today.date ? today : row))
    : report.days;
  const sameMonth = today.date.startsWith(report.month.month);
  return {
    ...report,
    days,
    today,
    range_up_bytes: Math.max(
      0,
      report.range_up_bytes + (inRange ? deltaUp : 0),
    ),
    range_down_bytes: Math.max(
      0,
      report.range_down_bytes + (inRange ? deltaDown : 0),
    ),
    month: {
      ...report.month,
      up_bytes: Math.max(0, report.month.up_bytes + (sameMonth ? deltaUp : 0)),
      down_bytes: Math.max(
        0,
        report.month.down_bytes + (sameMonth ? deltaDown : 0),
      ),
    },
    total: {
      up_bytes: Math.max(0, report.total.up_bytes + deltaUp),
      down_bytes: Math.max(0, report.total.down_bytes + deltaDown),
    },
    live,
  };
}

/**
 * Daily detail rows: only dates with traffic inside the effective range,
 * newest first, with today's live totals folded in. Unlike the chart helper
 * it never zero-fills the full range, so over-year ranges stay cheap.
 */
export function networkTableDays(
  report: NetworkReport,
  live: NetworkLive | null | undefined,
): NetworkDaily[] {
  const merged = withLiveToday(report, live);
  const byDate = new Map(merged.days.map((row) => [row.date, row]));
  if (
    merged.today.date >= merged.start &&
    merged.today.date <= merged.end &&
    (merged.today.up_bytes > 0 || merged.today.down_bytes > 0)
  ) {
    byDate.set(merged.today.date, merged.today);
  }
  return [...byDate.values()]
    .filter((row) => row.date >= merged.start && row.date <= merged.end)
    .filter((row) => row.up_bytes > 0 || row.down_bytes > 0)
    .sort((a, b) => (a.date < b.date ? 1 : a.date > b.date ? -1 : 0));
}

/** Chart rows for `[start, end]` with today's live totals folded in. */
export function networkChartDays(
  report: NetworkReport,
  live: NetworkLive | null | undefined,
): NetworkDaily[] {
  const merged = withLiveToday(report, live);
  const filled = fillNetworkDays(report.start, report.end, merged.days);
  return filled.map((row) =>
    row.date === merged.today.date ? merged.today : row,
  );
}

export type NetworkChartPoint = {
  date: string;
  label: string;
  down: number;
  up: number;
};

/**
 * Today's live row when it differs from the report snapshot. Returns null for
 * missing live data, a midnight rollover (different date), or unchanged totals
 * so callers can reuse their base rows by reference.
 */
function changedLiveToday(
  reportToday: NetworkDaily | null | undefined,
  live: NetworkLive | null | undefined,
): NetworkDaily | null {
  if (!reportToday || !live) return null;
  if (live.today_date !== reportToday.date) return null;
  if (
    live.today_up_bytes === reportToday.up_bytes &&
    live.today_down_bytes === reportToday.down_bytes
  ) {
    return null;
  }
  return {
    date: live.today_date,
    up_bytes: live.today_up_bytes,
    down_bytes: live.today_down_bytes,
  };
}

/** Scalar totals with today's live delta folded in without rebuilding days. */
export function networkLiveTotals(
  report: NetworkReport,
  live: NetworkLive | null | undefined,
): {
  range_up_bytes: number;
  range_down_bytes: number;
  total_up_bytes: number;
  total_down_bytes: number;
} {
  const today = changedLiveToday(report.today, live);
  if (!today) {
    return {
      range_up_bytes: report.range_up_bytes,
      range_down_bytes: report.range_down_bytes,
      total_up_bytes: report.total.up_bytes,
      total_down_bytes: report.total.down_bytes,
    };
  }
  const deltaUp = today.up_bytes - report.today.up_bytes;
  const deltaDown = today.down_bytes - report.today.down_bytes;
  const inRange = today.date >= report.start && today.date <= report.end;
  return {
    range_up_bytes: Math.max(
      0,
      report.range_up_bytes + (inRange ? deltaUp : 0),
    ),
    range_down_bytes: Math.max(
      0,
      report.range_down_bytes + (inRange ? deltaDown : 0),
    ),
    total_up_bytes: Math.max(0, report.total.up_bytes + deltaUp),
    total_down_bytes: Math.max(0, report.total.down_bytes + deltaDown),
  };
}

/**
 * Patch today's chart point from live totals, reusing the base array (and all
 * other point objects) when nothing changed. Base points must already contain
 * the report snapshot for today, as produced by `networkChartDays(report, null)`.
 */
export function overlayNetworkChartToday(
  points: NetworkChartPoint[],
  reportToday: NetworkDaily | null | undefined,
  live: NetworkLive | null | undefined,
): NetworkChartPoint[] {
  const today = changedLiveToday(reportToday, live);
  if (!today) return points;
  const index = points.findIndex((point) => point.date === today.date);
  if (index === -1) return points;
  const point = points[index];
  if (point.down === today.down_bytes && point.up === today.up_bytes) {
    return points;
  }
  const next = points.slice();
  next[index] = {
    ...point,
    down: today.down_bytes,
    up: today.up_bytes,
  };
  return next;
}

/**
 * Patch today's daily-detail row from live totals. Keeps the base array when
 * unchanged, inserts/removes today's row as its visibility changes, and shares
 * every untouched row object so only today's entry is replaced.
 */
export function overlayNetworkTableToday(
  rows: NetworkDaily[],
  report: NetworkReport | null,
  live: NetworkLive | null | undefined,
): NetworkDaily[] {
  if (!report) return rows;
  const today = changedLiveToday(report.today, live);
  if (!today) return rows;
  if (today.date < report.start || today.date > report.end) return rows;
  const visible = today.up_bytes > 0 || today.down_bytes > 0;
  const index = rows.findIndex((row) => row.date === today.date);
  if (!visible) {
    if (index === -1) return rows;
    const next = rows.slice();
    next.splice(index, 1);
    return next;
  }
  if (index !== -1) {
    const row = rows[index];
    if (
      row.up_bytes === today.up_bytes &&
      row.down_bytes === today.down_bytes
    ) {
      return rows;
    }
    const next = rows.slice();
    next[index] = today;
    return next;
  }
  const next = rows.slice();
  const at = next.findIndex((row) => row.date < today.date);
  if (at === -1) next.push(today);
  else next.splice(at, 0, today);
  return next;
}

/** Which live sample the status text should describe. */
export function networkStatusLabel(input: {
  enabled: boolean;
  sampling: boolean;
  paused: boolean;
  captureEnabled?: boolean;
}): string {
  if (!input.enabled) return "网络流量采集已在配置中关闭";
  if (input.captureEnabled === false) return "隔离验证模式 · 未启动网络采样";
  if (input.paused) return "采集已暂停";
  if (!input.sampling) return "网络采样器未运行";
  return "正在采集";
}
