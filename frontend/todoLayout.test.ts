import { describe, expect, it } from "vitest";
import css from "./styles.css?raw";

/**
 * 待办页复用 .session-overview 的三列概览条，而会话页在样式表后段把
 * .session-overview 覆盖成了四列/两列。待办规则必须排在那些覆盖之后，
 * 否则要素会被静默改成四列——这类回归在单元测试里看不出来，只能锁住顺序。
 */
const todoRulesAt = css.indexOf(".todo-overview {");
const sessionOverrides = [...css.matchAll(/\.session-overview \{[^}]*grid-template-columns:\s*repeat\(4/g)];

describe("待办页布局约束", () => {
  it("待办概览条自带列定义，不依赖 .session-overview 的规则", () => {
    // .session-overview 的列数是给会话页的；它和 .todo-overview 是两个不同的
    // 类，永远不会作用到待办页。这条只守「待办自己声明了列数」这一件事，
    // 早先那条「必须排在会话页规则之后」的断言是错的：顺序从来没起作用，
    // 第四格折行的真正原因就是这里写死了 3 列。
    expect(todoRulesAt).toBeGreaterThan(-1);
    expect(css.slice(todoRulesAt, todoRulesAt + 200)).toContain(
      "grid-template-columns",
    );
    expect(sessionOverrides.length).toBeGreaterThan(0);
  });

  it("四格计数排成一行（3 列会把第四格挤到第二行）", () => {
    expect(css).toMatch(
      /\.todo-overview \{[^}]*grid-template-columns:\s*repeat\(4, minmax\(0, 1fr\)\)/,
    );
    // The narrow fallback must exist and must come after the base rule.
    const base = css.indexOf(".todo-overview {");
    const narrow = css.search(
      /@media \(max-width: 560px\) \{[^}]*\.todo-overview/,
    );
    expect(narrow).toBeGreaterThan(base);
  });

  it("行不带不透明卡片背景，保持与排行榜一致的浅着色", () => {
    const row = css.match(/\.todo-row \{([^}]*)\}/)?.[1] ?? "";
    expect(row).toContain("background: linear-gradient");
    expect(row).not.toMatch(/background:\s*#/);
  });

  it("新建弹窗表单有上边距，详情面板保持自己的间距", () => {
    // .todo-list is `margin: 0` and its `gap` only separates its own items, so
    // the old inline add-row needed its own top margin. The add form now lives
    // in the create dialog, whose form keeps a top margin below the heading.
    const dialogForm =
      css.match(/\.todo-create-dialog \.todo-create-form \{([^}]*)\}/)?.[1] ??
      "";
    expect(dialogForm).toMatch(/margin:\s*\d+px 0 0/);
    expect(dialogForm).not.toMatch(/margin:\s*0 0/);
    // The detail panel narrows the gap but must keep a top margin of its own.
    // (Skip the narrow-viewport rule that only sets flex-wrap.)
    const detail =
      [...css.matchAll(/\.todo-detail \.todo-compose \{([^}]*)\}/g)]
        .map((match) => match[1])
        .find((body) => body.includes("margin")) ?? "";
    expect(detail).toMatch(/margin:\s*\d+px 0/);
  });

  it("行与输入框都定义了浅色主题覆盖", () => {
    expect(css).toMatch(/:root\[data-theme="light"\] \.todo-row \{/);
    expect(css).toMatch(/:root\[data-theme="light"\] \.todo-check \{/);
  });

  it("主标签页的图标与文字垂直对齐（行高收紧到 1）", () => {
    const button = css.match(/\.todo-tabs button\s*\{([^}]*)\}/)?.[1] ?? "";
    expect(button).toContain("display: inline-flex");
    expect(button).toContain("align-items: center");
    expect(button).toMatch(/line-height:\s*1\b/);
  });

  it("已完成行的子项数与“N 条进展”共用同一盒模型，圆点和标签能对齐", () => {
    // 绝对定位的 right 偏移按固定按钮宽度写死，遇到优先级圆点或“N 条进展”
    // 按钮时会把“N 个子项”和它们挤在一起；两者改用同一套行内盒模型后，
    // 相同字数的计数标签宽度一致，优先级圆点与文字列在不同行之间对齐。
    const chip =
      css.match(/\.todo-open,\s*\.todo-done-children \{([^}]*)\}/)?.[1] ?? "";
    expect(chip).toContain("flex: 0 0 auto");
    expect(chip).toContain("min-width:");
    expect(chip).toContain("padding: 0 8px");
    expect(chip).toContain("border: 1px solid");
    expect(chip).toContain("tabular-nums");
    expect(chip).not.toMatch(/position:\s*absolute/);
    expect(chip).not.toMatch(/right:\s*\d+px/);
    expect(css).not.toMatch(/\.todo-done-children \{[^}]*position:\s*absolute/);
  });
});

describe("月历事件 chip 宽度预算", () => {
  const monthCell = css.match(/\.meeting-month-cell\s*\{([^}]*)\}/)?.[1] ?? "";
  const monthTitle =
    css.match(/\.meeting-month-cell \.meeting-chip-title\s*\{([^}]*)\}/)?.[1] ??
    "";
  const compactStart = css.indexOf("@container month-cell (max-width: 120px)");
  const tinyStart = css.indexOf("@container month-cell (max-width: 78px)");

  it("按单元格容器宽度分档，不再依赖低于最小窗口的视口断点", () => {
    expect(monthCell).toContain("container-type: inline-size");
    expect(monthCell).toContain("container-name: month-cell");
    expect(compactStart).toBeGreaterThan(-1);
    expect(tinyStart).toBeGreaterThan(compactStart);
    const hideRule =
      ".meeting-month-cell .meeting-chip-time { display: none; }";
    expect(css.split(hideRule).length - 1).toBe(1);
    expect(css.indexOf(hideRule)).toBeGreaterThan(compactStart);
    const lastViewportBreakpoint = css.lastIndexOf("@media (max-width: 760px)");
    expect(
      css.slice(lastViewportBreakpoint, lastViewportBreakpoint + 500),
    ).not.toContain("meeting-chip-time");
  });

  it("标题保持为主 flex 项且最小宽度 3em，紧凑时两行、极窄时隐藏图标", () => {
    expect(monthTitle).toMatch(/flex:\s*1 1 3em/);
    expect(monthTitle).toMatch(/min-width:\s*3em/);
    expect(css.slice(compactStart, compactStart + 500)).toContain(
      "-webkit-line-clamp: 2",
    );
    expect(css.slice(tinyStart, tinyStart + 250)).toContain(
      ".meeting-month-cell .meeting-chip-icon { display: none; }",
    );
  });

  it("月历 chip 的圆点垂直居中：图标盒取一行高，不再贴住上边框", () => {
    const chip =
      css.match(/\.meeting-month-cell \.meeting-event-chip\s*\{([^}]*)\}/)?.[1] ??
      "";
    const icon =
      css.match(/\.meeting-month-cell \.meeting-chip-icon\s*\{([^}]*)\}/)?.[1] ??
      "";
    // flex-start 让两行标题的圆点留在首行；图标盒取一个行高并在盒内居中，
    // 单行标题下圆点就与文字行中心对齐（宽格子里即 chip 的垂直中线）。
    expect(chip).toContain("align-items: flex-start");
    expect(icon).toMatch(/height:\s*1lh/);
    expect(css).toMatch(
      /\.meeting-chip-icon \{[^}]*display: inline-flex; align-items: center;/,
    );
  });
});

describe("日视图卡片布局", () => {
  it("正文在时间列撑开的高度内垂直居中", () => {
    const card = css.match(/\.meeting-day-card\s*\{([^}]*)\}/)?.[1] ?? "";
    const body = css.match(/\.meeting-day-body\s*\{([^}]*)\}/)?.[1] ?? "";
    // 卡片按 align-items: stretch 把正文拉到左侧两行时间列的高度；
    // 正文只有一行标题时默认 flex-start 会贴顶，居中后才与时间列对齐。
    expect(card).toContain("align-items: stretch");
    expect(body).toContain("display: flex");
    expect(body).toContain("flex-direction: column");
    expect(body).toContain("justify-content: center");
  });
});
