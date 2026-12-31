import { describe, expect, it } from "vitest";
import ts from "typescript";
import source from "./FloatingOverview.tsx?raw";
import mainSource from "./main.tsx?raw";
import styles from "./styles.css?raw";
import panelStyles from "./floating-panel.css?raw";

const syntax = ts.createSourceFile(
  "FloatingOverview.tsx",
  source,
  ts.ScriptTarget.Latest,
  true,
  ts.ScriptKind.TSX,
);

function findElements(root: ts.Node, className: string): ts.JsxElement[] {
  const matches: ts.JsxElement[] = [];
  function visit(node: ts.Node) {
    if (
      ts.isJsxElement(node) &&
      node.openingElement.attributes.properties.some(
        (attr) =>
          ts.isJsxAttribute(attr) &&
          attr.name.getText(syntax) === "className" &&
          attr.initializer &&
          ts.isStringLiteral(attr.initializer) &&
          attr.initializer.text === className,
      )
    ) {
      matches.push(node);
    }
    ts.forEachChild(node, visit);
  }
  visit(root);
  return matches;
}

const panel = findElements(syntax, "floating-panel")[0];
const header = findElements(panel, "floating-top-row")[0];
const scroll = findElements(panel, "floating-panel-scroll")[0];

describe("悬浮窗口固定顶部栏", () => {
  it("顶部栏与滚动区域是并列元素，不随统计内容滚动", () => {
    expect(panel.children.filter(ts.isJsxElement)).toEqual([header, scroll]);
    expect(findElements(scroll, "floating-top-row")).toHaveLength(0);
    const headerSource = header.getText(syntax);
    expect(headerSource).toContain(
      'className="floating-top-row" data-window-drag-blank',
    );
    expect(headerSource).not.toContain("drag-handle");
    expect(headerSource).toContain("floating-live-state");
    expect(headerSource).toContain('aria-label="打开完整工作台"');
    expect(headerSource).toContain('aria-label="关闭悬浮总览"');
    expect(headerSource).toContain('aria-label="统计时段"');
  });

  it("顶部栏不被压缩，剩余高度由统计内容独立滚动", () => {
    const headerRules = panelStyles.match(
      /\.floating-panel \.floating-top-row\s*\{([^}]+)\}/,
    )?.[1];
    expect(headerRules).toContain("flex: 0 0 auto");
    expect(headerRules).toContain("padding: 14px 12px 0");
    expect(headerRules).toContain("margin-bottom: 0");
    const scrollRules = styles.match(
      /\.floating-panel-scroll\s*\{[^}]*overflow-y:[^}]*\}/,
    )?.[0];
    expect(scrollRules).toContain("min-height: 0");
    expect(scrollRules).toContain("flex: 1");
    expect(scrollRules).toContain("overflow-y: auto");
  });

  it("最小宽度下时段按钮与日期都保持单行，日期靠右对齐", () => {
    expect(
      mainSource.indexOf('import "./floating-panel.css";'),
    ).toBeGreaterThan(mainSource.indexOf('import "./styles.css";'));
    const switchRules = panelStyles.match(
      /\.floating-panel \.floating-top-row \.floating-range-switch\s*\{([^}]+)\}/,
    )?.[1];
    expect(switchRules).toContain("flex-wrap: nowrap");
    expect(switchRules).toContain("min-width: 0");
    const buttonRules = panelStyles.match(
      /\.floating-panel \.floating-top-row \.floating-range-switch button\s*\{([^}]+)\}/,
    )?.[1];
    expect(buttonRules).toContain("flex: 0 0 auto");
    expect(buttonRules).toContain("min-width: 40px");
    expect(buttonRules).toContain("padding: 4px 5px");
    expect(buttonRules).toContain("white-space: nowrap");
    const periodRules = panelStyles.match(
      /\.floating-panel \.floating-top-row \.floating-period\s*\{([^}]+)\}/,
    )?.[1];
    expect(periodRules).toContain("display: block");
    expect(periodRules).toContain("justify-self: end");
    expect(periodRules).toContain("white-space: nowrap");
  });
});
