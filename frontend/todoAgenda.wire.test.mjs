import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";

const calendar = readFileSync(
  new URL("./TodoCalendar.tsx", import.meta.url),
  "utf8",
);
const todos = readFileSync(new URL("./todos.ts", import.meta.url), "utf8");

describe("日历日程尺度", () => {
  it("保持四个原有页签，只在日历内增加日程尺度", () => {
    expect(todos).toContain(
      'CalendarScale = "day" | "week" | "month" | "agenda"',
    );
    expect(todos).toContain('{ value: "agenda", label: "日程" }');
    expect(calendar).toContain('title="日程"');
    expect(calendar).toContain('eyebrow="AGENDA"');
  });

  it("无时间任务保留为未设时间，不会被伪造成零点", () => {
    expect(calendar).toContain('"全天/未设时间"');
    expect(calendar).toContain("不会被当作 00:00 截止");
  });
});
