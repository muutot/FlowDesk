import type { Report, Period, Totals, Point, AppStat, Session } from "./types";
// Constructing Intl.NumberFormat is expensive and `number` is called hundreds
// of times per render; a single cached formatter is safe (it is immutable).
const numberFormatter = new Intl.NumberFormat("zh-CN");
export const number = (n: number) => numberFormatter.format(Math.round(n));
export const dateKey = (d: Date) =>
  [
    String(d.getFullYear()).padStart(4, "0"),
    String(d.getMonth() + 1).padStart(2, "0"),
    String(d.getDate()).padStart(2, "0"),
  ].join("-");
/** Strict YYYY-MM-DD calendar-date check for hand-entered ranges. */
export const isValidDateKey = (value: string): boolean => {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(value)) return false;
  const [y, m, d] = value.split("-").map(Number);
  if (y < 1 || y > 9999) return false;
  const date = new Date(0);
  date.setUTCFullYear(y, m - 1, d);
  return (
    date.getUTCFullYear() === y &&
    date.getUTCMonth() === m - 1 &&
    date.getUTCDate() === d
  );
};
const MIN_DATE_KEY = "0001-01-01";
/** 最多与前一等长时段比较、并生成每日序列的天数；超过则不比较、不显示趋势图。 */
export const MAX_COMPARE_DAYS = 366;
/** 演示数据窗口的最早日期；所选开始日早于它时收缩到该日期。 */
export const DEMO_DATA_START = "2024-01-01";
export const rangeDayCount = (start: string, end: string) =>
  Math.round(
    (new Date(end + "T12:00:00").getTime() -
      new Date(start + "T12:00:00").getTime()) /
      86400000,
  ) + 1;
export const isOverOneYear = (start: string, end: string): boolean =>
  isValidDateKey(start) &&
  isValidDateKey(end) &&
  start <= end &&
  rangeDayCount(start, end) > MAX_COMPARE_DAYS;
/**
 * 分钟明细（活跃时长、按小时统计等）相对所选时段的覆盖情况。日统计有完整
 * 历史，分钟明细从 `minute_activity` 的最早日期起才有记录。
 */
export type MinuteCoverage =
  | { kind: "full"; from: string }
  | { kind: "partial"; from: string }
  | { kind: "none"; from: string | null };
export const minuteCoverage = (report: Report): MinuteCoverage => {
  const from = report.current.activity.coverage_start;
  if (!from) return { kind: "none", from: null };
  if (from > report.end) return { kind: "none", from };
  if (from > report.start) return { kind: "partial", from };
  return { kind: "full", from };
};
/** 自定义统计时段：合法日期、开始不晚于结束、结束不晚于今天；跨度不限。 */
export const isValidCustomRange = (
  start: string,
  end: string,
  today: string,
): boolean =>
  isValidDateKey(start) && isValidDateKey(end) && start <= end && end <= today;
export const shiftDate = (date: string, days: number) => {
  const d = new Date(date + "T12:00:00");
  d.setDate(d.getDate() + days);
  return dateKey(d);
};
/** 可比较的等长前一时段；超过一年或前一时段早于 0001-01-01 时返回 null。 */
export const previousRange = (
  start: string,
  end: string,
): { start: string; end: string } | null => {
  if (!isValidDateKey(start) || !isValidDateKey(end) || start > end) {
    return null;
  }
  const days = rangeDayCount(start, end);
  if (days < 1 || days > MAX_COMPARE_DAYS) return null;
  const previousStart = shiftDate(start, -days);
  if (previousStart < MIN_DATE_KEY) return null;
  return { start: previousStart, end: shiftDate(start, -1) };
};
/** 本周起始（周一，本机时区）。date 为 YYYY-MM-DD。 */
export const startOfWeek = (date: string) => {
  const d = new Date(date + "T12:00:00");
  const day = d.getDay(); // 0=周日
  d.setDate(d.getDate() - (day === 0 ? 6 : day - 1));
  return dateKey(d);
};
/** 本月起始（1 号，本机时区）。date 为 YYYY-MM-DD。 */
export const startOfMonth = (date: string) => date.slice(0, 7) + "-01";

/** 前台时长页专属的日/周/月/年四维时段（与全局快捷筛选器相互独立）。 */
export type FgPreset = "day" | "week" | "month" | "year";
export const FG_PRESETS: FgPreset[] = ["day", "week", "month", "year"];
export const fgPresetLabel = (preset: FgPreset) =>
  ({ day: "日", week: "周", month: "月", year: "年" })[preset];

const endOfMonth = (date: string) => {
  const d = new Date(date + "T12:00:00");
  return dateKey(new Date(d.getFullYear(), d.getMonth() + 1, 0));
};
const clampFuture = (date: string, today: string) =>
  date > today ? today : date;

/** 前台页时段区间：周一周起始、月初 1 号、年初 1 号，结尾不超过今天。 */
export const fgPresetRange = (
  preset: FgPreset,
  date: string,
  today: string,
): { start: string; end: string } => {
  switch (preset) {
    case "day":
      return { start: date, end: date };
    case "week": {
      const start = startOfWeek(date);
      return { start, end: clampFuture(shiftDate(start, 6), today) };
    }
    case "month":
      return {
        start: startOfMonth(date),
        end: clampFuture(endOfMonth(date), today),
      };
    case "year":
      return {
        start: date.slice(0, 4) + "-01-01",
        end: clampFuture(date.slice(0, 4) + "-12-31", today),
      };
  }
};

/** 午夜翻日时：仅当锚点仍停在旧「今天」才跟随到新一天，手动翻页保持不变。 */
export const followTodayAnchor = (
  anchor: string,
  previousToday: string,
  today: string,
): string => (anchor === previousToday ? today : anchor);

/** 前台页时段平移：anchor 平移一个周期（月按日历平移并钳制月末）。 */
export const shiftFgAnchor = (
  preset: FgPreset,
  date: string,
  steps: number,
): string => {
  const d = new Date(date + "T12:00:00");
  if (preset === "day") d.setDate(d.getDate() + steps);
  else if (preset === "week") d.setDate(d.getDate() + 7 * steps);
  else if (preset === "month") {
    const day = d.getDate();
    d.setDate(1);
    d.setMonth(d.getMonth() + steps);
    d.setDate(
      Math.min(day, new Date(d.getFullYear(), d.getMonth() + 1, 0).getDate()),
    );
  } else d.setFullYear(d.getFullYear() + steps);
  return dateKey(d);
};

/** 前台页当前时段的可读标签（周标签同年省略年份）。 */
export const fgRangeLabel = (preset: FgPreset, start: string, end: string) => {
  const dot = (d: string) => d.replaceAll("-", ".");
  if (preset === "day") return dot(start);
  if (preset === "month") return start.slice(0, 7).replace("-", ".");
  if (preset === "year") return start.slice(0, 4) + " 年";
  return start.slice(0, 4) === end.slice(0, 4)
    ? `${dot(start).slice(5)} – ${dot(end).slice(5)}`
    : `${dot(start)} – ${dot(end)}`;
};

/** 统计时段快捷筛选器。preset 存标识而非天数，避免与固定天数混淆。 */
export type RangePreset = "day" | "week" | "month" | "7d" | "30d" | "custom";
export const RANGE_PRESETS: RangePreset[] = [
  "day",
  "week",
  "month",
  "7d",
  "30d",
];
export const presetLabel = (preset: RangePreset) =>
  ({
    day: "今天",
    week: "本周",
    month: "本月",
    "7d": "近 7 天",
    "30d": "近 30 天",
    custom: "自定义",
  })[preset];
/** 悬浮总览时段切换的紧凑标签：去掉“近”字，保证最小宽度下按钮单行显示。 */
export const compactPresetLabel = (preset: RangePreset) =>
  preset === "7d" ? "7 天" : preset === "30d" ? "30 天" : presetLabel(preset);
/** 由预设和「今天」算出区间 [start, end]；自定义返回 null。 */
export const presetRange = (
  preset: RangePreset,
  today: string,
): { start: string; end: string } | null => {
  switch (preset) {
    case "day":
      return { start: today, end: today };
    case "week":
      return { start: startOfWeek(today), end: today };
    case "month":
      return { start: startOfMonth(today), end: today };
    case "7d":
      return { start: shiftDate(today, -6), end: today };
    case "30d":
      return { start: shiftDate(today, -29), end: today };
    default:
      return null;
  }
};
/** 工作台未保存默认时段时的回退值（沿用原有默认）。 */
export const DEFAULT_RANGE_PRESET: RangePreset = "7d";
/** 悬浮总览未保存默认时段时的回退值（沿用原有默认）。 */
export const PANEL_DEFAULT_RANGE_PRESET: RangePreset = "day";
/** 默认统计时段的本地存储键。 */
export const DEFAULT_RANGE_STORAGE_KEY = "flowdesk-default-range";

/**
 * 读取保存的默认统计时段。只接受快捷预设（不含 custom）；缺失、损坏或未知
 * 值返回 null。
 */
export const readDefaultRangePreset = (
  storage: Pick<Storage, "getItem">,
): RangePreset | null => {
  const raw = storage.getItem(DEFAULT_RANGE_STORAGE_KEY);
  return raw && (RANGE_PRESETS as readonly string[]).includes(raw)
    ? (raw as RangePreset)
    : null;
};

/** 保存默认统计时段；只接受快捷预设，自定义区间不会成为默认。 */
export const writeDefaultRangePreset = (
  storage: Pick<Storage, "setItem">,
  preset: RangePreset,
) => {
  if ((RANGE_PRESETS as readonly string[]).includes(preset))
    storage.setItem(DEFAULT_RANGE_STORAGE_KEY, preset);
};

/**
 * 启动时的默认统计时段：悬浮总览保持默认今天，不读取保存值；工作台使用
 * 已保存的快捷预设，未设置时回退近 7 天。
 */
export const resolveDefaultRangePreset = (
  saved: RangePreset | null,
  panelMode: boolean,
): RangePreset =>
  panelMode ? PANEL_DEFAULT_RANGE_PRESET : (saved ?? DEFAULT_RANGE_PRESET);
export const duration = (s: number) =>
  s >= 3600
    ? (s / 3600).toFixed(1) + " 小时"
    : s >= 60
      ? Math.round(s / 60) + " 分钟"
      : Math.round(s) + " 秒";
export const delta = (now: number, prev: number) =>
  prev === 0 ? null : ((now - prev) / prev) * 100;
export const appName = (a: string) =>
  a
    .replace(/\.exe$/i, "")
    .replace(/^code$/i, "Visual Studio Code")
    .replace(/^msedge$/i, "Microsoft Edge")
    .replace(/^chrome$/i, "Google Chrome")
    .replace(/^flowdesk-desktop$/i, "FlowDesk");
export const classify = (counts: Record<string, number>): Totals =>
  Object.entries(counts).reduce(
    (t, [k, v]) => {
      t[
        k.startsWith("m_scroll_")
          ? "scrolls"
          : k.startsWith("m_")
            ? "clicks"
            : "keys"
      ] += v;
      t.total += v;
      return t;
    },
    { keys: 0, clicks: 0, scrolls: 0, total: 0 },
  );
export const keyboardEntries = (counts: Record<string, number>) =>
  Object.entries(counts)
    .filter(([k]) => !k.startsWith("m_"))
    .sort((a, b) => b[1] - a[1]);

const HEAT_STOPS = [
  { at: 0, rgb: [40, 47, 62] },
  { at: 0.28, rgb: [58, 88, 122] },
  { at: 0.55, rgb: [60, 108, 96] },
  { at: 0.78, rgb: [148, 118, 58] },
  { at: 1, rgb: [160, 72, 62] },
] as const;

export function heatRgb(value: number, max: number) {
  const t = max > 0 ? Math.pow(Math.min(value / max, 1), 0.55) : 0;
  const upperIndex = Math.max(
    1,
    HEAT_STOPS.findIndex((stop) => t <= stop.at),
  );
  const lower = HEAT_STOPS[upperIndex - 1];
  const upper = HEAT_STOPS[upperIndex] ?? HEAT_STOPS.at(-1)!;
  const span = upper.at - lower.at || 1;
  const amount = Math.min(1, Math.max(0, (t - lower.at) / span));
  const rgb = lower.rgb.map((channel, index) =>
    Math.round(channel + (upper.rgb[index] - channel) * amount),
  );
  return rgb.join(" ");
}

export type AppInsight = AppStat & {
  scrolls: number;
  active_seconds: number;
  share: number;
  active_share: number;
  journal_inputs: number;
  inputs_per_minute: number;
};

export function appInsights(period: Period): AppInsight[] {
  const activity = new Map(period.activity.apps.map((app) => [app.app, app]));
  const inputTotal = period.apps.reduce((sum, app) => sum + app.total, 0);
  const activeTotal = period.activity.apps.reduce(
    (sum, app) => sum + app.active_seconds,
    0,
  );
  return period.apps
    .map((app) => {
      const detail = activity.get(app.app);
      const activeSeconds = detail?.active_seconds ?? 0;
      // Intensity uses the journal's own event counts, not the daily
      // leaderboard: the leaderboard lacks scrolls and, with low-integrity
      // capture running, can exceed the journal's deduplicated inputs, which
      // produced rates above the physical speed limit.
      const journalInputs =
        (detail?.keys ?? 0) + (detail?.clicks ?? 0) + (detail?.scrolls ?? 0);
      return {
        ...app,
        scrolls: detail?.scrolls ?? 0,
        active_seconds: activeSeconds,
        journal_inputs: journalInputs,
        share: inputTotal ? (app.total / inputTotal) * 100 : 0,
        active_share: activeTotal ? (activeSeconds / activeTotal) * 100 : 0,
        inputs_per_minute: activeSeconds
          ? (journalInputs / activeSeconds) * 60
          : 0,
      };
    })
    .sort((a, b) => b.total - a.total);
}

export function topShare(values: number[], top = 3) {
  const total = values.reduce((sum, value) => sum + value, 0);
  if (!total) return 0;
  const selected = values
    .slice()
    .sort((a, b) => b - a)
    .slice(0, top)
    .reduce((sum, value) => sum + value, 0);
  return (selected / total) * 100;
}

export type SessionBucket = {
  label: string;
  count: number;
  share: number;
  active_seconds: number;
  inputs: number;
};

/** Full-range average input-active seconds per session. Uses aggregate totals
 *  because `sessions` only keeps the newest 30 entries. */
export function averageSessionSeconds(
  activity: Pick<Period["activity"], "active_seconds" | "session_count">,
): number {
  return activity.session_count > 0
    ? activity.active_seconds / activity.session_count
    : 0;
}

export function sessionBuckets(sessions: Session[]): SessionBucket[] {
  const defs = [
    { label: "< 5 分钟", min: 0, max: 300 },
    { label: "5–10 分钟", min: 300, max: 600 },
    { label: "10–20 分钟", min: 600, max: 1200 },
    { label: "20 分钟以上", min: 1200, max: Infinity },
  ];
  return defs.map(({ label, min, max }) => {
    const selected = sessions.filter(
      (session) =>
        session.active_seconds >= min && session.active_seconds < max,
    );
    return {
      label,
      count: selected.length,
      share: sessions.length ? (selected.length / sessions.length) * 100 : 0,
      active_seconds: selected.reduce(
        (sum, session) => sum + session.active_seconds,
        0,
      ),
      inputs: selected.reduce(
        (sum, session) => sum + session.keys + session.clicks,
        0,
      ),
    };
  });
}

export function sessionHours(sessions: Session[]) {
  const bins = Array.from({ length: 24 }, (_, hour) => ({
    hour,
    label: String(hour).padStart(2, "0"),
    count: 0,
    inputs: 0,
  }));
  sessions.forEach((session) => {
    const bin = bins[new Date(session.start).getHours()];
    if (!bin) return;
    bin.count += 1;
    bin.inputs += session.keys + session.clicks;
  });
  return bins;
}

export function reportCSV(r: Report) {
  const lines: (string | number)[][] = [];
  // Over one year no daily series is built; keep only aggregate key counts.
  if (r.current.daily.length > 0) {
    lines.push(["date", "total_inputs"]);
    r.current.daily.forEach((d) => lines.push([d.date, d.total]));
    lines.push([]);
  }
  lines.push(["key", "count"]);
  Object.entries(r.current.counts)
    .sort((a, b) => b[1] - a[1])
    .forEach(([key, count]) => lines.push([key, count]));
  return (
    "\uFEFF" +
    lines
      .map((row) =>
        row.map((v) => '"' + String(v).replaceAll('"', '""') + '"').join(","),
      )
      .join("\r\n")
  );
}
// Explicit opt-in preview fixture. No global input capture happens in a browser.
export const demoDataEnd = () => {
  const year = Math.max(new Date().getFullYear(), 2026);
  return `${year}-12-31`;
};
/** 演示数据实际生效起点：所选开始日与最早有数据日期中较晚者；无数据时保持所选开始日。 */
export const effectiveDemoStart = (start: string, end: string): string => {
  if (!isValidDateKey(start) || !isValidDateKey(end) || start > end) {
    return start;
  }
  const earliestAvailable = start < DEMO_DATA_START ? DEMO_DATA_START : start;
  if (
    earliestAvailable <= end &&
    earliestAvailable <= demoDataEnd() &&
    end >= DEMO_DATA_START
  ) {
    return earliestAvailable;
  }
  return start;
};
function demoPeriod(start: string, end: string): Period {
  const counts: Record<string, number> = {};
  const daily: Period["daily"] = [];
  const hourly: Point[] = Array.from({ length: 24 }, (_, h) => ({
    label: String(h).padStart(2, "0") + ":00",
    keys: 0,
    clicks: 0,
    scrolls: 0,
    active_seconds: 0,
  }));
  const appDefs = [
    ["code.exe", 0.43],
    ["chrome.exe", 0.27],
    ["WindowsTerminal.exe", 0.18],
    ["Figma.exe", 0.08],
    ["explorer.exe", 0.04],
  ] as const;
  const validRange =
    isValidDateKey(start) && isValidDateKey(end) && start <= end;
  const overYear = isOverOneYear(start, end);
  // Demo history has data from DEMO_DATA_START through the end of the current
  // (or at least 2026) year, so huge chosen ranges stay bounded.
  const dataStart = start < DEMO_DATA_START ? DEMO_DATA_START : start;
  const dataLast = end < demoDataEnd() ? end : demoDataEnd();
  const dataDays: Period["daily"] = [];
  let total = 0;
  if (validRange && dataStart <= dataLast) {
    let date = dataStart;
    while (date <= dataLast) {
      const seed = new Date(date + "T12:00:00").getDate();
      const n = Math.round(4800 + Math.sin(seed * 1.8) * 1800 + seed * 31);
      dataDays.push({ date, total: n });
      total += n;
      const next = shiftDate(date, 1);
      // Stop if a malformed date or the 9999-12-31 boundary stops advancing.
      if (next <= date) break;
      date = next;
    }
  }
  if (validRange && !overYear) {
    // Short ranges keep the zero-filled daily series the trend chart uses.
    // Over one year only aggregate data is returned, so `daily` stays empty.
    const byDate = new Map(dataDays.map((day) => [day.date, day]));
    let cursor = start;
    while (cursor <= end) {
      daily.push(byDate.get(cursor) ?? { date: cursor, total: 0 });
      if (cursor >= end) break;
      const next = shiftDate(cursor, 1);
      if (next <= cursor) break;
      cursor = next;
    }
  }
  const keyTotal = Math.round(total * 0.79),
    clicks = Math.round(total * 0.17);
  const keys = [
    "space",
    "e",
    "a",
    "s",
    "enter",
    "backspace",
    "t",
    "ctrl_l",
    "r",
    "o",
    "i",
    "n",
    "d",
    "l",
    "c",
    "tab",
    "shift_l",
    "h",
    "u",
    "m",
    "p",
    "f",
    "g",
    "w",
    "b",
    "y",
    "v",
    "k",
    "x",
    "j",
    "q",
    "z",
  ];
  const weights = keys.map((_, i) => Math.pow(0.91, i));
  const sum = weights.reduce((a, b) => a + b, 0);
  keys.forEach(
    (k, i) => (counts[k] = Math.floor((keyTotal * weights[i]) / sum)),
  );
  counts.space += keyTotal - Object.values(counts).reduce((a, b) => a + b, 0);
  counts.m_left = Math.round(clicks * 0.82);
  counts.m_right = clicks - counts.m_left;
  counts.m_scroll_down = total - keyTotal - clicks;
  const curve = [
    0, 0, 0, 0, 0, 0, 0, 30, 160, 470, 740, 650, 230, 450, 690, 970, 620, 490,
    280, 140, 80, 20, 0, 0,
  ];
  const curveSum = curve.reduce((a, b) => a + b, 0);
  hourly.forEach((p, h) => {
    p.keys = Math.round((keyTotal * curve[h]) / curveSum);
    p.clicks = Math.round((clicks * curve[h]) / curveSum);
    p.scrolls = Math.round((counts.m_scroll_down * curve[h]) / curveSum);
    p.active_seconds = Math.round(
      (dataDays.length * 1800 * curve[h]) / curveSum,
    );
  });
  const apps: AppStat[] = appDefs.map(([app, weight]) => ({
    app,
    keys: Math.round(keyTotal * weight),
    clicks: Math.round(clicks * weight),
    total: Math.round((keyTotal + clicks) * weight),
  }));
  const seconds = hourly.reduce((s, h) => s + h.active_seconds, 0);
  const clock = (minutes: number) =>
    `${String(Math.floor(minutes / 60)).padStart(2, "0")}:${String(
      minutes % 60,
    ).padStart(2, "0")}`;
  const allSessions: Session[] = [];
  dataDays.forEach((day, dayIndex) => {
    const daySeed =
      dayIndex +
      Number(day.date.slice(5, 7)) * 31 +
      Number(day.date.slice(8, 10));
    const dayKeys = Math.round(day.total * 0.79);
    const dayClicks = Math.round(day.total * 0.17);
    const starts = [9 * 60 + 5, 13 * 60 + 25, 16 * 60 + 40];
    starts.forEach((startMinutes, slot) => {
      const activeSeconds = 540 + ((daySeed * 7 + slot * 131) % 540);
      const endMinutes =
        startMinutes + Math.max(5, Math.round(activeSeconds / 60)) + 4;
      allSessions.push({
        start: `${day.date}T${clock(startMinutes)}:00`,
        end: `${day.date}T${clock(endMinutes)}:00`,
        keys:
          slot === 2
            ? dayKeys - Math.round(dayKeys / 3) * 2
            : Math.round(dayKeys / 3),
        clicks:
          slot === 2
            ? dayClicks - Math.round(dayClicks / 3) * 2
            : Math.round(dayClicks / 3),
        active_seconds: activeSeconds,
      });
    });
  });
  const sessions = allSessions.slice(-30);
  const inputTotal = keyTotal + clicks;
  return {
    totals: classify(counts),
    counts,
    daily,
    apps,
    peak_kps: dataDays.length ? 12 : 0,
    peak_cps: dataDays.length ? 6 : 0,
    active_days: dataDays.length,
    activity: {
      hourly,
      daily: overYear
        ? []
        : dataDays.map((d) => ({
            label: d.date,
            keys: Math.round(d.total * 0.79),
            clicks: Math.round(d.total * 0.17),
            scrolls: Math.round(d.total * 0.04),
            active_seconds: 1800,
          })),
      apps: apps.map((a) => ({
        ...a,
        active_seconds: inputTotal
          ? Math.round((seconds * a.total) / inputTotal)
          : 0,
        scrolls: 0,
      })),
      active_seconds: seconds,
      active_minutes: dataDays.length * 126,
      keys_per_active_minute: dataDays.length
        ? keyTotal / (dataDays.length * 126)
        : 0,
      sessions,
      session_count: dataDays.length * 3,
      longest_session_seconds: sessions.reduce(
        (max, session) => Math.max(max, session.active_seconds),
        0,
      ),
      coverage_start: dataDays.length ? shiftDate(end, -90) : null,
    },
  };
}
export function demoReport(start: string, end: string): Report {
  const effectiveStart = effectiveDemoStart(start, end);
  const previous = previousRange(effectiveStart, end);
  return {
    start: effectiveStart,
    end,
    compare: previous !== null,
    previous_start: previous?.start ?? null,
    previous_end: previous?.end ?? null,
    current: demoPeriod(effectiveStart, end),
    previous: previous ? demoPeriod(previous.start, previous.end) : null,
  };
}
