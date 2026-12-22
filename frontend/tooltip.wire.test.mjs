import { describe, expect, it } from "vitest";
import fs from "node:fs";

const read = (path) => fs.readFileSync(new URL(path, import.meta.url), "utf8");

const css = read("./styles.css");
const tip = read("./tip.ts");
const components = read("./components.tsx");
const app = read("./App.tsx");
// The archive tab is being added alongside this change; guard it when present.
const archiveUrl = new URL("./TodoArchive.tsx", import.meta.url);
const archive = fs.existsSync(archiveUrl)
  ? fs.readFileSync(archiveUrl, "utf8")
  : null;

const TODO_VIEWS = [
  "TodoWorkbench.tsx",
  "TodoPage.tsx",
  "TodoDetail.tsx",
  "TodoMeetings.tsx",
  "TodoCalendar.tsx",
  "TodoQuadrants.tsx",
  ...(archive === null ? [] : ["TodoArchive.tsx"]),
];

const fgTipRule = () => {
  const rules = css.match(/^\.fg-tip\s*\{[^}]*\}/gm) ?? [];
  expect(rules).toHaveLength(1);
  return rules[0];
};

// 列出 JSX 里直接写在原生标签上的 title 属性（会变成浏览器原生气泡）。
// 组件属性（<Panel title="…">）不算；属性值里的 {...} 表达式和字符串跳过，
// 所以 `disabled={count > 1}` 或嵌套 JSX 既不会截断扫描也不会误报。
function intrinsicTitleTags(src) {
  const hits = [];
  const tag = /<([a-z][a-zA-Z0-9-]*)(?=[\s/>])/g;
  let m;
  while ((m = tag.exec(src))) {
    let i = tag.lastIndex;
    const stack = [];
    let quote = null;
    let text = "";
    for (; i < src.length; i++) {
      const ch = src[i];
      if (quote) {
        if (ch === "\\") {
          if (stack.length === 0) text += ch + (src[i + 1] ?? "");
          i++;
          continue;
        }
        if (quote === "`" && ch === "$" && src[i + 1] === "{") {
          stack.push("tpl");
          quote = null;
          i++;
          continue;
        }
        if (ch === quote) quote = null;
        if (stack.length === 0) text += ch;
        continue;
      }
      if (ch === '"' || ch === "'" || ch === "`") {
        quote = ch;
        if (stack.length === 0) text += ch;
        continue;
      }
      if (ch === "{") {
        stack.push("brace");
        continue;
      }
      if (ch === "}") {
        if (stack.pop() === "tpl") quote = "`";
        continue;
      }
      if (
        stack.length === 0 &&
        (ch === ">" || (ch === "/" && src[i + 1] === ">"))
      ) {
        break;
      }
      if (stack.length === 0) text += ch;
    }
    if (/(?<![-\w])title\s*=/.test(text)) {
      hits.push(`${m[0]} ${text.trim().slice(0, 80)}`);
    }
    tag.lastIndex = Math.max(tag.lastIndex, i);
  }
  return hits;
}

const APP_VIEWS = fs
  .readdirSync(new URL(".", import.meta.url))
  .filter((name) => name.endsWith(".tsx") && !name.endsWith(".test.tsx"))
  .sort();

describe("统一的自绘悬浮提示", () => {
  it("所有提示复用同一份 .fg-tip 卡片样式并支持多行换行", () => {
    const rule = fgTipRule();
    expect(rule).toMatch(/max-width:\s*300px/);
    expect(rule).toContain("line-height: 1.5");
    expect(rule).toContain("white-space: normal");
    expect(rule).toContain("overflow-wrap: anywhere");
  });

  it("应用启动时安装单例提示并监听悬停", () => {
    expect(app).toContain('from "./tip"');
    expect(app).toContain("installTip()");
    expect(tip).toContain(
      'document.addEventListener("mouseover", onOver, true)',
    );
  });

  it("指标说明改用共享 data-tip，不再自带一套悬浮样式", () => {
    expect(css).not.toContain(".metric-help-tip");
    expect(components).toContain('className="metric-help"');
    expect(components).toContain("data-tip={m.foot}");
    expect(components).not.toContain("metric-help-tip");
  });

  it("Panel 标题说明收进 info 按钮，由共享提示浮层展示", () => {
    expect(components).toContain(
      'className="panel-title-row" data-tip={hint || undefined}',
    );
    expect(components).toContain('className="panel-hint"');
    expect(components).toContain("aria-label={`${title}说明`}");
    // 两个帮助按钮都通过 showTipFor 在点击（含 pointerdown 隐藏后）重新弹出。
    expect(
      components.match(
        /onClick=\{\(event\) => showTipFor\(event\.currentTarget\)\}/g,
      ),
    ).toHaveLength(2);
    expect(css).toMatch(/\.panel-title-row\s*\{/);
    expect(css).toMatch(/\.panel-hint\s*\{/);
  });

  it("单例提示按内容测量宽高后再定位，并支持键盘聚焦、读屏描述与 Esc 关闭", () => {
    expect(tip).toContain('host.className = "fg-tip"');
    expect(tip).toContain('const TIP_ID = "fg-tip";');
    expect(tip).toContain("host.id = TIP_ID");
    expect(tip).toContain("el.offsetWidth");
    expect(tip).toContain("el.offsetHeight");
    expect(tip).toContain("const GAP = 8;");
    expect(tip).toContain("const VIEWPORT_MARGIN = 8;");
    expect(tip).toContain("above >= VIEWPORT_MARGIN");
    expect(tip).toContain("el.contains(next)");
    expect(tip).toContain('"input, textarea, select, [contenteditable]"');
    expect(tip).toContain('addEventListener("mouseout"');
    expect(tip).toContain('addEventListener("focusin"');
    expect(tip).toContain(":focus-visible");
    expect(tip).toContain('addEventListener("focusout"');
    expect(tip).toContain('addEventListener("pointerdown", hide, true)');
    expect(tip).toContain('addEventListener("keydown", onKeyDown, true)');
    expect(tip).toContain('event.key === "Escape"');
    expect(tip).toContain('addEventListener("scroll", onScroll, true)');
    // 弹出时把气泡登记为触发元素的读屏描述，隐藏时清理，且不覆盖已有描述。
    expect(tip).toContain('setAttribute("aria-describedby", TIP_ID)');
    expect(tip).toContain('removeAttribute("aria-describedby")');
    expect(tip).toContain('hasAttribute("aria-describedby")');
    expect(tip).toContain("export function showTipFor(");
    expect(components).toContain('className="fg-tip"');
    // 先清空坐标、写入文本并量出宽高，再夹取 x / 翻转上下位置，最后显示。
    const order = [
      'el.style.left = "0px"',
      "el.textContent = text",
      "el.offsetWidth",
      "Math.min(Math.max(rect.left + rect.width / 2, minX), maxX)",
      "below + height <= window.innerHeight - VIEWPORT_MARGIN",
      'el.dataset.visible = "1"',
    ].map((token) => tip.indexOf(token));
    expect(order.every((index) => index >= 0)).toBe(true);
    expect(order).toEqual([...order].sort((a, b) => a - b));
    // 隐藏时同时复位可见标记并解除读屏描述。
    expect(tip).toContain('host.dataset.visible = "0"');
    expect(tip).toContain("describe(null)");
    expect(tip).toContain('window.addEventListener("blur", hide)');
    expect(tip).toContain('window.addEventListener("resize", hide)');
  });

  it("悬停、聚焦与禁用控件下的提示状态互不误伤", () => {
    // 禁用的表单控件不派发鼠标事件（事件落到祖先上），改为按坐标命中它们的盒子。
    expect(tip).toContain("DISABLED_TIP_SELECTOR");
    expect(tip).toContain(":disabled");
    expect(tip).toContain("disabledTipAt(event.clientX, event.clientY)");
    expect(tip).toContain(
      'document.addEventListener("mousemove", onMove, true)',
    );
    // 只有同来源的提示会被对应的离开事件关闭：移开鼠标不关聚焦/点击提示，
    // Tab 移走焦点也不关仍悬停着的提示。
    expect(tip).toContain('if (source === "hover") hide()');
    expect(tip).toContain('if (source === "focus") hide()');
    // 聚焦到屏外控件触发的滚动只重新贴靠触发器，不隐藏聚焦提示。
    expect(tip).toContain("activeAnchor?.isConnected");
    expect(tip).toContain("activeAnchor.contains(active)");
    // 回车/空格会激活聚焦控件（可能移除它或打开遮罩），此时收起聚焦提示。
    expect(tip).toContain('event.key === "Enter"');
    expect(tip).toContain('event.key === " "');
  });

  it("Recharts 趋势图提示卡片与 .fg-tip 共用同一套表面语言", () => {
    expect(css).toMatch(
      /\.fg-tip-card\s*\{[^}]*border-radius:\s*var\(--radius-md\)/,
    );
    expect(css).toMatch(/\.fg-tip-card\s*\{[^}]*color:\s*var\(--muted\)/);
    expect(css).toMatch(/\.fg-tip-card\s*\{[^}]*line-height:\s*1\.5/);
    expect(css).toMatch(/\.fg-tip-card\s*\{[^}]*overflow-wrap:\s*anywhere/);
    expect(css).toMatch(/:root\[data-theme="light"\] \.fg-tip-card\s*\{/);
    expect(
      components.match(/wrapperClassName="fg-tip-card"/g) ?? [],
    ).toHaveLength(2);
    expect(components).toContain('background: "var(--tooltip)"');
    expect(components).toContain(
      'border: "1px solid rgb(var(--glass-edge-rgb) / var(--glass-edge-alpha))"',
    );
    expect(components).toContain("maxWidth: 300");
    expect(components).toContain('whiteSpace: "normal"');
    expect(components).not.toContain("borderRadius: 14");
  });

  it("共享卡片里的合计行使用达到对比度要求的 --muted", () => {
    const total = css.match(/\.fg-tip-total\s*\{[^}]*\}/)?.[0] ?? "";
    expect(total).toContain("color: var(--muted)");
  });

  it("柱图提示的横向夹取与 .fg-tip 最大宽度保持同步", () => {
    const maxWidth = Number(
      fgTipRule().match(/max-width:\s*(\d+)px/)?.[1] ?? NaN,
    );
    expect(maxWidth).toBeGreaterThan(0);
    // 卡片以 translateX(-50%) 居中：夹取半径 = 半宽 + 12px 视口边距。
    expect(components).toContain(`const tipEdge = ${maxWidth / 2 + 12};`);
    expect(components).toContain("window.innerWidth - tipEdge");
  });

  it("柱图提示的上下翻转按 .fg-tip 实际高度与顶部视口边距估算", () => {
    // 8px/10px 内边距 + 1px 边框 + 12px×1.5 文本 + 5px 标题/合计间距。
    expect(components).toContain("const tipH = 70 + rowCount * 21;");
    expect(components).toContain("const up = box.top - tipH - 14 >= 0;");
  });

  it("待办视图不再用原生 title 属性做悬浮提示", () => {
    for (const name of TODO_VIEWS) {
      expect(intrinsicTitleTags(read("./" + name)), name).toEqual([]);
    }
  });

  it("整个前端界面没有残留的原生 title 悬浮气泡", () => {
    // 扫描器自检：能识别常见写法的原生 title，且不把组件属性当成 DOM title。
    expect(
      intrinsicTitleTags(
        '<button disabled={n > 1} title="提示">x</button><Panel title="面板" />',
      ),
    ).toEqual(['<button disabled= title="提示"']);
    for (const name of APP_VIEWS) {
      expect(intrinsicTitleTags(read("./" + name)), name).toEqual([]);
    }
  });

  it("待办日历与归档的悬浮提示也走 data-tip", () => {
    const calendar = read("./TodoCalendar.tsx");
    expect(calendar).toContain('data-tip="移出今天，不改截止日期"');
    expect(calendar).toContain("data-tip={`查看 ${day} 的待办`}");
    if (archive !== null) {
      expect(archive).toContain('data-tip="恢复到待办清单"');
      expect(archive).toContain("data-tip={`原属于：${openParent.title}`}");
    }
  });
});
