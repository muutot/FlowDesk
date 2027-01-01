import { beforeEach, describe, expect, it } from "vitest";
import {
  MONTH_MIN_ACTIVE_DAYS,
  WEEK_MIN_ACTIVE_DAYS,
  buildPeriodSnapshot,
  periodBounds,
  periodDefinitions,
  periodDisplayName,
  periodMetricRows,
  periodReportFilename,
  periodReportMarkdown,
  periodReportPlainText,
  resolvePeriodWindow,
  shiftDateKey,
  shiftPeriodAnchor,
  summarizeDays,
  weekStartKey,
  type PeriodDayFacts,
  type PeriodReportSnapshot,
} from "./periodReport";
import {
  demoGetWeeklyReview,
  demoOpenPeriodReport,
  demoSaveWeeklyReview,
  resetDemoPeriodReports,
} from "./service/demo/periodReport";
import type { DayReportSummary, TimelineApp } from "./types";
import type { WeeklyReviewRecord } from "./weeklyReview";

function summary(
  date: string,
  patch: Partial<DayReportSummary> = {},
): DayReportSummary {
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
    ...patch,
  };
}

function app(patch: Partial<TimelineApp> & { app: string }): TimelineApp {
  return {
    app: patch.app,
    foregroundSeconds: patch.foregroundSeconds ?? 600,
    activeSeconds: patch.activeSeconds ?? 300,
    keys: patch.keys ?? 100,
    clicks: patch.clicks ?? 10,
    scrolls: patch.scrolls ?? 2,
    category: patch.category ?? "work",
    categoryName: patch.categoryName ?? "工作",
    color: patch.color ?? "#4f8cff",
  };
}

function facts(
  date: string,
  seconds: number,
  apps: TimelineApp[] = [],
): PeriodDayFacts {
  return {
    summary: summary(date, {
      hasData: true,
      foregroundSeconds: seconds,
      inputActiveSeconds: Math.floor(seconds / 2),
      keys: 120,
      clicks: 12,
      completedTodoCount: 1,
      networkDownBytes: 2048,
    }),
    apps,
  };
}

function readyFacts(
  start: string,
  days: number,
): Record<string, PeriodDayFacts> {
  const map: Record<string, PeriodDayFacts> = {};
  for (let i = 0; i < days; i += 1) {
    const date = shiftDateKey(start, i);
    map[date] = facts(date, 3600 + i * 60, [
      app({
        app: "Code.exe",
        foregroundSeconds: 3600 + i * 60,
        category: "work",
        categoryName: "工作",
        color: "#4f8cff",
      }),
      app({
        app: "Browser.exe",
        foregroundSeconds: 1200,
        category: "browse",
        categoryName: "浏览",
        color: "#22aa88",
      }),
    ]);
  }
  return map;
}

const review: WeeklyReviewRecord = {
  weekStart: "2026-12-14",
  updatedAt: "2026-12-18T10:00:00+08:00",
  decisions: [
    {
      id: "d1",
      at: "2026-12-18T09:55:00+08:00",
      step: "overdue",
      targetId: "todo-1",
      targetTitle: "提交周报",
      decision: "改期到下周",
      note: "等设计确认",
    },
    {
      id: "d2",
      at: "2026-12-18T09:58:00+08:00",
      step: "next_week",
      targetId: "todo-2",
      targetTitle: null,
      decision: "定为下周重点",
      note: "",
    },
  ],
};

describe("周/月报日期与窗口", () => {
  it("跨年、闰年与 ISO 周键正确，日期加减按日历而非本地时区", () => {
    expect(weekStartKey("2027-01-02")).toBe("2026-12-28");
    expect(periodBounds("week", "2027-01-02")).toEqual({
      start: "2026-12-28",
      end: "2027-01-03",
      key: "2026-W53",
    });
    expect(periodBounds("week", "2027-01-04")).toEqual({
      start: "2027-01-04",
      end: "2027-01-10",
      key: "2027-W01",
    });
    expect(periodBounds("month", "2028-02-10")).toEqual({
      start: "2028-02-01",
      end: "2028-02-29",
      key: "2028-02",
    });
    // DST transition dates are pure calendar dates; UTC arithmetic avoids drift.
    expect(shiftDateKey("2026-03-08", 1)).toBe("2026-03-09");
    expect(shiftDateKey("2026-11-01", -1)).toBe("2026-10-31");
    expect(shiftDateKey("2026-12-31", 1)).toBe("2027-01-01");
    expect(shiftPeriodAnchor("month", "2026-01-15", -1)).toBe("2025-12-01");
    expect(shiftPeriodAnchor("month", "2026-12-15", 1)).toBe("2027-01-01");
    expect(periodDisplayName("week", "2026-W53")).toBe("2026 年第 53 周");
    expect(periodDisplayName("month", "2026-02")).toBe("2026 年 2 月");
  });

  it("未来周期拒绝生成；未结束周期只与已结束的等长日期比较", () => {
    expect(() =>
      resolvePeriodWindow("week", "2027-01-04", "2027-01-02"),
    ).toThrow("尚未开始的周期");
    const inWeek = resolvePeriodWindow("week", "2026-12-16", "2026-12-18");
    expect(inWeek).toMatchObject({
      periodKey: "2026-W51",
      periodStart: "2026-12-14",
      periodEnd: "2026-12-20",
      inProgress: true,
      rangeStart: "2026-12-14",
      rangeEnd: "2026-12-18",
      rangeDays: 5,
      comparisonStart: "2026-12-07",
      comparisonEnd: "2026-12-11",
    });
    expect(inWeek.comparisonEnd < inWeek.periodStart).toBe(true);
    expect(shiftDateKey(inWeek.comparisonStart, inWeek.rangeDays - 1)).toBe(
      inWeek.comparisonEnd,
    );

    // Full ended week compares the previous full week.
    expect(
      resolvePeriodWindow("week", "2026-12-09", "2027-01-02"),
    ).toMatchObject({
      inProgress: false,
      rangeStart: "2026-12-07",
      rangeEnd: "2026-12-13",
      comparisonStart: "2026-11-30",
      comparisonEnd: "2026-12-06",
    });
  });

  it("月报未结束：上月在长度内取前缀，否则取等长的已结束区间；已结束对比上月整月", () => {
    const march = resolvePeriodWindow("month", "2026-03-10", "2026-03-31");
    expect(march).toMatchObject({
      inProgress: true,
      rangeStart: "2026-03-01",
      rangeEnd: "2026-03-31",
      rangeDays: 31,
      comparisonStart: "2026-01-29",
      comparisonEnd: "2026-02-28",
    });
    expect(march.comparisonEnd < march.periodStart).toBe(true);

    const midMarch = resolvePeriodWindow("month", "2026-03-20", "2026-03-20");
    expect(midMarch).toMatchObject({
      inProgress: true,
      rangeDays: 20,
      comparisonStart: "2026-02-01",
      comparisonEnd: "2026-02-20",
    });

    const dec = resolvePeriodWindow("month", "2026-12-31", "2026-12-31");
    expect(dec).toMatchObject({
      inProgress: true,
      rangeDays: 31,
      comparisonStart: "2026-10-31",
      comparisonEnd: "2026-11-30",
    });
    expect(dec.comparisonEnd < dec.periodStart).toBe(true);

    const early = resolvePeriodWindow("month", "2026-03-05", "2026-03-05");
    expect(early).toMatchObject({
      rangeDays: 5,
      comparisonStart: "2026-02-01",
      comparisonEnd: "2026-02-05",
    });

    const ended = resolvePeriodWindow("month", "2026-01-10", "2027-01-02");
    expect(ended).toMatchObject({
      inProgress: false,
      rangeStart: "2026-01-01",
      rangeEnd: "2026-01-31",
      comparisonStart: "2025-12-01",
      comparisonEnd: "2025-12-31",
    });
  });
});

describe("快照门槛、冻结与对比", () => {
  it("周报需 3 个活跃日、月报需 10 个活跃日，不足只保留短笺", () => {
    expect(WEEK_MIN_ACTIVE_DAYS).toBe(3);
    expect(MONTH_MIN_ACTIVE_DAYS).toBe(10);
    const week = resolvePeriodWindow("week", "2026-12-16", "2026-12-18");
    const twoDays = buildPeriodSnapshot(week, "2026-12-18T10:00:00+08:00", 1, {
      "2026-12-14": facts("2026-12-14", 3600),
      "2026-12-15": facts("2026-12-15", 3600),
    });
    expect(twoDays.status).toBe("insufficient");
    expect(twoDays.activeDays).toBe(2);
    expect(twoDays.summary).toBeNull();
    expect(twoDays.apps).toEqual([]);
    expect(twoDays.comparison).toBeNull();
    expect(twoDays.note).toContain("2 个活跃日");
    expect(twoDays.note).toContain("少于生成周报所需的 3 个活跃日");
    expect(twoDays.definitions).toContain(
      "周报门槛：至少 3 个活跃日；不足时只保留短笺。",
    );
    const threeDays = buildPeriodSnapshot(
      week,
      "2026-12-18T10:00:00+08:00",
      1,
      readyFacts("2026-12-14", 3),
    );
    expect(threeDays.status).toBe("ready");
    expect(threeDays.activeDays).toBe(3);
    expect(threeDays.summary).not.toBeNull();

    const month = resolvePeriodWindow("month", "2026-12-15", "2026-12-15");
    const nineDays = buildPeriodSnapshot(
      month,
      "2026-12-15T10:00:00+08:00",
      1,
      readyFacts("2026-12-01", 9),
    );
    expect(nineDays.status).toBe("insufficient");
    expect(nineDays.note).toContain("少于生成月报所需的 10 个活跃日");
    expect(nineDays.definitions).toContain(
      "月报门槛：至少 10 个活跃日；不足时只保留短笺。",
    );
    const tenDays = buildPeriodSnapshot(
      month,
      "2026-12-15T10:00:00+08:00",
      1,
      readyFacts("2026-12-01", 10),
    );
    expect(tenDays.status).toBe("ready");
    expect(tenDays.activeDays).toBe(10);
  });

  it("聚合保留应用当时的名称/分类/颜色，定义冻结在快照中，并计算等长对比期", () => {
    const window = resolvePeriodWindow("week", "2026-12-16", "2026-12-18");
    const input = readyFacts("2026-12-14", 5);
    for (const date of ["2026-12-07", "2026-12-08"]) {
      input[date] = facts(date, 1800, [
        app({ app: "Code.exe", category: "legacy", categoryName: "旧分类" }),
      ]);
    }
    const snapshot = buildPeriodSnapshot(
      window,
      "2026-12-18T10:00:00+08:00",
      2,
      input,
    );
    expect(snapshot.id).toBe("week:2026-W51:r2");
    expect(snapshot.revision).toBe(2);
    expect(snapshot.inProgress).toBe(true);
    expect(snapshot.rangeDays).toBe(5);
    expect(snapshot.days.map((day) => day.date)).toEqual([
      "2026-12-14",
      "2026-12-15",
      "2026-12-16",
      "2026-12-17",
      "2026-12-18",
    ]);
    expect(snapshot.definitions).toEqual(periodDefinitions("week"));
    expect(snapshot.apps.map((item) => item.app)).toEqual([
      "Code.exe",
      "Browser.exe",
    ]);
    expect(snapshot.apps[0].categoryName).toBe("工作");
    expect(snapshot.apps[0].color).toBe("#4f8cff");
    expect(snapshot.categories.map((item) => item.name)).toEqual([
      "工作",
      "浏览",
    ]);
    expect(snapshot.categories[0].seconds).toBe(
      snapshot.apps[0].foregroundSeconds,
    );
    // Comparison covers only 5 ended days (Dec 7-11), two of which have data.
    expect(snapshot.comparison).toEqual({
      rangeStart: "2026-12-07",
      rangeEnd: "2026-12-11",
      summary: summarizeDays([
        summary("2026-12-07", {
          hasData: true,
          foregroundSeconds: 1800,
          inputActiveSeconds: 900,
          keys: 120,
          clicks: 12,
          completedTodoCount: 1,
          networkDownBytes: 2048,
        }),
        summary("2026-12-08", {
          hasData: true,
          foregroundSeconds: 1800,
          inputActiveSeconds: 900,
          keys: 120,
          clicks: 12,
          completedTodoCount: 1,
          networkDownBytes: 2048,
        }),
        summary("2026-12-09"),
        summary("2026-12-10"),
        summary("2026-12-11"),
      ]),
    });
    // Later renames cannot alter the already-built snapshot objects.
    input["2026-12-14"].apps[0].categoryName = "改名";
    expect(snapshot.apps[0].categoryName).toBe("工作");
    const rows = periodMetricRows(snapshot);
    expect(rows).toHaveLength(11);
    expect(rows.find((row) => row.key === "foregroundSeconds")?.deltaTone).toBe(
      "up",
    );
    expect(rows.find((row) => row.key === "keys")?.deltaText).toBe(
      "+360 次（+150%）",
    );
    expect(periodMetricRows({ ...snapshot, status: "insufficient" })).toEqual(
      [],
    );
  });
});

describe("导出 Markdown / 纯文本", () => {
  it("就绪周报导出指标、应用、分类、每日摘要、冻结口径与周回顾决定", () => {
    const window = resolvePeriodWindow("week", "2026-12-16", "2026-12-18");
    const snapshot = buildPeriodSnapshot(
      window,
      "2026-12-18T10:00:00+08:00",
      1,
      readyFacts("2026-12-14", 5),
    );
    const markdown = periodReportMarkdown(snapshot, review);
    expect(markdown).toContain("# 周报 · 2026 年第 51 周");
    expect(markdown).toContain(
      "对比范围：进行中周期仅与已结束的等长日期比较（2026-12-07 ~ 2026-12-11）",
    );
    expect(markdown).toContain("| 指标 | 本期 | 对比期 | 变化 |");
    expect(markdown).toContain("| Code.exe | 工作 |");
    expect(markdown).toContain("| 工作 |");
    expect(markdown).toContain("| 2026-12-14 | 是 |");
    expect(markdown).toContain(
      "- 周报门槛：至少 3 个活跃日；不足时只保留短笺。",
    );
    expect(markdown).toContain("## 周回顾决定");
    expect(markdown).toContain(
      "[2 处理逾期] 对象：提交周报 · 决定：改期到下周 · 备注：等设计确认",
    );
    expect(markdown).toContain(
      "[5 下周重点] 对象：todo-2 · 决定：定为下周重点",
    );
    expect(markdown.endsWith("\n")).toBe(true);

    const text = periodReportPlainText(snapshot, review);
    expect(text).not.toContain("| --- |");
    expect(text).toContain("周报 · 2026 年第 51 周");
    expect(text).toContain("[指标比较]");
    expect(text).toContain("- Code.exe（工作）：前台");
    expect(text).toContain("[周回顾决定]");
    expect(text).toContain("提交周报");
  });

  it("数据不足快照只导出短笺与口径；空周回顾有明确说明", () => {
    const window = resolvePeriodWindow("week", "2026-12-16", "2026-12-18");
    const snapshot = buildPeriodSnapshot(
      window,
      "2026-12-18T10:00:00+08:00",
      1,
      {},
    );
    const markdown = periodReportMarkdown(snapshot, {
      weekStart: "2026-12-14",
      updatedAt: "",
      decisions: [],
    });
    expect(markdown).toContain("状态：数据不足（仅短笺）");
    expect(markdown).toContain("> 本周统计范围内有 0 个活跃日");
    expect(markdown).not.toContain("## 指标概览");
    expect(markdown).toContain("## 统计口径（v1）");
    expect(markdown).toContain("本周尚未记录回顾决定。");
    const text = periodReportPlainText(snapshot);
    expect(text).toContain("短笺：本周统计范围内有 0 个活跃日");
    expect(text).not.toContain("[指标比较]");
    expect(periodReportFilename(snapshot, "md")).toBe(
      "flowdesk-week-2026-W51.md",
    );
    expect(
      periodReportFilename(
        { ...snapshot, kind: "month", periodKey: "2026-12" },
        "txt",
      ),
    ).toBe("flowdesk-month-2026-12.txt");
  });
});

describe("演示模式快照与周回顾持久化", () => {
  beforeEach(() => resetDemoPeriodReports());

  it("按需生成、重复打开冻结同一版本、重新生成保留旧快照", () => {
    const first = demoOpenPeriodReport(
      "week",
      "2026-12-16",
      false,
      "2026-12-18",
    );
    expect(first.current.revision).toBe(1);
    expect(first.current.status).toBe("ready");
    expect(first.current.inProgress).toBe(true);
    expect(first.history.map((item) => item.revision)).toEqual([1]);

    const second = demoOpenPeriodReport(
      "week",
      "2026-12-18",
      false,
      "2026-12-18",
    );
    expect(second.current).toEqual(first.current);

    const regenerated = demoOpenPeriodReport(
      "week",
      "2026-12-16",
      true,
      "2026-12-18",
    );
    expect(regenerated.current.revision).toBe(2);
    expect(regenerated.history.map((item) => item.revision)).toEqual([2, 1]);
    expect(regenerated.history[1]).toEqual(first.current);

    const otherWeek = demoOpenPeriodReport(
      "week",
      "2026-12-09",
      false,
      "2026-12-18",
    );
    expect(otherWeek.current.revision).toBe(1);
    expect(otherWeek.current.periodKey).toBe("2026-W50");
  });

  it("周回顾决定保存在独立存储中，按周归一化并可覆盖", () => {
    expect(demoGetWeeklyReview("2026-12-16")).toEqual({
      weekStart: "2026-12-14",
      updatedAt: "",
      decisions: [],
    });
    const saved = demoSaveWeeklyReview("2026-12-16", review.decisions);
    expect(saved.weekStart).toBe("2026-12-14");
    expect(saved.decisions).toEqual(review.decisions);
    expect(demoGetWeeklyReview("2026-12-20")).toEqual(saved);
    const replaced = demoSaveWeeklyReview("2026-12-14", [review.decisions[0]]);
    expect(replaced.decisions).toHaveLength(1);
    expect(demoGetWeeklyReview("2026-12-14").decisions).toHaveLength(1);
  });
});
