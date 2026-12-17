import { describe, expect, it } from "vitest";
import css from "./styles.css?raw";

/**
 * 前台时长页的三张总览小卡（前台总时长 / 占用应用 / 覆盖天数）直接落在页面背景上，
 * 不像排行卡片那样由 .panel 包着。旧规则沿用分段控件的配方：
 *   border: 1px solid rgb(var(--glass-rgb) / .16)
 *   background: rgb(var(--glass-rgb) / var(--glass-fill-soft))
 * --glass-rgb 在浅色主题是白色（255 255 255），默认玻璃 70% 时 --glass-fill-soft
 * 被 App.tsx 写成 .089：白边/白底压在白页面上，描边对比度只有 ~1.03:1。
 * 深色主题里 --glass-rgb 翻成深炭色（61 68 76），同样只有 ~1.07:1。
 * 这里锁住两套主题的描边/底色取值，防止再次引用随主题翻转的 --glass-rgb 低透明度配方。
 */
const cleanCss = css.replace(/\/\*[\s\S]*?\*\//g, "");

function ruleBody(selector: RegExp): string {
  const match = cleanCss.match(selector);
  if (!match) throw new Error(`missing CSS rule: ${selector}`);
  return match[1];
}

const base = ruleBody(/(?:^|\})\s*\.fg-overview-card\s*\{([^}]*)\}/);
const light = ruleBody(
  /:root\[data-theme="light"\]\s+\.fg-overview-card\s*\{([^}]*)\}/,
);
const dark = ruleBody(
  /:root\[data-theme="dark"\]\s+\.fg-overview-card\s*\{([^}]*)\}/,
);

function declaration(body: string, prop: string): string {
  const match = body.match(new RegExp(`(?:^|[;\\s])${prop}\\s*:\\s*([^;]+);`));
  if (!match) throw new Error(`${prop} is missing in: ${body}`);
  return match[1].trim();
}

const compact = (value: string) => value.replace(/\s+/g, "");

type Rgba = { r: number; g: number; b: number; a: number };

function parseColor(value: string): Rgba {
  const text = value.trim();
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

// 页面背景取浅色 app-shell 渐变中段（~#ecebe8）与深色 app-shell（~#232527）。
const pageBackground: Record<"light" | "dark", Rgba> = {
  light: { r: 236, g: 235, b: 232, a: 1 },
  dark: { r: 35, g: 37, b: 39, a: 1 },
};

describe("前台总览小卡（.fg-overview-card）轮廓可见度", () => {
  it("基础规则使用随主题调整的玻璃边/填充，不再用低透明度 --glass-rgb 描边", () => {
    expect(compact(declaration(base, "border"))).toBe(
      compact(
        "1px solid rgb(var(--glass-edge-rgb) / var(--glass-edge-alpha))",
      ),
    );
    expect(compact(declaration(base, "background"))).toBe(
      compact("rgb(var(--glass-rgb) / var(--glass-fill))"),
    );
    expect(base).not.toContain("--glass-fill-soft");
  });

  it("浅色主题使用与 .panel 相同的白描边和固定 .38 底色", () => {
    expect(compact(declaration(light, "border-color"))).toBe(
      compact("rgba(255,255,255,.8)"),
    );
    expect(compact(declaration(light, "background"))).toBe(
      compact("rgb(var(--glass-rgb) / .38)"),
    );
  });

  it("深色主题使用与 .panel 相同的亮色描边", () => {
    expect(compact(declaration(dark, "border-color"))).toBe(
      compact("rgba(210,227,235,.14)"),
    );
  });

  it.each(["light", "dark"] as const)(
    "%s 主题描边叠加在页面背景上的对比度与 .panel 一致（不再隐形）",
    (theme) => {
      const border = parseColor(
        declaration(theme === "light" ? light : dark, "border-color"),
      );
      const ratio = contrast(
        over(border, pageBackground[theme]),
        pageBackground[theme],
      );
      // 浅色与 .panel 的白描边相同（~1.15:1 亮线）；深色亮边 ~1.46:1。
      expect(ratio).toBeGreaterThanOrEqual(theme === "light" ? 1.14 : 1.4);
    },
  );

  it("浅色主题底色在页面背景上可分辨（旧的软填充只有 ~1.04:1）", () => {
    const alpha = Number(
      declaration(light, "background").match(
        /rgb\(var\(--glass-rgb\)\s*\/\s*([\d.]+)\s*\)/,
      )?.[1],
    );
    expect(alpha).toBeCloseTo(0.38, 3);
    const fill: Rgba = { r: 255, g: 255, b: 255, a: alpha };
    const ratio = contrast(
      over(fill, pageBackground.light),
      pageBackground.light,
    );
    expect(ratio).toBeGreaterThanOrEqual(1.06);
  });
});
