import { describe, expect, it } from "vitest";
import fs from "node:fs";

const page = fs.readFileSync(
  new URL("./TodoPage.tsx", import.meta.url),
  "utf8",
);

describe("清单快捷键接线", () => {
  it("输入控件或弹窗打开时不劫持按键", () => {
    expect(page).toContain('window.addEventListener("keydown", onKey)');
    expect(page).toContain("isContentEditable");
    expect(page).toContain(
      "input, textarea, select, dialog, [role='dialog'], [contenteditable]",
    );
    expect(page).toContain("e.defaultPrevented");
    expect(page).toContain("if (detail || dialog) return;");
  });

  it("A、/、J/K、0 与 R 对应清单动作", () => {
    expect(page).toContain('data-tip="快捷键：A"');
    expect(page).toContain('data-tip="快捷键：/"');
    expect(page).toContain('e.key === "a" || e.key === "A"');
    expect(page).toContain('e.key === "/"');
    expect(page).toContain('e.key === "j" || e.key === "J"');
    expect(page).toContain('e.key === "k" || e.key === "K"');
    expect(page).toContain('e.key === "0"');
    expect(page).toContain('e.key === "r" || e.key === "R"');
  });

  it("下拉浮层展开时列表快捷键不穿透", () => {
    const onKeyStart = page.indexOf("const onKey = (e: KeyboardEvent) => {");
    const onKeyEnd = page.indexOf(
      'window.addEventListener("keydown", onKey)',
      onKeyStart,
    );
    expect(onKeyStart).toBeGreaterThan(-1);
    expect(onKeyEnd).toBeGreaterThan(onKeyStart);
    const onKey = page.slice(onKeyStart, onKeyEnd);
    const guard = onKey.indexOf(
      "document.querySelector(\".app-sort-menu.portal, [role='listbox']\")",
    );
    expect(guard).toBeGreaterThan(-1);
    for (const key of [
      'e.key === "a" || e.key === "A"',
      'e.key === "/"',
      'e.key === "j" || e.key === "J"',
      'e.key === "k" || e.key === "K"',
      'e.key === "0"',
      'e.key === "r" || e.key === "R"',
    ]) {
      expect(guard).toBeLessThan(onKey.indexOf(key));
    }
  });
});
