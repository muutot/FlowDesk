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

  it("应用名统一经 appName 显示，不直接露出 .exe 后缀", () => {
    expect(source).toContain('import { appName } from "./lib";');
    expect(source).toContain('{appName(a.app)}');
    expect(source).toContain('{appName(app)}');
    expect(source).toContain('合并「{appName(mergeFrom)}」到');
    expect(source).not.toContain(">{a.app}<");
    expect(source).not.toContain(">{app}<");
    // 搜索同时匹配原始 exe 名与显示名
    expect(source).toContain("appName(s).toLowerCase().includes(needle)");
  });

  it("待归类行为内置其它提供独立按钮，一键归入 other", () => {
    const helper = source.match(
      /const assignToOther = \(app: string\) => \{([\s\S]*?)\n  \};/,
    )?.[1];
    expect(helper).toBeTruthy();
    expect(helper).toContain("void apply(");
    expect(helper).toContain(
      "await service.assignAppCategory(app, OTHER_CATEGORY_ID)",
    );
    const at = source.indexOf('className="cat-other-button"');
    expect(at).toBeGreaterThan(-1);
    const button = source.slice(
      source.lastIndexOf("<button", at),
      source.indexOf("</button>", at),
    );
    expect(button).toContain("添加到其它");
    expect(button).toContain("aria-label={`把 ${appName(app)} 添加到其它`}");
    expect(button).toContain('data-tip="添加到内置「其它」分类（No Kind）"');
    expect(button).toMatch(/onClick=\{\(\) =>\s*assignToOther\(app\)\}/);
    // 按钮直接写内置 other 分类，不走「归类到…」下拉菜单。
    const pendingAt = source.indexOf('assignTab === "pending" ? (');
    const dropdownAt = source.indexOf("ariaLabel={`将 ${app} 归类到`}");
    expect(pendingAt).toBeGreaterThan(-1);
    expect(at).toBeGreaterThan(pendingAt);
    expect(at).toBeLessThan(dropdownAt);
    // 下拉菜单不再重复内置 other，避免两条路径的状态不一致。
    expect(source).toContain(".filter((c) => c.id !== OTHER_CATEGORY_ID)");
  });

  it("No Kind 行提供取消归类，误点后可以移回待归类", () => {
    const at = source.indexOf("取消 ${appName(a.app)} 的其它归类");
    expect(at).toBeGreaterThan(-1);
    const button = source.slice(
      source.lastIndexOf("<button", at),
      source.indexOf("</button>", at),
    );
    expect(button).toContain('data-tip="移回待归类"');
    expect(button).toMatch(/service\.unassignApp\(a\.app\)/);
  });

  it("合并目标下拉支持搜索，值仍传原始应用名", () => {
    expect(source).toMatch(/<DropdownSelect[\s\S]*?searchable[\s\S]*?searchPlaceholder="搜索目标应用…"/);
    expect(source).toMatch(/options=\{mergeTargets\.map\(\(app\) => \(\{[\s\S]*?value: app,[\s\S]*?label: appName\(app\)/);
  });
});
