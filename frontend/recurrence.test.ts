import { describe, expect, it } from "vitest";
import {
  WEEKDAY_OPTIONS,
  defaultRecurrenceRule,
  describeRecurrence,
  formatRecurrenceDateLabel,
  nextRecurrenceDate,
  previewRecurrenceDates,
  recurrenceWeekdayLabel,
  type RecurrenceRule,
} from "./recurrence";

function rule(overrides: Partial<RecurrenceRule> = {}): RecurrenceRule {
  return { ...defaultRecurrenceRule(), ...overrides };
}

describe("共享重复规则引擎（与 Rust common::recurrence 同一组向量）", () => {
  it("月锚点 31 日在短月钳制并在闰年回到 31 日", () => {
    const r = rule({ frequency: "monthly", anchorDay: 31 });
    const anchor = "2026-01-31";
    const next = nextRecurrenceDate(r, anchor, anchor, 1, anchor);
    expect(next).toBe("2026-02-28");
    expect(nextRecurrenceDate(r, anchor, next!, 2, anchor)).toBe("2026-03-31");

    const leap = "2024-01-31";
    const leapNext = nextRecurrenceDate(r, leap, leap, 1, leap);
    expect(leapNext).toBe("2024-02-29");
    expect(nextRecurrenceDate(r, leap, leapNext!, 2, leap)).toBe("2024-03-31");
  });

  it("每月最后一天与第 N 个周几（含第 5 个不足取最后一个）", () => {
    const last = rule({ frequency: "monthly", monthMode: "last_day" });
    const anchor = "2026-01-31";
    const feb = nextRecurrenceDate(last, anchor, anchor, 1, anchor);
    expect(feb).toBe("2026-02-28");
    expect(nextRecurrenceDate(last, anchor, feb!, 2, anchor)).toBe(
      "2026-03-31",
    );

    const nth = rule({
      frequency: "monthly",
      monthMode: "nth_weekday",
      monthNth: 2,
      monthWeekday: 2,
    });
    const nthAnchor = "2026-01-13";
    const next = nextRecurrenceDate(nth, nthAnchor, nthAnchor, 1, nthAnchor);
    expect(next).toBe("2026-02-10");
    expect(nextRecurrenceDate(nth, nthAnchor, next!, 2, nthAnchor)).toBe(
      "2026-03-10",
    );

    const fifth = rule({
      frequency: "monthly",
      monthMode: "nth_weekday",
      monthNth: 5,
      monthWeekday: 1,
    });
    const fifthAnchor = "2026-01-26";
    expect(
      nextRecurrenceDate(fifth, fifthAnchor, fifthAnchor, 1, fifthAnchor),
    ).toBe("2026-02-23");
  });

  it("每周多选星期按间隔周和锚定周推进", () => {
    const r = rule({ frequency: "weekly", interval: 2, weekdays: [5, 1, 3] });
    const anchor = "2026-01-05";
    const wed = nextRecurrenceDate(r, anchor, anchor, 1, anchor);
    expect(wed).toBe("2026-01-07");
    const fri = nextRecurrenceDate(r, anchor, wed!, 2, anchor);
    expect(fri).toBe("2026-01-09");
    expect(nextRecurrenceDate(r, anchor, fri!, 3, anchor)).toBe("2026-01-19");
  });

  it("按完成日从本地完成日计算 N 天/周/月", () => {
    const daily = rule({
      interval: 3,
      basis: "completion",
    });
    expect(
      nextRecurrenceDate(daily, "2026-01-01", "2026-01-01", 1, "2026-03-10"),
    ).toBe("2026-03-13");

    const monthly = rule({
      frequency: "monthly",
      basis: "completion",
      monthMode: "last_day",
    });
    expect(
      nextRecurrenceDate(monthly, "2026-01-31", "2026-01-31", 1, "2026-01-31"),
    ).toBe("2026-02-28");

    const weekly = rule({
      frequency: "weekly",
      basis: "completion",
      weekdays: [1, 3],
    });
    expect(
      nextRecurrenceDate(weekly, "2026-01-01", "2026-01-01", 1, "2026-01-07"),
    ).toBe("2026-01-12");
  });

  it("落后策略：保留全部 / 只保留最新 / 等完成再做，准时不受影响", () => {
    const anchor = "2026-01-01";
    const completedOn = "2026-03-01";
    expect(nextRecurrenceDate(rule(), anchor, anchor, 1, completedOn)).toBe(
      "2026-01-02",
    );
    expect(
      nextRecurrenceDate(
        rule({ catchUp: "latest_only" }),
        anchor,
        anchor,
        1,
        completedOn,
      ),
    ).toBe(completedOn);
    expect(
      nextRecurrenceDate(
        rule({ catchUp: "wait_done" }),
        anchor,
        anchor,
        1,
        completedOn,
      ),
    ).toBe("2026-03-02");
    expect(
      nextRecurrenceDate(
        rule({ catchUp: "wait_done" }),
        anchor,
        anchor,
        1,
        anchor,
      ),
    ).toBe("2026-01-02");
  });

  it("结束条件按次数与含当天的结束日期终止", () => {
    const anchor = "2026-01-01";
    const counted = rule({ count: 3 });
    expect(nextRecurrenceDate(counted, anchor, anchor, 1, anchor)).toBe(
      "2026-01-02",
    );
    expect(nextRecurrenceDate(counted, anchor, "2026-01-02", 2, anchor)).toBe(
      "2026-01-03",
    );
    expect(
      nextRecurrenceDate(counted, anchor, "2026-01-03", 3, anchor),
    ).toBeNull();

    const until = rule({ until: "2026-01-03" });
    expect(nextRecurrenceDate(until, anchor, "2026-01-02", 2, anchor)).toBe(
      "2026-01-03",
    );
    expect(
      nextRecurrenceDate(until, anchor, "2026-01-03", 3, anchor),
    ).toBeNull();
  });

  it("按本地日历日推进，跨夏令时切换日期不偏移", () => {
    const spring = "2026-03-07";
    const daily = rule();
    const mar8 = nextRecurrenceDate(daily, spring, spring, 1, spring);
    expect(mar8).toBe("2026-03-08");
    expect(nextRecurrenceDate(daily, spring, mar8!, 2, spring)).toBe(
      "2026-03-09",
    );

    const weekly = rule({ frequency: "weekly", weekdays: [7] });
    const anchor = "2026-10-25";
    const nov1 = nextRecurrenceDate(weekly, anchor, anchor, 1, anchor);
    expect(nov1).toBe("2026-11-01");
    expect(nextRecurrenceDate(weekly, anchor, nov1!, 2, anchor)).toBe(
      "2026-11-08",
    );

    const completion = rule({ interval: 2, basis: "completion" });
    expect(
      nextRecurrenceDate(completion, spring, spring, 1, "2026-03-08"),
    ).toBe("2026-03-10");
  });

  it("暂停与预览遵守结束条件和暂停状态", () => {
    const anchor = "2026-01-01";
    const counted = rule({ count: 3 });
    expect(
      previewRecurrenceDates(counted, anchor, anchor, 1, anchor, 3),
    ).toEqual(["2026-01-01", "2026-01-02", "2026-01-03"]);
    expect(
      previewRecurrenceDates(
        { ...counted, paused: true },
        anchor,
        anchor,
        1,
        anchor,
        3,
      ),
    ).toEqual([]);
    expect(previewRecurrenceDates(rule(), anchor, null, 1, anchor, 3)).toEqual(
      [],
    );
    expect(
      previewRecurrenceDates(
        rule({ interval: 3, basis: "completion" }),
        anchor,
        anchor,
        1,
        "2026-03-01",
        3,
      ),
    ).toEqual(["2026-03-04", "2026-03-07", "2026-03-10"]);
  });

  it("分享给会议的预览文案保持原有标签", () => {
    const meeting = (overrides: Partial<RecurrenceRule>) =>
      describeRecurrence(rule(overrides), { style: "meeting" });
    expect(meeting({})).toBe("每天");
    expect(
      meeting({ interval: 2, frequency: "weekly", weekdays: [1, 5] }),
    ).toBe("每 2 周 · 周一、周五");
    expect(meeting({ frequency: "weekly", weekdays: [3] })).toBe("每周三");
    expect(meeting({ frequency: "monthly", anchorDay: 31 })).toBe("每月 31 日");
    expect(meeting({ frequency: "monthly", interval: 2, anchorDay: 15 })).toBe(
      "每 2 个月 · 每月 15 日",
    );
    expect(meeting({ interval: 3, until: "2026-12-31" })).toBe(
      "每 3 天 · 至 2026.12.31",
    );
  });

  it("待办预览文案描述基准、落后策略、月布局、结束与暂停", () => {
    expect(describeRecurrence(rule())).toBe("每天 · 按截止日期 · 落后保留全部");
    expect(describeRecurrence(rule({ basis: "completion" }))).toBe(
      "每天 · 按完成日",
    );
    expect(describeRecurrence(rule({ catchUp: "latest_only" }))).toContain(
      "落后只保留最新",
    );
    expect(describeRecurrence(rule({ catchUp: "wait_done" }))).toContain(
      "落后等完成再做",
    );
    expect(
      describeRecurrence(
        rule({ frequency: "weekly", interval: 2, weekdays: [5, 1] }),
      ),
    ).toBe("每 2 周（周一、周五） · 按截止日期 · 落后保留全部");
    expect(describeRecurrence(rule({ frequency: "weekly" }))).toBe(
      "每周（沿用截止日期的星期） · 按截止日期 · 落后保留全部",
    );
    expect(
      describeRecurrence(rule({ frequency: "monthly", anchorDay: 31 })),
    ).toBe("每个月（每月 31 日，短月取月末） · 按截止日期 · 落后保留全部");
    expect(
      describeRecurrence(rule({ frequency: "monthly", monthMode: "last_day" })),
    ).toBe("每个月（最后一天） · 按截止日期 · 落后保留全部");
    expect(
      describeRecurrence(
        rule({
          frequency: "monthly",
          monthMode: "nth_weekday",
          monthNth: 2,
          monthWeekday: 2,
        }),
      ),
    ).toBe("每个月（第 2 个周二） · 按截止日期 · 落后保留全部");
    expect(
      describeRecurrence(
        rule({
          frequency: "monthly",
          monthMode: "nth_weekday",
          monthNth: 5,
          monthWeekday: 1,
        }),
      ),
    ).toBe(
      "每个月（第 5 个周一，不足时取最后一个） · 按截止日期 · 落后保留全部",
    );
    expect(
      describeRecurrence(
        rule({
          until: "2026-01-31",
          count: 5,
          paused: true,
        }),
      ),
    ).toBe(
      "每天 · 按截止日期 · 落后保留全部 · 到 2026-01-31 结束 · 共 5 次 · 已暂停",
    );
  });

  it("日期标签与星期表与会议共享", () => {
    expect(WEEKDAY_OPTIONS.map((day) => day.label)).toEqual([
      "周一",
      "周二",
      "周三",
      "周四",
      "周五",
      "周六",
      "周日",
    ]);
    expect(recurrenceWeekdayLabel(1)).toBe("周一");
    expect(recurrenceWeekdayLabel(0)).toBe("");
    expect(formatRecurrenceDateLabel("2026-01-05")).toBe("2026-01-05 周一");
    expect(formatRecurrenceDateLabel("2026-11-01")).toBe("2026-11-01 周日");
    expect(formatRecurrenceDateLabel("not-a-date")).toBe("not-a-date");
  });
});
