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
    expect(page).toContain(
      "detail || deleteId || clearDoneOpen || filterEditorOpen || reviewOpen",
    );
  });

  it("A、/、J/K、0 与 R 对应清单动作", () => {
    expect(page).toContain('title="快捷键：A"');
    expect(page).toContain('title="快捷键：/"');
    expect(page).toContain('e.key === "a" || e.key === "A"');
    expect(page).toContain('e.key === "/"');
    expect(page).toContain('e.key === "j" || e.key === "J"');
    expect(page).toContain('e.key === "k" || e.key === "K"');
    expect(page).toContain('e.key === "0"');
    expect(page).toContain('e.key === "r" || e.key === "R"');
  });
});
