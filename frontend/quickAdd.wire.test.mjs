import { describe, expect, it } from "vitest";
import fs from "node:fs";

const page = fs.readFileSync(
  new URL("./TodoPage.tsx", import.meta.url),
  "utf8",
);
const css = fs.readFileSync(new URL("./styles.css", import.meta.url), "utf8");

describe("快速添加接线", () => {
  it("解析并预览本地待办输入", () => {
    expect(page).toContain('from "./quickAdd"');
    expect(page).toContain("parseQuickAdd(draft)");
    expect(page).toContain("quickAddToTodoInput(quickAdd.patch)");
    expect(page).toContain('aria-describedby="todo-quick-add-hint"');
    expect(page).toContain("todo-quick-hint");
    expect(css).toContain(".todo-compose-field {");
    expect(css).toContain(".todo-quick-hint {");
  });

  it("识别字段可在保存前逐项取消", () => {
    expect(page).toContain("cancelledQuickAddTokens");
    expect(page).toContain(
      "parseQuickAdd(draft, new Date(), cancelledQuickAddTokens)",
    );
    expect(page).toContain("quickAddTokens.map((token)");
    expect(page).toContain("aria-pressed={!token.cancelled}");
    expect(page).toContain("取消识别${token.label}");
    expect(page).toContain("恢复识别${token.label}");
    expect(page).toContain("setCancelledQuickAddTokens([])");
    expect(page).toContain(
      "setCancelledQuickAddTokens([]);\n                  if (createError)",
    );
    expect(page).toContain("保存并加入我的今天");
    expect(page).toContain('type="checkbox"');
    expect(page).toContain(
      "quickAddCanJoinMyDay = quickAdd.ok && !quickAdd.patch.due_date",
    );
    expect(css).toContain(".todo-quick-join {");
    expect(css).toContain(
      ".todo-create-dialog .todo-create-form .todo-quick-join input {",
    );
    expect(css).toContain(".todo-quick-tokens {");
    expect(css).toContain('.todo-quick-token[aria-pressed="false"] {');
  });

  it("快速添加表单放在新建待办弹窗中，由上一行新增按钮打开", () => {
    expect(page).toContain('className="primary-button todo-create-open"');
    expect(page).toContain('aria-label="新增待办"');
    expect(page).toContain('className="todo-compose todo-create-form"');
    expect(page).toContain('aria-label="新建待办"');
    expect(page).toContain('className="todo-create-dialog"');
    expect(page).toContain('setDialog({ kind: "create" })');
  });
});
