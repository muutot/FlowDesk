import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import TodoDetail from "./TodoDetail";
import type { MeetingItem, TodoItem } from "./types";

const TODO: TodoItem = {
  id: "todo-1",
  title: "发布 3.6.0 检查清单",
  notes: "",
  done: false,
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
  location: "线上 · 回顾板",
  notes: "",
  repeat: "weekly",
  repeat_interval: 1,
  repeat_weekdays: [4],
  repeat_until: null,
  todo_ids: [TODO.id],
  created_at: "2026-12-01T09:00:00+08:00",
  updated_at: "2026-12-01T09:00:00+08:00",
};

describe("待办详情「关联会议」跳转入口", () => {
  it("已关联会议渲染为可点击按钮，与取消关联按钮并列且带箭头提示", () => {
    const html = renderToStaticMarkup(
      <TodoDetail
        item={TODO}
        items={[TODO]}
        meetings={[MEETING]}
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

    expect(html).toContain('class="meeting-linked-main meeting-linked-jump"');
    expect(html).toContain('title="打开会议：冲刺复盘"');
    expect(html).toContain('aria-label="打开会议：冲刺复盘"');
    expect(html).toContain("meeting-link-jump-icon");
    expect(html).toContain('aria-label="取消关联会议：冲刺复盘"');
    // Both actions must be sibling buttons: no button nested inside the jump
    // button (invalid HTML, and a click would trigger both actions).
    const jumpStart = html.indexOf('aria-label="打开会议：冲刺复盘"');
    const jumpButtonEnd = html.indexOf("</button>", jumpStart);
    const unlinkStart = html.indexOf('aria-label="取消关联会议：冲刺复盘"');
    expect(jumpStart).toBeGreaterThan(-1);
    expect(jumpButtonEnd).toBeGreaterThan(jumpStart);
    expect(unlinkStart).toBeGreaterThan(jumpButtonEnd);
    expect(html.slice(jumpStart, jumpButtonEnd)).not.toContain("<button");
  });

  it("「关联会议」页签保留数量与跳转提示", () => {
    const html = renderToStaticMarkup(
      <TodoDetail
        item={TODO}
        items={[TODO]}
        meetings={[MEETING]}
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
    expect(html).toContain("1 场关联会议");
    expect(html).toContain("点击会议可打开编辑");
  });
});
