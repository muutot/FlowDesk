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
});
