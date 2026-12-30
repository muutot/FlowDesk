import { describe, expect, it } from "vitest";
import { readModuleSources } from "./sourceFiles.mjs";
import { todoDetailSource } from "./todoDetailSource.mjs";

const detail = todoDetailSource;
const service = readModuleSources(new URL("./service.ts", import.meta.url));
const todos = readModuleSources(new URL("./todos.ts", import.meta.url));

describe("手动完成接线", () => {
  it("详情页的开关读写 manual_complete 并带上无障碍说明", () => {
    expect(detail).toContain("manual_complete: item.manual_complete === true,");
    expect(detail).toContain("buildTodoPatch(item, draft)");
    expect(detail).toContain('aria-label="手动完成"');
    expect(detail).toContain('aria-describedby="todo-manual-complete-hint"');
    expect(detail).toContain('id="todo-manual-complete-hint"');
    expect(detail).toContain("aria-checked={draft.manual_complete}");
    expect(detail).toContain(
      "setDraft({ ...draft, manual_complete: !draft.manual_complete })",
    );
    expect(detail).toContain(
      "item.manual_complete === true || draft.manual_complete",
    );
    expect(detail).toContain("子项全部完成时不会自动完成本项");
  });

  it("稀疏补丁只在 manual_complete 变化时提交该字段", () => {
    expect(todos).toContain(
      "if (draft.manual_complete !== (item.manual_complete === true)) {",
    );
    expect(todos).toContain("next.manual_complete = draft.manual_complete;");
  });

  it("演示模式镜像后端的向上级联开关与 v10 导出", () => {
    expect(service).toContain(
      "manual_complete: input.manual_complete ?? true,",
    );
    expect(service).toContain("if (parent.manual_complete) break;");
    expect(service).toContain(
      "JSON.stringify({ version: 10, items: await listAllTodos() }, null, 2)",
    );
    expect(service).toContain("export async function listAllTodos()");
  });
});
