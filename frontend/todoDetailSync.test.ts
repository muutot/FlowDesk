import { describe, expect, it } from "vitest";
import { decideDetailAfterReload } from "./todoDetailSync";
import type { TodoItem } from "./types";
import { todoPageSource as page } from "./todoPageSource.mjs";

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

describe("decideDetailAfterReload", () => {
  it("刷新后的活跃、已完成或归档集合仍包含详情 id 时保留", () => {
    expect(decideDetailAfterReload("a", [todo("a")], [], [], [])).toBe("a");
    // A detail that moved out of the active list survives when the refreshed
    // completed or archived list carries it.
    expect(
      decideDetailAfterReload("a", [], [todo("a", { done: true })], [], []),
    ).toBe("a");
    expect(
      decideDetailAfterReload(
        "a",
        [],
        [todo("a", { done: true })],
        [todo("a", { done: true, archived: true })],
        [],
      ),
    ).toBe("a");
  });

  it("完成待办后刷新得到的新集合不再包含它时返回 null", () => {
    const activeAfterComplete = [todo("other")];
    expect(
      decideDetailAfterReload(
        "a",
        activeAfterComplete,
        null,
        null,
        [],
      ),
    ).toBeNull();
    // A loaded completed list without the old id also clears the detail.
    expect(
      decideDetailAfterReload(
        "a",
        activeAfterComplete,
        [todo("b", { done: true })],
        null,
        [],
      ),
    ).toBeNull();
  });

  it("详情 id 已清空后，切到已完成重新加载也不会复活", () => {
    expect(
      decideDetailAfterReload("a", [], [todo("a", { done: true })], [], []),
    ).toBe("a");
    expect(
      decideDetailAfterReload(
        null,
        [],
        [todo("a", { done: true })],
        [todo("a", { done: true, archived: true })],
        [todo("a", { done: true })],
      ),
    ).toBeNull();
  });

  it("仅旧 completedItems/detailExtras 存在时不把旧副本当作唯一依据", () => {
    expect(
      decideDetailAfterReload(
        "a",
        [],
        null,
        null,
        [todo("a", { done: true })],
      ),
    ).toBeNull();
    expect(
      decideDetailAfterReload(null, [], null, null, [todo("a")]),
    ).toBeNull();
  });
});

describe("TodoPage 详情刷新与收敛接线", () => {
  it("refreshCurrent 刷新已加载的完成/归档缓存并清理旧 detailExtras", () => {
    const start = page.indexOf("const refreshCurrent = useCallback(");
    const end = page.indexOf("const run = useCallback(", start);
    expect(start).toBeGreaterThan(-1);
    expect(end).toBeGreaterThan(start);
    const block = page.slice(start, end);
    expect(block).toContain('if (scope === "meetings") {');
    expect(block).toContain("await reload();");
    expect(block).toContain("setDetailExtras((prev) => (prev === null ? prev : null));");
    expect(block).toContain(
      "if (archivedItems !== null || tab === \"archive\") await loadArchive();",
    );
    expect(block).toContain("completedItems !== null ||");
    expect(block).toContain("await loadCompleted();");
  });

  it("收敛 effect 在新集合不含详情时清空 detailId，并跳过按需加载过渡态", () => {
    const start = page.indexOf(
      "// A detail only stays open while a refreshed source still holds it",
    );
    const end = page.indexOf("const loadCompleted = useCallback", start);
    expect(start).toBeGreaterThan(-1);
    expect(end).toBeGreaterThan(start);
    const block = page.slice(start, end);
    expect(block).toContain(
      "if (!detailId || detailFamilyLoading || detailFamilyPendingRef.current)",
    );
    expect(block).toContain("const kept = decideDetailAfterReload(");
    expect(block).toContain("if (kept === detailId) return;");
    expect(block).toContain("setDetailId(null);");
    expect(block).toContain(
      "detailExtras &&\n      detailExtras.forId === detailId &&\n      detailExtras.rows.some((row) => row.id === detailId)",
    );
  });

  it("openDetail 接受 seed 并立即 upsert 到 detailExtras，空结果或失败会报错并关闭", () => {
    const openStart = page.indexOf("const openDetail = useCallback(");
    const openEnd = page.indexOf("const openMeeting", openStart);
    const openBlock = page.slice(openStart, openEnd);
    expect(openBlock).toContain("seed?: TodoItem,");
    expect(openBlock).toContain("seed ??");
    expect(openBlock).toContain("rows.some((row) => row.id === id)");
    expect(openBlock).toContain("return { forId: id, rows: nextRows };");
    const familyStart = page.indexOf(
      "const missingFromActive = !items.some((row) => row.id === detailId);",
    );
    const familyEnd = page.indexOf("// A detail only stays open", familyStart);
    expect(familyStart).toBeGreaterThan(-1);
    expect(familyEnd).toBeGreaterThan(familyStart);
    const familyBlock = page.slice(familyStart, familyEnd);
    expect(familyBlock).toContain(
      "!todoDetailNeedsFamily(detailId, items, familyExtras, summary)",
    );
    expect(familyBlock).toContain(".getTodoSubtrees([detailId])");
    expect(familyBlock).toContain(
      "if (!fetched.some((row) => row.id === detailId)) {",
    );
    expect(familyBlock).toContain("setError(");
    expect(familyBlock).toMatch(/setError\([^)]*\);\s*setDetailId\(null\);/);
    expect(familyBlock).toContain("detailFamilyPendingRef.current = true;");
    expect(familyBlock).toContain("setDetailId(null);");
  });

  it("会议关联打开待办时传入已解析的 seed", () => {
    expect(page).toContain(
      'onOpenTodo={(todo) => openDetail(todo.id, "detail", todo)}',
    );
  });
});
