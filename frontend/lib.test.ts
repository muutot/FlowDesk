import { describe, it, expect } from "vitest";
import {
  shiftDate,
  delta,
  classify,
  demoReport,
  reportCSV,
  appInsights,
  topShare,
  appName,
  sessionBuckets,
  sessionHours,
  averageSessionSeconds,
  heatRgb,
  isValidDateKey,
  isValidCustomRange,
  isOverOneYear,
  minuteCoverage,
  previousRange,
  effectiveDemoStart,
  MAX_COMPARE_DAYS,
  startOfWeek,
  startOfMonth,
  presetRange,
  presetLabel,
  compactPresetLabel,
  RANGE_PRESETS,
  DEFAULT_RANGE_PRESET,
  PANEL_DEFAULT_RANGE_PRESET,
  DEFAULT_RANGE_STORAGE_KEY,
  readDefaultRangePreset,
  writeDefaultRangePreset,
  resolveDefaultRangePreset,
  FG_PRESETS,
  fgPresetRange,
  followTodayAnchor,
  fgPresetLabel,
  fgRangeLabel,
  shiftFgAnchor,
} from "./lib";
describe("统计口径", () => {
  it("appName 只去掉真正的 .exe 后缀", () => {
    expect(appName("foo.exe")).toBe("foo");
    expect(appName("foo.EXE")).toBe("foo");
    expect(appName("fooXexe")).toBe("fooXexe");
    expect(appName("code.exe")).toBe("Visual Studio Code");
  });
  it("滚动不会混进鼠标点击", () =>
    expect(classify({ a: 10, m_left: 2, m_scroll_up: 8 })).toEqual({
      keys: 10,
      clicks: 2,
      scrolls: 8,
      total: 20,
    }));
  it("零基期不编造增长百分比", () => expect(delta(100, 0)).toBeNull());
  it("手工输入日期按真实日历校验", () => {
    expect(isValidDateKey("2026-02-28")).toBe(true);
    expect(isValidDateKey("2024-02-29")).toBe(true);
    expect(isValidDateKey("2026-02-31")).toBe(false);
    expect(isValidDateKey("2026-2-8")).toBe(false);
    expect(isValidDateKey("not-a-date")).toBe(false);
    expect(isValidDateKey("0099-12-28")).toBe(true);
    expect(isValidDateKey("0000-01-01")).toBe(false);
    expect(isValidDateKey("9999-12-31")).toBe(true);
    expect(isValidDateKey("10000-01-01")).toBe(false);
  });
  it("自定义时段不限跨度，校验日期、顺序与今天上限", () => {
    expect(isValidCustomRange("2020-01-01", "2026-11-01", "2026-11-01")).toBe(
      true,
    );
    expect(isValidCustomRange("1014-01-01", "2026-12-29", "2026-12-29")).toBe(
      true,
    );
    expect(isValidCustomRange("5001-01-01", "9999-12-31", "9999-12-31")).toBe(
      true,
    );
    expect(isValidCustomRange("0001-01-02", "0001-01-02", "0001-01-02")).toBe(
      true,
    );
    expect(isValidCustomRange("0001-01-01", "0001-01-01", "0001-01-01")).toBe(
      true,
    );
    expect(isValidCustomRange("1013-12-31", "2026-12-29", "2026-12-29")).toBe(
      true,
    );
    expect(isValidCustomRange("2026-11-02", "2026-11-01", "2026-11-01")).toBe(
      false,
    );
    expect(isValidCustomRange("2026-11-01", "2026-11-02", "2026-11-01")).toBe(
      false,
    );
    expect(isValidCustomRange("2026-02-31", "2026-03-01", "2026-03-01")).toBe(
      false,
    );
    expect(isValidCustomRange("bad", "2026-11-01", "2026-11-01")).toBe(false);
  });
  it("超过一年不比较，前一时段保持在日历内", () => {
    expect(MAX_COMPARE_DAYS).toBe(366);
    expect(isOverOneYear("2024-01-01", "2024-12-31")).toBe(false);
    expect(isOverOneYear("2024-01-01", "2025-01-01")).toBe(true);
    expect(previousRange("2024-01-01", "2024-12-31")).toEqual({
      start: "2022-12-31",
      end: "2023-12-31",
    });
    expect(previousRange("2024-01-01", "2025-01-01")).toBeNull();
    expect(previousRange("0001-01-02", "0001-01-02")).toEqual({
      start: "0001-01-01",
      end: "0001-01-01",
    });
    expect(previousRange("0001-01-01", "0001-01-01")).toBeNull();
    expect(effectiveDemoStart("2020-01-01", "2026-12-29")).toBe("2024-01-01");
    expect(effectiveDemoStart("2025-06-01", "2026-12-29")).toBe("2025-06-01");
    expect(effectiveDemoStart("2010-01-01", "2010-12-31")).toBe("2010-01-01");
  });
  it("分钟明细覆盖范围按所选时段判定", () => {
    expect(minuteCoverage(demoReport("2026-11-22", "2026-11-28"))).toEqual({
      kind: "full",
      from: "2026-08-30",
    });
    expect(minuteCoverage(demoReport("2024-01-01", "2025-12-31"))).toEqual({
      kind: "partial",
      from: "2025-10-02",
    });
    expect(minuteCoverage(demoReport("2010-01-01", "2010-12-31"))).toEqual({
      kind: "none",
      from: null,
    });
    const report = demoReport("2026-11-22", "2026-11-28");
    report.current.activity.coverage_start = "2026-11-27";
    expect(minuteCoverage(report)).toEqual({
      kind: "partial",
      from: "2026-11-27",
    });
    report.current.activity.coverage_start = "2026-12-05";
    expect(minuteCoverage(report)).toEqual({
      kind: "none",
      from: "2026-12-05",
    });
  });
  it("日期跨月跨年正确", () => {
    expect(shiftDate("2026-01-01", -1)).toBe("2025-12-31");
    expect(shiftDate("2024-03-01", -1)).toBe("2024-02-29");
    expect(shiftDate("0099-12-31", 1)).toBe("0100-01-01");
    expect(shiftDate("0100-01-01", -1)).toBe("0099-12-31");
    expect(shiftDate("0001-01-01", 0)).toBe("0001-01-01");
  });
  it("比较等长且日总量一致", () => {
    const r = demoReport("2026-11-22", "2026-11-28");
    expect(r.compare).toBe(true);
    expect(r.previous_start).toBe("2026-11-15");
    expect(r.previous_end).toBe("2026-11-21");
    expect(r.current.daily.length).toBe(7);
    expect(r.current.daily.reduce((s, d) => s + d.total, 0)).toBe(
      r.current.totals.total,
    );
  });
  it("演示报表超过一年不比较，只返回汇总数据", () => {
    const r = demoReport("2024-01-01", "2025-12-31");
    expect(r.compare).toBe(false);
    expect(r.previous).toBeNull();
    expect(r.previous_start).toBeNull();
    expect(r.previous_end).toBeNull();
    expect(r.current.daily).toEqual([]);
    expect(r.current.activity.daily).toEqual([]);
    expect(r.current.totals.total).toBeGreaterThan(0);
    expect(r.current.active_days).toBe(731);

    // Chosen start before the demo window shrinks to the earliest data date;
    // over one year no daily series is generated at all.
    const clamped = demoReport("2023-01-01", "2025-12-31");
    expect(clamped.start).toBe("2024-01-01");
    expect(clamped.end).toBe("2025-12-31");
    expect(clamped.compare).toBe(false);
    expect(clamped.previous).toBeNull();
    expect(clamped.current.daily).toEqual([]);
    expect(clamped.current.activity.daily).toEqual([]);
    expect(clamped.current.totals.total).toBe(r.current.totals.total);
  });
  it("演示报表在 0001-01-01 边界不比较且不产生 NaN", () => {
    const r = demoReport("0001-01-01", "0001-01-01");
    expect(r.start).toBe("0001-01-01");
    expect(r.compare).toBe(false);
    expect(r.previous).toBeNull();
    expect(r.previous_start).toBeNull();
    expect(r.previous_end).toBeNull();
    expect(r.current.daily).toHaveLength(1);
    expect(r.current.daily[0]).toEqual({ date: "0001-01-01", total: 0 });
    expect(r.current.totals.total).toBe(0);
    expect(r.current.activity.keys_per_active_minute).toBe(0);
    expect(
      r.current.activity.apps.every((a) => Number.isFinite(a.active_seconds)),
    ).toBe(true);
  });
  it("演示报表在数据窗口之前返回空时段", () => {
    const r = demoReport("2010-01-01", "2010-12-31");
    expect(r.compare).toBe(true);
    expect(r.current.daily).toHaveLength(365);
    expect(r.current.daily.every((day) => day.total === 0)).toBe(true);
    expect(r.current.totals.total).toBe(0);
    expect(r.current.active_days).toBe(0);
    expect(r.current.activity.coverage_start).toBeNull();
    expect(r.previous?.totals.total).toBe(0);
  });
  it("导出保留 CSV BOM 与键位", () => {
    const csv = reportCSV(demoReport("2026-11-28", "2026-11-28"));
    expect(csv.charCodeAt(0)).toBe(0xfeff);
    expect(csv).toContain('"date","total_inputs"');
    expect(csv).toContain('"space"');
    // Over one year has no daily series; CSV keeps the aggregate key counts.
    const longCsv = reportCSV(demoReport("2024-01-01", "2025-12-31"));
    expect(longCsv.charCodeAt(0)).toBe(0xfeff);
    expect(longCsv).not.toContain("total_inputs");
    expect(longCsv).toContain('"key","count"');
    expect(longCsv).toContain('"space"');
  });
  it("应用洞察保留输入占比、活跃占比与强度", () => {
    const period = demoReport("2026-11-22", "2026-11-28").current;
    const insights = appInsights(period);
    expect(insights[0].app).toBe("code.exe");
    expect(insights.reduce((sum, app) => sum + app.share, 0)).toBeCloseTo(100);
    expect(insights.every((app) => app.inputs_per_minute >= 0)).toBe(true);
    expect(
      topShare(
        insights.map((app) => app.total),
        3,
      ),
    ).toBeCloseTo(88, 1);
  });
  it("输入强度只使用分钟日志自身的计数与秒数", () => {
    const period = demoReport("2026-11-22", "2026-11-28").current;
    const insights = appInsights(period);
    for (const app of insights) {
      expect(app.journal_inputs).toBe(
        (period.activity.apps.find((a) => a.app === app.app)?.keys ?? 0) +
          (period.activity.apps.find((a) => a.app === app.app)?.clicks ?? 0) +
          (period.activity.apps.find((a) => a.app === app.app)?.scrolls ?? 0),
      );
      if (app.active_seconds > 0) {
        // 上限 6480 次/分 = 108 次/秒，远超人类速度且物理上仅当计时口径错误时可达。
        expect(app.inputs_per_minute).toBeLessThanOrEqual(6480);
      }
    }
  });
  it("会话按活跃时长分桶并按开始小时聚合", () => {
    const sessions = [
      {
        start: "2026-11-28T09:00:00",
        end: "2026-11-28T09:03:00",
        keys: 10,
        clicks: 2,
        active_seconds: 180,
      },
      {
        start: "2026-11-28T16:00:00",
        end: "2026-11-28T16:10:00",
        keys: 20,
        clicks: 4,
        active_seconds: 600,
      },
      {
        start: "2026-11-28T16:30:00",
        end: "2026-11-28T17:00:00",
        keys: 30,
        clicks: 6,
        active_seconds: 1500,
      },
    ];
    expect(sessionBuckets(sessions).map((bucket) => bucket.count)).toEqual([
      1, 0, 1, 1,
    ]);
    const hours = sessionHours(sessions);
    expect(hours[9].count).toBe(1);
    expect(hours[16]).toMatchObject({ count: 2, inputs: 60 });
  });
  it("平均每段活跃使用完整时段总量，而不是最近 30 段明细", () => {
    expect(
      averageSessionSeconds({ active_seconds: 18000, session_count: 90 }),
    ).toBe(200);
    expect(
      averageSessionSeconds({ active_seconds: 3000, session_count: 0 }),
    ).toBe(0);
    const period = demoReport("2026-12-01", "2026-12-30").current;
    expect(period.activity.sessions.length).toBeLessThan(
      period.activity.session_count,
    );
    expect(averageSessionSeconds(period.activity)).toBeCloseTo(
      period.activity.active_seconds / period.activity.session_count,
    );
  });
  it("键位热力使用多段彩色映射", () => {
    expect(heatRgb(0, 100)).toBe("40 47 62");
    expect(heatRgb(100, 100)).toBe("160 72 62");
    expect(heatRgb(50, 100)).not.toBe(heatRgb(100, 100));
  });
  it("周起始按周一算，跨月跨年正确", () => {
    expect(startOfWeek("2026-12-06")).toBe("2026-11-30"); // 周日
    expect(startOfWeek("2026-12-07")).toBe("2026-12-07"); // 周一
    expect(startOfWeek("2026-01-01")).toBe("2025-12-29");
  });
  it("月起始固定在 1 号", () => {
    expect(startOfMonth("2026-11-30")).toBe("2026-11-01");
    expect(startOfMonth("2026-01-01")).toBe("2026-01-01");
  });
  it("前台四维筛选：日/周/月/年区间闭合且不越今天", () => {
    const today = "2026-11-30"; // 周一
    expect(FG_PRESETS).toEqual(["day", "week", "month", "year"]);
    expect(fgPresetLabel("year")).toBe("年");
    expect(fgPresetRange("day", today, today)).toEqual({
      start: today,
      end: today,
    });
    // 本周：周一至周日，结尾钳制到今天
    expect(fgPresetRange("week", today, today)).toEqual({
      start: "2026-11-30",
      end: "2026-11-30",
    });
    expect(fgPresetRange("week", "2026-11-25", "2026-11-30")).toEqual({
      start: "2026-11-23",
      end: "2026-11-29",
    });
    // 本月：1 号至月末，年末钳制
    expect(fgPresetRange("month", today, today)).toEqual({
      start: "2026-11-01",
      end: "2026-11-30",
    });
    expect(fgPresetRange("month", "2026-12-15", "2026-12-15")).toEqual({
      start: "2026-12-01",
      end: "2026-12-15",
    });
    // 年：1 月 1 日起，今年结尾钳制到今天，往年完整到 12 月 31 日
    expect(fgPresetRange("year", today, today)).toEqual({
      start: "2026-01-01",
      end: "2026-11-30",
    });
    expect(fgPresetRange("year", "2024-05-20", "2026-11-30")).toEqual({
      start: "2024-01-01",
      end: "2024-12-31",
    });
  });
  it("前台时段平移：周跨月、月钳制月末、年跨年", () => {
    expect(shiftFgAnchor("day", "2026-12-01", -1)).toBe("2026-11-30");
    expect(shiftFgAnchor("week", "2026-12-01", -1)).toBe("2026-11-24");
    // 1 月平移 -1 到上一年 12 月
    expect(shiftFgAnchor("month", "2026-01-15", -1)).toBe("2025-12-15");
    // 3 月 31 日平移 -1 钳制到 2 月 28 日（2026 非闰年）
    expect(shiftFgAnchor("month", "2026-03-31", -1)).toBe("2026-02-28");
    expect(shiftFgAnchor("year", "2026-11-30", -6)).toBe("2020-11-30");
    // 平移回来保持锚点语义（28 → 2/28 → 3/28 不回弹到 31）
    expect(shiftFgAnchor("month", "2026-02-28", 1)).toBe("2026-03-28");
  });
  it("前台时段标签：日/周/月/年可读", () => {
    expect(fgRangeLabel("day", "2026-11-30", "2026-11-30")).toBe("2026.11.30");
    expect(fgRangeLabel("week", "2026-11-23", "2026-11-29")).toBe(
      "11.23 – 11.29",
    );
    expect(fgRangeLabel("month", "2026-11-01", "2026-11-30")).toBe("2026.11");
    expect(fgRangeLabel("year", "2026-01-01", "2026-12-31")).toBe("2026 年");
  });
  it("前台锚点跨午夜跟随今天，手动翻页保持不变", () => {
    // 跨日、跨周（周日→周一）、跨月末、跨年
    expect(followTodayAnchor("2026-11-29", "2026-11-29", "2026-11-30")).toBe(
      "2026-11-30",
    );
    expect(followTodayAnchor("2026-11-30", "2026-11-30", "2026-12-01")).toBe(
      "2026-12-01",
    );
    expect(followTodayAnchor("2026-01-31", "2026-01-31", "2026-02-01")).toBe(
      "2026-02-01",
    );
    expect(followTodayAnchor("2026-12-31", "2026-12-31", "2027-01-01")).toBe(
      "2027-01-01",
    );
    // 手动翻到旧日期后不被新的一天拉走
    expect(followTodayAnchor("2026-11-23", "2026-11-29", "2026-11-30")).toBe(
      "2026-11-23",
    );
    // 跟随后的默认视图始终以新今天结尾（fgIsCurrent 为真）
    const week = followTodayAnchor("2026-11-29", "2026-11-29", "2026-11-30");
    expect(fgPresetRange("week", week, "2026-11-30")).toEqual({
      start: "2026-11-30",
      end: "2026-11-30",
    });
    const month = followTodayAnchor("2026-12-31", "2026-12-31", "2027-01-01");
    expect(fgPresetRange("month", month, "2027-01-01")).toEqual({
      start: "2027-01-01",
      end: "2027-01-01",
    });
    const manual = followTodayAnchor("2026-11-23", "2026-11-29", "2026-11-30");
    expect(fgPresetRange("week", manual, "2026-11-30").end).toBe("2026-11-29");
  });
  it("演示会话按日期分布且最长会话与分桶一致", () => {
    const period = demoReport("2026-12-01", "2026-12-30").current;
    const sessions = period.activity.sessions;
    expect(period.activity.session_count).toBe(90);
    expect(sessions).toHaveLength(30);
    expect(period.activity.longest_session_seconds).toBe(
      Math.max(...sessions.map((session) => session.active_seconds)),
    );
    const startDates = new Set(
      sessions.map((session) => session.start.slice(0, 10)),
    );
    expect(startDates.size).toBeGreaterThan(1);
    expect(
      sessions.some((session) => session.start.slice(0, 10) !== "2026-12-30"),
    ).toBe(true);
    // 会话时间戳使用本地墙上时间，不硬编码固定偏移
    expect(sessions.every((session) => !session.start.includes("+08:00"))).toBe(
      true,
    );
    expect(sessions.every((session) => !session.end.includes("+08:00"))).toBe(
      true,
    );
    const expectedCounts = new Map<number, number>();
    const expectedInputs = new Map<number, number>();
    for (const session of sessions) {
      const hour = new Date(session.start).getHours();
      expectedCounts.set(hour, (expectedCounts.get(hour) ?? 0) + 1);
      expectedInputs.set(
        hour,
        (expectedInputs.get(hour) ?? 0) + session.keys + session.clicks,
      );
    }
    sessionHours(sessions).forEach((bin, hour) => {
      expect(bin.count).toBe(expectedCounts.get(hour) ?? 0);
      expect(bin.inputs).toBe(expectedInputs.get(hour) ?? 0);
    });
  });
  it("快捷筛选器含当日/本周/本月且区间闭合", () => {
    const today = "2026-11-30"; // 周一
    expect(RANGE_PRESETS).toEqual(["day", "week", "month", "7d", "30d"]);
    expect(presetRange("day", today)).toEqual({ start: today, end: today });
    expect(presetRange("week", today)).toEqual({
      start: "2026-11-30",
      end: today,
    });
    expect(presetRange("month", today)).toEqual({
      start: "2026-11-01",
      end: today,
    });
    expect(presetRange("7d", today)?.start).toBe("2026-11-24");
    expect(presetRange("30d", today)?.start).toBe("2026-11-01");
    expect(presetRange("custom", today)).toBeNull();
    expect(presetLabel("week")).toBe("本周");
    expect(presetLabel("month")).toBe("本月");
    expect(compactPresetLabel("7d")).toBe("7 天");
    expect(compactPresetLabel("30d")).toBe("30 天");
    expect(compactPresetLabel("day")).toBe("今天");
    expect(compactPresetLabel("custom")).toBe("自定义");
  });
  it("默认统计时段只接受快捷预设，损坏或自定义值回退为空", () => {
    const storage = (entries: Record<string, string>) => ({
      getItem: (key: string) => entries[key] ?? null,
    });
    expect(DEFAULT_RANGE_STORAGE_KEY).toBe("flowdesk-default-range");
    expect(readDefaultRangePreset(storage({}))).toBeNull();
    for (const preset of RANGE_PRESETS) {
      expect(
        readDefaultRangePreset(
          storage({ [DEFAULT_RANGE_STORAGE_KEY]: preset }),
        ),
      ).toBe(preset);
    }
    expect(
      readDefaultRangePreset(
        storage({ [DEFAULT_RANGE_STORAGE_KEY]: "custom" }),
      ),
    ).toBeNull();
    expect(
      readDefaultRangePreset(storage({ [DEFAULT_RANGE_STORAGE_KEY]: "bogus" })),
    ).toBeNull();
  });
  it("启动默认时段：工作台回到近 7 天，悬浮总览始终默认今天", () => {
    expect(DEFAULT_RANGE_PRESET).toBe("7d");
    expect(PANEL_DEFAULT_RANGE_PRESET).toBe("day");
    expect(resolveDefaultRangePreset(null, false)).toBe("7d");
    expect(resolveDefaultRangePreset(null, true)).toBe("day");
    expect(resolveDefaultRangePreset("month", false)).toBe("month");
    // 默认统计时段只作用于工作台，悬浮总览保持自己的今天默认。
    expect(resolveDefaultRangePreset("month", true)).toBe("day");
  });
  it("保存默认统计时段只写入合法预设", () => {
    const saved = new Map<string, string>();
    const storage = {
      setItem: (key: string, value: string) => saved.set(key, value),
    };
    writeDefaultRangePreset(storage, "day");
    expect(saved.get(DEFAULT_RANGE_STORAGE_KEY)).toBe("day");
    writeDefaultRangePreset(storage, "custom");
    expect(saved.get(DEFAULT_RANGE_STORAGE_KEY)).toBe("day");
  });
});
