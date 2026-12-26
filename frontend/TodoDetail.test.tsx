import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import TodoDetail from "./TodoDetail";
import type { TodoItem } from "./types";

const todo = (id: string, extra: Partial<TodoItem> = {}): TodoItem => ({
  id,
  title: id,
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
  ...extra,
});

function renderSubsTab(item: TodoItem, items: TodoItem[]) {
  return renderToStaticMarkup(
    <TodoDetail
      item={item}
      items={items}
      meetings={[]}
      parent={null}
      children={items.filter((entry) => entry.parent_id === item.id)}
      onClose={() => {}}
      onChanged={async () => {}}
      onOpenMeeting={() => {}}
      onOpenParent={() => {}}
      onOpenChild={() => {}}
      onDelete={() => {}}
      onNavigate={() => {}}
      canNavigatePrev={false}
      canNavigateNext={false}
      initialTab="subs"
    />,
  );
}

describe("待办详情「子项」页签只列出直接子项", () => {
  const root = todo("root", { title: "根任务" });
  const first = todo("first", {
    title: "第一层子项甲",
    parent_id: "root",
  });
  const second = todo("second", {
    title: "第一层子项乙",
    parent_id: "root",
    done: true,
  });
  const grandchild = todo("grandchild", {
    title: "第二层子项丙",
    parent_id: "first",
  });
  const greatGrandchild = todo("great-grandchild", {
    title: "第三层子项丁",
    parent_id: "grandchild",
    done: true,
  });
  const items = [root, first, second, grandchild, greatGrandchild];
  const html = renderSubsTab(root, items);

  it("只渲染当前待办的直接子项，不展开更深层级", () => {
    expect(html).toContain("第一层子项甲");
    expect(html).toContain("第一层子项乙");
    expect(html).not.toContain("第二层子项丙");
    expect(html).not.toContain("第三层子项丁");
    expect(html).not.toContain("todo-children");
  });

  it("页签计数与完成进度只统计直接子项", () => {
    expect(html).toContain('子项<span class="todo-tab-count">2</span>');
    expect(html).toContain("1/2 完成 · 50%");
  });

  it("直接子项行仍显示其下一层子项的数量", () => {
    expect(html).toContain("0/1 子项");
  });

  it("新增子项输入框位于子项列表上方", () => {
    // New sub-items are inserted at the top of the sibling group, so the
    // compose form sits directly above the list instead of below it.
    const composeAt = html.indexOf('class="todo-compose"');
    const listAt = html.indexOf('class="todo-list"');
    const firstRowAt = html.indexOf("第一层子项甲");
    expect(composeAt).toBeGreaterThan(-1);
    expect(listAt).toBeGreaterThan(composeAt);
    expect(firstRowAt).toBeGreaterThan(listAt);
  });

  it("子项自己的详情页签只显示它的直接子项", () => {
    const childHtml = renderSubsTab(first, items);
    expect(childHtml).toContain("第二层子项丙");
    expect(childHtml).not.toContain("第三层子项丁");
    expect(childHtml).toContain('子项<span class="todo-tab-count">1</span>');
    expect(childHtml).toContain("0/1 完成 · 0%");
  });
});

function renderDetailTab(
  item: TodoItem,
  items: TodoItem[],
  parent: TodoItem | null = null,
) {
  return renderToStaticMarkup(
    <TodoDetail
      item={item}
      items={items}
      meetings={[]}
      parent={parent}
      children={items.filter((entry) => entry.parent_id === item.id)}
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

describe("待办详情修改父项", () => {
  const root = todo("root", { title: "根任务" });
  const first = todo("first", { title: "甲", parent_id: "root" });
  const second = todo("second", { title: "乙", parent_id: "root" });
  const items = [root, first, second];

  it("未完成条目显示可搜索的父项选择器与层级提示", () => {
    const html = renderDetailTab(second, items, root);
    expect(html).toContain('aria-label="父项"');
    expect(html).toContain('aria-haspopup="listbox"');
    expect(html).toContain("根任务");
    expect(html).toContain("可选未完成且移动后不超过 5 层的待办");
    expect(html).not.toContain("已完成或已归档的待办不能修改父项");
  });

  it("顶层条目的父项选择器显示无（顶层）", () => {
    const html = renderDetailTab(root, items);
    expect(html).toContain('aria-label="父项"');
    expect(html).toContain("无（顶层）");
  });

  it("已完成条目显示禁用的当前父项与说明", () => {
    const doneChild = {
      ...second,
      done: true,
      done_at: "2026-12-10T10:00:00+08:00",
    };
    const html = renderDetailTab(doneChild, [root, first, doneChild], root);
    expect(html).toContain('aria-label="父项"');
    expect(html).toContain("disabled");
    expect(html).toContain("根任务");
    expect(html).toContain("已完成或已归档的待办不能修改父项");
  });
});
