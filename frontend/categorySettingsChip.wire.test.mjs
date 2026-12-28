import { describe, expect, it } from "vitest";
import fs from "node:fs";

const source = fs.readFileSync(
  new URL("./CategorySettings.tsx", import.meta.url),
  "utf8",
);
const styles = fs.readFileSync(
  new URL("./styles.css", import.meta.url),
  "utf8",
);

const refreshBody = () => {
  const start = source.indexOf("const refresh = useCallback(async () => {");
  expect(start).toBeGreaterThan(-1);
  const end = source.indexOf("\n  }, []);", start);
  expect(end).toBeGreaterThan(start);
  return source.slice(start, end);
};

const deleteButton = () => {
  const at = source.indexOf("aria-label={`删除分类 ${cat.name}`}");
  expect(at).toBeGreaterThan(-1);
  return source.slice(
    source.lastIndexOf("<button", at),
    source.indexOf("</button>", at),
  );
};

const chipOpening = () => {
  const mark = source.indexOf("data-tip={`只看归类到 ${cat.name} 的应用`}");
  expect(mark).toBeGreaterThan(-1);
  const start = source.lastIndexOf("<div", mark);
  const end = source.indexOf("\n              >", mark);
  expect(start).toBeGreaterThan(-1);
  expect(end).toBeGreaterThan(mark);
  return source.slice(start, end);
};

describe("分类 chip 筛选状态、键盘操作与 ID 生成", () => {
  it("新建分类改用 nextCategoryId 避免同 slug 主键冲突", () => {
    expect(source).toContain('import { nextCategoryId } from "./categoryId";');
    expect(source).toContain("const id = nextCategoryId(base, catById.keys());");
    expect(source).not.toContain("catById.has(base) ? `${base}-2` : base");
  });

  it("refresh 加载分类后清除已不存在的 chipFilter", () => {
    const refresh = refreshBody();
    expect(refresh).toContain("setCategories(cats);");
    expect(refresh).toMatch(
      /setChipFilter\(\(cur\) =>\s*cur && !cats\.some\(\(c\) => c\.id === cur\) \? null : cur,?\s*\);/,
    );
    expect(refresh.indexOf("setCategories(cats)")).toBeLessThan(
      refresh.indexOf("setChipFilter"),
    );
  });

  it("删除当前筛分类后重置 chipFilter", () => {
    const button = deleteButton();
    expect(button).toContain("await service.deleteCategory(cat.id)");
    expect(button).toMatch(
      /setChipFilter\(\(cur\) =>\s*\(cur === cat\.id \? null : cur\),?\s*\);/,
    );
  });

  it("可选择 chip 可聚焦、暴露按下状态并仅在自身按键时切换", () => {
    const markup = chipOpening();
    expect(markup).toContain("tabIndex={0}");
    expect(markup).toContain("aria-pressed={chipFilter === cat.id}");
    const keyStart = markup.indexOf("onKeyDown={(e) => {");
    expect(keyStart).toBeGreaterThan(-1);
    const keydown = markup.slice(keyStart);
    expect(keydown).toContain("if (e.target !== e.currentTarget) return;");
    expect(keydown).toContain(
      'if (e.key !== "Enter" && e.key !== " ") return;',
    );
    expect(keydown).toContain("e.preventDefault();");
    const guard = keydown.indexOf("if (e.target !== e.currentTarget) return;");
    const toggle = keydown.indexOf("setChipFilter");
    expect(toggle).toBeGreaterThan(guard);
    expect(keydown).toMatch(
      /setChipFilter\(\(cur\) => \(cur === cat\.id \? null : cat\.id\)\)/,
    );
  });

  it("chip 的键盘焦点有可见轮廓", () => {
    const rule = styles.match(/\.cat-chip:focus-visible\s*\{([^}]+)\}/);
    expect(rule).toBeTruthy();
    expect(rule[1]).toMatch(/outline:\s*2px solid/);
  });
});
