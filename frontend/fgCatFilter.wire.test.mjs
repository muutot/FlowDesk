import { describe, expect, it } from "vitest";
import fs from "node:fs";

const read = (relative) =>
  fs.readFileSync(new URL(relative, import.meta.url), "utf8");

const app = read("./App.tsx");

describe("前台分类筛选跨周期失效清理", () => {
  it("切换周期或翻页时重置分类筛选", () => {
    expect(app).toMatch(
      /useEffect\(\(\) => \{\s*setFgCatFilter\(null\);\s*\}, \[fgPreset, fgAnchor\]\);/,
    );
  });

  it("分类在当前前台数据中消失时清除筛选", () => {
    const effect = app.slice(
      app.indexOf("useEffect(() => {\n    if (\n      fgCatFilter &&"),
      app.indexOf("const {\n    report: networkReport"),
    );
    expect(effect).toContain("fgCatFilter");
    expect(effect).toContain("foreground.categories.some");
    expect(effect).toContain("entry.category === fgCatFilter");
    expect(effect).toContain("setFgCatFilter(null)");
    expect(effect).toContain("[foreground, fgCatFilter]");
  });

  it("保留清除按钮与分类点击写入路径", () => {
    expect(app).toContain("onClick={() => setFgCatFilter(null)}");
    expect(app).toContain("onSelect={setFgCatFilter}");
  });
});
