import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { Tabs, nextTabIndexForKey, tabId, tabPanelId } from "./components/Tabs";
import { TodoPageHeader } from "./TodoPageHeader";
import TodoDetail from "./TodoDetail";
import type { TodoItem } from "./types";
import { todoPageSource } from "./todoPageSource.mjs";
import reviewSource from "./TodoReviewDialog.tsx?raw";

const escapeRegExp = (value: string) =>
  value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

const todo = (id: string): TodoItem => ({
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
});

describe("共享页签键盘导航", () => {
  it("左右箭头移动并在两端回绕", () => {
    expect(nextTabIndexForKey("ArrowRight", 0, 3)).toBe(1);
    expect(nextTabIndexForKey("ArrowRight", 1, 3)).toBe(2);
    expect(nextTabIndexForKey("ArrowRight", 2, 3)).toBe(0);
    expect(nextTabIndexForKey("ArrowLeft", 0, 3)).toBe(2);
    expect(nextTabIndexForKey("ArrowLeft", 2, 3)).toBe(1);
  });

  it("Home/End 跳到首尾，其他按键不处理", () => {
    expect(nextTabIndexForKey("Home", 2, 5)).toBe(0);
    expect(nextTabIndexForKey("End", 0, 5)).toBe(4);
    expect(nextTabIndexForKey("Enter", 1, 3)).toBeNull();
    expect(nextTabIndexForKey("ArrowRight", 0, 0)).toBeNull();
    expect(nextTabIndexForKey("ArrowRight", -1, 3)).toBeNull();
    expect(nextTabIndexForKey("ArrowRight", 3, 3)).toBeNull();
  });

  it("Tabs 渲染 roving tabindex、id 与控制关系", () => {
    const html = renderToStaticMarkup(
      <Tabs
        idBase="tb"
        ariaLabel="分组"
        items={[
          { key: "a", label: "甲" },
          { key: "b", label: "乙" },
          { key: "c", label: "丙" },
        ]}
        value="b"
        onChange={() => {}}
      />,
    );
    expect(html).toContain('role="tablist" aria-label="分组"');
    expect(html).toMatch(
      /id="tb-a-tab"[^>]*role="tab"[^>]*aria-selected="false"[^>]*aria-controls="tb-a-panel"[^>]*tabindex="-1"/,
    );
    expect(html).toMatch(
      /id="tb-b-tab"[^>]*role="tab"[^>]*aria-selected="true"[^>]*aria-controls="tb-b-panel"[^>]*tabindex="0"/,
    );
    expect(tabId("tb", "b")).toBe("tb-b-tab");
    expect(tabPanelId("tb", "b")).toBe("tb-b-panel");
  });
});

describe("待办、详情与周回顾接入共享页签", () => {
  it("TodoPageHeader 页签与页面 tabpanel 关联", () => {
    const html = renderToStaticMarkup(
      <TodoPageHeader
        tabBaseId="todo-page"
        tab="workbench"
        onSelectTab={() => {}}
        openArchive={() => {}}
        storeWarnings={[]}
        error=""
        onDismissError={() => {}}
      />,
    );
    expect((html.match(/role="tab"/g) ?? []).length).toBe(6);
    expect(html).toMatch(
      /id="todo-page-workbench-tab"[^>]*role="tab"[^>]*aria-selected="true"[^>]*aria-controls="todo-page-workbench-panel"[^>]*tabindex="0"/,
    );
    expect(html).toMatch(
      /id="todo-page-calendar-tab"[^>]*role="tab"[^>]*aria-selected="false"[^>]*aria-controls="todo-page-calendar-panel"[^>]*tabindex="-1"/,
    );
    expect(todoPageSource).toContain("id={tabPanelId(pageTabBaseId, tab)}");
    expect(todoPageSource).toContain(
      "aria-labelledby={tabId(pageTabBaseId, tab)}",
    );
    expect(todoPageSource).toContain('role="tabpanel"');
  });

  it("TodoDetail 四个页签与当前 tabpanel 关联", () => {
    const root = todo("root");
    const child = { ...todo("child"), parent_id: "root" };
    const html = renderToStaticMarkup(
      <TodoDetail
        item={root}
        items={[root, child]}
        meetings={[]}
        parent={null}
        children={[child]}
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
    expect((html.match(/role="tab"/g) ?? []).length).toBe(4);
    const selected = html.match(/id="([^"]+)-subs-tab"/);
    expect(selected).not.toBeNull();
    const base = escapeRegExp(selected![1]);
    expect(html).toMatch(
      new RegExp(
        `id="${base}-subs-tab"[^>]*role="tab"[^>]*aria-selected="true"[^>]*aria-controls="${base}-subs-panel"[^>]*tabindex="0"`,
      ),
    );
    expect(html).toMatch(
      new RegExp(
        `id="${base}-detail-tab"[^>]*role="tab"[^>]*aria-selected="false"[^>]*aria-controls="${base}-detail-panel"[^>]*tabindex="-1"`,
      ),
    );
    expect(html).toMatch(
      new RegExp(
        `id="${base}-subs-panel"[^>]*role="tabpanel"[^>]*aria-labelledby="${base}-subs-tab"`,
      ),
    );
  });

  it("TodoReviewDialog 步骤页签与 tabpanel 关联", () => {
    expect(reviewSource).toContain("<Tabs");
    expect(reviewSource).toContain('ariaLabel="回顾步骤"');
    expect(reviewSource).toContain("items={reviewSteps}");
    expect(reviewSource).toContain("id={tabPanelId(tabBaseId, reviewStep)}");
    expect(reviewSource).toContain('role="tabpanel"');
    expect(reviewSource).toContain(
      "aria-labelledby={tabId(tabBaseId, reviewStep)}",
    );
  });
});
