import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import TodoMeetings, { MeetingEditor } from "./TodoMeetings";
import type { MeetingItem } from "./types";

const FIXED_NOW = new Date(2026, 11, 22, 12, 0);

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(FIXED_NOW);
});
afterEach(() => {
  vi.useRealTimers();
});

const meeting = (extra: Partial<MeetingItem> = {}): MeetingItem => ({
  id: "meeting-1",
  title: "每日站会",
  date: "2026-12-21",
  start_time: "09:30",
  duration_minutes: 15,
  reminder_lead_seconds: null,
  repeat: "daily",
  repeat_interval: 1,
  repeat_weekdays: [],
  repeat_until: null,
  occurrences: {},
  created_at: "2026-12-01T09:00:00+08:00",
  updated_at: "2026-12-01T09:00:00+08:00",
  ...extra,
});

function renderEditor(item: MeetingItem, occurrenceDate = "2026-12-23") {
  return renderToStaticMarkup(
    <MeetingEditor
      editor={{ mode: "edit", meeting: item, occurrenceDate }}
      todos={[]}
      onClose={() => {}}
      onChanged={async () => {}}
      onOpenTodo={() => {}}
    />,
  );
}

describe("周期会议编辑弹窗的日程上下文", () => {
  it("把本次日程收进标题栏，默认不渲染修改范围说明", () => {
    const html = renderEditor(meeting());
    expect(html).toContain('class="meeting-editor-head"');
    expect(html).toContain(
      'class="meeting-occurrence-chip meeting-kind-recurring"',
    );
    expect(html).toContain("本次：");
    expect(html).toContain("明天 · 12月23日 周三");
    expect(html).toContain("09:30–09:45");
    expect(html).toContain('class="meeting-occurrence-help"');
    expect(html).toContain('aria-label="修改范围说明"');
    expect(html).toContain('data-tip="修改范围说明"');
    expect(html).toContain('aria-expanded="false"');
    // 日程标签位于标题栏、类型标签之前，而不是表单上方单独占一行。
    const headAt = html.indexOf("todo-detail-head");
    const chipAt = html.indexOf("meeting-occurrence-chip");
    const kindAt = html.indexOf("meeting-kind-pill");
    const tabsAt = html.indexOf("meeting-editor-tabs");
    expect(headAt).toBeGreaterThanOrEqual(0);
    expect(chipAt).toBeGreaterThan(headAt);
    expect(chipAt).toBeLessThan(kindAt);
    expect(chipAt).toBeLessThan(tabsAt);
    // 说明与提醒默认收起，不常驻占用空间。
    expect(html).not.toContain("meeting-occurrence-notes");
    expect(html).not.toContain("meeting-occurrence-hint");
    expect(html).not.toContain("不会与其他周期共享");
    expect(html).not.toContain("作用于整个系列");
  });

  it("基本信息页展示会议级提前提醒并按单位回填", () => {
    const html = renderEditor(meeting({ reminder_lead_seconds: 900 }));
    expect(html).toContain("提前提醒（留空用全局）");
    expect(html).toContain('aria-label="提前提醒"');
    expect(html).toContain('aria-label="提前提醒单位"');
    expect(html).toMatch(/aria-label="提前提醒"[^>]*value="15"/);
    const empty = renderEditor(meeting());
    expect(empty).toMatch(/aria-label="提前提醒"[^>]*value=""/);
    expect(empty).toContain("作用于整个会议系列");
  });

  it("一次性会议不显示日程标签与说明按钮", () => {
    const html = renderEditor(
      meeting({ repeat: "none", date: "2026-12-23" }),
      "2026-12-23",
    );
    expect(html).not.toContain("meeting-occurrence-chip");
    expect(html).not.toContain("meeting-occurrence-help");
    expect(html).not.toContain("meeting-occurrence-notes");
    expect(html).not.toContain("修改范围说明");
  });
});

describe("会议月视图", () => {
  const cellHtml = (html: string, day: string) => {
    const start = html.indexOf(`data-date="${day}"`);
    expect(start).toBeGreaterThanOrEqual(0);
    const next = html.indexOf('data-date="', start + 1);
    return html.slice(start, next < 0 ? undefined : next);
  };

  it("补位日期上的会议进入分桶与“本视图”计数", () => {
    vi.setSystemTime(new Date(2026, 11, 17, 12, 0));
    const html = renderToStaticMarkup(
      <TodoMeetings
        meetings={[
          meeting({
            id: "meeting-padding",
            title: "补位日评审",
            date: "2027-01-03",
            repeat: "none",
            repeat_weekdays: [],
          }),
        ]}
        todos={[]}
        onChanged={async () => {}}
        onOpenTodo={() => {}}
      />,
    );
    const cell = cellHtml(html, "2027-01-03");
    expect(cell).toContain('data-meeting-id="meeting-padding"');
    expect(cell).toContain('data-meeting-date="2027-01-03"');
    expect(cell).toContain("补位日评审");
    expect(html).toContain("本视图 1 场");
  });
});
