import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { PeriodReportToolbar, PeriodReportView } from "./PeriodReportPage";
import {
  buildPeriodSnapshot,
  periodBounds,
  resolvePeriodWindow,
  shiftDateKey,
  type PeriodDayFacts,
  type PeriodReportSnapshot,
} from "./periodReport";
import type { WeeklyReviewRecord } from "./weeklyReview";

function dayFacts(date: string, seconds: number): PeriodDayFacts {
  return {
    summary: {
      date,
      keys: 100,
      clicks: 10,
      scrolls: 1,
      inputActiveSeconds: seconds / 2,
      foregroundSeconds: seconds,
      sessionSeconds: 0,
      plannedTodoCount: 0,
      completedTodoCount: 1,
      meetingCount: 0,
      networkUpBytes: 0,
      networkDownBytes: 1024,
      hasData: true,
    },
    apps: [
      {
        app: "Code.exe",
        foregroundSeconds: seconds,
        activeSeconds: seconds / 2,
        keys: 100,
        clicks: 10,
        scrolls: 1,
        category: "work",
        categoryName: "工作",
        color: "#4f8cff",
      },
    ],
  };
}

function snapshot(
  kind: "week" | "month",
  activeDays: number,
): PeriodReportSnapshot {
  const window = resolvePeriodWindow(
    kind,
    kind === "week" ? "2026-12-16" : "2026-12-16",
    "2026-12-18",
  );
  const facts: Record<string, PeriodDayFacts> = {};
  for (let i = 0; i < activeDays; i += 1) {
    const date = shiftDateKey(window.rangeStart, i);
    facts[date] = dayFacts(date, 3600);
  }
  return buildPeriodSnapshot(window, "2026-12-18T10:00:00+08:00", 1, facts);
}

const review: WeeklyReviewRecord = {
  weekStart: "2026-12-14",
  updatedAt: "2026-12-18T11:00:00+08:00",
  decisions: [
    {
      id: "d1",
      at: "2026-12-18T10:30:00+08:00",
      step: "inbox",
      targetId: "t1",
      targetTitle: "整理收集箱",
      decision: "保留",
      note: "周五再看",
    },
  ],
};

describe("周/月报页面（静态渲染）", () => {
  it("工具栏包含周期切换、前后导航、重新生成、打印与导出，且无原生 title 属性", () => {
    const html = renderToStaticMarkup(
      <PeriodReportToolbar
        kind="week"
        bounds={periodBounds("week", "2026-12-16")}
        today="2026-12-18"
        canPrevious
        canNext
        history={[
          {
            ...snapshot("week", 5),
            id: "week:2026-W51:r2",
            revision: 2,
            capturedAt: "2026-12-18T11:00:00+08:00",
          },
          {
            ...snapshot("week", 5),
            id: "week:2026-W51:r1",
            revision: 1,
            capturedAt: "2026-12-18T10:00:00+08:00",
          },
        ]}
        selectedId="week:2026-W51:r2"
        onKindChange={() => {}}
        onPrevious={() => {}}
        onNext={() => {}}
        onCurrent={() => {}}
        onRegenerate={() => {}}
        onSelectSnapshot={() => {}}
        onPrint={() => {}}
        onExportMarkdown={() => {}}
        onExportText={() => {}}
      />,
    );
    expect(html).toContain("周报");
    expect(html).toContain("月报");
    expect(html).toContain('aria-label="上一周"');
    expect(html).toContain('aria-label="下一周"');
    expect(html).toContain("重新生成");
    expect(html).toContain("打印视图");
    expect(html).toContain("导出 Markdown");
    expect(html).toContain("导出文本");
    expect(html).toContain('aria-label="选择历史快照"');
    expect(html).toContain("第 2 版");
    expect(html).toContain("（最新）");
    expect(html).toContain("（历史）");
    expect(html).toContain("不启用后台任务");
    expect(html).not.toMatch(/\stitle="/);
  });

  it("无历史快照时不显示选择器；禁用状态正确", () => {
    const html = renderToStaticMarkup(
      <PeriodReportToolbar
        kind="month"
        bounds={periodBounds("month", "2026-12-16")}
        today="2026-12-18"
        isCurrent
        canNext={false}
        actionsDisabled
        onKindChange={() => {}}
        onPrevious={() => {}}
        onNext={() => {}}
        onCurrent={() => {}}
        onRegenerate={() => {}}
        onPrint={() => {}}
        onExportMarkdown={() => {}}
        onExportText={() => {}}
      />,
    );
    expect(html).not.toContain("选择历史快照");
    expect(html).toContain("2026 年 12 月");
    expect(html).toMatch(/aria-label="下一月"[^>]*disabled/);
    expect(html).toMatch(/>本月<\/button>/);
  });

  it("周报就绪快照渲染指标表并与周回顾决定并排展示", () => {
    const html = renderToStaticMarkup(
      <PeriodReportView snapshot={snapshot("week", 5)} review={review} />,
    );
    expect(html).toContain("2026 年第 51 周");
    expect(html).toContain("完整报告 · 进行中");
    expect(html).toContain("指标比较");
    expect(html).toContain("应用分布");
    expect(html).toContain("Code.exe");
    expect(html).toContain("分类分布");
    expect(html).toContain("每日摘要");
    expect(html).toContain("统计口径 v1（已冻结在快照中）");
    expect(html).toContain('aria-label="周回顾决定"');
    expect(html).toContain("整理收集箱");
    expect(html).toContain("保留");
    expect(html).toContain("周五再看");
    expect(html).toContain("不自动改写待办");
    expect(html).toContain("with-weekly-review");
  });

  it("数据不足显示短笺且不渲染表格；月报不显示周回顾面板", () => {
    const short = renderToStaticMarkup(
      <PeriodReportView snapshot={snapshot("week", 2)} review={null} />,
    );
    expect(short).toContain("数据不足 · 短笺");
    expect(short).toContain("数据不足，仅保留短笺");
    expect(short).toContain("少于生成周报所需的 3 个活跃日");
    expect(short).not.toContain("指标比较");
    expect(short).not.toContain("应用分布");

    const month = renderToStaticMarkup(
      <PeriodReportView snapshot={snapshot("month", 5)} review={review} />,
    );
    expect(month).toContain("2026 年 12 月");
    expect(month).toContain("数据不足 · 短笺");
    expect(month).not.toContain("周回顾决定");
    expect(month).not.toContain("with-weekly-review");
  });

  it("周回顾加载/错误/空状态有明确提示", () => {
    const loading = renderToStaticMarkup(
      <PeriodReportView snapshot={snapshot("week", 5)} reviewLoading />,
    );
    expect(loading).toContain("正在读取本周回顾决定");
    const error = renderToStaticMarkup(
      <PeriodReportView
        snapshot={snapshot("week", 5)}
        reviewError="读取失败"
      />,
    );
    expect(error).toContain("读取周回顾决定失败：读取失败");
    const empty = renderToStaticMarkup(
      <PeriodReportView
        snapshot={snapshot("week", 5)}
        review={{ weekStart: "2026-12-14", updatedAt: "", decisions: [] }}
      />,
    );
    expect(empty).toContain("本周尚未记录回顾决定");
  });
});
