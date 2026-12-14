import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";

const source = readFileSync(
  new URL("./CategorySettings.tsx", import.meta.url),
  "utf8",
);
const app = readFileSync(new URL("./App.tsx", import.meta.url), "utf8");
const styles = readFileSync(
  new URL("./styles.css", import.meta.url),
  "utf8",
);

describe("应用分类面板", () => {
  it("已归类不包含内置 other，并给 No Kind 单独标签页", () => {
    expect(source).toContain('const OTHER_CATEGORY_ID = "other";');
    expect(source).toContain('type AssignTab = "assigned" | "other" | "pending";');
    expect(source).toContain("a.category !== OTHER_CATEGORY_ID");
    expect(source).toContain('aria-selected={assignTab === "other"}');
    expect(source).toContain("No Kind <span className=\"cat-tab-count\">");
    expect(source).toContain('className="cat-tag cat-tag-muted">No Kind</span>');
    expect(app).toContain(
      "assignments={foreground?.assignments ?? EMPTY_ASSIGNMENTS}",
    );
  });

  it("分类标签只有边框色、无背景色且高度更紧凑", () => {
    const tagRule = styles.match(/\.cat-tag\s*\{([^}]+)\}/)?.[1];
    expect(tagRule).toContain("min-height:22px");
    expect(tagRule).toContain("border:1px solid currentColor");
    expect(tagRule).toContain("background:transparent");
    expect(source).toContain("borderColor:");
    expect(source).not.toMatch(/\.cat-tag[\s\S]{0,200}background:/);
  });

  it("归类切换标签与计数胶囊降低高度", () => {
    const tabRule = styles.match(/\.cat-tabs button\s*\{([^}]+)\}/)?.[1];
    const countRule = styles.match(/\.cat-tab-count\s*\{([^}]+)\}/)?.[1];
    expect(tabRule).toContain("min-height:24px");
    expect(countRule).toContain("height:16px");
    expect(countRule).toContain("font-size:12px");
  });
});
