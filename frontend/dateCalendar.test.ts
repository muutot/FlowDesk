import { describe, expect, it } from "vitest";
import type { ReactElement, ReactNode } from "react";
import {
  DateCalendarPanel,
  calendarMonthFromDate,
  formatCalendarDate,
  shiftCalendarMonth,
} from "./DateTimeFields";

type ButtonElement = ReactElement<{
  "aria-label"?: string;
  children?: ReactNode;
  onClick?: () => void;
}>;

function buttonsIn(node: ReactNode): ButtonElement[] {
  const found: ButtonElement[] = [];
  const visit = (current: ReactNode) => {
    if (Array.isArray(current)) {
      current.forEach(visit);
      return;
    }
    if (!current || typeof current !== "object") return;
    const element = current as ButtonElement;
    if (element.type === "button") found.push(element);
    const children = element.props?.children;
    if (children !== undefined) visit(children);
  };
  visit(node);
  return found;
}

function calendarHarness(initialDate: string, now: Date) {
  let view = calendarMonthFromDate(initialDate, now);
  let committed = initialDate;
  let commits = 0;
  const render = () =>
    DateCalendarPanel({
      view,
      selectedDate: committed,
      today: "2026-01-15",
      onShiftMonth: (delta) => {
        view = shiftCalendarMonth(view, delta);
      },
      onSelectDay: (day) => {
        committed = formatCalendarDate(view, day);
        commits += 1;
      },
    });
  const press = (predicate: (button: ButtonElement) => boolean) => {
    const button = buttonsIn(render()).find(predicate);
    if (!button) throw new Error("calendar button not found");
    button.props.onClick?.();
  };
  return {
    nextMonth() {
      press((button) => button.props["aria-label"] === "下一月");
    },
    previousMonth() {
      press((button) => button.props["aria-label"] === "上一月");
    },
    pickDay(day: number) {
      press((button) => button.props.children === day);
    },
    get view() {
      return view;
    },
    get date() {
      return committed;
    },
    get commits() {
      return commits;
    },
  };
}

describe("日期弹层翻月与提交分离", () => {
  const now = new Date(2026, 0, 15);

  it("空日期翻月只改变浏览月份，不写入任何日期", () => {
    const harness = calendarHarness("", now);
    expect(harness.view).toEqual({ year: 2026, month: 1 });
    harness.nextMonth();
    expect(harness.view).toEqual({ year: 2026, month: 2 });
    expect(harness.date).toBe("");
    expect(harness.commits).toBe(0);
  });

  it("1 月 31 日翻到 2 月后直接关闭仍保留原日期", () => {
    const harness = calendarHarness("2026-01-31", now);
    harness.nextMonth();
    expect(harness.view).toEqual({ year: 2026, month: 2 });
    expect(harness.date).toBe("2026-01-31");
    expect(harness.commits).toBe(0);
  });

  it("1 月 15 日翻月后不选择也不会提交错误日期", () => {
    const harness = calendarHarness("2026-01-15", now);
    harness.nextMonth();
    expect(harness.date).toBe("2026-01-15");
    expect(harness.commits).toBe(0);
  });

  it("只有点击具体日期才提交所选月份的日期", () => {
    const harness = calendarHarness("2026-01-15", now);
    harness.nextMonth();
    harness.pickDay(15);
    expect(harness.date).toBe("2026-02-15");
    expect(harness.commits).toBe(1);

    const empty = calendarHarness("", now);
    empty.nextMonth();
    empty.pickDay(3);
    expect(empty.date).toBe("2026-02-03");
  });

  it("翻月可跨年且从已提交日期重新打开时回到该月", () => {
    expect(shiftCalendarMonth({ year: 2026, month: 12 }, 1)).toEqual({
      year: 2027,
      month: 1,
    });
    expect(shiftCalendarMonth({ year: 2026, month: 1 }, -1)).toEqual({
      year: 2025,
      month: 12,
    });
    expect(calendarMonthFromDate("2026-01-31", now)).toEqual({
      year: 2026,
      month: 1,
    });
  });
});
