import type { DayReportSummary, ReportCategory, TimelineApp } from "./types";
import { formatTaskDuration } from "./taskSessions";
import { formatBytes } from "./network";
import { number } from "./lib";
import type {
  WeeklyReviewDecision,
  WeeklyReviewRecord,
  WeeklyReviewStep,
} from "./weeklyReview";

/** Local deterministic week/month reports. No AI, no network requests. */
export const WEEK_MIN_ACTIVE_DAYS = 3;
export const MONTH_MIN_ACTIVE_DAYS = 10;
export const PERIOD_DEFINITIONS = [
  "前台时长：应用处于前台的实际时间，不要求输入。",
  "输入活跃：分钟活动掩码累计的活跃秒数，按键/点击/滚轮分别计数。",
  "任务会话：仅统计用户手动计时或确认的任务会话时间。",
  "待办与会议：按本地日历日期统计计划/完成待办数与会议次数。",
  "网络流量：每日上传/下载总字节数，不记录连接内容。",
  "活跃日：当日任一统计口径有数据即计为活跃日。",
] as const;

export type PeriodKind = "week" | "month";

export type PeriodSummary = {
  keys: number;
  clicks: number;
  scrolls: number;
  inputActiveSeconds: number;
  foregroundSeconds: number;
  sessionSeconds: number;
  plannedTodoCount: number;
  completedTodoCount: number;
  meetingCount: number;
  networkUpBytes: number;
  networkDownBytes: number;
};

export type PeriodComparison = {
  rangeStart: string;
  rangeEnd: string;
  summary: PeriodSummary;
};

export type PeriodReportSnapshot = {
  id: string;
  kind: PeriodKind;
  periodKey: string;
  periodStart: string;
  periodEnd: string;
  capturedAt: string;
  reportingDate: string;
  inProgress: boolean;
  status: "ready" | "insufficient";
  revision: number;
  thresholdActiveDays: number;
  activeDays: number;
  rangeStart: string;
  rangeEnd: string;
  rangeDays: number;
  comparisonStart: string;
  comparisonEnd: string;
  summary: PeriodSummary | null;
  days: DayReportSummary[];
  apps: TimelineApp[];
  categories: ReportCategory[];
  comparison: PeriodComparison | null;
  definitions: string[];
  note: string;
};

export type PeriodReportBundle = {
  current: PeriodReportSnapshot;
  history: PeriodReportSnapshot[];
};

export type PeriodWindow = {
  kind: PeriodKind;
  periodKey: string;
  periodStart: string;
  periodEnd: string;
  reportingDate: string;
  inProgress: boolean;
  rangeStart: string;
  rangeEnd: string;
  rangeDays: number;
  comparisonStart: string;
  comparisonEnd: string;
};

export type PeriodDayFacts = {
  summary: DayReportSummary;
  apps: TimelineApp[];
};

export type PeriodBounds = { start: string; end: string; key: string };

const pad2 = (value: number) => String(value).padStart(2, "0");
const pad4 = (value: number) => String(value).padStart(4, "0");

function dateParts(date: string): [number, number, number] {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(date);
  if (!match) throw new Error("日期格式应为 YYYY-MM-DD");
  const year = Number(match[1]);
  const month = Number(match[2]);
  const day = Number(match[3]);
  if (year < 1 || year > 9999 || month < 1 || month > 12 || day < 1) {
    throw new Error("日期格式应为 YYYY-MM-DD");
  }
  const check = new Date(Date.UTC(year, month - 1, day));
  if (
    check.getUTCFullYear() !== year ||
    check.getUTCMonth() !== month - 1 ||
    check.getUTCDate() !== day
  ) {
    throw new Error("日期格式应为 YYYY-MM-DD");
  }
  return [year, month, day];
}

function fromUtcDate(date: Date): string {
  const year = date.getUTCFullYear();
  if (year < 1 || year > 9999) throw new Error("日期超出支持范围");
  return `${pad4(year)}-${pad2(date.getUTCMonth() + 1)}-${pad2(date.getUTCDate())}`;
}

function utcDate(date: string): Date {
  const [year, month, day] = dateParts(date);
  return new Date(Date.UTC(year, month - 1, day));
}

/** Calendar-date arithmetic done in UTC so local DST changes never shift a day. */
export function shiftDateKey(date: string, days: number): string {
  const value = utcDate(date);
  value.setUTCDate(value.getUTCDate() + days);
  return fromUtcDate(value);
}

function daysInclusive(start: string, end: string): number {
  if (end < start) return 0;
  return (
    Math.round((utcDate(end).getTime() - utcDate(start).getTime()) / 86400000) +
    1
  );
}

export function weekStartKey(date: string): string {
  const weekday = (utcDate(date).getUTCDay() + 6) % 7;
  return shiftDateKey(date, -weekday);
}

function isoWeekKey(date: string): string {
  const value = utcDate(date);
  const day = value.getUTCDay() || 7;
  value.setUTCDate(value.getUTCDate() + 4 - day);
  const year = value.getUTCFullYear();
  const yearStart = new Date(Date.UTC(year, 0, 1));
  const week = Math.ceil(
    ((value.getTime() - yearStart.getTime()) / 86400000 + 1) / 7,
  );
  return `${pad4(year)}-W${pad2(week)}`;
}

function monthStart(date: string): {
  year: number;
  month: number;
  start: string;
} {
  const [year, month] = dateParts(date);
  return { year, month, start: `${pad4(year)}-${pad2(month)}-01` };
}

/** Monday-based week or calendar-month bounds and period key for an anchor. */
export function periodBounds(kind: PeriodKind, anchor: string): PeriodBounds {
  if (kind === "week") {
    const start = weekStartKey(anchor);
    return {
      start,
      end: shiftDateKey(start, 6),
      key: isoWeekKey(start),
    };
  }
  const { year, month, start } = monthStart(anchor);
  const nextYear = month === 12 ? year + 1 : year;
  const nextMonth = month === 12 ? 1 : month + 1;
  if (nextYear > 9999) throw new Error("日期超出支持范围");
  const end = shiftDateKey(`${pad4(nextYear)}-${pad2(nextMonth)}-01`, -1);
  return { start, end, key: `${pad4(year)}-${pad2(month)}` };
}

/** Move an anchor by whole periods; returns the first date of that period. */
export function shiftPeriodAnchor(
  kind: PeriodKind,
  anchor: string,
  delta: number,
): string {
  const bounds = periodBounds(kind, anchor);
  if (kind === "week") return shiftDateKey(bounds.start, delta * 7);
  const [year, month] = dateParts(bounds.start);
  const date = new Date(Date.UTC(year, month - 1 + delta, 1));
  return fromUtcDate(date);
}

function previousMonthStart(periodStart: string): string {
  const [year, month] = dateParts(periodStart);
  if (month === 1) {
    if (year <= 1) throw new Error("日期超出支持范围");
    return `${pad4(year - 1)}-12-01`;
  }
  return `${pad4(year)}-${pad2(month - 1)}-01`;
}

/**
 * Resolve the reporting range and an already-ended comparison range, mirroring
 * the Rust window rules (local calendar date keys only):
 * - completed week/month compares the full previous week/calendar month;
 * - in-progress ranges compare the elapsed, equal-length prefix of the
 *   previous period, or an ended equal-length span before the current period
 *   when the previous month is shorter than the elapsed prefix.
 */
export function resolvePeriodWindow(
  kind: PeriodKind,
  anchor: string,
  today: string,
): PeriodWindow {
  const bounds = periodBounds(kind, anchor);
  const periodStart = bounds.start;
  const periodEnd = bounds.end;
  if (today < periodStart) throw new Error("尚未开始的周期无法生成报告");
  const inProgress = today <= periodEnd;
  const rangeStart = periodStart;
  const rangeEnd = inProgress ? today : periodEnd;
  const rangeDays = daysInclusive(rangeStart, rangeEnd);
  if (rangeDays <= 0) throw new Error("报告周期没有可统计的日期");
  const before = shiftDateKey(periodStart, -1);
  let comparisonStart: string;
  let comparisonEnd: string;
  if (inProgress) {
    if (kind === "week") {
      comparisonStart = shiftDateKey(periodStart, -7);
      comparisonEnd = shiftDateKey(comparisonStart, rangeDays - 1);
    } else {
      const previousStart = previousMonthStart(periodStart);
      const previousDays = daysInclusive(previousStart, before);
      if (rangeDays <= previousDays) {
        comparisonStart = previousStart;
        comparisonEnd = shiftDateKey(previousStart, rangeDays - 1);
      } else {
        comparisonStart = shiftDateKey(periodStart, -rangeDays);
        comparisonEnd = before;
      }
    }
  } else if (kind === "week") {
    comparisonStart = shiftDateKey(periodStart, -7);
    comparisonEnd = before;
  } else {
    comparisonStart = previousMonthStart(periodStart);
    comparisonEnd = before;
  }
  if (comparisonEnd >= periodStart || comparisonStart > comparisonEnd) {
    throw new Error("对比日期范围无效");
  }
  return {
    kind,
    periodKey: bounds.key,
    periodStart,
    periodEnd,
    reportingDate: today,
    inProgress,
    rangeStart,
    rangeEnd,
    rangeDays,
    comparisonStart,
    comparisonEnd,
  };
}

export function periodKindLabel(kind: PeriodKind): string {
  return kind === "week" ? "周报" : "月报";
}

export function periodUnit(kind: PeriodKind): string {
  return kind === "week" ? "周" : "月";
}

export function periodDisplayName(kind: PeriodKind, key: string): string {
  if (kind === "month") {
    const [year, month] = key.split("-");
    return `${Number(year)} 年 ${Number(month)} 月`;
  }
  const match = /^(\d{4})-W(\d{2})$/.exec(key);
  if (!match) return key;
  return `${Number(match[1])} 年第 ${Number(match[2])} 周`;
}

export function periodDefinitions(kind: PeriodKind): string[] {
  return [
    ...PERIOD_DEFINITIONS,
    `${periodKindLabel(kind)}门槛：至少 ${
      kind === "week" ? WEEK_MIN_ACTIVE_DAYS : MONTH_MIN_ACTIVE_DAYS
    } 个活跃日；不足时只保留短笺。`,
  ];
}

export function zeroDaySummary(date: string): DayReportSummary {
  return {
    date,
    keys: 0,
    clicks: 0,
    scrolls: 0,
    inputActiveSeconds: 0,
    foregroundSeconds: 0,
    sessionSeconds: 0,
    plannedTodoCount: 0,
    completedTodoCount: 0,
    meetingCount: 0,
    networkUpBytes: 0,
    networkDownBytes: 0,
    hasData: false,
  };
}

function zeroPeriodSummary(): PeriodSummary {
  return {
    keys: 0,
    clicks: 0,
    scrolls: 0,
    inputActiveSeconds: 0,
    foregroundSeconds: 0,
    sessionSeconds: 0,
    plannedTodoCount: 0,
    completedTodoCount: 0,
    meetingCount: 0,
    networkUpBytes: 0,
    networkDownBytes: 0,
  };
}

export function summarizeDays(days: DayReportSummary[]): PeriodSummary {
  const summary = zeroPeriodSummary();
  for (const day of days) {
    summary.keys += day.keys;
    summary.clicks += day.clicks;
    summary.scrolls += day.scrolls;
    summary.inputActiveSeconds += day.inputActiveSeconds;
    summary.foregroundSeconds += day.foregroundSeconds;
    summary.sessionSeconds += day.sessionSeconds;
    summary.plannedTodoCount += day.plannedTodoCount;
    summary.completedTodoCount += day.completedTodoCount;
    summary.meetingCount += day.meetingCount;
    summary.networkUpBytes += day.networkUpBytes;
    summary.networkDownBytes += day.networkDownBytes;
  }
  return summary;
}

function aggregateApps(facts: PeriodDayFacts[]): TimelineApp[] {
  const apps = new Map<string, TimelineApp>();
  for (const day of facts) {
    for (const app of day.apps) {
      const existing = apps.get(app.app);
      if (existing) {
        existing.foregroundSeconds += app.foregroundSeconds;
        existing.activeSeconds += app.activeSeconds;
        existing.keys += app.keys;
        existing.clicks += app.clicks;
        existing.scrolls += app.scrolls;
      } else {
        apps.set(app.app, { ...app });
      }
    }
  }
  return [...apps.values()].sort(
    (a, b) =>
      b.foregroundSeconds - a.foregroundSeconds ||
      b.activeSeconds - a.activeSeconds ||
      b.keys - a.keys ||
      b.clicks - a.clicks ||
      a.app.localeCompare(b.app),
  );
}

function aggregateCategories(apps: TimelineApp[]): ReportCategory[] {
  const totals = new Map<string, ReportCategory>();
  for (const app of apps) {
    if (app.foregroundSeconds <= 0) continue;
    const existing = totals.get(app.category);
    if (existing) {
      existing.seconds += app.foregroundSeconds;
    } else {
      totals.set(app.category, {
        id: app.category,
        name: app.categoryName,
        color: app.color,
        seconds: app.foregroundSeconds,
      });
    }
  }
  return [...totals.values()].sort(
    (a, b) => b.seconds - a.seconds || a.id.localeCompare(b.id),
  );
}

function datesInRange(start: string, end: string): string[] {
  const dates: string[] = [];
  if (end < start) return dates;
  let cursor = start;
  while (true) {
    dates.push(cursor);
    if (cursor === end) break;
    cursor = shiftDateKey(cursor, 1);
  }
  return dates;
}

/** Pure snapshot builder used by demo fixtures and tests; backend mirrors it. */
export function buildPeriodSnapshot(
  window: PeriodWindow,
  capturedAt: string,
  revision: number,
  factsByDate: Record<string, PeriodDayFacts>,
): PeriodReportSnapshot {
  if (revision < 1) throw new Error("报告快照版本必须从 1 开始");
  const rangeDates = datesInRange(window.rangeStart, window.rangeEnd);
  const days = rangeDates.map(
    (date) => factsByDate[date]?.summary ?? zeroDaySummary(date),
  );
  const activeDays = days.filter((day) => day.hasData).length;
  const threshold =
    window.kind === "week" ? WEEK_MIN_ACTIVE_DAYS : MONTH_MIN_ACTIVE_DAYS;
  const base: PeriodReportSnapshot = {
    id: `${window.kind}:${window.periodKey}:r${revision}`,
    kind: window.kind,
    periodKey: window.periodKey,
    periodStart: window.periodStart,
    periodEnd: window.periodEnd,
    capturedAt,
    reportingDate: window.reportingDate,
    inProgress: window.inProgress,
    status: "insufficient",
    revision,
    thresholdActiveDays: threshold,
    activeDays,
    rangeStart: window.rangeStart,
    rangeEnd: window.rangeEnd,
    rangeDays: window.rangeDays,
    comparisonStart: window.comparisonStart,
    comparisonEnd: window.comparisonEnd,
    summary: null,
    days: [],
    apps: [],
    categories: [],
    comparison: null,
    definitions: periodDefinitions(window.kind),
    note: "",
  };
  if (activeDays < threshold) {
    return {
      ...base,
      note: `本${periodUnit(window.kind)}统计范围内有 ${activeDays} 个活跃日，少于生成${periodKindLabel(
        window.kind,
      )}所需的 ${threshold} 个活跃日；数据不足，仅保留短笺。`,
    };
  }
  const rangeFacts = rangeDates
    .map((date) => factsByDate[date])
    .filter((facts): facts is PeriodDayFacts => Boolean(facts));
  const apps = aggregateApps(rangeFacts);
  const categories = aggregateCategories(apps);
  const comparisonDays = datesInRange(
    window.comparisonStart,
    window.comparisonEnd,
  ).map((date) => factsByDate[date]?.summary ?? zeroDaySummary(date));
  return {
    ...base,
    status: "ready",
    summary: summarizeDays(days),
    days,
    apps,
    categories,
    comparison: {
      rangeStart: window.comparisonStart,
      rangeEnd: window.comparisonEnd,
      summary: summarizeDays(comparisonDays),
    },
    note: "",
  };
}

export type PeriodMetricRow = {
  key: string;
  label: string;
  current: number;
  previous: number | null;
  currentText: string;
  previousText: string;
  deltaText: string;
  deltaTone: "up" | "down" | "flat" | "none";
};

type MetricDef = {
  key: string;
  label: string;
  value: (summary: PeriodSummary) => number;
  format: (value: number) => string;
};

function countText(value: number): string {
  return `${number(Math.max(0, value))} 次`;
}

function itemText(value: number): string {
  return `${number(Math.max(0, value))} 项`;
}

const PERIOD_METRICS: MetricDef[] = [
  {
    key: "foregroundSeconds",
    label: "前台时长",
    value: (s) => s.foregroundSeconds,
    format: (v) => formatTaskDuration(v),
  },
  {
    key: "inputActiveSeconds",
    label: "输入活跃",
    value: (s) => s.inputActiveSeconds,
    format: (v) => formatTaskDuration(v),
  },
  {
    key: "keys",
    label: "按键",
    value: (s) => s.keys,
    format: countText,
  },
  {
    key: "clicks",
    label: "点击",
    value: (s) => s.clicks,
    format: countText,
  },
  {
    key: "scrolls",
    label: "滚轮",
    value: (s) => s.scrolls,
    format: countText,
  },
  {
    key: "completedTodoCount",
    label: "完成待办",
    value: (s) => s.completedTodoCount,
    format: itemText,
  },
  {
    key: "plannedTodoCount",
    label: "计划待办",
    value: (s) => s.plannedTodoCount,
    format: itemText,
  },
  {
    key: "meetingCount",
    label: "会议",
    value: (s) => s.meetingCount,
    format: countText,
  },
  {
    key: "sessionSeconds",
    label: "任务会话",
    value: (s) => s.sessionSeconds,
    format: (v) => formatTaskDuration(v),
  },
  {
    key: "networkDownBytes",
    label: "下载流量",
    value: (s) => s.networkDownBytes,
    format: (v) => formatBytes(v),
  },
  {
    key: "networkUpBytes",
    label: "上传流量",
    value: (s) => s.networkUpBytes,
    format: (v) => formatBytes(v),
  },
];

function deltaValueText(def: MetricDef, diff: number): string {
  if (def.key === "networkDownBytes" || def.key === "networkUpBytes") {
    return formatBytes(Math.abs(diff));
  }
  if (def.key === "foregroundSeconds" || def.key === "inputActiveSeconds") {
    return formatTaskDuration(Math.abs(diff));
  }
  if (def.key === "sessionSeconds") return formatTaskDuration(Math.abs(diff));
  if (def.key === "keys" || def.key === "clicks" || def.key === "scrolls") {
    return `${number(Math.abs(diff))} 次`;
  }
  if (def.key === "meetingCount") return `${number(Math.abs(diff))} 次`;
  return `${number(Math.abs(diff))} 项`;
}

/** Metric comparison rows for a ready snapshot; empty for short notes. */
export function periodMetricRows(
  snapshot: PeriodReportSnapshot,
): PeriodMetricRow[] {
  if (snapshot.status !== "ready" || !snapshot.summary) return [];
  const previous = snapshot.comparison?.summary ?? null;
  return PERIOD_METRICS.map((def) => {
    const current = def.value(snapshot.summary!);
    if (!previous) {
      return {
        key: def.key,
        label: def.label,
        current,
        previous: null,
        currentText: def.format(current),
        previousText: "—",
        deltaText: "—",
        deltaTone: "none",
      };
    }
    const before = def.value(previous);
    const diff = current - before;
    if (diff === 0) {
      return {
        key: def.key,
        label: def.label,
        current,
        previous: before,
        currentText: def.format(current),
        previousText: def.format(before),
        deltaText: "持平",
        deltaTone: "flat",
      };
    }
    const sign = diff > 0 ? "+" : "−";
    const percent =
      before > 0
        ? `（${sign}${Math.round((Math.abs(diff) / before) * 100)}%）`
        : "";
    return {
      key: def.key,
      label: def.label,
      current,
      previous: before,
      currentText: def.format(current),
      previousText: def.format(before),
      deltaText: `${sign}${deltaValueText(def, diff)}${percent}`,
      deltaTone: diff > 0 ? "up" : "down",
    };
  });
}

export function periodComparisonCaption(
  snapshot: PeriodReportSnapshot,
): string {
  if (snapshot.inProgress) {
    return `进行中周期仅与已结束的等长日期比较（${snapshot.comparisonStart} ~ ${snapshot.comparisonEnd}）`;
  }
  return `对比期（上一${periodUnit(snapshot.kind)}）：${
    snapshot.comparisonStart
  } ~ ${snapshot.comparisonEnd}`;
}

export function periodRangeCaption(snapshot: PeriodReportSnapshot): string {
  if (snapshot.inProgress) {
    return `${snapshot.rangeStart} ~ ${snapshot.rangeEnd}（进行中，截至 ${snapshot.reportingDate}，共 ${snapshot.rangeDays} 天）`;
  }
  return `${snapshot.rangeStart} ~ ${snapshot.rangeEnd}（已结束，共 ${snapshot.rangeDays} 天）`;
}

export const WEEKLY_REVIEW_STEP_LABELS: Record<WeeklyReviewStep, string> = {
  inbox: "1 整理收集箱",
  overdue: "2 处理逾期",
  stale: "3 推进停滞",
  load: "4 检查负荷",
  next_week: "5 下周重点",
};

function decisionTarget(decision: WeeklyReviewDecision): string {
  if (decision.targetTitle?.trim()) return decision.targetTitle.trim();
  if (decision.targetId) return decision.targetId;
  return "未选择对象";
}

function decisionLine(decision: WeeklyReviewDecision): string {
  const step = WEEKLY_REVIEW_STEP_LABELS[decision.step] ?? decision.step;
  const note = decision.note ? ` · 备注：${decision.note}` : "";
  return `[${step}] 对象：${decisionTarget(decision)} · 决定：${
    decision.decision
  }${note}`;
}

function reviewMarkdown(review?: WeeklyReviewRecord | null): string[] {
  if (!review) return [];
  const lines = ["## 周回顾决定", ""];
  if (review.decisions.length === 0) {
    lines.push("本周尚未记录回顾决定。", "");
    return lines;
  }
  lines.push(`周起始：${review.weekStart}`, "");
  for (const decision of review.decisions) {
    lines.push(`- ${decisionLine(decision)}（记录于 ${decision.at}）`);
  }
  lines.push("");
  return lines;
}

/** Deterministic Markdown export including frozen snapshot and decisions. */
export function periodReportMarkdown(
  snapshot: PeriodReportSnapshot,
  review?: WeeklyReviewRecord | null,
): string {
  const lines: string[] = [
    `# ${periodKindLabel(snapshot.kind)} · ${periodDisplayName(
      snapshot.kind,
      snapshot.periodKey,
    )}`,
    "",
    `- 周期：${snapshot.periodStart} ~ ${snapshot.periodEnd}`,
    `- 统计范围：${periodRangeCaption(snapshot)}`,
    `- 对比范围：${periodComparisonCaption(snapshot)}`,
    `- 快照：第 ${snapshot.revision} 版 · 生成于 ${snapshot.capturedAt}`,
    `- 状态：${
      snapshot.status === "ready"
        ? snapshot.inProgress
          ? "完整报告（进行中）"
          : "完整报告（已结束）"
        : "数据不足（仅短笺）"
    }`,
    `- 活跃日：${snapshot.activeDays} / 门槛 ${snapshot.thresholdActiveDays}`,
    "",
  ];
  if (snapshot.status !== "ready" || !snapshot.summary) {
    lines.push(`> ${snapshot.note}`, "");
  } else {
    lines.push(
      "## 指标概览",
      "",
      "| 指标 | 本期 | 对比期 | 变化 |",
      "| --- | ---: | ---: | ---: |",
    );
    for (const row of periodMetricRows(snapshot)) {
      lines.push(
        `| ${row.label} | ${row.currentText} | ${row.previousText} | ${row.deltaText} |`,
      );
    }
    lines.push("", "## 应用", "");
    if (snapshot.apps.length === 0) {
      lines.push("无应用记录。");
    } else {
      lines.push(
        "| 应用 | 分类 | 前台时长 | 输入活跃 | 按键 | 点击 | 滚轮 |",
        "| --- | --- | ---: | ---: | ---: | ---: | ---: |",
      );
      for (const app of snapshot.apps) {
        lines.push(
          `| ${app.app} | ${app.categoryName} | ${formatTaskDuration(
            app.foregroundSeconds,
          )} | ${formatTaskDuration(app.activeSeconds)} | ${number(
            app.keys,
          )} | ${number(app.clicks)} | ${number(app.scrolls)} |`,
        );
      }
    }
    lines.push("", "## 分类", "");
    if (snapshot.categories.length === 0) {
      lines.push("无分类记录。");
    } else {
      lines.push("| 分类 | 前台时长 | 占比 |", "| --- | ---: | ---: |");
      const total = snapshot.summary.foregroundSeconds;
      for (const category of snapshot.categories) {
        const share =
          total > 0 ? `${Math.round((category.seconds / total) * 100)}%` : "0%";
        lines.push(
          `| ${category.name} | ${formatTaskDuration(
            category.seconds,
          )} | ${share} |`,
        );
      }
    }
    lines.push("", "## 每日摘要", "");
    lines.push(
      "| 日期 | 活跃 | 前台时长 | 输入活跃 | 按键 | 点击 | 完成待办 | 会议 |",
      "| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |",
    );
    for (const day of snapshot.days) {
      lines.push(
        `| ${day.date} | ${day.hasData ? "是" : "否"} | ${formatTaskDuration(
          day.foregroundSeconds,
        )} | ${formatTaskDuration(day.inputActiveSeconds)} | ${number(
          day.keys,
        )} | ${number(day.clicks)} | ${day.completedTodoCount} | ${
          day.meetingCount
        } |`,
      );
    }
    lines.push("");
  }
  lines.push("## 统计口径（v1）", "");
  for (const definition of snapshot.definitions) {
    lines.push(`- ${definition}`);
  }
  lines.push("");
  lines.push(...reviewMarkdown(review));
  return lines.join("\n").trimEnd() + "\n";
}

/** Plain-text export without Markdown table syntax. */
export function periodReportPlainText(
  snapshot: PeriodReportSnapshot,
  review?: WeeklyReviewRecord | null,
): string {
  const lines: string[] = [
    `${periodKindLabel(snapshot.kind)} · ${periodDisplayName(
      snapshot.kind,
      snapshot.periodKey,
    )}`,
    `周期：${snapshot.periodStart} ~ ${snapshot.periodEnd}`,
    `统计范围：${periodRangeCaption(snapshot)}`,
    `对比范围：${periodComparisonCaption(snapshot)}`,
    `快照：第 ${snapshot.revision} 版 · 生成于 ${snapshot.capturedAt}`,
    `状态：${
      snapshot.status === "ready"
        ? snapshot.inProgress
          ? "完整报告（进行中）"
          : "完整报告（已结束）"
        : "数据不足（仅短笺）"
    }`,
    `活跃日：${snapshot.activeDays} / 门槛 ${snapshot.thresholdActiveDays}`,
    "",
  ];
  if (snapshot.status !== "ready" || !snapshot.summary) {
    lines.push(`短笺：${snapshot.note}`, "");
  } else {
    lines.push("[指标比较]");
    for (const row of periodMetricRows(snapshot)) {
      lines.push(
        `${row.label}：本期 ${row.currentText}；对比期 ${row.previousText}；变化 ${row.deltaText}`,
      );
    }
    lines.push("", "[应用]");
    if (snapshot.apps.length === 0) lines.push("无应用记录。");
    for (const app of snapshot.apps) {
      lines.push(
        `- ${app.app}（${app.categoryName}）：前台 ${formatTaskDuration(
          app.foregroundSeconds,
        )}；输入活跃 ${formatTaskDuration(
          app.activeSeconds,
        )}；按键 ${number(app.keys)}；点击 ${number(
          app.clicks,
        )}；滚轮 ${number(app.scrolls)}`,
      );
    }
    lines.push("", "[分类]");
    if (snapshot.categories.length === 0) lines.push("无分类记录。");
    for (const category of snapshot.categories) {
      lines.push(`- ${category.name}：${formatTaskDuration(category.seconds)}`);
    }
    lines.push("", "[每日摘要]");
    for (const day of snapshot.days) {
      lines.push(
        `- ${day.date}：${day.hasData ? "活跃" : "无数据"}；前台 ${formatTaskDuration(
          day.foregroundSeconds,
        )}；输入活跃 ${formatTaskDuration(
          day.inputActiveSeconds,
        )}；按键 ${number(day.keys)}；点击 ${number(
          day.clicks,
        )}；完成待办 ${day.completedTodoCount}；会议 ${day.meetingCount}`,
      );
    }
    lines.push("");
  }
  lines.push("[统计口径 v1]");
  for (const definition of snapshot.definitions) {
    lines.push(`- ${definition}`);
  }
  lines.push("");
  if (review) {
    lines.push("[周回顾决定]");
    lines.push(`周起始：${review.weekStart}`);
    if (review.decisions.length === 0) lines.push("本周尚未记录回顾决定。");
    for (const decision of review.decisions) {
      lines.push(`- ${decisionLine(decision)}（记录于 ${decision.at}）`);
    }
    lines.push("");
  }
  return lines.join("\n").trimEnd() + "\n";
}

export function periodReportFilename(
  snapshot: PeriodReportSnapshot,
  extension: "md" | "txt",
): string {
  return `flowdesk-${snapshot.kind}-${snapshot.periodKey}.${extension}`;
}
