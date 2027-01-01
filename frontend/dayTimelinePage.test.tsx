import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import DailyReportCard, { DailyReportPreview } from "./DailyReportCard";
import { DayTimelineView, TimelineDateToolbar } from "./DayTimelinePage";
import { buildDailyReportLayout } from "./dailyReport";
import { demoDayOverview } from "./service/demo/timeline";
import type { DayOverview, DayReportSummary, DayTimeline } from "./types";

const DATE = "2026-12-10";
const TODAY = "2026-12-26";

function renderView(overview: DayOverview, date = DATE) {
  return renderToStaticMarkup(
    <DayTimelineView
      date={date}
      today={TODAY}
      overview={overview}
      onDateChange={() => {}}
      onOpenApps={() => {}}
    />,
  );
}

function emptySummary(date: string): DayReportSummary {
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

function emptyTimeline(date: string): DayTimeline {
  return {
    date,
    granularity: "none",
    aggregateOnly: false,
    dayStartSecs: 0,
    dayEndSecs: 86_400,
    foregroundSeconds: 0,
    inputActiveSeconds: 0,
    hourly: [],
    segments: [],
    apps: [],
    minutes: [],
    meetings: [],
    todos: [],
    sessions: [],
    hasData: false,
  };
}

describe("一日时间线页面（静态渲染）", () => {
  it("日期工具栏提供前后一天、日期输入与今天，并限制未来日期", () => {
    const html = renderToStaticMarkup(
      <TimelineDateToolbar
        date={DATE}
        today={TODAY}
        tag="精确前台区段"
        onDateChange={() => {}}
      />,
    );
    expect(html).toContain('aria-label="前一天"');
    expect(html).toContain('aria-label="后一天"');
    expect(html).toContain('aria-label="选择日期"');
    expect(html).toContain('max="2026-12-26"');
    expect(html).toContain('value="2026-12-10"');
    expect(html).toContain("今天");
    expect(html).toContain("精确前台区段");

    const atToday = renderToStaticMarkup(
      <TimelineDateToolbar date={TODAY} today={TODAY} />,
    );
    expect(atToday).toMatch(
      /(aria-label="后一天"[^>]*disabled="")|(disabled=""[^>]*aria-label="后一天")/,
    );
    expect(atToday).toMatch(/(<button[^>]*disabled=""[^>]*>今天<\/button>)/);
    const earliest = renderToStaticMarkup(
      <TimelineDateToolbar date="0001-01-01" today={TODAY} />,
    );
    expect(earliest).toMatch(
      /(aria-label="前一天"[^>]*disabled="")|(disabled=""[^>]*aria-label="前一天")/,
    );
  });

  it("精确区段日展示三种口径、应用泳道、叠加层、网络卡与日报卡", () => {
    const overview = demoDayOverview(DATE);
    const html = renderView(overview);
    expect(html).toContain("三种时间口径图例");
    expect(html).toContain("前台（含无操作）");
    expect(html).toContain("输入活跃");
    expect(html).toContain("任务会话（用户声明）");
    expect(html).toContain("三种口径相互独立，不合成单一“生产力”数字");
    expect(html).toContain("24 小时时间线");
    expect(html).toContain("00:00");
    expect(html).toContain("09:00");
    expect(html).toContain("24:00");
    expect(html).toContain("查看 09 点输入详情");
    expect(html.match(/查看 \d\d 点输入详情/g) ?? []).toHaveLength(24);
    expect(html).toContain("在应用洞察中查看 Code.exe");
    expect(html).toContain("Code.exe 前台泳道");
    expect(html).toContain('class="tl-segment"');
    expect(html).not.toContain("仅聚合数据，无前台区段");
    expect(html).toContain("会议时间带");
    expect(html).toContain("项目周会");
    expect(html).toContain("任务会话时间带");
    expect(html).toContain("整理本周记录");
    expect(html).toContain("待办标记时间带");
    expect(html).toContain("回复评审意见");
    expect(html).toContain("网络日总量");
    expect(html).toContain("只有每日上下行总量摘要，不伪造时间位置");
    // Network summary is a separate card outside the timeline panel.
    const panelStart = html.indexOf("panel tl-panel");
    const networkStart = html.indexOf("tl-network-card");
    const reportStart = html.indexOf("本地日报卡");
    expect(panelStart).toBeGreaterThan(-1);
    expect(networkStart).toBeGreaterThan(panelStart);
    expect(reportStart).toBeGreaterThan(networkStart);
    const timelinePanel = html.slice(
      panelStart,
      html.indexOf("</section>", panelStart),
    );
    expect(timelinePanel).not.toContain("网络日总量");
    expect(html).toContain("本地日报卡");
    expect(html).toContain("复制 Markdown");
    expect(html).toContain("复制文本");
    expect(html).toContain("导出 1080px PNG");
    expect(html).toContain("隐藏应用名称");
    expect(html).toContain("逐项隐藏");
    expect(html).toContain("本地日报预览：2026-12-10");
    expect(html).toContain("近 7 日日期切换");
    expect(html).toContain("查看 2026-12-09");
    expect(html).not.toMatch(/\stitle=/);
  });

  it("小时聚合旧日期显著标注仅聚合数据，不渲染精确区段", () => {
    const base = demoDayOverview(DATE);
    const overview: DayOverview = {
      ...base,
      timeline: {
        ...base.timeline,
        granularity: "hourly",
        aggregateOnly: true,
        segments: [],
      },
    };
    const html = renderView(overview);
    expect(html).toContain("仅聚合数据，无前台区段");
    expect(html).toContain("小时粒度（仅聚合）");
    expect(html).toContain('class="tl-hour-block"');
    expect(html).not.toContain('class="tl-segment"');
    expect(html).toContain("小时粒度聚合");
  });

  it("空数据日显示空状态与数据不足日报，不渲染空洞时间线", () => {
    const base = demoDayOverview(DATE);
    const overview: DayOverview = {
      timeline: emptyTimeline(DATE),
      report: {
        ...base.report,
        summary: emptySummary(DATE),
        previousSevenDays: base.report.previousSevenDays.map((day) => ({
          ...day,
          hasData: false,
        })),
        lastWeekSameDay: null,
        apps: [],
        categories: [],
        plannedTodos: [],
        completedTodos: [],
        meetings: [],
        sessions: [],
        network: {
          date: DATE,
          upBytes: 0,
          downBytes: 0,
          hasData: false,
        },
        hasAnyData: false,
      },
    };
    const html = renderView(overview);
    expect(html).toContain("当日暂无时间线记录");
    expect(html).not.toContain("24 小时时间线");
    expect(html).toContain("数据不足");
    expect(html).toContain("没有输入活动、前台、日程或任务会话数据");
    expect(html).toContain("数据不足：这一天没有可用的本地记录。");
    expect(html).toContain("report-preview-empty");
  });

  it("日报预览在隐藏应用名称和逐项隐藏后不渲染对应内容", () => {
    const overview = demoDayOverview(DATE);
    const layout = buildDailyReportLayout(overview.report, {
      hidden: new Set(["meeting:" + overview.report.meetings[0].id]),
      hideAppNames: true,
    });
    const html = renderToStaticMarkup(<DailyReportPreview layout={layout} />);
    expect(html).toContain("应用 1");
    expect(html).not.toContain("Code.exe");
    expect(html).not.toContain("chrome.exe");
    expect(html).not.toContain(overview.report.meetings[0].title);
    expect(html).toContain("数据不足");
  });

  it("日报卡提供快捷开关、逐项隐藏、复制与 PNG 导出入口", () => {
    const overview = demoDayOverview(DATE);
    const html = renderToStaticMarkup(
      <DailyReportCard report={overview.report} />,
    );
    expect(html).toContain("隐藏应用名称");
    expect(html).toContain('type="checkbox"');
    expect(html).toContain("逐项隐藏");
    expect(html).toContain("勾选的条目不会出现在预览、复制文本与 PNG 中");
    expect(html).toContain("复制 Markdown");
    expect(html).toContain("复制文本");
    expect(html).toContain("导出 1080px PNG");
    expect(html).toContain("本地日报预览");
  });
});
