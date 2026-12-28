import { afterEach, describe, expect, it, vi } from "vitest";
import type { TodoItem } from "./types";

async function loadService(fixture: TodoItem[]) {
  vi.stubGlobal("location", new URL("http://127.0.0.1:1420/?todos-demo=1"));
  vi.stubGlobal("window", {
    localStorage: {
      getItem: () => null,
      setItem: () => {
        throw new Error("demo mode must not write localStorage");
      },
    },
  });
  vi.resetModules();
  const service = await import("./service");
  await service.commitTodosImport(
    JSON.stringify({ version: 9, items: fixture }),
  );
  return service;
}

function todo(overrides: Partial<TodoItem> & { id: string }): TodoItem {
  return {
    title: overrides.id,
    notes: "",
    done: false,
    archived: false,
    created_at: "2026-12-20T09:00:00+08:00",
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
    ...overrides,
  };
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("演示模式清单排序", () => {
  it("listTodos 按 sort_order 返回顶层与子项", async () => {
    const service = await loadService([
      todo({ id: "root-a", sort_order: 1 }),
      todo({ id: "root-b", sort_order: 0 }),
      todo({ id: "parent" }),
      todo({ id: "child-a", parent_id: "parent", sort_order: 1 }),
      todo({ id: "child-b", parent_id: "parent", sort_order: 0 }),
      todo({ id: "done-root", done: true }),
    ]);
    const active = await service.listTodos();
    expect(
      active.filter((item) => !item.parent_id).map((item) => item.id),
    ).toEqual(["root-b", "root-a", "parent"]);
    expect(
      active
        .filter((item) => item.parent_id === "parent")
        .map((item) => item.id),
    ).toEqual(["child-b", "child-a"]);
  });

  it("reorderTopLevelTodos 持久保存未完成顶层顺序并校验完整列表", async () => {
    const service = await loadService([
      todo({ id: "a" }),
      todo({ id: "b" }),
      todo({ id: "c" }),
      todo({ id: "child", parent_id: "a" }),
      todo({ id: "finished", done: true }),
    ]);
    const reordered = await service.reorderTopLevelTodos(["c", "a", "b"]);
    expect(reordered.map((item) => item.id)).toEqual(["c", "a", "b"]);
    expect(reordered.map((item) => item.sort_order)).toEqual([0, 1, 2]);
    expect(
      (await service.listTodos())
        .filter((item) => !item.parent_id)
        .map((item) => item.id),
    ).toEqual(["c", "a", "b"]);

    await expect(service.reorderTopLevelTodos(["c", "a"])).rejects.toThrow(
      "顶层顺序必须包含全部未完成顶层待办，且不重复",
    );
    await expect(service.reorderTopLevelTodos(["c", "c", "a"])).rejects.toThrow(
      "顶层顺序必须包含全部未完成顶层待办，且不重复",
    );
    await expect(
      service.reorderTopLevelTodos(["c", "a", "child"]),
    ).rejects.toThrow("顶层顺序必须包含全部未完成顶层待办，且不重复");
  });

  it("顶层完成时离开手动顺序，重新打开后排在手动顺序之后", async () => {
    const service = await loadService([
      todo({ id: "a" }),
      todo({ id: "b" }),
      todo({ id: "c" }),
    ]);
    await service.reorderTopLevelTodos(["c", "a", "b"]);
    await service.setTodoDone("a", true);
    expect((await service.listTodos()).map((item) => item.id)).toEqual([
      "c",
      "b",
    ]);
    const reopened = await service.setTodoDone("a", false);
    expect(reopened.item.sort_order ?? null).toBeNull();
    expect((await service.listTodos()).map((item) => item.id)).toEqual([
      "c",
      "b",
      "a",
    ]);
  });

  it("reorderTodoChildren 保存含已完成子项的完整顺序", async () => {
    const service = await loadService([
      todo({ id: "parent" }),
      todo({ id: "a", parent_id: "parent", sort_order: 0 }),
      todo({ id: "b", parent_id: "parent", sort_order: 1 }),
      todo({ id: "c", parent_id: "parent", sort_order: 2, done: true }),
    ]);
    const reordered = await service.reorderTodoChildren("parent", [
      "b",
      "c",
      "a",
    ]);
    expect(reordered.map((item) => item.id)).toEqual(["b", "c", "a"]);
    expect(
      (await service.listTodos())
        .filter((item) => item.parent_id === "parent")
        .map((item) => item.id),
    ).toEqual(["b", "a"]);
    // 只给未完成子项会漏掉已完成子项，后端同样拒绝。
    await expect(
      service.reorderTodoChildren("parent", ["b", "a"]),
    ).rejects.toThrow("子项顺序必须包含该父项下的全部子项，且不重复");
  });
});
