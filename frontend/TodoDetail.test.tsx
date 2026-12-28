import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import TodoDetail from "./TodoDetail";
import type { TodoChildStat, TodoItem } from "./types";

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

function renderSubsTab(
  item: TodoItem,
  items: TodoItem[],
  options: {
    childStats?: TodoChildStat | null;
    childrenLoading?: boolean;
  } = {},
) {
  return renderToStaticMarkup(
    <TodoDetail
      item={item}
      items={items}
      meetings={[]}
      parent={null}
      children={items.filter((entry) => entry.parent_id === item.id)}
      childStats={options.childStats ?? null}
      childrenLoading={options.childrenLoading ?? false}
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

describe("待办详情「子项」页签显示已完成与已归档子项", () => {
  const root = todo("root", { title: "根任务" });
  const active = todo("active", { title: "进行中的子项", parent_id: "root" });
  const active2 = todo("active2", { title: "另一个子项", parent_id: "root" });
  const done = todo("done", {
    title: "已完成的子项",
    parent_id: "root",
    done: true,
    done_at: "2026-12-10T10:00:00+08:00",
  });
  const archived = todo("archived", {
    title: "已归档的子项",
    parent_id: "root",
    done: true,
    archived: true,
    done_at: "2026-12-09T10:00:00+08:00",
  });
  const all = [root, active, done, archived];
  const childRow = (html: string, id: string) => {
    const start = html.indexOf(`data-todo-id="${id}"`);
    const rest = html.slice(start + 1);
    const next = rest.indexOf("data-todo-id=");
    return next === -1 ? rest : rest.slice(0, next);
  };

  it("已完成和已归档的直接子项都渲染为已勾选行，不再显示未加载提示", () => {
    const html = renderSubsTab(root, all, {
      childStats: { total: 3, done: 2 },
    });
    expect(html).toContain("进行中的子项");
    expect(html).toContain("已完成的子项");
    expect(html).toContain("已归档的子项");
    expect(html).toContain('子项<span class="todo-tab-count">3</span>');
    expect(html).toContain("2/3 完成 · 67%");
    expect(html).not.toContain("另有");
    expect(html).not.toContain("不在这里加载");
    expect((html.match(/class="todo-row done"/g) ?? []).length).toBe(2);
    expect(childRow(html, "done")).toContain('aria-pressed="true"');
    expect(childRow(html, "archived")).toContain('aria-pressed="true"');
    expect(childRow(html, "active")).toContain('aria-pressed="false"');
  });

  it("子项加载期间显示加载提示，不闪现未加载说明", () => {
    const html = renderSubsTab(root, [root], {
      childStats: { total: 3, done: 3 },
      childrenLoading: true,
    });
    expect(html).toContain("正在加载 3 个已完成或已归档子项…");
    expect(html).not.toContain("不在这里加载");
    expect(html).toContain("3/3 完成 · 100%");
  });

  it("加载失败或未加载时保留回退说明", () => {
    const html = renderSubsTab(root, [root], {
      childStats: { total: 3, done: 3 },
    });
    expect(html).toContain(
      "另有 3 个已完成或已归档子项在「已完成」/「归档」中管理，不在这里加载。",
    );
    expect(html).not.toContain("正在加载");
  });

  it("已完成或已归档的子项行禁用添加下级子项", () => {
    const html = renderSubsTab(root, all, {
      childStats: { total: 3, done: 2 },
    });
    const doneRow = childRow(html, "done");
    expect(doneRow).toContain(
      'data-tip="已完成或已归档的子项不能添加下级子项"',
    );
    expect(doneRow).toContain('aria-label="添加子项"');
    expect(doneRow).toContain('disabled=""');
    expect(doneRow).toContain('aria-label="标记为未完成"');
    const archivedRow = childRow(html, "archived");
    expect(archivedRow).toContain(
      'data-tip="已完成或已归档的子项不能添加下级子项"',
    );
    expect(archivedRow).toContain('disabled=""');
    expect(archivedRow).toContain('aria-label="标记为未完成"');
    const activeRow = childRow(html, "active");
    expect(activeRow).toContain('data-tip="在这个子项下添加下级子项"');
    expect(activeRow).not.toContain("disabled");
  });

  it("子项列表与摘要不一致（缺已完成子项或残留已删除行）时禁用拖动排序手柄", () => {
    const dragHandle = (html: string) =>
      html.match(/<button[^>]*aria-label="拖动子项排序"[^>]*>/)?.[0] ?? "";

    const loadingHandle = dragHandle(
      renderSubsTab(root, [root, active, active2], {
        childStats: { total: 4, done: 2 },
      }),
    );
    expect(loadingHandle).toContain(
      'data-tip="子项尚未加载完整，暂不能拖动排序"',
    );
    expect(loadingHandle).toContain('disabled=""');

    // A deleted child still cached makes the loaded list longer than the summary.
    const staleHandle = dragHandle(
      renderSubsTab(root, [root, active, active2], {
        childStats: { total: 1, done: 0 },
      }),
    );
    expect(staleHandle).toContain(
      'data-tip="子项尚未加载完整，暂不能拖动排序"',
    );
    expect(staleHandle).toContain('disabled=""');

    // Without the summary there is no proof the active rows are all siblings.
    const unknownHandle = dragHandle(
      renderSubsTab(root, [root, active, active2]),
    );
    expect(unknownHandle).toContain(
      'data-tip="子项尚未加载完整，暂不能拖动排序"',
    );
    expect(unknownHandle).toContain('disabled=""');

    // A refresh in flight disables dragging even while the counts still match.
    const refreshingHandle = dragHandle(
      renderSubsTab(root, all, {
        childStats: { total: 3, done: 2 },
        childrenLoading: true,
      }),
    );
    expect(refreshingHandle).toContain(
      'data-tip="子项尚未加载完整，暂不能拖动排序"',
    );
    expect(refreshingHandle).toContain('disabled=""');

    const loadedHtml = renderSubsTab(root, all, {
      childStats: { total: 3, done: 2 },
    });
    const loadedHandles = [
      ...loadedHtml.matchAll(/<button[^>]*aria-label="拖动子项排序"[^>]*>/g),
    ].map((match) => match[0]);
    // Every sibling row — active, completed and archived — can be dragged.
    expect(loadedHandles).toHaveLength(3);
    for (const handle of loadedHandles) {
      expect(handle).toContain('data-tip="按住拖动排序"');
      expect(handle).not.toContain("disabled");
    }
  });

  it("已完成或已归档的待办详情禁用新增子项表单", () => {
    const doneRoot = todo("done-root", {
      title: "已完成的父项",
      done: true,
      done_at: "2026-12-10T10:00:00+08:00",
    });
    const doneHtml = renderSubsTab(doneRoot, [doneRoot]);
    expect(doneHtml).toContain(
      'placeholder="已完成或已归档的待办不能添加子项"',
    );
    // The empty-state line must not invite splitting a finished leaf.
    expect(doneHtml).toContain("已完成或已归档，不能再添加子项");
    expect(doneHtml).not.toContain("拆成可勾选的小步");
    const doneInput =
      doneHtml.match(/<input[^>]*aria-label="新增子项"[^>]*>/)?.[0] ?? "";
    expect(doneInput).toContain("disabled");

    const archivedRoot = todo("archived-root", {
      title: "已归档的父项",
      done: true,
      archived: true,
    });
    const archivedHtml = renderSubsTab(archivedRoot, [archivedRoot]);
    expect(archivedHtml).toContain(
      'placeholder="已完成或已归档的待办不能添加子项"',
    );
    expect(archivedHtml).toContain("已完成或已归档，不能再添加子项");
    expect(archivedHtml).not.toContain("拆成可勾选的小步");
    const archivedInput =
      archivedHtml.match(/<input[^>]*aria-label="新增子项"[^>]*>/)?.[0] ?? "";
    expect(archivedInput).toContain("disabled");
  });

  it("进行中的待办仍可新增子项", () => {
    const html = renderSubsTab(root, [root, active], {
      childStats: { total: 1, done: 0 },
    });
    expect(html).toContain('placeholder="新增子项，回车添加"');
    const input =
      html.match(/<input[^>]*aria-label="新增子项"[^>]*>/)?.[0] ?? "";
    expect(input).not.toContain("disabled");

    const leafHtml = renderSubsTab(root, [root], {
      childStats: null,
    });
    expect(leafHtml).toContain("拆成可勾选的小步");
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
    expect(html).toContain('aria-label="父项：根任务"');
    expect(html).toContain('aria-haspopup="tree"');
    expect(html).toContain("根任务");
    expect(html).toContain("可选未完成且移动后不超过 5 层的待办");
    expect(html).not.toContain("已完成或已归档的待办不能修改父项");
  });

  it("顶层条目的父项选择器显示无（顶层）", () => {
    const html = renderDetailTab(root, items);
    expect(html).toContain('aria-label="父项：无（顶层）"');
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
