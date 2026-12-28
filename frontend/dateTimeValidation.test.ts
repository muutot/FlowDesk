import { describe, expect, it } from "vitest";
import {
  type DateTimeDraft,
  type DateTimeSegment,
  dateTimeDraftFromValue,
  dateTimeValueFromDraft,
  editDateTimeSegment,
  validDateTime,
} from "./DateTimeFields";

function typeSegments(
  initialDate: string,
  initialTime: string,
  edits: [DateTimeSegment, string][],
  showSeconds = true,
) {
  let draft: DateTimeDraft = dateTimeDraftFromValue(initialDate, initialTime);
  const emitted: { date: string; time: string }[] = [];
  for (const [segment, raw] of edits) {
    const result = editDateTimeSegment(draft, segment, raw, showSeconds);
    draft = result.draft;
    if (result.value) emitted.push(result.value);
  }
  return { draft, emitted };
}

describe("日期时间手动输入强校验", () => {
  it("接受真实存在的日期和完整时间", () => {
    expect(validDateTime("2026-12-10", "06:05:00")).toBe(true);
    expect(validDateTime("2024-02-29", "23:59:59")).toBe(true);
    expect(validDateTime("2026-12-10", "")).toBe(true);
    expect(validDateTime("", "")).toBe(true);
  });

  it("拒绝不存在的日历日与闰年误判", () => {
    expect(validDateTime("2026-02-30", "")).toBe(false);
    expect(validDateTime("2026-04-31", "")).toBe(false);
    expect(validDateTime("2025-02-29", "")).toBe(false);
  });

  it("拒绝越界时间与非补零格式", () => {
    expect(validDateTime("2026-12-10", "24:00:00")).toBe(false);
    expect(validDateTime("2026-12-10", "12:60:00")).toBe(false);
    expect(validDateTime("2026-12-10", "12:30:60")).toBe(false);
    expect(validDateTime("2026-12-10", "6:05:00")).toBe(false);
  });

  it("拒绝格式不完整的日期", () => {
    expect(validDateTime("26-12-10", "")).toBe(false);
    expect(validDateTime("2026-1-10", "")).toBe(false);
  });
});

describe("日期时间分段草稿状态机", () => {
  it("空日期可以逐段输入 2026/12/25，不完整输入不触发 onChange", () => {
    const { draft, emitted } = typeSegments("", "", [
      ["year", "2026"],
      ["month", "12"],
      ["day", "25"],
    ]);
    expect(emitted).toEqual([{ date: "2026-12-25", time: "" }]);
    expect(draft).toEqual({
      year: "2026",
      month: "12",
      day: "25",
      hour: "",
      minute: "",
      second: "",
    });
  });

  it("已有日期下空时间可以逐段输入 09/30，中途分段不丢已完成段", () => {
    let draft = dateTimeDraftFromValue("2026-12-25", "");
    const hour = editDateTimeSegment(draft, "hour", "09");
    expect(hour.value).toBeNull();
    expect(hour.draft.hour).toBe("09");
    draft = hour.draft;
    const minute = editDateTimeSegment(draft, "minute", "30");
    expect(minute.value).toEqual({
      date: "2026-12-25",
      time: "09:30:00",
    });
    expect(minute.draft).toMatchObject({ hour: "09", minute: "30" });

    const minutesOnly = typeSegments(
      "2026-12-25",
      "",
      [
        ["hour", "09"],
        ["minute", "30"],
      ],
      false,
    );
    expect(minutesOnly.emitted).toEqual([
      { date: "2026-12-25", time: "09:30" },
    ]);
  });

  it("清空月份后保留年月日其余段并可重输", () => {
    let draft = dateTimeDraftFromValue("2026-12-25", "");
    const cleared = editDateTimeSegment(draft, "month", "");
    expect(cleared.value).toEqual({ date: "", time: "" });
    expect(cleared.draft).toMatchObject({ year: "2026", month: "", day: "25" });
    draft = cleared.draft;
    const restored = editDateTimeSegment(draft, "month", "12");
    expect(restored.value).toEqual({ date: "2026-12-25", time: "" });
    expect(restored.draft.month).toBe("12");
  });

  it("清空日期时同步输出空时间，重输日期后时间恢复", () => {
    const draft = dateTimeDraftFromValue("2026-12-25", "09:30:00");
    const cleared = editDateTimeSegment(draft, "day", "");
    expect(cleared.value).toEqual({ date: "", time: "" });
    expect(cleared.draft).toMatchObject({
      hour: "09",
      minute: "30",
      second: "00",
    });
    const restored = editDateTimeSegment(cleared.draft, "day", "25");
    expect(restored.value).toEqual({
      date: "2026-12-25",
      time: "09:30:00",
    });
  });

  it("不完整与非法输入不触发 onChange，也不会产生无日期的时间", () => {
    const draft = dateTimeDraftFromValue("2026-01-31", "");
    expect(editDateTimeSegment(draft, "month", "13").value).toBeNull();
    expect(editDateTimeSegment(draft, "day", "32").value).toBeNull();
    expect(editDateTimeSegment(draft, "hour", "24").value).toBeNull();
    expect(editDateTimeSegment(draft, "minute", "60").value).toBeNull();
    const feb = dateTimeDraftFromValue("2026-02-10", "");
    const invalidFebDay = editDateTimeSegment(feb, "day", "31");
    expect(invalidFebDay.value).toBeNull();
    expect(invalidFebDay.draft).toBe(feb);

    let empty = dateTimeDraftFromValue("", "");
    const hour = editDateTimeSegment(empty, "hour", "09");
    expect(hour.value).toBeNull();
    empty = hour.draft;
    const minute = editDateTimeSegment(empty, "minute", "30");
    expect(minute.value).toBeNull();
    expect(dateTimeValueFromDraft(minute.draft)).toEqual({
      date: "",
      time: "",
    });
    const dated = typeSegments("", "", [
      ["hour", "09"],
      ["minute", "30"],
      ["year", "2026"],
      ["month", "12"],
      ["day", "25"],
    ]);
    expect(dated.emitted).toEqual([{ date: "2026-12-25", time: "09:30:00" }]);
  });

  it("切换年月导致日期不存在时清空日段并通知模型", () => {
    const jan = dateTimeDraftFromValue("2026-01-31", "");
    const feb = editDateTimeSegment(jan, "month", "02");
    expect(feb.draft).toMatchObject({ year: "2026", month: "02", day: "" });
    expect(feb.value).toEqual({ date: "", time: "" });
  });
});
