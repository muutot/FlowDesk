import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import TodoDetail from "./TodoDetail";
import type { MeetingItem, TodoItem } from "./types";

const TODO: TodoItem = {
  id: "todo-1",
  title: "发布 3.6.0 检查清单",
  notes: "",
  done: false,
  archived: false,
  created_at: "2026-12-10T09:00:00+08:00",
  done_at: null,
  due_date: null,
  due_time: null,
  repeat_rule: null,
  duration_minutes: null,
  reminder_lead_seconds: null,
  priority: 0,
  tags: [],
  parent_id: null,
  progress: [],
};

const MEETING: MeetingItem = {
  id: "meeting-1",
  title: "冲刺复盘",
  date: "2026-12-03",
  start_time: "17:00",
  duration_minutes: 45,
  reminder_lead_seconds: null,
  repeat: "weekly",
  repeat_interval: 1,
  repeat_weekdays: [4],
  repeat_until: null,
  occurrences: {
    "2026-12-10": {
      location: "线上 · 回顾板",
      notes: "",
      summary: "复盘结论",
      todo_ids: [TODO.id],
    },
  },
  created_at: "2026-12-01T09:00:00+08:00",
  updated_at: "2026-12-01T09:00:00+08:00",
};

function renderDetail(meeting: MeetingItem) {
  return renderToStaticMarkup(
    <TodoDetail
      item={TODO}
      items={[TODO]}
      meetings={[meeting]}
      parent={null}
      children={[]}
      onClose={() => {}}
      onChanged={async () => {}}
      onOpenMeeting={() => {}}
      onOpenParent={() => {}}
      onOpenChild={() => {}}
      onDelete={() => {}}
      onNavigate={() => {}}
      canNavigatePrev={false}
      canNavigateNext={false}
      initialTab="meetings"
    />,
  );
}

describe("待办详情「关联会议」跳转入口", () => {
  it("已关联会议渲染为可点击按钮，与取消关联按钮并列且带箭头提示", () => {
    const html = renderDetail(MEETING);
    const label = "冲刺复盘（2026-12-10）";

    expect(html).toContain('class="meeting-linked-main meeting-linked-jump"');
    expect(html).toContain(`data-tip="打开会议：${label}"`);
    expect(html).toContain(`aria-label="打开会议：${label}"`);
    expect(html).toContain("meeting-link-jump-icon");
    expect(html).toContain(`aria-label="取消关联会议：${label}"`);
    // 展示的是该次日程的日期与内容，而不是系列锚点。
    expect(html).toContain("2026-12-10 · 17:00–17:45");
    expect(html).toContain("线上 · 回顾板");
    expect(html).not.toContain("2026-12-03 ·");
    expect(html).not.toContain("meeting-orphan-tag");
    // Both actions must be sibling buttons: no button nested inside the jump
    // button (invalid HTML, and a click would trigger both actions).
    const jumpStart = html.indexOf(`aria-label="打开会议：${label}"`);
    const jumpButtonEnd = html.indexOf("</button>", jumpStart);
    const unlinkStart = html.indexOf(`aria-label="取消关联会议：${label}"`);
    expect(jumpStart).toBeGreaterThan(-1);
    expect(jumpButtonEnd).toBeGreaterThan(jumpStart);
    expect(unlinkStart).toBeGreaterThan(jumpButtonEnd);
    expect(html.slice(jumpStart, jumpButtonEnd)).not.toContain("<button");
  });

  it("「关联会议」页签保留数量与跳转提示", () => {
    const html = renderDetail(MEETING);
    expect(html).toContain("1 个关联日程");
    expect(html).toContain("点击会议可打开对应日期的编辑");
  });

  it("同一系列的多个日程分别列出，并标记不在当前周期的关联", () => {
    const html = renderDetail({
      ...MEETING,
      occurrences: {
        "2026-12-10": {
          location: "线上 · 回顾板",
          notes: "",
          summary: "",
          todo_ids: [TODO.id],
        },
        "2026-12-16": {
          location: "旧会议室",
          notes: "",
          summary: "移出周期前的记录",
          todo_ids: [TODO.id],
        },
        "2026-12-17": {
          location: "3F 会议室",
          notes: "",
          summary: "本周复盘",
          todo_ids: [TODO.id],
        },
      },
    });
    expect(html).toContain("3 个关联日程");
    for (const date of ["2026-12-10", "2026-12-16", "2026-12-17"]) {
      expect(html).toContain(`aria-label="打开会议：冲刺复盘（${date}）"`);
      expect(html).toContain(`aria-label="取消关联会议：冲刺复盘（${date}）"`);
    }
    expect(html).toContain("旧会议室");
    expect(html).toContain("3F 会议室");
    expect(html).toContain("不在当前周期");
    // 只有 12-16 不在周四的周期内。
    expect(html.match(/meeting-orphan-tag/g)).toHaveLength(1);
  });
});
