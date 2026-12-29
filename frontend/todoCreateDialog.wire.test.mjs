import { describe, expect, it } from "vitest";
import fs from "node:fs";
import { todoPageSource } from "./todoPageSource.mjs";

const page = todoPageSource;
const css = fs.readFileSync(new URL("./styles.css", import.meta.url), "utf8");

const dialogStart = page.indexOf('{dialog?.kind === "create" && (');
const dialog = page.slice(
  dialogStart,
  page.indexOf("</TodoModal>", dialogStart),
);

describe("清单页新增弹窗", () => {
  it("上一行工具栏里的新增按钮默认可点击并标明 A 快捷键", () => {
    const toolbar = page.indexOf('className="todo-list-toolbar"');
    const end = page.indexOf("{completedView && completedCount > 0 && (", toolbar);
    const open = page.indexOf(
      'className="primary-button todo-create-open"',
      toolbar,
    );
    expect(toolbar).toBeGreaterThan(-1);
    expect(end).toBeGreaterThan(toolbar);
    expect(open).toBeGreaterThan(toolbar);
    expect(open).toBeLessThan(end);
    const start = page.lastIndexOf("<button", open);
    const button = page.slice(start, page.indexOf("</button>", open));
    expect(button).toContain('aria-label="新增待办"');
    expect(button).toContain('data-tip="快捷键：A"');
    expect(button).toContain("onClick={openCreate}");
    expect(button).not.toContain("disabled");
    // Match the visible label node, not the aria-label containing 新增待办.
    expect(button).toMatch(/>\s*新增\s*$/);
  });

  it("点击新增打开根层新建窗口，聚焦输入框并复用快速添加表单", () => {
    expect(dialogStart).toBeGreaterThan(page.lastIndexOf("</Panel>"));
    expect(dialog).toContain('aria-label="新建待办"');
    expect(dialog).toContain('className="todo-create-dialog"');
    expect(dialog).toContain("initialFocusRef={composeRef}");
    expect(dialog).toContain("onClose={closeCreate}");
    expect(dialog).toContain('className="todo-compose todo-create-form"');
    expect(dialog).toContain("ref={composeRef}");
    expect(dialog).toContain("保存并加入我的今天");
    expect(dialog).toContain("取消");
    expect(dialog).toContain("添加");
  });

  it("清单页签不再内联新增框，A 快捷键改为打开新建窗口", () => {
    expect(page).not.toMatch(/<form\s+className="todo-compose"/);
    expect(page).toContain('className="todo-compose todo-create-form"');
    expect(page).toContain(
      'if (action === "add") {\n        openCreate();\n        return;\n      }',
    );
    expect(page).not.toContain("composeRef.current?.focus()");
  });

  it("保存成功后关闭窗口并清空输入，失败时保留输入", () => {
    const add = page.slice(
      page.indexOf("const add = () => {"),
      page.indexOf("const saveEdit"),
    );
    expect(add.indexOf("if (busy) return;")).toBeGreaterThan(-1);
    // 保存并加入我的今天 is part of the same create call as a planned_date.
    expect(add).toContain("...(joinMyDay ? { planned_date: todayKey } : {})");
    expect(add).not.toContain("storeMyDay");
    expect(add).not.toContain("toggleMyDaySelection");
    const thenStart = add.indexOf(".then(() => {");
    const reloadAt = add.indexOf("return reload();");
    expect(thenStart).toBeGreaterThan(-1);
    expect(reloadAt).toBeGreaterThan(thenStart);
    const success = add.slice(thenStart, reloadAt);
    for (const reset of [
      'setDraft("")',
      "setQuickAddJoinMyDay(false)",
      "setCancelledQuickAddTokens([])",
      "setDialog(null)",
    ]) {
      expect(success).toContain(reset);
    }
    // Nothing clears the draft or closes the dialog before the write lands.
    const beforeWrite = add.slice(0, thenStart);
    expect(beforeWrite).not.toContain('setDraft("")');
    expect(beforeWrite).not.toContain("setDialog(null)");
    // A failed save keeps the draft and the open dialog, showing only the error.
    const failure = add.slice(add.indexOf(".catch("));
    expect(failure).toContain(".catch((e) => setCreateError(String(e)))");
    expect(failure).not.toContain('setDraft("")');
    expect(failure).not.toContain("setDialog(null)");
  });

  it("弹窗错误独立于页面错误横幅，保存中不可关闭", () => {
    expect(page).toContain(
      'const [createError, setCreateError] = useState("");',
    );
    expect(dialog).toContain("{createError && (");
    expect(dialog).not.toContain("{error &&");
    expect(dialog).toMatch(/aria-label="关闭新建待办"\s+disabled=\{busy\}/);
    expect(dialog).toMatch(
      /className="secondary-button"\s+disabled=\{busy\}\s+onClick=\{closeCreate\}/,
    );
    const close = page.slice(
      page.indexOf("const closeCreate = useCallback(() => {"),
      page.indexOf("const openDetail"),
    );
    expect(close).toContain("if (busy) return;");
    expect(close).toContain('setCreateError("");');
    expect(close).toContain("setDialog(null);");
    expect(close).not.toContain("setError(");
    const busyGuard = close.indexOf("if (busy) return;");
    for (const reset of [
      'setDraft("")',
      "setCancelledQuickAddTokens([])",
      "setQuickAddJoinMyDay(false)",
    ]) {
      const at = close.indexOf(reset);
      expect(at).toBeGreaterThan(busyGuard);
      expect(at).toBeLessThan(close.indexOf("setDialog(null);"));
    }
    // Plain browser preview cannot save: say so inside the modal and let
    // TodoModal fall back from the disabled input to an enabled control.
    expect(dialog).toContain("浏览器预览不会保存待办");
    expect(page).toContain('preferred && !preferred.matches(":disabled")');
  });

  it("新建窗口与工具栏按钮样式定义在样式表中", () => {
    expect(css).toContain(".todo-create-dialog { width: min(560px, 100%); }");
    expect(css).toContain(".todo-create-dialog .todo-create-form {");
    expect(css).toContain(".todo-create-actions {");
    expect(css).toContain(".todo-list-toolbar-actions .primary-button {");
    expect(css).toContain(
      ".todo-create-dialog .error-text { margin-top: 0; color: var(--accent-rose-text); }",
    );
    expect(css).toContain(
      ".todo-create-dialog .todo-create-form input:focus-visible { outline: 2px solid var(--gold-text); outline-offset: 3px; }",
    );
    expect(css).toContain(
      ".todo-create-dialog .todo-create-buttons button { min-height: 34px; padding: 0 13px; font-size: var(--font-caption); }",
    );
    // 窄屏旧规则只作用于详情面板，不能把弹窗的添加按钮拉成整行。
    expect(css).toContain(
      ".todo-detail .todo-compose .primary-button { width: 100%; justify-content: center; }",
    );
    expect(css).not.toMatch(
      /^\s*\.todo-compose \.primary-button \{ width: 100%/m,
    );
  });
});
