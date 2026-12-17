import { describe, expect, it } from "vitest";
import css from "./styles.css?raw";

/**
 * 浅色模式的 --selected-* 曾被后段「活泼色板」块重新抄成深色主题的 #7dd3fc：
 * 浅蓝字压在浅蓝选中底上（对比度约 1.3:1），待办页签和主按钮几乎看不清。
 * 单测看不到层叠结果，这里按 CSS 级联（选择器优先级 + 源码顺序）解析出最终生效的
 * 变量值，锁住选中态文字与底色的对比度，防止再次被后段同名声明覆盖。
 */
type Theme = "light" | "dark";
type Rgba = { r: number; g: number; b: number; a: number };

const cleanCss = css.replace(/\/\*[\s\S]*?\*\//g, "");

function parseColor(value: string): Rgba {
  const text = value.trim();
  const hex = text.match(/^#([0-9a-fA-F]{6})$/);
  if (hex) {
    const n = parseInt(hex[1], 16);
    return { r: (n >> 16) & 255, g: (n >> 8) & 255, b: n & 255, a: 1 };
  }
  const fn = text.match(
    /^rgba?\(\s*([\d.]+)\s*,\s*([\d.]+)\s*,\s*([\d.]+)(?:\s*,\s*([\d.]+))?\s*\)$/,
  );
  if (!fn) throw new Error(`unsupported color: ${value}`);
  return {
    r: Number(fn[1]),
    g: Number(fn[2]),
    b: Number(fn[3]),
    a: fn[4] === undefined ? 1 : Number(fn[4]),
  };
}

/** Specificity of a `:root` / `:root[data-theme="…"]` selector list for the given theme, or -1 if it doesn't apply. */
function rootSpecificity(selectorList: string, theme: Theme): number {
  let best = -1;
  for (const raw of selectorList.split(",")) {
    const match = raw.trim().match(/^:root(?:\[data-theme="(light|dark)"\])?$/);
    if (!match) continue;
    const want = match[1] as Theme | undefined;
    if (want && want !== theme) continue;
    // :root[data-theme] (0,2,0) beats plain :root (0,1,0) regardless of order.
    best = Math.max(best, want ? 2 : 1);
  }
  return best;
}

function effectiveVar(theme: Theme, name: string): string {
  const pattern = new RegExp(`${name}\\s*:\\s*([^;]+);`);
  let winner = { specificity: -1, order: -1, value: "" };
  let order = 0;
  for (const block of cleanCss.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    const specificity = rootSpecificity(block[1], theme);
    if (specificity < 0) continue;
    const decl = block[2].match(pattern);
    if (!decl) continue;
    order += 1;
    if (
      specificity > winner.specificity ||
      (specificity === winner.specificity && order > winner.order)
    ) {
      winner = { specificity, order, value: decl[1].trim() };
    }
  }
  if (winner.specificity < 0) {
    throw new Error(`${name} is not defined for ${theme} theme`);
  }
  return winner.value;
}

function over(fg: Rgba, bg: Rgba): Rgba {
  return {
    r: fg.r * fg.a + bg.r * (1 - fg.a),
    g: fg.g * fg.a + bg.g * (1 - fg.a),
    b: fg.b * fg.a + bg.b * (1 - fg.a),
    a: 1,
  };
}

function luminance({ r, g, b }: Rgba): number {
  const linear = (v: number) => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
  };
  return 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
}

function contrast(a: Rgba, b: Rgba): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

// 页签条叠在面板玻璃上；浅色约 #f0f0ee，深色约 #2a2c2e。
const surfaces: Record<Theme, Rgba> = {
  light: { r: 240, g: 240, b: 238, a: 1 },
  dark: { r: 42, g: 44, b: 46, a: 1 },
};

describe("选中态文字对比度（--selected-*）", () => {
  it.each(["light", "dark"] as const)(
    "%s 主题下选中文字与选中底色对比度不低于 WCAG AA 4.5:1",
    (theme) => {
      const text = parseColor(effectiveVar(theme, "--selected-text"));
      const fill = parseColor(effectiveVar(theme, "--selected-bg"));
      expect(text.a).toBe(1);
      expect(
        contrast(text, over(fill, surfaces[theme])),
      ).toBeGreaterThanOrEqual(4.5);
    },
  );

  it("浅色主题的选中文字不再沿用深色主题的浅天蓝", () => {
    expect(effectiveVar("light", "--selected-text").toLowerCase()).not.toBe(
      effectiveVar("dark", "--selected-text").toLowerCase(),
    );
  });

  it("待办页签（复用 .settings-tabs）的选中文字与底色取自 --selected-*", () => {
    const rule =
      cleanCss.match(/\.settings-tabs button\.selected\s*\{([^}]*)\}/)?.[1] ??
      "";
    expect(rule).toContain("color: var(--selected-text)");
    expect(rule).toContain("background: var(--selected-bg)");
  });
});

/**
 * .danger-button 的基色 #e8b7a8 只适合深色面板；浅色模式曾直接沿用，
 * 浅橙红字压在浅灰底上（对比度约 1.1:1），待办详情的「删除」几乎看不见。
 * 这里分别锁住深色基色与浅色覆盖两套文字/底色组合。
 */
function ruleBodies(selector: RegExp): string[] {
  return [...cleanCss.matchAll(selector)].map((match) => match[1]);
}

function declaration(body: string, prop: string): string {
  const match = body.match(new RegExp(`(?:^|[;\\s])${prop}\\s*:\\s*([^;]+);`));
  if (!match) throw new Error(`${prop} is missing in: ${body}`);
  return match[1].trim();
}

describe("危险操作按钮（.danger-button）对比度", () => {
  const [base] = ruleBodies(/\.danger-button\s*\{([^}]*)\}/g);

  it("浅色主题有独立覆盖，深红文字压在浅红底上仍达到 4.5:1", () => {
    const [light] = ruleBodies(
      /:root\[data-theme="light"\]\s*\.danger-button\s*\{([^}]*)\}/g,
    );
    expect(light).toBeTruthy();
    const text = parseColor(declaration(light, "color"));
    const fill = parseColor(declaration(light, "background"));
    // 详情面板的浅色玻璃实测约 #cfd7db～#eef0f0，取较暗一端做保守校验。
    const panel: Rgba = { r: 207, g: 215, b: 219, a: 1 };
    expect(contrast(text, over(fill, panel))).toBeGreaterThanOrEqual(4.5);
  });

  it("深色主题基色在深色面板上依然达标", () => {
    const text = parseColor(declaration(base, "color"));
    const fill = parseColor(declaration(base, "background"));
    expect(contrast(text, over(fill, surfaces.dark))).toBeGreaterThanOrEqual(
      4.5,
    );
  });
});
