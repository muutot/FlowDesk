import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { MeetingEditor } from "./TodoMeetings";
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

describe("周期会议编辑弹窗的上下文栏", () => {
  it("默认只显示本次日程与说明按钮，修改范围说明按需展开", () => {
    const html = renderEditor(meeting());
    expect(html).toContain(
      'class="meeting-occurrence-bar meeting-kind-recurring"',
    );
    expect(html).toContain("本次：");
    expect(html).toContain("明天 · 12月23日 周三");
    expect(html).toContain("09:30–09:45");
    expect(html).toContain('class="meeting-occurrence-help"');
    expect(html).toContain('aria-label="修改范围说明"');
    expect(html).toContain('title="修改范围说明"');
    expect(html).toContain('aria-expanded="false"');
    // 说明默认收起，不常驻占用顶部上下文栏的空间。
    expect(html).not.toContain("meeting-occurrence-bar-hint");
    expect(html).not.toContain("不会与其他周期共享");
    expect(html).not.toContain("作用于整个系列");
  });

  it("一次性会议不显示周期上下文栏与说明按钮", () => {
    const html = renderEditor(
      meeting({ repeat: "none", date: "2026-12-23" }),
      "2026-12-23",
    );
    expect(html).not.toContain("meeting-occurrence-bar");
    expect(html).not.toContain("meeting-occurrence-help");
    expect(html).not.toContain("修改范围说明");
  });
});
