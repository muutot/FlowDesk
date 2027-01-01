import { number } from "./lib";
import { formatBytes } from "./network";
import { formatTaskDuration } from "./taskSessions";
import type { DailyReportData, DayReportSummary, ReportNetwork } from "./types";

/** Local deterministic daily report template. No AI, no network requests. */
export const DAILY_REPORT_TOP_N = 5;
export const DAILY_REPORT_SUBTITLE =
  "本地确定性模板 · 无 AI · 无网络请求 · 仅本机数据";

export type ReportHideItem = {
  key: string;
  group: string;
  label: string;
};

export type ReportHideState = {
  hidden: ReadonlySet<string>;
  hideAppNames: boolean;
};

export const EMPTY_REPORT_HIDES: ReadonlySet<string> = new Set<string>();
export const DEFAULT_REPORT_HIDE_STATE: ReportHideState = {
  hidden: EMPTY_REPORT_HIDES,
  hideAppNames: false,
};

export type ReportMetric = { label: string; value: string };

export type ReportComparisonRow = {
  key: string;
  label: string;
  current: string;
  sevenDay: string;
  lastWeek: string;
  sevenDayInsufficient: boolean;
  lastWeekInsufficient: boolean;
};

export type ReportListSection = {
  id: string;
  title: string;
  kind: "list";
  items: string[];
  emptyText?: string;
  note?: string;
};

export type ReportMetricsSection = {
  id: string;
  title: string;
  kind: "metrics";
  metrics: ReportMetric[];
  note?: string;
};

export type ReportComparisonsSection = {
  id: string;
  title: string;
  kind: "comparisons";
  rows: ReportComparisonRow[];
  note?: string;
};

export type ReportSection =
  ReportListSection | ReportMetricsSection | ReportComparisonsSection;

export type DailyReportLayout = {
  date: string;
  title: string;
  subtitle: string;
  empty: boolean;
  emptyText: string | null;
  sections: ReportSection[];
};

function clock(minuteOfDay: number): string {
  const clamped = Math.max(0, Math.min(1440, Math.floor(minuteOfDay)));
  const hours = Math.floor(clamped / 60);
  const minutes = clamped % 60;
  return `${String(hours).padStart(2, "0")}:${String(minutes).padStart(2, "0")}`;
}

function duration(seconds: number): string {
  return formatTaskDuration(Math.max(0, seconds));
}

function count(value: number): string {
  return number(Math.max(0, value));
}

function categoryShare(seconds: number, total: number): string {
  if (total <= 0) return "0%";
  return `${Math.round((Math.max(0, seconds) / total) * 100)}%`;
}

type MetricDef = {
  key: string;
  label: string;
  value: (summary: DayReportSummary) => number;
  format: (value: number) => string;
};

const COMPARISON_METRICS: MetricDef[] = [
  {
    key: "keys",
    label: "按键",
    value: (s) => s.keys,
    format: (v) => `${count(v)} 次`,
  },
  {
    key: "clicks",
    label: "点击",
    value: (s) => s.clicks,
    format: (v) => `${count(v)} 次`,
  },
  {
    key: "scrolls",
    label: "滚轮",
    value: (s) => s.scrolls,
    format: (v) => `${count(v)} 次`,
  },
  {
    key: "inputActive",
    label: "输入活跃",
    value: (s) => s.inputActiveSeconds,
    format: (v) => duration(v),
  },
  {
    key: "foreground",
    label: "前台（含无操作）",
    value: (s) => s.foregroundSeconds,
    format: (v) => duration(v),
  },
  {
    key: "session",
    label: "任务会话（用户声明）",
    value: (s) => s.sessionSeconds,
    format: (v) => duration(v),
  },
  {
    key: "completed",
    label: "完成待办",
    value: (s) => s.completedTodoCount,
    format: (v) => `${count(v)} 项`,
  },
  {
    key: "meetings",
    label: "会议",
    value: (s) => s.meetingCount,
    format: (v) => `${count(v)} 场`,
  },
];

function deltaText(current: number, baseline: number): string {
  if (baseline === 0) return current > 0 ? "新增" : "持平";
  if (current === baseline) return "持平";
  const percent = Math.round(((current - baseline) / baseline) * 100);
  if (percent === 0) return current > baseline ? "略高" : "略低";
  return `${percent > 0 ? "+" : ""}${percent}%`;
}

function averageOfComparable(
  days: DayReportSummary[],
  metric: MetricDef,
): number | null {
  const usable = days.filter((day) => day.hasData);
  if (usable.length < 2) return null;
  const total = usable.reduce((sum, day) => sum + metric.value(day), 0);
  return total / usable.length;
}

function comparisonRows(report: DailyReportData): ReportComparisonRow[] {
  const current = report.summary;
  const lastWeek =
    report.lastWeekSameDay && report.lastWeekSameDay.hasData
      ? report.lastWeekSameDay
      : null;
  return COMPARISON_METRICS.map((metric) => {
    const currentValue = metric.value(current);
    const average = averageOfComparable(report.previousSevenDays, metric);
    const lastValue = lastWeek ? metric.value(lastWeek) : null;
    const sevenDayInsufficient = average === null;
    const lastWeekInsufficient = lastValue === null;
    return {
      key: metric.key,
      label: metric.label,
      current: metric.format(currentValue),
      sevenDay: sevenDayInsufficient
        ? "数据不足"
        : `${metric.format(average)}（${deltaText(currentValue, average)}）`,
      lastWeek: lastWeekInsufficient
        ? "数据不足"
        : `${metric.format(lastValue)}（${deltaText(currentValue, lastValue)}）`,
      sevenDayInsufficient,
      lastWeekInsufficient,
    };
  });
}

/** Hideable report items in deterministic display order. */
export function reportHideItems(report: DailyReportData): ReportHideItem[] {
  const items: ReportHideItem[] = [];
  for (const app of report.apps.slice(0, DAILY_REPORT_TOP_N)) {
    items.push({ key: `app:${app.app}`, group: "应用", label: app.app });
  }
  for (const category of report.categories) {
    items.push({
      key: `category:${category.id}`,
      group: "分类",
      label: category.name,
    });
  }
  for (const todo of report.plannedTodos) {
    items.push({
      key: `planned-todo:${todo.id}`,
      group: "待办",
      label: `计划 · ${todo.title}`,
    });
  }
  for (const todo of report.completedTodos) {
    items.push({
      key: `completed-todo:${todo.id}`,
      group: "待办",
      label: `完成 · ${todo.title}`,
    });
  }
  for (const meeting of report.meetings) {
    items.push({
      key: `meeting:${meeting.id}`,
      group: "会议",
      label: meeting.title,
    });
  }
  for (const session of report.sessions) {
    items.push({
      key: `session:${session.id}`,
      group: "任务会话",
      label: `${clock(session.startMinute)} ${session.title ?? "未关联待办标题"}`,
    });
  }
  if (report.hasAnyData) {
    items.push({ key: "network", group: "网络", label: "网络日总量" });
  }
  return items;
}

function appLabel(app: string, index: number, hideAppNames: boolean): string {
  return hideAppNames ? `应用 ${index + 1}` : app;
}

export function buildDailyReportLayout(
  report: DailyReportData,
  hide: ReportHideState = DEFAULT_REPORT_HIDE_STATE,
): DailyReportLayout {
  const title = `FlowDesk 日报 · ${report.date}`;
  if (!report.hasAnyData) {
    return {
      date: report.date,
      title,
      subtitle: DAILY_REPORT_SUBTITLE,
      empty: true,
      emptyText: "数据不足：这一天没有可用的本地记录。",
      sections: [],
    };
  }
  const hidden = hide.hidden;
  const isHidden = (key: string) => hidden.has(key);
  const summary = report.summary;
  const sections: ReportSection[] = [];

  const metrics: ReportMetric[] = [
    { label: "按键", value: `${count(summary.keys)} 次` },
    { label: "点击", value: `${count(summary.clicks)} 次` },
    { label: "滚轮", value: `${count(summary.scrolls)} 次` },
    { label: "输入活跃", value: duration(summary.inputActiveSeconds) },
    {
      label: "前台（含无操作）",
      value: duration(summary.foregroundSeconds),
    },
    {
      label: "任务会话（用户声明）",
      value: `${duration(summary.sessionSeconds)} · ${report.sessions.length} 段`,
    },
    {
      label: "待办",
      value: `计划 ${count(summary.plannedTodoCount)} 项 · 完成 ${count(
        summary.completedTodoCount,
      )} 项`,
    },
    { label: "会议", value: `${count(summary.meetingCount)} 场` },
  ];
  sections.push({
    id: "overview",
    title: "当日概览",
    kind: "metrics",
    metrics,
    note: "三个时间口径相互独立：前台（含无操作）、输入活跃、任务会话（用户声明），不合成单一“生产力”数字。",
  });

  sections.push({
    id: "comparisons",
    title: "对比近 7 日均值与上周同日",
    kind: "comparisons",
    rows: comparisonRows(report),
    note: "近 7 日均值只统计有数据的日期；当日或基线数据不足（有效对比日少于 2 天、上周同日无记录）时显示“数据不足”。",
  });

  const appSource = report.apps.slice(0, DAILY_REPORT_TOP_N);
  const appItems: string[] = [];
  appSource.forEach((app, index) => {
    if (isHidden(`app:${app.app}`)) return;
    const categoryHidden = isHidden(`category:${app.category}`);
    const parts = [
      `${index + 1}. ${appLabel(app.app, index, hide.hideAppNames)}`,
      `${duration(app.foregroundSeconds)} 前台（含无操作）`,
      `${duration(app.activeSeconds)} 输入活跃`,
      `按键 ${count(app.keys)}`,
      `点击 ${count(app.clicks)}`,
    ];
    if (!categoryHidden) parts.push(app.categoryName);
    appItems.push(parts.join(" · "));
  });
  sections.push({
    id: "apps",
    title: `应用 Top ${DAILY_REPORT_TOP_N}`,
    kind: "list",
    items: appItems,
    emptyText:
      appSource.length === 0
        ? "数据不足：当日没有应用前台记录。"
        : appItems.length === 0
          ? "已隐藏全部应用。"
          : undefined,
    note: "按前台（含无操作）时长排序；同一应用同时列出输入活跃时长，两者口径不同。",
  });

  const categoryTotal = report.categories.reduce(
    (sum, category) => sum + Math.max(0, category.seconds),
    0,
  );
  const categoryItems: string[] = [];
  report.categories.forEach((category, index) => {
    if (isHidden(`category:${category.id}`)) return;
    categoryItems.push(
      `${index + 1}. ${category.name} · ${duration(category.seconds)}（${categoryShare(
        category.seconds,
        categoryTotal,
      )}）`,
    );
  });
  sections.push({
    id: "categories",
    title: "前台分类",
    kind: "list",
    items: categoryItems,
    emptyText:
      report.categories.length === 0
        ? "数据不足：当日没有前台分类记录。"
        : categoryItems.length === 0
          ? "已隐藏全部分类。"
          : undefined,
  });

  const todoItems: string[] = [];
  let todoSourceCount = 0;
  for (const todo of report.plannedTodos) {
    todoSourceCount += 1;
    if (isHidden(`planned-todo:${todo.id}`)) continue;
    const suffix = `${todo.dueTime ? `（${todo.dueTime} 到期）` : ""}${
      todo.done ? "（已完成）" : ""
    }`;
    todoItems.push(`计划 · ${todo.title}${suffix}`);
  }
  for (const todo of report.completedTodos) {
    todoSourceCount += 1;
    if (isHidden(`completed-todo:${todo.id}`)) continue;
    const done = todo.doneTime ? `（${todo.doneTime} 完成）` : "";
    const due = todo.dueTime ? ` · 到期 ${todo.dueTime}` : "";
    todoItems.push(`完成 · ${todo.title}${done}${due}`);
  }
  sections.push({
    id: "todos",
    title: "待办计划与完成",
    kind: "list",
    items: todoItems,
    emptyText:
      todoSourceCount === 0
        ? "当日没有计划或完成的待办。"
        : todoItems.length === 0
          ? "已隐藏全部待办。"
          : undefined,
  });

  const meetingItems: string[] = [];
  for (const meeting of report.meetings) {
    if (isHidden(`meeting:${meeting.id}`)) continue;
    meetingItems.push(
      `${clock(meeting.startMinute)}–${clock(meeting.endMinute)} · ${
        meeting.title
      } · ${meeting.durationMinutes} 分钟`,
    );
  }
  sections.push({
    id: "meetings",
    title: "会议",
    kind: "list",
    items: meetingItems,
    emptyText:
      report.meetings.length === 0
        ? "当日没有会议安排。"
        : meetingItems.length === 0
          ? "已隐藏全部会议。"
          : undefined,
  });

  const sessionItems: string[] = [];
  for (const session of report.sessions) {
    if (isHidden(`session:${session.id}`)) continue;
    sessionItems.push(
      `${clock(session.startMinute)}–${clock(session.endMinute)} · ${
        session.title ?? "未关联待办标题"
      } · ${duration(session.seconds)} · ${
        session.source === "manual" ? "手动补录" : "计时器"
      }`,
    );
  }
  sections.push({
    id: "sessions",
    title: "任务会话（用户声明）",
    kind: "list",
    items: sessionItems,
    emptyText:
      report.sessions.length === 0
        ? "当日没有任务会话记录。"
        : sessionItems.length === 0
          ? "已隐藏全部任务会话。"
          : undefined,
    note: "任务会话是用户声明的挂钟时间，不等同于输入活跃时长，也不是前台时长。",
  });

  if (!isHidden("network")) {
    const network: ReportNetwork = report.network;
    sections.push({
      id: "network",
      title: "网络日总量",
      kind: "list",
      items: network.hasData
        ? [
            `下载 ${formatBytes(network.downBytes)}`,
            `上传 ${formatBytes(network.upBytes)}`,
          ]
        : [],
      emptyText: network.hasData
        ? undefined
        : "数据不足：当日没有网络流量记录。",
      note: "只保存每日上下行总量，不包含时间位置、连接明细或域名。",
    });
  }

  return {
    date: report.date,
    title,
    subtitle: DAILY_REPORT_SUBTITLE,
    empty: false,
    emptyText: null,
    sections,
  };
}

/** Markdown copy of a report layout; hidden items are already absent. */
export function dailyReportMarkdown(layout: DailyReportLayout): string {
  const lines: string[] = [`# ${layout.title}`, "", `> ${layout.subtitle}`, ""];
  if (layout.empty) {
    lines.push(layout.emptyText ?? "数据不足。", "");
    return lines.join("\n").trimEnd() + "\n";
  }
  for (const section of layout.sections) {
    lines.push(`## ${section.title}`, "");
    if (section.kind === "metrics") {
      for (const metric of section.metrics) {
        lines.push(`- **${metric.label}**：${metric.value}`);
      }
    } else if (section.kind === "list") {
      if (section.items.length === 0 && section.emptyText) {
        lines.push(`- ${section.emptyText}`);
      } else {
        for (const item of section.items) lines.push(`- ${item}`);
      }
    } else {
      lines.push(
        "| 指标 | 当日 | 近 7 日均值 | 上周同日 |",
        "| --- | --- | --- | --- |",
      );
      for (const row of section.rows) {
        lines.push(
          `| ${row.label} | ${row.current} | ${row.sevenDay} | ${row.lastWeek} |`,
        );
      }
    }
    if (section.note) lines.push("", `> ${section.note}`);
    lines.push("");
  }
  return lines.join("\n").trimEnd() + "\n";
}

/** Plain-text copy of a report layout; hidden items are already absent. */
export function dailyReportPlainText(layout: DailyReportLayout): string {
  const lines: string[] = [layout.title, layout.subtitle, ""];
  if (layout.empty) {
    lines.push(layout.emptyText ?? "数据不足。");
    return lines.join("\n") + "\n";
  }
  layout.sections.forEach((section, index) => {
    if (index > 0) lines.push("");
    lines.push(`【${section.title}】`);
    if (section.kind === "metrics") {
      for (const metric of section.metrics) {
        lines.push(`${metric.label}：${metric.value}`);
      }
    } else if (section.kind === "list") {
      if (section.items.length === 0 && section.emptyText) {
        lines.push(section.emptyText);
      } else {
        for (const item of section.items) lines.push(item);
      }
    } else {
      for (const row of section.rows) {
        lines.push(
          `${row.label}：当日 ${row.current}；近7日均值 ${row.sevenDay}；上周同日 ${row.lastWeek}`,
        );
      }
    }
    if (section.note) lines.push(`说明：${section.note}`);
  });
  return lines.join("\n").trimEnd() + "\n";
}

/** Flatten every visible string in a layout (used by preview/PNG tests). */
export function dailyReportStrings(layout: DailyReportLayout): string[] {
  const out: string[] = [layout.title, layout.subtitle];
  if (layout.emptyText) out.push(layout.emptyText);
  for (const section of layout.sections) {
    out.push(section.title);
    if (section.note) out.push(section.note);
    if (section.kind === "metrics") {
      for (const metric of section.metrics)
        out.push(metric.label, metric.value);
    } else if (section.kind === "list") {
      out.push(...section.items);
      if (section.emptyText) out.push(section.emptyText);
    } else {
      for (const row of section.rows) {
        out.push(row.label, row.current, row.sevenDay, row.lastWeek);
      }
    }
  }
  return out;
}
