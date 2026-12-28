import { describe, expect, it } from "vitest";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import TodoParentPicker, {
  TodoParentList,
  buildTodoParentMenuRows,
  emptyTodoParentExpansion,
  firstTodoParentMatch,
  nextTodoParentFocusIndex,
  openTodoParentExpansion,
  resetTodoParentSearch,
  todoParentRowValue,
  toggleTodoParentExpansion,
  type TodoParentMenuRow,
} from "./TodoParentPicker";
import {
  TODO_FULL_ERROR,
  TODO_MAX_CHILDREN,
  TODO_TOO_MANY_CHILDREN_ERROR,
  todoParentTree,
} from "./todos";
import type { TodoItem } from "./types";

const item = (over: Partial<TodoItem> & { id: string }): TodoItem => ({
  title: over.id,
  notes: "",
  done: false,
  archived: false,
  created_at: "2026-12-28T09:00:00+08:00",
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

const items = [
  item({ id: "reading", title: "文章阅读" }),
  item({
    id: "minimax",
    title: "Minimax M4",
    parent_id: "reading",
    sort_order: 0,
  }),
  item({
    id: "attention",
    title: "Attention",
    parent_id: "reading",
    sort_order: 1,
  }),
  item({
    id: "sub",
    title: "子层",
    parent_id: "minimax",
    sort_order: 0,
  }),
  item({ id: "torch", title: "Torchitan" }),
  item({
    id: "moving",
    title: "当前条目",
    parent_id: "reading",
    sort_order: 2,
  }),
];
const tree = todoParentTree(items, "moving");

const nodeIds = (rows: TodoParentMenuRow[]) =>
  rows.flatMap((row) => (row.kind === "node" ? [row.node.id] : []));

describe("父项层级选择器", () => {
  it("无搜索时只显示顶层候选，展开才出现下一层", () => {
    const collapsed = buildTodoParentMenuRows({
      nodes: tree,
      value: "reading",
      query: "",
      expandedIds: new Set(),
      searchOverrides: new Map(),
    });
    expect(collapsed.map((row) => row.kind)).toEqual(["top", "node", "node"]);
    expect(nodeIds(collapsed)).toEqual(["reading", "torch"]);
    expect(collapsed[1]).toMatchObject({
      kind: "node",
      expanded: false,
      hasChildren: true,
    });

    const expandedRoot = buildTodoParentMenuRows({
      nodes: tree,
      value: "reading",
      query: "",
      expandedIds: new Set(["reading"]),
      searchOverrides: new Map(),
    });
    expect(nodeIds(expandedRoot)).toEqual([
      "reading",
      "minimax",
      "attention",
      "torch",
    ]);

    const expandedBoth = buildTodoParentMenuRows({
      nodes: tree,
      value: "reading",
      query: "",
      expandedIds: new Set(["reading", "minimax"]),
      searchOverrides: new Map(),
    });
    expect(nodeIds(expandedBoth)).toEqual([
      "reading",
      "minimax",
      "sub",
      "attention",
      "torch",
    ]);
  });

  it("搜索任意层级时展开祖先路径并区分真正匹配的行", () => {
    const rows = buildTodoParentMenuRows({
      nodes: tree,
      value: "",
      query: "Attention",
      expandedIds: new Set(),
      searchOverrides: new Map(),
    });
    expect(nodeIds(rows)).toEqual(["reading", "attention"]);
    expect(rows[0]).toMatchObject({
      kind: "node",
      expanded: true,
      matched: false,
    });
    expect(rows[1]).toMatchObject({
      kind: "node",
      expanded: false,
      matched: true,
    });

    const deepRows = buildTodoParentMenuRows({
      nodes: tree,
      value: "",
      query: "子层",
      expandedIds: new Set(),
      searchOverrides: new Map(),
    });
    expect(nodeIds(deepRows)).toEqual(["reading", "minimax", "sub"]);
    expect(deepRows.map((row) => row.matched)).toEqual([false, false, true]);

    const collapsedSearch = buildTodoParentMenuRows({
      nodes: tree,
      value: "",
      query: "Attention",
      expandedIds: new Set(),
      searchOverrides: new Map([["reading", false]]),
    });
    expect(nodeIds(collapsedSearch)).toEqual(["reading"]);
    expect(collapsedSearch[0]).toMatchObject({
      kind: "node",
      expanded: false,
      matched: false,
    });

    const topMatch = buildTodoParentMenuRows({
      nodes: tree,
      value: "",
      query: "顶层",
      expandedIds: new Set(),
      searchOverrides: new Map(),
    });
    expect(topMatch).toHaveLength(1);
    expect(topMatch[0]).toMatchObject({ kind: "top", matched: true });
  });

  it("打开时只展开当前父项所在路径，其他分支保持折叠", () => {
    const expansion = openTodoParentExpansion(tree, "sub");
    expect([...expansion.expandedIds].sort()).toEqual(["minimax", "reading"]);
    expect(expansion.searchOverrides.size).toBe(0);
    const rows = buildTodoParentMenuRows({
      nodes: tree,
      value: "sub",
      query: "",
      ...expansion,
    });
    expect(nodeIds(rows)).toEqual([
      "reading",
      "minimax",
      "sub",
      "attention",
      "torch",
    ]);
    expect(rows[3]).toMatchObject({
      kind: "node",
      node: { id: "sub" },
    });
    expect(
      rows.find((row) => row.kind === "node" && row.node.id === "reading"),
    ).toMatchObject({ kind: "node", expanded: true });
    expect(
      rows.find((row) => row.kind === "node" && row.node.id === "minimax"),
    ).toMatchObject({ kind: "node", expanded: true });
  });

  it("搜索回车跳过不可选分组和路径上下文，只选首个真正匹配", () => {
    const attentionRows = buildTodoParentMenuRows({
      nodes: tree,
      value: "",
      query: "Attention",
      expandedIds: new Set(),
      searchOverrides: new Map(),
    });
    const attention = firstTodoParentMatch(attentionRows, "Attention");
    expect(attention?.kind).toBe("node");
    expect(todoParentRowValue(attention!)).toBe("attention");

    const deepRows = buildTodoParentMenuRows({
      nodes: tree,
      value: "",
      query: "子层",
      expandedIds: new Set(),
      searchOverrides: new Map(),
    });
    const deep = firstTodoParentMatch(deepRows, "子层");
    expect(deep?.kind).toBe("node");
    expect(todoParentRowValue(deep!)).toBe("sub");

    const topRows = buildTodoParentMenuRows({
      nodes: tree,
      value: "",
      query: "顶层",
      expandedIds: new Set(),
      searchOverrides: new Map(),
    });
    const top = firstTodoParentMatch(topRows, "顶层");
    expect(top?.kind).toBe("top");
    expect(todoParentRowValue(top!)).toBe("");

    const blankRows = buildTodoParentMenuRows({
      nodes: tree,
      value: "sub",
      query: "",
      expandedIds: new Set(),
      searchOverrides: new Map(),
    });
    // Plain Enter on the auto-focused search field must not pick the top row.
    expect(firstTodoParentMatch(blankRows, "")).toBeUndefined();
    expect(firstTodoParentMatch(blankRows, "   ")).toBeUndefined();

    const capParent = item({ id: "p", title: "满员父项" });
    const kids = Array.from({ length: TODO_MAX_CHILDREN }, (_, index) =>
      item({ id: `k${index}`, parent_id: "p", sort_order: index }),
    );
    const capped = todoParentTree(
      [capParent, ...kids, item({ id: "x", title: "额外" })],
      "x",
    );
    const groupRows = buildTodoParentMenuRows({
      nodes: capped,
      value: "",
      query: "满员",
      expandedIds: new Set(),
      searchOverrides: new Map([["p", true]]),
    });
    // The matched group is disabled and its context children are not matches.
    expect(firstTodoParentMatch(groupRows, "满员")).toBeUndefined();
  });

  it("菜单方向键在所有可用按钮间循环移动", () => {
    expect(nextTodoParentFocusIndex(0, -1, 1)).toBe(-1);
    expect(nextTodoParentFocusIndex(3, -1, 1)).toBe(0);
    expect(nextTodoParentFocusIndex(3, -1, -1)).toBe(2);
    expect(nextTodoParentFocusIndex(3, 0, 1)).toBe(1);
    expect(nextTodoParentFocusIndex(3, 2, 1)).toBe(0);
    expect(nextTodoParentFocusIndex(3, 0, -1)).toBe(2);
  });

  it("搜索折叠只改搜索展开，清空搜索后恢复原来的普通展开", () => {
    const opened = openTodoParentExpansion(tree, "sub");
    const collapsedInSearch = toggleTodoParentExpansion(
      opened,
      true,
      "reading",
      true,
    );
    expect(collapsedInSearch.searchOverrides.get("reading")).toBe(false);
    expect([...collapsedInSearch.expandedIds].sort()).toEqual([
      "minimax",
      "reading",
    ]);
    const collapsedRows = buildTodoParentMenuRows({
      nodes: tree,
      value: "sub",
      query: "Attention",
      ...collapsedInSearch,
    });
    expect(nodeIds(collapsedRows)).toEqual(["reading"]);

    const afterReset = resetTodoParentSearch(collapsedInSearch);
    expect(afterReset.searchOverrides.size).toBe(0);
    expect([...afterReset.expandedIds].sort()).toEqual(["minimax", "reading"]);
    const normalRows = buildTodoParentMenuRows({
      nodes: tree,
      value: "sub",
      query: "",
      ...afterReset,
    });
    expect(nodeIds(normalRows)).toEqual([
      "reading",
      "minimax",
      "sub",
      "attention",
      "torch",
    ]);

    const normalToggled = toggleTodoParentExpansion(
      afterReset,
      false,
      "reading",
      true,
    );
    expect(normalToggled.expandedIds.has("reading")).toBe(false);
    expect(normalToggled.searchOverrides.size).toBe(0);
    expect(
      toggleTodoParentExpansion(
        normalToggled,
        false,
        "reading",
        false,
      ).expandedIds.has("reading"),
    ).toBe(true);

    const searchExpanded = toggleTodoParentExpansion(
      emptyTodoParentExpansion(),
      true,
      "p",
      false,
    );
    expect(searchExpanded.searchOverrides.get("p")).toBe(true);
    expect(searchExpanded.expandedIds.size).toBe(0);
  });

  it("当前选择不在候选树中时保留当前选择行", () => {
    const rows = buildTodoParentMenuRows({
      nodes: [],
      value: "ghost",
      fallbackTitle: "已选父项",
      query: "",
      expandedIds: new Set(),
      searchOverrides: new Map(),
    });
    expect(rows).toEqual([
      {
        kind: "top",
        label: "无（顶层）",
        matched: true,
        selectable: true,
      },
      {
        kind: "fallback",
        id: "ghost",
        label: "当前选择：已选父项",
        matched: true,
      },
    ]);
  });

  it("顶层达到上限时无（顶层）行不可选且回车跳过", () => {
    const rows = buildTodoParentMenuRows({
      nodes: tree,
      value: "reading",
      query: "顶层",
      expandedIds: new Set(),
      searchOverrides: new Map(),
      topDisabledReason: TODO_FULL_ERROR,
    });
    expect(rows[0]).toEqual({
      kind: "top",
      label: "无（顶层）",
      matched: true,
      selectable: false,
      reason: TODO_FULL_ERROR,
    });
    expect(firstTodoParentMatch(rows, "顶层")).toBeUndefined();
    const html = renderToStaticMarkup(
      createElement(TodoParentList, {
        ariaLabel: "父项",
        rows,
        value: "reading",
        onChoose: () => {},
        onToggle: () => {},
      }),
    );
    expect(html).toContain('aria-disabled="true"');
    expect(html).toContain("unavailable");
    expect(html).toContain(
      `aria-label="无（顶层），不可选：${TODO_FULL_ERROR}"`,
    );
    expect(html).toContain(`data-tip="${TODO_FULL_ERROR}"`);
  });

  it("列表默认折叠渲染，仅顶层行带展开按钮", () => {
    const rows = buildTodoParentMenuRows({
      nodes: tree,
      value: "reading",
      query: "",
      expandedIds: new Set(),
      searchOverrides: new Map(),
    });
    const html = renderToStaticMarkup(
      createElement(TodoParentList, {
        ariaLabel: "父项",
        rows,
        value: "reading",
        onChoose: () => {},
        onToggle: () => {},
      }),
    );
    expect(html).toContain('role="tree"');
    expect(html).toContain('role="treeitem"');
    expect(html).toContain("无（顶层）");
    expect(html).toContain("文章阅读");
    expect(html).toContain("Torchitan");
    expect(html).not.toContain("Minimax M4");
    expect(html).not.toContain("Attention");
    expect(html).toContain('aria-label="文章阅读"');
    expect(html).toContain('aria-expanded="false"');
    expect(html).toContain('aria-level="1"');
    expect(html).not.toContain('aria-label="展开 文章阅读"');
    expect(html).toContain('data-depth="1"');
    expect(html).toContain('aria-selected="true"');
  });

  it("展开一层后渲染直接子项与各自的展开按钮", () => {
    const rows = buildTodoParentMenuRows({
      nodes: tree,
      value: "attention",
      query: "",
      expandedIds: new Set(["reading"]),
      searchOverrides: new Map(),
    });
    const html = renderToStaticMarkup(
      createElement(TodoParentList, {
        ariaLabel: "父项",
        rows,
        value: "attention",
        onChoose: () => {},
        onToggle: () => {},
      }),
    );
    expect(html).toContain("Minimax M4");
    expect(html).toContain("Attention");
    expect(html).not.toContain("子层");
    expect(html).toContain('aria-label="文章阅读 / Minimax M4"');
    expect(html).toContain('aria-label="文章阅读 / Attention"');
    expect(html).not.toContain('aria-label="折叠 文章阅读"');
    expect(html).not.toContain('aria-label="展开 Minimax M4"');
    expect(html.split('aria-expanded="true"')).toHaveLength(2);
    expect(html).toContain('aria-level="2"');
    expect(html).toContain('data-depth="2"');
  });

  it("搜索命中的不可选分组默认折叠，展开后才显示下一层", () => {
    const capParent = item({ id: "p", title: "满员父项" });
    const kids = Array.from({ length: TODO_MAX_CHILDREN }, (_, index) =>
      item({
        id: `k${index}`,
        title: `子项 ${index}`,
        parent_id: "p",
        sort_order: index,
      }),
    );
    const grandchild = item({
      id: "g",
      title: "孙项",
      parent_id: "k0",
      sort_order: 0,
    });
    const capped = todoParentTree(
      [capParent, ...kids, grandchild, item({ id: "x", title: "额外" })],
      "x",
    );
    const collapsed = buildTodoParentMenuRows({
      nodes: capped,
      value: "",
      query: "满员",
      expandedIds: new Set(),
      searchOverrides: new Map(),
    });
    expect(nodeIds(collapsed)).toEqual(["p"]);
    expect(collapsed[0]).toMatchObject({
      kind: "node",
      expanded: false,
      hasChildren: true,
      matched: true,
    });

    const expanded = buildTodoParentMenuRows({
      nodes: capped,
      value: "",
      query: "满员",
      expandedIds: new Set(),
      searchOverrides: new Map([["p", true]]),
    });
    // One level only: the grandchildren stay hidden until k0 is expanded.
    expect(nodeIds(expanded)).toEqual(["p", ...kids.map((kid) => kid.id)]);
    expect(expanded[0]).toMatchObject({ kind: "node", expanded: true });
    expect(expanded[1]).toMatchObject({
      kind: "node",
      expanded: false,
      hasChildren: true,
    });
    expect(nodeIds(expanded)).not.toContain("g");
  });

  it("搜索同时命中父子项时展开到匹配的子项", () => {
    const both = [
      item({ id: "parent", title: "Alpha 父" }),
      item({ id: "child", title: "Alpha 子", parent_id: "parent" }),
      item({ id: "other", title: "Beta", parent_id: "parent" }),
    ];
    const tree = todoParentTree(both, "other");
    const rows = buildTodoParentMenuRows({
      nodes: tree,
      value: "",
      query: "Alpha",
      expandedIds: new Set(),
      searchOverrides: new Map(),
    });
    expect(nodeIds(rows)).toEqual(["parent", "child"]);
    expect(rows[0]).toMatchObject({
      kind: "node",
      expanded: true,
      matched: true,
    });
    expect(rows[1]).toMatchObject({
      kind: "node",
      expanded: false,
      matched: true,
    });
  });

  it("已满父项作为不可选分组仍可展开", () => {
    const capParent = item({ id: "p", title: "满员父项" });
    const kids = Array.from({ length: TODO_MAX_CHILDREN }, (_, index) =>
      item({ id: `k${index}`, parent_id: "p", sort_order: index }),
    );
    const capped = todoParentTree(
      [capParent, ...kids, item({ id: "x", title: "额外" })],
      "x",
    );
    const rows = buildTodoParentMenuRows({
      nodes: capped,
      value: "",
      query: "",
      expandedIds: new Set(),
      searchOverrides: new Map(),
    });
    const html = renderToStaticMarkup(
      createElement(TodoParentList, {
        ariaLabel: "父项",
        rows,
        value: "",
        onChoose: () => {},
        onToggle: () => {},
      }),
    );
    expect(html).toContain('data-todo-parent-id="p"');
    expect(html).toContain('data-selectable="false"');
    expect(html).toContain('aria-disabled="true"');
    expect(html).not.toMatch(/\sdisabled=""/);
    expect(html).toContain("不可选");
    expect(html).toContain(
      `aria-label="满员父项，不可选：${TODO_TOO_MANY_CHILDREN_ERROR}"`,
    );
    expect(html).toContain(`data-tip="${TODO_TOO_MANY_CHILDREN_ERROR}"`);
    expect(html).toContain("todo-parent-toggle");
    expect(html).not.toContain('aria-label="展开 满员父项"');
  });

  it("触发器显示当前父项、顶层或失效选择的回退标签", () => {
    const selected = renderToStaticMarkup(
      createElement(TodoParentPicker, {
        ariaLabel: "父项",
        value: "reading",
        nodes: tree,
        onChange: () => {},
        searchPlaceholder: "搜索父项标题",
      }),
    );
    expect(selected).toContain('aria-label="父项：文章阅读"');
    expect(selected).toContain('aria-haspopup="tree"');
    expect(selected).toContain('aria-expanded="false"');
    expect(selected).not.toContain("aria-controls=");
    expect(selected).toContain("文章阅读");
    expect(selected).not.toContain("app-sort-menu");

    const top = renderToStaticMarkup(
      createElement(TodoParentPicker, {
        ariaLabel: "父项",
        value: "",
        nodes: tree,
        onChange: () => {},
      }),
    );
    expect(top).toContain('aria-label="父项：无（顶层）"');
    expect(top).toContain("无（顶层）");

    const fallback = renderToStaticMarkup(
      createElement(TodoParentPicker, {
        ariaLabel: "父项",
        value: "ghost",
        nodes: [],
        fallbackTitle: "已选父项",
        onChange: () => {},
      }),
    );
    expect(fallback).toContain('aria-label="父项：当前选择：已选父项"');
    expect(fallback).toContain("当前选择：已选父项");
  });
});
