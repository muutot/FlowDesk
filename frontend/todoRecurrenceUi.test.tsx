import type { Dispatch, SetStateAction } from "react";
import { describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import TodoDetail from "./TodoDetail";
import { TodoRecurrenceFields } from "./TodoRecurrenceFields";
import { draftFromTodo, type TodoDetailDraft } from "./todos";
import type { TodoItem } from "./types";

function todo(overrides: Partial<TodoItem> = {}): TodoItem {
  return {
    id: "todo-1",
    title: "重复待办",
    notes: "",
    done: false,
    archived: false,
    created_at: "2026-01-01T09:00:00+08:00",
    done_at: null,
    due_date: null,
    due_time: null,
    planned_date: null,
    repeat_rule: null,
    repeat_interval: 1,
    repeat_weekdays: [],
    repeat_month_mode: null,
    repeat_month_nth: null,
    repeat_month_weekday: null,
    repeat_basis: null,
    repeat_catch_up: null,
    repeat_until: null,
    repeat_count: null,
    repeat_paused: false,
    recurrence_series_id: null,
    recurrence_index: null,
    recurrence_cursor_date: null,
    recurrence_template: null,
    recurrence_anchor_day: null,
    duration_minutes: null,
    reminder_lead_seconds: null,
    priority: 0,
    tags: [],
    parent_id: null,
    progress: [],
    ...overrides,
  };
}

function renderDetail(item: TodoItem) {
  return renderToStaticMarkup(
    <TodoDetail
      item={item}
      items={[item]}
      meetings={[]}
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
      initialTab="detail"
    />,
  );
}

function renderFields(item: TodoItem, draft: TodoDetailDraft) {
  const setDraft = vi.fn() as Dispatch<SetStateAction<TodoDetailDraft>>;
  return renderToStaticMarkup(
    <TodoRecurrenceFields
      item={item}
      draft={draft}
      setDraft={setDraft}
      busy={false}
    />,
  );
}

const weekly = todo({
  id: "weekly",
  title: "一三五",
  due_date: "2026-01-05",
  repeat_rule: "weekly",
  repeat_interval: 2,
  repeat_weekdays: [1, 3, 5],
  recurrence_series_id: "weekly",
  recurrence_index: 1,
  recurrence_cursor_date: "2026-01-05",
});

const secondOccurrence = todo({
  id: "daily-2",
  title: "每日站会",
  due_date: "2026-01-02",
  repeat_rule: "daily",
  recurrence_series_id: "daily-1",
  recurrence_index: 2,
  recurrence_cursor_date: "2026-01-02",
});

describe("待办详情重复设置界面", () => {
  it("不重复的待办不渲染重复设置卡片", () => {
    const html = renderDetail(todo());
    expect(html).not.toContain("todo-recurrence-card");
    expect(html).not.toContain("未来日期预览");
    expect(html).not.toContain('aria-label="重复间隔"');
  });

  it("周期条目渲染编辑范围、间隔、星期、落后策略、暂停与三日期预览", () => {
    const html = renderDetail(weekly);
    expect(html).toContain('aria-label="重复设置"');
    expect(html).toContain('aria-label="编辑范围"');
    expect(html).toContain("本次及以后");
    expect(html).toContain("仅本次");
    expect(html).toContain('aria-pressed="true"');
    expect(html).toContain('aria-label="重复间隔"');
    expect(html).toContain('aria-label="重复基准"');
    expect(html).toContain('aria-label="落后策略"');
    expect(html).toContain('aria-label="每周重复日期"');
    expect(html).toContain('aria-label="结束条件"');
    expect(html).toContain('aria-label="暂停系列"');
    expect(html).toContain(
      "每 2 周（周一、周三、周五） · 按截止日期 · 落后保留全部",
    );
    expect(html).toContain("2026-01-05 周一");
    expect(html).toContain("2026-01-07 周三");
    expect(html).toContain("2026-01-09 周五");
    expect(html).toContain("预览与保存后后端生成共用同一规则");
  });

  it("每周多选按钮标记已选星期", () => {
    const html = renderDetail(weekly);
    const weekdaysHtml = html.slice(html.indexOf('aria-label="每周重复日期"'));
    const selected = [
      ...weekdaysHtml.matchAll(
        /class="todo-recurrence-choice selected" aria-pressed="true"[^>]*>([^<]+)<\/button>/g,
      ),
    ].map((match) => match[1]);
    expect(selected).toEqual(["周一", "周三", "周五"]);
  });

  it("每月第 N 个周几显示序号与星期控件及共享文案", () => {
    const nth = todo({
      id: "monthly-nth",
      due_date: "2026-01-13",
      repeat_rule: "monthly",
      repeat_month_mode: "nth_weekday",
      repeat_month_nth: 2,
      repeat_month_weekday: 2,
      recurrence_series_id: "monthly-nth",
      recurrence_index: 1,
      recurrence_cursor_date: "2026-01-13",
    });
    const html = renderDetail(nth);
    expect(html).toContain('aria-label="每月重复方式"');
    expect(html).toContain('aria-label="每月第几个周几"');
    expect(html).toContain('aria-label="每月第几个周几的星期"');
    expect(html).toContain("第 N 个周几");
    expect(html).toContain("每个月（第 2 个周二） · 按截止日期 · 落后保留全部");
    expect(html).toContain("2026-01-13 周二");
    expect(html).toContain("2026-02-10 周二");
    expect(html).toContain("2026-03-10 周二");
  });

  it("暂停的系列在预览中说明不会生成下一期", () => {
    const paused = todo({
      ...weekly,
      id: "paused",
      repeat_paused: true,
    });
    const html = renderDetail(paused);
    expect(html).toContain("系列已暂停，不会生成下一期。");
    expect(html).toContain("已暂停");
    expect(html).not.toContain('class="todo-recurrence-preview-date"');
    expect(html).toMatch(/aria-label="暂停系列"[^>]*aria-checked="true"/);
  });

  it("仅本次编辑隐藏规则控件、显示锁定说明并按系列游标预览", () => {
    const draft: TodoDetailDraft = {
      ...draftFromTodo(secondOccurrence),
      due_date: "2026-01-05",
      title: "仅本次改名",
      recurrence_scope: "this",
    };
    const html = renderFields(secondOccurrence, draft);
    expect(html).toContain(
      "仅本次编辑只修改当前这一期的内容和日期，重复规则保持不变。",
    );
    expect(html).not.toContain('aria-label="重复间隔"');
    expect(html).not.toContain('aria-label="每周重复日期"');
    expect(html).not.toContain('aria-label="暂停系列"');
    expect(html).toContain('aria-pressed="true"');
    expect(html).toContain("仅本次");
    const first = html.indexOf("2026-01-03 周六");
    const second = html.indexOf("2026-01-04 周日");
    const third = html.indexOf("2026-01-05 周一");
    expect(first).toBeGreaterThan(-1);
    expect(second).toBeGreaterThan(first);
    expect(third).toBeGreaterThan(second);
  });

  it("切换本次及以后预览从编辑后的截止日重新起算", () => {
    const draft: TodoDetailDraft = {
      ...draftFromTodo(secondOccurrence),
      due_date: "2026-01-05",
      recurrence_scope: "future",
    };
    const html = renderFields(secondOccurrence, draft);
    expect(html).not.toContain("仅本次编辑只修改当前这一期");
    expect(html).toContain('aria-label="重复间隔"');
    expect(html).toContain("2026-01-05 周一");
    expect(html).toContain("2026-01-06 周二");
    expect(html).toContain("2026-01-07 周三");
  });
});
