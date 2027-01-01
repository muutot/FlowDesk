import { describe, expect, it } from "vitest";
import {
  dayRangePct,
  formatTimelineMinutes,
  granularityLabel,
  hourDetail,
  hourlyIntensity,
  hourlyTooltip,
  minuteRangePct,
  sessionLabel,
  todoMarkerLabel,
} from "./dayTimeline";
import { demoDayOverview } from "./service/demo/timeline";
import type { DayTimeline } from "./types";

function timeline(overrides: Partial<DayTimeline> = {}): DayTimeline {
  return {
    date: "2026-12-26",
    granularity: "segments",
    aggregateOnly: false,
    dayStartSecs: 0,
    dayEndSecs: 86_400,
    foregroundSeconds: 4200,
    inputActiveSeconds: 60,
    hourly: [],
    segments: [
      { startSecs: 33_000, endSecs: 34_800, app: "Code.exe" },
      { startSecs: 34_200, endSecs: 36_600, app: "chrome.exe" },
    ],
    apps: [
      {
        app: "Code.exe",
        category: "code",
        categoryName: "开发",
        color: "#a78bfa",
        foregroundSeconds: 1800,
        activeSeconds: 30,
        keys: 10,
        clicks: 2,
        scrolls: 1,
      },
      {
        app: "chrome.exe",
        category: "browse",
        categoryName: "浏览",
        color: "#60a5fa",
        foregroundSeconds: 2400,
        activeSeconds: 30,
        keys: 5,
        clicks: 1,
        scrolls: 0,
      },
    ],
    minutes: [
      {
        minuteOfDay: 9 * 60 + 15,
        keys: 4,
        clicks: 1,
        scrolls: 0,
        activeSeconds: 20,
      },
    ],
    meetings: [],
    todos: [],
    sessions: [],
    hasData: true,
    ...overrides,
  };
}

describe("时间线纯函数", () => {
  it("按 24 小时聚合分钟输入强度并忽略越界分钟", () => {
    const hours = hourlyIntensity([
      {
        minuteOfDay: 9 * 60 + 5,
        keys: 10,
        clicks: 2,
        scrolls: 1,
        activeSeconds: 30,
      },
      {
        minuteOfDay: 9 * 60 + 20,
        keys: 5,
        clicks: 0,
        scrolls: 0,
        activeSeconds: 10,
      },
      {
        minuteOfDay: 10 * 60,
        keys: 3,
        clicks: 0,
        scrolls: 0,
        activeSeconds: 5,
      },
      {
        minuteOfDay: 23 * 60 + 59,
        keys: 1,
        clicks: 1,
        scrolls: 0,
        activeSeconds: 2,
      },
      {
        minuteOfDay: 1440,
        keys: 99,
        clicks: 99,
        scrolls: 99,
        activeSeconds: 60,
      },
      { minuteOfDay: -1, keys: 99, clicks: 99, scrolls: 99, activeSeconds: 60 },
    ]);
    expect(hours).toHaveLength(24);
    expect(hours[9]).toMatchObject({
      keys: 15,
      clicks: 2,
      scrolls: 1,
      activeSeconds: 40,
      intensity: 18,
      heightPct: 100,
    });
    expect(hours[10]).toMatchObject({ intensity: 3, heightPct: 17 });
    expect(hours[23]).toMatchObject({ intensity: 2, heightPct: 11 });
    expect(hours[0].heightPct).toBe(0);
    expect(hours.reduce((sum, hour) => sum + hour.keys, 0)).toBe(19);
    expect(hourlyTooltip(hours[9])).toContain("09:00–10:00");
    expect(hourlyTooltip(hours[9])).toContain("按键 15");
    expect(hourlyTooltip(hours[0])).toContain("无输入活跃记录");
  });

  it("小时详情按精确区段裁切，并在仅聚合时改用小时聚合", () => {
    const day = timeline();
    const nine = hourDetail(day, 9);
    expect(nine.label).toBe("09:00–10:00");
    expect(nine.keys).toBe(4);
    expect(nine.aggregateOnly).toBe(false);
    const shares = new Map(nine.apps.map((app) => [app.app, app.seconds]));
    expect(shares.get("Code.exe")).toBe(1800);
    expect(shares.get("chrome.exe")).toBe(1800);
    const ten = hourDetail(day, 10);
    expect(ten.apps).toHaveLength(1);
    expect(ten.apps[0]).toMatchObject({
      app: "chrome.exe",
      seconds: 600,
      color: "#60a5fa",
    });

    const aggregate = timeline({
      granularity: "hourly",
      aggregateOnly: true,
      segments: [],
      hourly: [
        { hour: 9, app: "Code.exe", seconds: 1200 },
        { hour: 9, app: "chrome.exe", seconds: 600 },
        { hour: 10, app: "Code.exe", seconds: 300 },
      ],
    });
    const aggregateNine = hourDetail(aggregate, 9);
    expect(aggregateNine.aggregateOnly).toBe(true);
    const aggregateShares = new Map(
      aggregateNine.apps.map((app) => [app.app, app.seconds]),
    );
    expect(aggregateShares.get("Code.exe")).toBe(1200);
    expect(aggregateShares.get("chrome.exe")).toBe(600);
    expect(hourDetail(aggregate, 11).apps).toEqual([]);
    expect(granularityLabel(day)).toBe("精确前台区段");
    expect(granularityLabel(aggregate)).toBe("小时粒度（仅聚合）");
    expect(granularityLabel(timeline({ granularity: "none" }))).toBe(
      "无前台记录",
    );
  });

  it("百分比定位钳制在 0–100，时间与标签格式稳定", () => {
    expect(minuteRangePct(0, 720)).toEqual({ leftPct: 0, widthPct: 50 });
    expect(minuteRangePct(720, 1440)).toEqual({
      leftPct: 50,
      widthPct: 50,
    });
    expect(minuteRangePct(-30, 2000)).toEqual({
      leftPct: 0,
      widthPct: 100,
    });
    expect(dayRangePct(-10, 43_200, 0, 86_400)).toEqual({
      leftPct: 0,
      widthPct: 50,
    });
    expect(dayRangePct(0, 100_000, 0, 86_400)).toEqual({
      leftPct: 0,
      widthPct: 100,
    });
    expect(formatTimelineMinutes(0)).toBe("00:00");
    expect(formatTimelineMinutes(600)).toBe("10:00");
    expect(formatTimelineMinutes(1440)).toBe("24:00");
    expect(formatTimelineMinutes(2000)).toBe("24:00");
    expect(
      todoMarkerLabel({
        id: "t1",
        title: "写周报",
        kind: "planned",
        minuteOfDay: null,
        done: false,
      }),
    ).toBe("计划 · 全天 · 写周报");
    expect(
      todoMarkerLabel({
        id: "t1",
        title: "写周报",
        kind: "done",
        minuteOfDay: 920,
        done: true,
      }),
    ).toBe("完成 · 15:20 · 写周报（已完成）");
    expect(
      sessionLabel({
        id: "s1",
        todoId: "t1",
        title: "写周报",
        status: "completed",
        source: "manual",
        startSecs: 0,
        endSecs: 3600,
        startMinute: 570,
        endMinute: 630,
        seconds: 3600,
      }),
    ).toBe("09:30–10:30 · 写周报 · 1 小时 · 手动补录");
  });
});

describe("演示用一日时间线夹具", () => {
  it("同一日期结果确定，并有近 7 日摘要与上周同日", () => {
    const first = demoDayOverview("2026-12-10");
    const second = demoDayOverview("2026-12-10");
    expect(first).toEqual(second);
    expect(first.timeline.date).toBe("2026-12-10");
    expect(first.timeline.granularity).toBe("segments");
    expect(first.timeline.segments.length).toBeGreaterThan(0);
    expect(first.timeline.apps.length).toBeGreaterThan(0);
    expect(first.report.previousSevenDays).toHaveLength(7);
    expect(first.report.previousSevenDays.map((day) => day.date)).toEqual([
      "2026-12-03",
      "2026-12-04",
      "2026-12-05",
      "2026-12-06",
      "2026-12-07",
      "2026-12-08",
      "2026-12-09",
    ]);
    expect(first.report.lastWeekSameDay?.date).toBe("2026-12-03");
    expect(first.report.hasAnyData).toBe(true);
    expect(first.report.summary.foregroundSeconds).toBe(
      first.timeline.foregroundSeconds,
    );
  });

  it("升级前日期只给小时聚合，不生成精确前台区段", () => {
    const legacy = demoDayOverview("2025-12-31");
    expect(legacy.timeline.granularity).toBe("hourly");
    expect(legacy.timeline.aggregateOnly).toBe(true);
    expect(legacy.timeline.segments).toEqual([]);
    expect(legacy.timeline.hourly.length).toBeGreaterThan(0);
    expect(legacy.timeline.foregroundSeconds).toBeGreaterThan(0);
  });
});
