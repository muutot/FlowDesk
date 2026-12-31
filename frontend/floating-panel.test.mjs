import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
const styles = readFileSync(
  new URL("./floating-panel.css", import.meta.url),
  "utf8",
);

describe("悬浮面板排版", () => {
  it("使用离线等宽字体和明确的中文回退字体", () => {
    expect(styles).toContain("--panel-mono: var(--font-mono)");
    expect(styles).not.toContain('"Cascadia Mono"');
    expect(styles).not.toMatch(/https?:/);
  });
  it("指标数字保持紧凑，不随窗口放大", () => {
    const metrics = styles.match(
      /.floating-panel .floating-metric strong\s*\{([^}]+)\}/,
    )?.[1];
    expect(metrics).toContain("font-size: 15px");
    expect(metrics).not.toContain("clamp(");
    expect(styles).toContain(
      "grid-template-columns: repeat(4, minmax(0, 1fr))",
    );
  });
  it("鼠标统计缩放后仍有上下留白，标签和数字不会挤出单元格", () => {
    const cell = styles
      .match(/\.floating-panel \.keyboard-mouse-key\s*\{([^}]+)\}/)?.[1]
      ?.replace(/\s+/g, " ");
    expect(cell).toContain("height: calc(38px / var(--keyboard-scale, 1))");
    expect(cell).toContain("justify-content: center");
    expect(cell).toContain("gap: calc(2px / var(--keyboard-scale, 1))");
    expect(cell).toContain(
      "padding-block: calc(5px / var(--keyboard-scale, 1)) calc(3px / var(--keyboard-scale, 1))",
    );
    for (const tag of ["span", "b"]) {
      const text = styles.match(
        new RegExp(
          "\\.floating-panel \\.keyboard-mouse-key " +
            tag +
            "\\s*\\{([^}]+)\\}",
        ),
      )?.[1];
      expect(text).toContain("flex: 0 0 auto");
      expect(text).toContain(
        "font-size: calc(11px / var(--keyboard-scale, 1))",
      );
    }
  });
  it("键位计数比键名小一号，窄键位放得下四位缩写", () => {
    const count = styles.match(
      /\.floating-panel \.floating-keymap-section \.keyboard-main-area \.key small\s*\{([^}]+)\}/,
    )?.[1];
    expect(count).toContain("font-size: calc(10px / var(--keyboard-scale, 1))");
    const label = styles.match(
      /\.floating-panel \.floating-keymap-section \.keyboard-main-area \.key span\s*\{([^}]+)\}/,
    )?.[1];
    expect(label).toContain("font-size: calc(12px / var(--keyboard-scale, 1))");
  });
  it("悬浮键盘和鼠标行去掉外框与底色，保留独立按键样式", () => {
    const zone = styles.match(
      /\.floating-panel \.floating-keymap-section \.heatmap-top-zone\s*\{([^}]+)\}/,
    )?.[1];
    const mouse = styles.match(
      /\.floating-panel \.floating-keymap-section \.keyboard-mouse-panel\s*\{([^}]+)\}/,
    )?.[1];
    for (const container of [zone, mouse]) {
      expect(container).toContain("border: 0;");
      expect(container).toContain("border-radius: 0;");
      expect(container).toContain("background: transparent;");
      expect(container).toContain("box-shadow: none;");
    }
    expect(zone).toContain("padding: 0;");
    expect(mouse).toContain("padding: 4px 0;");
  });
  it("窗口背景透明，面板贴合边界且键位文字不换行", () => {
    expect(styles).toContain("background: transparent !important");
    expect(styles).toContain("padding: 0");
    expect(styles).toContain("max-width: none");
    expect(styles).toContain("white-space: nowrap");
  });
});
