import { describe, expect, it } from "vitest";
import {
  DEFAULT_REPORT_HIDE_STATE,
  buildDailyReportLayout,
  dailyReportStrings,
} from "./dailyReport";
import {
  DAILY_REPORT_PNG_WIDTH,
  buildReportPngModel,
  drawReportPng,
  reportPngStrings,
  wrapReportText,
} from "./dailyReportPng";
import type { DailyReportData } from "./types";

function report(): DailyReportData {
  return {
    date: "2026-12-26",
    summary: {
      date: "2026-12-26",
      keys: 100,
      clicks: 20,
      scrolls: 3,
      inputActiveSeconds: 600,
      foregroundSeconds: 1200,
      sessionSeconds: 900,
      plannedTodoCount: 1,
      completedTodoCount: 1,
      meetingCount: 1,
      networkUpBytes: 1024,
      networkDownBytes: 2048,
      hasData: true,
    },
    previousSevenDays: [],
    lastWeekSameDay: null,
    apps: [
      {
        app: "SecretApp.exe",
        category: "code",
        categoryName: "开发",
        color: "#a78bfa",
        foregroundSeconds: 1200,
        activeSeconds: 600,
        keys: 100,
        clicks: 20,
        scrolls: 3,
      },
    ],
    categories: [{ id: "code", name: "开发", color: "#a78bfa", seconds: 1200 }],
    plannedTodos: [
      {
        id: "p1",
        title: "私密计划",
        done: false,
        dueTime: null,
        doneTime: null,
      },
    ],
    completedTodos: [],
    meetings: [
      {
        id: "m1",
        title: "私密会议",
        startTime: "10:00",
        durationMinutes: 30,
        startMinute: 600,
        endMinute: 630,
      },
    ],
    sessions: [
      {
        id: "s1",
        todoId: "p1",
        title: "私密会话",
        status: "completed",
        source: "timer",
        startSecs: 0,
        endSecs: 900,
        startMinute: 600,
        endMinute: 615,
        seconds: 900,
      },
    ],
    network: {
      date: "2026-12-26",
      upBytes: 1024,
      downBytes: 2048,
      hasData: true,
    },
    hasAnyData: true,
  };
}

describe("1080px PNG 日报布局模型", () => {
  it("固定 1080px 宽、确定性高度并覆盖所有可见文本", () => {
    const layout = buildDailyReportLayout(report());
    const first = buildReportPngModel(layout);
    const second = buildReportPngModel(layout);
    expect(first).toEqual(second);
    expect(first.width).toBe(DAILY_REPORT_PNG_WIDTH);
    expect(first.width).toBe(1080);
    expect(first.height).toBeGreaterThan(400);
    expect(first.height).toBeLessThan(20000);
    const texts = reportPngStrings(first).join("\n");
    expect(texts).toContain("FlowDesk 日报 · 2026-12-26");
    expect(texts).toContain("当日概览");
    expect(texts).toContain("对比近 7 日均值与上周同日");
    expect(texts).toContain("数据不足");
    expect(texts).toContain("SecretApp.exe");
    for (const op of first.ops) {
      if (op.kind === "rect") {
        expect(op.w).toBeGreaterThanOrEqual(0);
        expect(op.h).toBeGreaterThanOrEqual(0);
        expect(op.x).toBeGreaterThanOrEqual(0);
        expect(op.y).toBeGreaterThanOrEqual(0);
      } else {
        expect(op.x).toBeGreaterThanOrEqual(0);
        expect(op.y).toBeGreaterThanOrEqual(0);
        expect(op.size).toBeGreaterThan(0);
      }
    }
  });

  it("隐藏项与隐藏应用名称不出现在模型文本和实际绘制调用中", () => {
    const layout = buildDailyReportLayout(report(), {
      hidden: new Set([
        "meeting:m1",
        "planned-todo:p1",
        "session:s1",
        "network",
      ]),
      hideAppNames: true,
    });
    const model = buildReportPngModel(layout);
    const texts = reportPngStrings(model);
    const joined = texts.join("\n");
    for (const absent of [
      "SecretApp.exe",
      "私密计划",
      "私密会议",
      "私密会话",
      "下载",
      "上传",
    ]) {
      expect(joined).not.toContain(absent);
    }
    expect(joined).toContain("应用 1");
    // The actual canvas draw calls only consume model ops, never raw report data.
    const drawn: string[] = [];
    const ctx = {
      fillStyle: "",
      font: "",
      textBaseline: "",
      textAlign: "",
      save() {},
      restore() {},
      fillRect() {},
      beginPath() {},
      moveTo() {},
      arcTo() {},
      closePath() {},
      fill() {},
      fillText(text: string) {
        drawn.push(text);
      },
    } as unknown as CanvasRenderingContext2D;
    drawReportPng(ctx, model);
    expect(drawn).toEqual(texts);
    expect(drawn.join("\n")).not.toContain("SecretApp.exe");
    expect(drawn.join("\n")).not.toContain("私密会议");
  });

  it("空数据日只渲染数据不足，不生成各分区", () => {
    const layout = buildDailyReportLayout({
      ...report(),
      hasAnyData: false,
    });
    const model = buildReportPngModel(layout);
    expect(model.width).toBe(1080);
    const joined = reportPngStrings(model).join("\n");
    expect(joined).toContain("数据不足");
    expect(joined).not.toContain("当日概览");
    expect(joined).not.toContain("SecretApp.exe");
  });

  it("文本折行保留全部字符且每行不超过估算宽度", () => {
    const input = "这是一段用于验证 PNG 自动折行的中文与 English mixed text。";
    const lines = wrapReportText(input, 20, 160);
    expect(lines.length).toBeGreaterThan(1);
    expect(lines.join("")).toBe(input);
    for (const line of lines) {
      let width = 0;
      for (const ch of line) {
        const code = ch.codePointAt(0) ?? 0;
        width +=
          code > 0x2e7f
            ? 20
            : ch === " "
              ? 20 * 0.32
              : /[A-Z]/.test(ch)
                ? 20 * 0.68
                : /[ilI.,:;'|!]/.test(ch)
                  ? 20 * 0.3
                  : 20 * 0.58;
      }
      expect(width).toBeLessThanOrEqual(160 + 0.01);
    }
  });

  it("布局字符串不包含隐藏项原始数据（防回归）", () => {
    const layout = buildDailyReportLayout(report(), {
      ...DEFAULT_REPORT_HIDE_STATE,
      hideAppNames: true,
    });
    const strings = dailyReportStrings(layout).join("\n");
    expect(strings).not.toContain("SecretApp.exe");
    expect(
      reportPngStrings(buildReportPngModel(layout)).join("\n"),
    ).not.toContain("SecretApp.exe");
  });
});
