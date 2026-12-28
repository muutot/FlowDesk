import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import TodoArchive from "./TodoArchive";
import type { TodoItem } from "./types";

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date(2026, 11, 22, 12, 0));
});
afterEach(() => {
  vi.useRealTimers();
});

const item = (id: string, extra: Partial<TodoItem> = {}): TodoItem => ({
  id,
  title: id,
  notes: "",
  done: false,
  archived: false,
  created_at: "2026-12-01T09:00:00+08:00",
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

const renderArchive = (
  items: TodoItem[],
  overrides: Partial<Parameters<typeof TodoArchive>[0]> = {},
) =>
  renderToStaticMarkup(
    <TodoArchive
      items={items}
      loading={false}
      busy={false}
      activeItems={[]}
      totalCount={items.length}
      onOpen={() => {}}
      onRestore={() => {}}
      onUnarchive={() => {}}
      onDelete={() => {}}
      onClear={() => {}}
      {...overrides}
    />,
  );

describe("归档页签", () => {
  it("首次打开且尚未拿到数据时显示读取中，清空按钮仍按摘要禁用", () => {
    const html = renderArchive([], { loading: true, totalCount: 0 });
    expect(html).toContain("正在读取归档…");
    expect(html).toContain("0 项已归档");
    expect(html).toMatch(/<button[^>]*class="secondary-button todo-archive-clear"[^>]*disabled/);
    expect(html).not.toContain("归档是空的");
  });

  it("加载失败时显示错误文本与重试按钮，不显示空归档", () => {
    const html = renderArchive([], {
      error: "读取归档失败：IPC 拒绝",
      onRetry: () => {},
    });
    expect(html).toContain("读取归档失败：IPC 拒绝");
    expect(html).toContain("重试");
    expect(html).not.toContain("归档是空的");
    expect(html).toMatch(/<button[^>]*>重试<\/button>/);
  });

  it("没有归档项时显示空状态，清空按钮禁用", () => {
    const html = renderArchive([]);
    expect(html).toContain("归档是空的");
    expect(html).toContain("在「已完成」里点击「归档」后");
    expect(html).toContain("日常清单不显示，也不会在平时加载");
    expect(html).toMatch(/<button[^>]*class="secondary-button todo-archive-clear"[^>]*disabled/);
  });

  it("按完成时间倒序显示归档行、子项数量与原父项，并提供恢复/移回已完成/详情/删除动作", () => {
    const activeParent = item("active-parent", { title: "进行中的父项" });
    const parent = item("parent", {
      title: "已归档父项",
      done: true,
      archived: true,
      done_at: new Date(2026, 11, 21, 10, 0).toISOString(),
      tags: ["发布"],
    });
    const childA = item("child-a", {
      title: "归档子项 A",
      parent_id: "parent",
      sort_order: 0,
      done: true,
      archived: true,
      done_at: new Date(2026, 11, 21, 10, 1).toISOString(),
    });
    const childB = item("child-b", {
      title: "归档子项 B",
      parent_id: "parent",
      sort_order: 1,
      done: true,
      archived: true,
      done_at: new Date(2026, 11, 21, 10, 2).toISOString(),
    });
    const orphan = item("orphan", {
      title: "父项仍进行中的已完成子项",
      parent_id: "active-parent",
      done: true,
      archived: true,
      done_at: new Date(2026, 11, 22, 9, 30).toISOString(),
    });
    const older = item("older", {
      title: "更早完成",
      done: true,
      archived: true,
      done_at: new Date(2026, 11, 19, 8, 0).toISOString(),
    });
    const html = renderArchive(
      [older, parent, childA, childB, orphan],
      { activeItems: [activeParent], totalCount: 5 },
    );

    expect(html).toContain("归档");
    expect(html).toContain("ARCHIVE");
    expect(html).toContain("5 项已归档");
    // Roots sorted by done_at descending: orphan, parent, older.
    expect(html.indexOf("父项仍进行中的已完成子项")).toBeLessThan(
      html.indexOf("已归档父项"),
    );
    expect(html.indexOf("已归档父项")).toBeLessThan(
      html.indexOf("更早完成"),
    );
    // Children are counted on their archived parent, not listed as roots.
    expect(html).not.toContain("归档子项 A");
    expect(html).not.toContain("归档子项 B");
    expect(html).toContain("2 个子项");
    // An archived child whose parent is still open names that parent.
    expect(html).toContain("属于：进行中的父项");
    expect(html).toContain("今天 09:30");
    expect(html).toContain("发布");

    const restore = html.match(/aria-label="标记为未完成"/g) ?? [];
    expect(restore.length).toBe(3);
    const unarchive = html.match(/aria-label="移回已完成"/g) ?? [];
    expect(unarchive.length).toBe(3);
    const open = html.match(/aria-label="打开详情"/g) ?? [];
    expect(open.length).toBe(3);
    const remove = html.match(/aria-label="删除待办"/g) ?? [];
    expect(remove.length).toBe(3);
    expect(html).not.toContain("todo-done-row");
    expect(html).toContain("todo-archive-row");
    expect(html).toMatch(
      /<button[^>]*class="secondary-button todo-archive-clear"[^>]*>[\s\S]*清空归档/,
    );
  });
});
