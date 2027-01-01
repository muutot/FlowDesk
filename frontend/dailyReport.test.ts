import { describe, expect, it } from "vitest";
import {
  DEFAULT_REPORT_HIDE_STATE,
  buildDailyReportLayout,
  dailyReportMarkdown,
  dailyReportPlainText,
  dailyReportStrings,
  reportHideItems,
} from "./dailyReport";
import type { DailyReportData, DayReportSummary, TimelineApp } from "./types";

function summary(overrides: Partial<DayReportSummary> = {}): DayReportSummary {
  return {
    date: "2026-12-26",
    keys: 1200,
    clicks: 300,
    scrolls: 45,
    inputActiveSeconds: 5400,
    foregroundSeconds: 7200,
    sessionSeconds: 3600,
    plannedTodoCount: 2,
    completedTodoCount: 1,
    meetingCount: 2,
    networkUpBytes: 1_048_576,
    networkDownBytes: 2_097_152,
    hasData: true,
    ...overrides,
  };
}

function app(overrides: Partial<TimelineApp> & { app: string }): TimelineApp {
  return {
    category: "other",
    categoryName: "其它",
    color: "#94a3b8",
    foregroundSeconds: 0,
    activeSeconds: 0,
    keys: 0,
    clicks: 0,
    scrolls: 0,
    ...overrides,
  };
}

function report(overrides: Partial<DailyReportData> = {}): DailyReportData {
  const previousSevenDays: DayReportSummary[] = [
    summary({
      date: "2026-12-19",
      keys: 800,
      clicks: 200,
      scrolls: 30,
      inputActiveSeconds: 4800,
      foregroundSeconds: 6000,
      sessionSeconds: 2400,
      completedTodoCount: 0,
      meetingCount: 1,
    }),
    summary({
      date: "2026-12-20",
      keys: 1000,
      clicks: 250,
      scrolls: 40,
      inputActiveSeconds: 5400,
      foregroundSeconds: 7200,
      sessionSeconds: 3600,
      completedTodoCount: 1,
      meetingCount: 2,
    }),
    summary({
      date: "2026-12-21",
      keys: 1200,
      clicks: 300,
      scrolls: 50,
      inputActiveSeconds: 6000,
      foregroundSeconds: 8400,
      sessionSeconds: 4800,
      completedTodoCount: 2,
      meetingCount: 3,
    }),
    summary({
      date: "2026-12-22",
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
    }),
    summary({
      date: "2026-12-23",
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
    }),
    summary({
      date: "2026-12-24",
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
    }),
    summary({
      date: "2026-12-25",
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
    }),
  ];
  return {
    date: "2026-12-26",
    summary: summary(),
    previousSevenDays,
    lastWeekSameDay: previousSevenDays[0],
    apps: [
      app({
        app: "Code.exe",
        category: "code",
        categoryName: "开发",
        color: "#a78bfa",
        foregroundSeconds: 3600,
        activeSeconds: 2400,
        keys: 500,
        clicks: 100,
      }),
      app({
        app: "chrome.exe",
        category: "browse",
        categoryName: "浏览",
        color: "#60a5fa",
        foregroundSeconds: 2400,
        activeSeconds: 1800,
        keys: 300,
        clicks: 120,
      }),
      app({
        app: "WINWORD.EXE",
        category: "office",
        categoryName: "办公",
        color: "#fbbf24",
        foregroundSeconds: 600,
        activeSeconds: 400,
        keys: 120,
        clicks: 30,
      }),
      app({
        app: "Telegram.exe",
        category: "talk",
        categoryName: "沟通",
        color: "#34d399",
        foregroundSeconds: 300,
        activeSeconds: 200,
        keys: 80,
        clicks: 20,
      }),
      app({
        app: "steam.exe",
        category: "game",
        categoryName: "游戏",
        color: "#f472b6",
        foregroundSeconds: 200,
        activeSeconds: 100,
        keys: 40,
        clicks: 10,
      }),
      app({
        app: "explorer.exe",
        foregroundSeconds: 100,
        activeSeconds: 50,
        keys: 10,
        clicks: 5,
      }),
    ],
    categories: [
      { id: "code", name: "开发", color: "#a78bfa", seconds: 3600 },
      { id: "browse", name: "浏览", color: "#60a5fa", seconds: 2400 },
      { id: "office", name: "办公", color: "#fbbf24", seconds: 600 },
    ],
    plannedTodos: [
      {
        id: "p1",
        title: "写周报",
        done: false,
        dueTime: "17:30",
        doneTime: null,
      },
      {
        id: "p2",
        title: "评审文档",
        done: true,
        dueTime: null,
        doneTime: null,
      },
    ],
    completedTodos: [
      {
        id: "c1",
        title: "回复邮件",
        done: true,
        dueTime: "17:30",
        doneTime: "15:20",
      },
    ],
    meetings: [
      {
        id: "m1",
        title: "项目周会",
        startTime: "10:00",
        durationMinutes: 60,
        startMinute: 600,
        endMinute: 660,
      },
      {
        id: "m2",
        title: "需求同步",
        startTime: "14:30",
        durationMinutes: 30,
        startMinute: 870,
        endMinute: 900,
      },
    ],
    sessions: [
      {
        id: "s1",
        todoId: "p1",
        title: "写周报",
        status: "completed",
        source: "timer",
        startSecs: 100,
        endSecs: 5500,
        startMinute: 570,
        endMinute: 660,
        seconds: 5400,
      },
      {
        id: "s2",
        todoId: "p2",
        title: null,
        status: "completed",
        source: "manual",
        startSecs: 600,
        endSecs: 4200,
        startMinute: 840,
        endMinute: 900,
        seconds: 3600,
      },
    ],
    network: {
      date: "2026-12-26",
      upBytes: 1_048_576,
      downBytes: 2_097_152,
      hasData: true,
    },
    hasAnyData: true,
    ...overrides,
  };
}

describe("确定性本地中文日报模板", () => {
  it("生成固定中文分区、三种口径与 Top 5 列表，重复调用结果一致", () => {
    const data = report();
    const first = buildDailyReportLayout(data);
    const second = buildDailyReportLayout(data);
    expect(first).toEqual(second);
    expect(first.empty).toBe(false);
    expect(first.title).toBe("FlowDesk 日报 · 2026-12-26");
    expect(first.subtitle).toContain("无 AI");
    expect(first.subtitle).toContain("无网络请求");
    expect(first.sections.map((section) => section.id)).toEqual([
      "overview",
      "comparisons",
      "apps",
      "categories",
      "todos",
      "meetings",
      "sessions",
      "network",
    ]);
    const strings = dailyReportStrings(first);
    for (const text of [
      "前台（含无操作）",
      "输入活跃",
      "任务会话（用户声明）",
      "不合成单一“生产力”数字",
      "1,200 次",
      "1 小时 30 分钟",
      "2 小时",
      "1 小时",
      "计划 2 项 · 完成 1 项",
      "2 场",
      "1. Code.exe",
      "按键 500",
      "点击 100",
      "开发",
      "55%",
      "36%",
      "9%",
      "计划 · 写周报（17:30 到期）",
      "完成 · 回复邮件（15:20 完成） · 到期 17:30",
      "10:00–11:00 · 项目周会 · 60 分钟",
      "09:30–11:00 · 写周报 · 1 小时 30 分钟 · 计时器",
      "14:00–15:00 · 未关联待办标题 · 1 小时 · 手动补录",
      "下载 2.00 MB",
      "上传 1.00 MB",
    ]) {
      expect(strings.join("\n")).toContain(text);
    }
    // Top 5 only: the sixth app is not listed in the report card.
    expect(strings.join("\n")).not.toContain("explorer.exe");
    expect(first.sections[0].kind).toBe("metrics");
    const markdown = dailyReportMarkdown(first);
    expect(markdown).toContain("# FlowDesk 日报 · 2026-12-26");
    expect(markdown).toContain("| 指标 | 当日 | 近 7 日均值 | 上周同日 |");
    expect(markdown).toContain("- **按键**：");
    const plain = dailyReportPlainText(first);
    expect(plain).toContain("【当日概览】");
    expect(plain).toContain("说明：三个时间口径相互独立");
    expect(plain).not.toContain("explorer.exe");
  });

  it("对比近 7 日均值只使用有数据的日期，并对比上周同日", () => {
    const layout = buildDailyReportLayout(report());
    const comparisons = layout.sections.find(
      (section) => section.id === "comparisons",
    );
    expect(comparisons?.kind).toBe("comparisons");
    if (!comparisons || comparisons.kind !== "comparisons") return;
    const byKey = new Map(comparisons.rows.map((row) => [row.key, row]));
    expect(byKey.get("keys")).toMatchObject({
      current: "1,200 次",
      sevenDay: "1,000 次（+20%）",
      lastWeek: "800 次（+50%）",
      sevenDayInsufficient: false,
      lastWeekInsufficient: false,
    });
    expect(byKey.get("scrolls")?.sevenDay).toBe("40 次（+13%）");
    expect(byKey.get("inputActive")).toMatchObject({
      current: "1 小时 30 分钟",
      sevenDay: "1 小时 30 分钟（持平）",
      lastWeek: "1 小时 20 分钟（+13%）",
    });
    expect(byKey.get("completed")).toMatchObject({
      current: "1 项",
      sevenDay: "1 项（持平）",
      lastWeek: "0 项（新增）",
    });
    expect(byKey.get("meetings")?.lastWeek).toBe("1 场（+100%）");
    expect(comparisons.note).toContain("有效对比日少于 2 天");
  });

  it("数据不足的基线与空数据日明确显示数据不足而不输出空洞报告", () => {
    const sparse = report({
      previousSevenDays: [
        summary({ date: "2026-12-25", keys: 900 }),
        summary({ date: "2026-12-24", hasData: false, keys: 0 }),
      ],
      lastWeekSameDay: summary({
        date: "2026-12-19",
        hasData: false,
        keys: 0,
      }),
    });
    const sparseLayout = buildDailyReportLayout(sparse);
    const comparisons = sparseLayout.sections.find(
      (section) => section.id === "comparisons",
    );
    if (!comparisons || comparisons.kind !== "comparisons")
      throw new Error("missing comparisons");
    for (const row of comparisons.rows) {
      expect(row.sevenDay, row.label).toBe("数据不足");
      expect(row.lastWeek, row.label).toBe("数据不足");
      expect(row.sevenDayInsufficient).toBe(true);
      expect(row.lastWeekInsufficient).toBe(true);
    }
    expect(dailyReportStrings(sparseLayout).join("\n")).not.toMatch(/[+-]\d+%/);

    const empty = report({
      hasAnyData: false,
      summary: summary({
        hasData: false,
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
      }),
      apps: [],
      categories: [],
      plannedTodos: [],
      completedTodos: [],
      meetings: [],
      sessions: [],
      network: {
        date: "2026-12-26",
        upBytes: 0,
        downBytes: 0,
        hasData: false,
      },
    });
    const emptyLayout = buildDailyReportLayout(empty);
    expect(emptyLayout.empty).toBe(true);
    expect(emptyLayout.sections).toEqual([]);
    expect(emptyLayout.emptyText).toBe("数据不足：这一天没有可用的本地记录。");
    expect(dailyReportMarkdown(emptyLayout)).not.toContain("## ");
    expect(dailyReportMarkdown(emptyLayout)).toContain("数据不足");
    expect(dailyReportPlainText(emptyLayout)).toContain("数据不足");
    expect(reportHideItems(empty)).toEqual([]);
  });

  it("逐项隐藏与快捷隐藏应用名称在布局、Markdown 与纯文本中生效", () => {
    const data = report();
    const items = reportHideItems(data);
    expect(items.map((item) => item.key)).toContain("app:Code.exe");
    expect(items.map((item) => item.key)).not.toContain("app:explorer.exe");
    expect(items.map((item) => item.key)).toContain("category:code");
    expect(items.map((item) => item.key)).toContain("planned-todo:p1");
    expect(items.map((item) => item.key)).toEqual(
      expect.arrayContaining(["meeting:m1", "session:s1", "network"]),
    );

    const hidden = new Set([
      "app:Code.exe",
      "category:code",
      "planned-todo:p1",
      "meeting:m1",
      "session:s1",
      "network",
    ]);
    const layout = buildDailyReportLayout(data, {
      hidden,
      hideAppNames: false,
    });
    const all = [
      dailyReportStrings(layout).join("\n"),
      dailyReportMarkdown(layout),
      dailyReportPlainText(layout),
    ].join("\n");
    for (const absent of [
      "Code.exe",
      "开发",
      "写周报",
      "项目周会",
      "网络日总量",
      "下载 2.00 MB",
    ]) {
      expect(all).not.toContain(absent);
    }
    for (const present of [
      "chrome.exe",
      "评审文档",
      "需求同步",
      "回复邮件",
      "任务会话（用户声明）",
    ]) {
      expect(all).toContain(present);
    }
    // Hiding a category also removes its label from app rows.
    const categoryHidden = buildDailyReportLayout(data, {
      hidden: new Set(["category:code"]),
      hideAppNames: false,
    });
    expect(categoryHidden.sections).toContainEqual(
      expect.objectContaining({
        id: "categories",
        items: expect.not.arrayContaining([expect.stringContaining("开发")]),
      }),
    );
    expect(dailyReportStrings(categoryHidden).join("\n")).not.toContain("开发");
    expect(dailyReportStrings(categoryHidden).join("\n")).toContain("Code.exe");

    const anonymized = buildDailyReportLayout(data, {
      hidden: new Set<string>(),
      hideAppNames: true,
    });
    const anonymizedAll = [
      dailyReportStrings(anonymized).join("\n"),
      dailyReportMarkdown(anonymized),
      dailyReportPlainText(anonymized),
    ].join("\n");
    for (const name of [
      "Code.exe",
      "chrome.exe",
      "WINWORD.EXE",
      "Telegram.exe",
      "steam.exe",
    ]) {
      expect(anonymizedAll).not.toContain(name);
    }
    expect(anonymizedAll).toContain("应用 1");
    expect(anonymizedAll).toContain("应用 5");
    expect(anonymizedAll).toContain("开发");

    const allAppsHidden = buildDailyReportLayout(data, {
      hidden: new Set([
        "app:Code.exe",
        "app:chrome.exe",
        "app:WINWORD.EXE",
        "app:Telegram.exe",
        "app:steam.exe",
      ]),
      hideAppNames: false,
    });
    const appsSection = allAppsHidden.sections.find(
      (section) => section.id === "apps",
    );
    expect(appsSection).toMatchObject({
      kind: "list",
      items: [],
      emptyText: "已隐藏全部应用。",
    });
    expect(dailyReportStrings(allAppsHidden).join("\n")).not.toContain(
      "Code.exe",
    );
    expect(buildDailyReportLayout(data, DEFAULT_REPORT_HIDE_STATE)).toEqual(
      buildDailyReportLayout(data),
    );
  });
});
