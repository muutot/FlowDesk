import { afterEach, describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import TodoDetail from "./TodoDetail";
import { buildTodoPatch, leadDraftFor, type TodoDetailDraft } from "./todos";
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

function renderDetail(item: TodoItem, items: TodoItem[] = [item]) {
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
    />,
  );
}

describe("待办详情「手动完成」开关", () => {
  it("父项详情显示开关，旧条目缺省关闭", () => {
    const parent = todo("p", { title: "父项" });
    const child = todo("c", { title: "子项", parent_id: "p" });
    const html = renderDetail(parent, [parent, child]);
    expect(html).toContain('role="switch"');
    expect(html).toContain('aria-label="手动完成"');
    expect(html).toContain('aria-checked="false"');
    expect(html).toContain('aria-describedby="todo-manual-complete-hint"');
    expect(html).toContain('id="todo-manual-complete-hint"');
    expect(html).toContain("子项全部完成时不会自动完成本项");
    expect(html).toContain('class="switch "');
  });

  it("开启后渲染为已打开状态", () => {
    const parent = todo("p", { manual_complete: true });
    const child = todo("c", { parent_id: "p" });
    const html = renderDetail(parent, [parent, child]);
    expect(html).toContain('aria-checked="true"');
    expect(html).toContain('class="switch on"');
  });

  it("无子项的条目不显示开关；开启过设置的父项即使子项已清空也保留可见", () => {
    expect(renderDetail(todo("leaf"))).not.toContain('aria-label="手动完成"');
    const chain = [
      todo("l1"),
      todo("l2", { parent_id: "l1" }),
      todo("l3", { parent_id: "l2" }),
      todo("l4", { parent_id: "l3" }),
      todo("l5", { parent_id: "l4" }),
    ];
    expect(renderDetail(chain[4], chain)).not.toContain(
      'aria-label="手动完成"',
    );
    const cleared = renderDetail({ ...todo("p"), manual_complete: true });
    expect(cleared).toContain('aria-label="手动完成"');
    expect(cleared).toContain('aria-checked="true"');
  });
});

describe("详情页稀疏补丁", () => {
  const draftFor = (
    item: TodoItem,
    extra: Partial<TodoDetailDraft> = {},
  ): TodoDetailDraft => ({
    title: item.title,
    parent_id: item.parent_id ?? "",
    notes: item.notes,
    due_date: item.due_date ?? "",
    due_time: item.due_time ?? "",
    repeat_rule: item.repeat_rule ?? "",
    duration_minutes: item.duration_minutes?.toString() ?? "",
    ...leadDraftFor(item.reminder_lead_seconds),
    priority: item.priority,
    tags: item.tags.join(", "),
    manual_complete: item.manual_complete === true,
    ...extra,
  });

  it("未改动时不生成任何字段；只切换手动完成时只提交该字段", () => {
    const on = todo("p", { manual_complete: true });
    expect(buildTodoPatch(on, draftFor(on))).toEqual({});
    expect(
      buildTodoPatch(on, draftFor(on, { manual_complete: false })),
    ).toEqual({ manual_complete: false });

    const off = todo("p");
    expect(
      buildTodoPatch(off, draftFor(off, { manual_complete: true })),
    ).toEqual({ manual_complete: true });
    expect(buildTodoPatch(off, draftFor(off))).toEqual({});
  });

  it("只修改父项时只提交 parent_id，清空父项提交 null", () => {
    const parent = todo("p");
    const child = todo("c", { parent_id: "p" });
    expect(
      buildTodoPatch(parent, draftFor(parent, { parent_id: "q" })),
    ).toEqual({ parent_id: "q" });
    expect(buildTodoPatch(child, draftFor(child, { parent_id: "" }))).toEqual({
      parent_id: null,
    });
    expect(buildTodoPatch(child, draftFor(child))).toEqual({});
  });
});

async function loadDemoService() {
  vi.stubGlobal("location", new URL("http://127.0.0.1:1420/?demo=1"));
  vi.stubGlobal("window", {
    __TODO_FIXTURE__: undefined,
    localStorage: {
      getItem: () => null,
      setItem: () => {
        throw new Error("demo mode must not write localStorage");
      },
    },
  });
  vi.resetModules();
  return import("./service");
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.resetModules();
});

describe("浏览器演示模式的手动完成级联", () => {
  it("开启手动完成的父项在子项全部完成后保持未完成，手动点击后才完成", async () => {
    const service = await loadDemoService();
    const parent = await service.createTodo({
      title: "演示手动父项",
      manual_complete: true,
    });
    expect(parent.manual_complete).toBe(true);
    const a = await service.createTodo({
      title: "子 A",
      parent_id: parent.id,
    });
    const b = await service.createTodo({
      title: "子 B",
      parent_id: parent.id,
    });
    await service.setTodoDone(a.id, true);
    await service.setTodoDone(b.id, true);
    let items = await service.listAllTodos();
    expect(items.find((item) => item.id === parent.id)?.done).toBe(false);
    expect(items.find((item) => item.id === a.id)?.done).toBe(true);
    expect(items.find((item) => item.id === b.id)?.done).toBe(true);

    await service.setTodoDone(parent.id, true);
    items = await service.listAllTodos();
    expect(items.find((item) => item.id === parent.id)?.done).toBe(true);

    // 重开任一子项仍会重开已手动完成的父项。
    await service.setTodoDone(a.id, false);
    items = await service.listAllTodos();
    expect(items.find((item) => item.id === parent.id)?.done).toBe(false);
  });

  it("关闭开关后可恢复自动完成", async () => {
    const service = await loadDemoService();
    const parent = await service.createTodo({
      title: "演示父项",
      manual_complete: true,
    });
    const only = await service.createTodo({
      title: "唯一子项",
      parent_id: parent.id,
    });
    await service.updateTodo(parent.id, { manual_complete: false });
    await service.setTodoDone(only.id, true);
    const items = await service.listAllTodos();
    expect(items.find((item) => item.id === parent.id)?.done).toBe(true);
  });

  it("新建条目默认开启手动完成，显式关闭后恢复自动完成", async () => {
    const service = await loadDemoService();
    const parent = await service.createTodo({ title: "默认手动父项" });
    expect(parent.manual_complete).toBe(true);
    const child = await service.createTodo({
      title: "默认子项",
      parent_id: parent.id,
    });
    expect(child.manual_complete).toBe(true);
    await service.setTodoDone(child.id, true);
    let items = await service.listAllTodos();
    expect(items.find((item) => item.id === parent.id)?.done).toBe(false);

    const auto = await service.createTodo({
      title: "自动父项",
      manual_complete: false,
    });
    expect(auto.manual_complete).toBe(false);
    const autoChild = await service.createTodo({
      title: "自动子项",
      parent_id: auto.id,
    });
    await service.setTodoDone(autoChild.id, true);
    items = await service.listAllTodos();
    expect(items.find((item) => item.id === auto.id)?.done).toBe(true);
  });

  it("多层子树中手动完成的中间父项挡住向上级联，显式完成后根节点才自动完成", async () => {
    const service = await loadDemoService();
    const root = await service.createTodo({
      title: "演示根",
      manual_complete: false,
    });
    const mid = await service.createTodo({
      title: "演示中间",
      parent_id: root.id,
      manual_complete: true,
    });
    const leaf = await service.createTodo({
      title: "演示叶子",
      parent_id: mid.id,
    });
    await service.setTodoDone(leaf.id, true);
    let items = await service.listAllTodos();
    expect(items.find((item) => item.id === mid.id)?.done).toBe(false);
    expect(items.find((item) => item.id === root.id)?.done).toBe(false);

    await service.setTodoDone(mid.id, true);
    items = await service.listAllTodos();
    expect(items.find((item) => item.id === mid.id)?.done).toBe(true);
    expect(items.find((item) => item.id === root.id)?.done).toBe(true);
  });

  it("关闭开关不会补完成已满足条件的父项，下一次子项完成才恢复自动完成", async () => {
    const service = await loadDemoService();
    const parent = await service.createTodo({
      title: "演示父项",
      manual_complete: true,
    });
    const a = await service.createTodo({
      title: "子 A",
      parent_id: parent.id,
    });
    await service.setTodoDone(a.id, true);
    await service.updateTodo(parent.id, { manual_complete: false });
    let items = await service.listAllTodos();
    expect(items.find((item) => item.id === parent.id)?.done).toBe(false);

    const b = await service.createTodo({
      title: "子 B",
      parent_id: parent.id,
    });
    await service.setTodoDone(b.id, true);
    items = await service.listAllTodos();
    expect(items.find((item) => item.id === parent.id)?.done).toBe(true);
  });
});
