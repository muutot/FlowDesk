import type { ReactElement, ReactNode } from "react";
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import TodoQuadrants from "./TodoQuadrants";
import { todayKeyOf } from "./todos";
import type { TodoItem } from "./types";

const day = (offset: number) => {
  const d = new Date();
  d.setDate(d.getDate() + offset);
  return todayKeyOf(d);
};

const item = (
  id: string,
  title: string,
  over: Partial<TodoItem> = {},
): TodoItem => ({
  id,
  title,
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
  ...over,
});

type RowProps = {
  children?: ReactNode;
  role?: string;
  "data-tip"?: string;
  onClick?: () => void;
  onKeyDown?: (e: { key: string; preventDefault: () => void }) => void;
};

/** Walk a JSX tree without a DOM to reach the focusable row buttons. */
const rowButtons = (
  node: ReactNode,
  out: ReactElement<RowProps>[] = [],
): ReactElement<RowProps>[] => {
  if (Array.isArray(node)) {
    for (const child of node) rowButtons(child, out);
    return out;
  }
  if (!node || typeof node !== "object" || !("props" in node)) return out;
  const el = node as ReactElement<RowProps>;
  if (el.props.role === "button") out.push(el);
  rowButtons(el.props.children, out);
  return out;
};

describe("四象限视图", () => {
  const items: TodoItem[] = [
    // DO FIRST：项目 -> 阶段 -> 收尾，另有未完成兄弟与已完成子项
    item("project", "项目", {
      due_date: day(0),
      priority: 3,
      tags: ["根标签"],
    }),
    item("stage", "阶段", { parent_id: "project", sort_order: 0 }),
    item("finish", "收尾", {
      parent_id: "stage",
      sort_order: 0,
      due_date: day(1),
      tags: ["叶子标签"],
    }),
    item("misc", "杂项", { parent_id: "project", sort_order: 1 }),
    item("skipped", "已完成子项", {
      parent_id: "project",
      sort_order: 2,
      done: true,
    }),
    // SCHEDULE：子项全部完成，只显示父项
    item("plan", "计划", { priority: 3 }),
    item("plan-child", "已完成的子项", {
      parent_id: "plan",
      done: true,
    }),
    // DELEGATE：无子项的普通条目
    item("reply", "回复", { due_date: day(-1) }),
    // ELIMINATE：展开到未完成的最深层子项
    item("idle", "空闲"),
    item("idle-child", "待办子项", { parent_id: "idle" }),
    // 已完成顶层整棵不显示
    item("gone", "已完成顶层", { done: true }),
    item("gone-child", "未完成但跟随父项", { parent_id: "gone" }),
  ];
  const html = renderToStaticMarkup(
    <TodoQuadrants items={items} onOpen={() => {}} />,
  );
  const panel = (eyebrow: string) => {
    const start = html.indexOf(`<span class="eyebrow">${eyebrow}</span>`);
    expect(start).toBeGreaterThanOrEqual(0);
    const next = html.indexOf("<section", start + 1);
    return html.slice(start, next < 0 ? undefined : next);
  };

  it("按最深层子项显示父项-子项路径", () => {
    const doFirst = panel("DO FIRST");
    expect(doFirst).toContain(">项目-阶段-收尾</b>");
    expect(doFirst).toContain(">项目-杂项</b>");
    expect(doFirst).not.toContain(">项目-阶段</b>");
    expect(doFirst).not.toContain(">收尾</b>");
    expect(doFirst).toContain('data-tip="项目-阶段-收尾"');
    expect(doFirst).not.toContain("已完成子项");
    expect(doFirst).toContain('panel-tag">2 条');
  });

  it("子项全部完成时只显示父项，父项仍按自身字段落位", () => {
    const schedule = panel("SCHEDULE");
    expect(schedule).toContain(">计划</b>");
    expect(schedule).not.toContain("计划-已完成的子项");
    expect(schedule).toContain('panel-tag">1 条');
  });

  it("其余象限按顶层字段落位并展开", () => {
    expect(panel("DELEGATE")).toContain(">回复</b>");
    expect(panel("ELIMINATE")).toContain(">空闲-待办子项</b>");
    expect(html).not.toContain("已完成顶层");
    expect(html).not.toContain("未完成但跟随父项");
  });

  it("行内截止与标签取顶层条目，与落位字段一致", () => {
    const doFirst = panel("DO FIRST");
    expect(doFirst).toContain('class="todo-due today">今天</span>');
    expect(doFirst).toContain("根标签");
    expect(doFirst).not.toContain("叶子标签");
  });

  it("点击与键盘打开最深子项", () => {
    const opened: string[] = [];
    const rows = rowButtons(
      TodoQuadrants({ items, onOpen: (item) => opened.push(item.id) }),
    );
    expect(rows.map((row) => row.props["data-tip"])).toEqual([
      "项目-阶段-收尾",
      "项目-杂项",
      "计划",
      "回复",
      "空闲-待办子项",
    ]);
    rows[0].props.onClick?.();
    expect(opened).toEqual(["finish"]);
    rows[4].props.onKeyDown?.({ key: "Enter", preventDefault: () => {} });
    rows[4].props.onKeyDown?.({ key: " ", preventDefault: () => {} });
    expect(opened).toEqual(["finish", "idle-child", "idle-child"]);
  });
});
