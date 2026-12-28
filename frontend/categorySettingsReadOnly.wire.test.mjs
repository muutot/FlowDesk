import { describe, expect, it } from "vitest";
import fs from "node:fs";

const source = fs.readFileSync(
  new URL("./CategorySettings.tsx", import.meta.url),
  "utf8",
);

const buttonContaining = (needle) => {
  const at = source.indexOf(needle);
  expect(at).toBeGreaterThan(-1);
  return source.slice(
    source.lastIndexOf("<button", at),
    source.indexOf("</button>", at),
  );
};

const buttonsContaining = (needle) => {
  const buttons = [];
  let from = 0;
  for (;;) {
    const at = source.indexOf(needle, from);
    if (at < 0) return buttons;
    const end = source.indexOf("</button>", at);
    buttons.push(source.slice(source.lastIndexOf("<button", at), end));
    from = end + 1;
  }
};

const fnBody = (signature) => {
  const start = source.indexOf(signature);
  expect(start).toBeGreaterThan(-1);
  const end = source.indexOf("\n  };", start);
  expect(end).toBeGreaterThan(start);
  return source.slice(start, end);
};

describe("分类面板浏览器只读门控", () => {
  it("读取 service.desktop 作为编辑开关，apply 与写操作处理函数提前返回", () => {
    expect(source).toContain("const editable = service.desktop;");
    expect(fnBody("const apply = async")).toContain("if (!editable) return;");
    for (const signature of [
      "const assignToOther = (app: string) => {",
      "const create = () => {",
      "const startRename = (cat: CategoryDef) => {",
      "const commitRename = () => {",
      "const commitMerge = (from: string, to: string) => {",
    ]) {
      expect(fnBody(signature), signature).toContain("if (!editable) return;");
    }
  });

  it("非桌面渲染只读说明，同时保留 chip 筛选、搜索与页签查看", () => {
    expect(source).toContain(
      'import { DropdownSelect, Note } from "./components";',
    );
    expect(source).toMatch(
      /\{!editable &&\s*\(?\s*<Note>浏览器预览仅可查看分类，修改需在桌面端进行。<\/Note>/,
    );
    const chip = source.slice(
      source.indexOf("data-tip={`只看归类到 ${cat.name} 的应用`}"),
      source.indexOf('<span className="cat-swatch"'),
    );
    expect(chip).toContain("setChipFilter");
    expect(chip).not.toContain("!editable");
    expect(source).toContain("onChange={(e) => setFilter(e.target.value)}");
    expect(source).toContain('onClick={() => setAssignTab("assigned")}');
  });

  it("新建输入、调色板与新建按钮在非桌面全部禁用", () => {
    const createInput = source.slice(
      source.indexOf('aria-label="新分类名称"'),
      source.indexOf('aria-label="分类颜色"'),
    );
    expect(createInput).toContain("disabled={!editable}");
    const palette = source.slice(
      source.indexOf('<div className="cat-palette"'),
      source.indexOf('className="secondary-button"'),
    );
    expect(palette).toContain("disabled={!editable}");
    expect(palette).toContain("if (!editable) return;");
    const createButton = buttonContaining('className="secondary-button"');
    expect(createButton).toContain(
      "disabled={!editable || !name.trim() || creating}",
    );
  });

  it("重命名、删除、取消归类、合并与添加到其它按钮禁用且带门控", () => {
    const renameButton = buttonContaining(
      "aria-label={`重命名分类 ${cat.name}`}",
    );
    expect(renameButton).toContain("disabled={!editable}");
    expect(renameButton).toContain("if (!editable) return;");
    const deleteButton = buttonContaining(
      "aria-label={`删除分类 ${cat.name}`}",
    );
    expect(deleteButton).toContain("disabled={!editable}");
    expect(deleteButton).toContain("if (!editable) return;");
    const mergeButtons = buttonsContaining("cat-merge-trigger");
    expect(mergeButtons).toHaveLength(3);
    for (const button of mergeButtons) {
      expect(button).toContain("disabled={!editable}");
      expect(button).toContain("if (!editable) return;");
    }
    const unassignButtons = [
      ...buttonsContaining("aria-label={`取消 ${appName(a.app)} 的其它归类`}"),
      ...buttonsContaining("aria-label={`取消 ${appName(a.app)} 的归类`}"),
    ];
    expect(unassignButtons).toHaveLength(2);
    for (const button of unassignButtons) {
      expect(button).toContain("disabled={!editable}");
      expect(button).toContain("if (!editable) return;");
    }
    const otherButton = buttonContaining('className="cat-other-button"');
    expect(otherButton).toContain("disabled={!editable}");
    expect(otherButton).toContain("assignToOther(app)");
  });

  it("非桌面用禁用的占位按钮代替两个 DropdownSelect", () => {
    expect(source.match(/editable \?/g) ?? []).toHaveLength(2);
    const categoryFallbackStart = source.indexOf(
      "aria-label={`将 ${app} 归类到`}",
    );
    expect(categoryFallbackStart).toBeGreaterThan(-1);
    const categoryFallback = source.slice(
      categoryFallbackStart,
      source.indexOf("归类到…", categoryFallbackStart),
    );
    expect(categoryFallback).toContain("disabled");
    const fallbackButtons = buttonsContaining('className="app-sort-trigger"');
    expect(fallbackButtons).toHaveLength(2);
    for (const button of fallbackButtons) {
      expect(button).toContain("disabled");
    }
    expect(source).toContain("选择目标应用…");
    expect(source).toContain("if (!editable || !id) return;");
  });
});
