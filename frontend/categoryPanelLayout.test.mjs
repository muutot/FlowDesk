import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";

const styles = readFileSync(new URL("./styles.css", import.meta.url), "utf8");

const block = (selector) => {
  const escaped = selector.replace(/[.[\]()]/g, "\\$&");
  return styles.match(new RegExp(escaped + "\\s*\\{([^}]+)\\}"))?.[1] ?? "";
};

const num = (rules, prop) =>
  Number(new RegExp("(?:^|;)\\s*" + prop + ":\\s*(-?[\\d.]+)").exec(rules)?.[1] ?? NaN);

describe("应用分类面板的行内密度", () => {
  it("计数徽标自己钉住行高，数字才和旁边文字对齐", () => {
    const count = block(".cat-tab-count");
    expect(count).not.toBe("");
    // 不能继承 :root 的 1.6 行高：19.2px 行盒高过胶囊，数字被顶出中心
    expect(num(count, "line-height")).toBe(1);
    expect(num(count, "height")).toBeGreaterThan(num(count, "font-size"));
    // 上下留白等量且为整数，行盒才真正落在胶囊正中
    expect((num(count, "height") - num(count, "font-size")) % 2).toBe(0);
  });

  it("图标按钮必须清掉浏览器默认 padding，图形才真正居中", () => {
    // button 的 UA 默认 padding 是 1px 6px；窄按钮里内容盒比图标还窄，
    // grid 轨道溢出后图形整体右移（截图里 X 看着没居中）。
    const base = block(".icon-button");
    expect(base).not.toBe("");
    expect(/padding:\s*0/.test(base)).toBe(true);
  });

  it("列表行内的图标按钮不高于行本身，相邻行的 X 不会叠在一起", () => {
    const row = block(".cat-assign-row");
    const rowPadding = num(row, "padding");
    const rowHeight = num(row, "min-height");
    for (const scope of [".cat-assign-row", ".cat-search", ".cat-chip-actions"]) {
      const button = block(scope + " .icon-button");
      expect(button).not.toBe("");
      const buttonHeight = Math.min(
        num(button, "min-height") || Infinity,
        num(button, "height") || Infinity,
      );
      const container = block(scope);
      const containerHeight = num(container, "min-height") || num(container, "height");
      if (Number.isFinite(containerHeight)) {
        expect(buttonHeight).toBeLessThan(containerHeight);
      }
      // 按钮高 + 行上下内边距 不得超过行高，否则会压到相邻行
      expect(buttonHeight + rowPadding * 2).toBeLessThanOrEqual(rowHeight);
    }
  });

  it("行内「添加到其它」按钮与下拉同高且不收缩", () => {
    const trigger = block(".cat-assign-row .app-sort-trigger");
    expect(trigger).not.toBe("");
    const triggerHeight = num(trigger, "height");
    expect(triggerHeight).toBe(28);
    const button = block(".cat-other-button");
    expect(button).not.toBe("");
    expect(num(button, "height")).toBe(triggerHeight);
    expect(num(button, "min-height")).toBe(triggerHeight);
    expect(/flex:\s*none/.test(button)).toBe(true);
  });

  it("窄窗口下双栏提前改为单栏，避免行内按钮把应用名挤没", () => {
    const breakpoint = Number(
      styles.match(
        /@media \(max-width:(\d+)px\) \{ \.cat-columns \{ grid-template-columns:1fr; \} \}/,
      )?.[1] ?? NaN,
    );
    expect(breakpoint).toBeGreaterThanOrEqual(1080);
  });
});
