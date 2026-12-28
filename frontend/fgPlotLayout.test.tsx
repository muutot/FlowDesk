import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { HourStackChart } from "./components";
import type { ForegroundHour } from "./types";
import css from "./styles.css?raw";

const CAT = (category: string, seconds: number) => ({ category, seconds });
const HOUR = (
  hour: number,
  categories: ReturnType<typeof CAT>[],
): ForegroundHour => ({
  hour,
  categories,
});

/**
 * 柱图布局约束：旧 .fg-stacked-chart 时代的死规则（.fg-bar-col 二次定义，
 * flex-direction:column + 居中 + max-width）曾把新柱子从「底部对齐」改写成
 * 「垂直居中」——柱子悬空、图下留一截空。删掉后这里锁死，防旧账回归。
 */
describe("前台柱图布局约束", () => {
  it(".fg-bar-col 只有一条规则且底部对齐、不限宽", () => {
    const rules = css.match(/\.fg-bar-col\s*\{[^}]*\}/g) ?? [];
    expect(rules.length).toBe(1);
    expect(rules[0]).toMatch(/align-items:\s*flex-end/);
    expect(rules[0]).not.toMatch(/flex-direction:\s*column(?!-reverse)/);
    expect(rules[0]).not.toContain("max-width");
  });

  it("旧堆叠图死类（fg-stacked-chart/fg-bar-track/fg-chart-title）不再存在", () => {
    expect(css).not.toMatch(/\.fg-stacked-chart(?![a-z])/);
    expect(css).not.toMatch(/\.fg-bar-track(?![a-z])/);
    expect(css).not.toMatch(/\.fg-chart-title(?![a-z])/);
  });

  it("悬浮提示是主题化卡片：.fg-tip 存在，原生 title 已移除", () => {
    expect(css).toMatch(/\.fg-tip\s*\{/);
    expect(css).toMatch(/\.fg-tip-row\s*\{/);
    const hours = [
      ...Array.from({ length: 9 }, (_, i) => HOUR(i, [])),
      HOUR(9, [CAT("browse", 1860)]),
      ...Array.from({ length: 14 }, (_, i) => HOUR(i + 10, [])),
    ];
    const html = renderToStaticMarkup(<HourStackChart hours={hours} />);
    // 不再依赖浏览器原生 title 气泡
    expect(html).not.toContain("title=");
    // 分类明细/合计结构由 hover 状态渲染，SSR 下不出现
    expect(html).not.toContain("fg-tip-row");
  });

  it("空柱类名是 blank 不是 empty（避开全局 .empty 的 min-height:140px）", () => {
    expect(css).not.toMatch(/\.fg-bar\.empty/);
    expect(css).toMatch(/\.fg-bar\.blank/);
  });

  it("日视图 Y 轴走 nice 档：31m 峰值 → 45m 满刻度（不再大片空）", () => {
    const hours = [
      ...Array.from({ length: 9 }, (_, i) => HOUR(i, [])),
      HOUR(9, [CAT("browse", 1860)]), // 31 分钟峰值
      ...Array.from({ length: 14 }, (_, i) => HOUR(i + 10, [])),
    ];
    const html = renderToStaticMarkup(<HourStackChart hours={hours} />);
    // 满刻度 45m：刻度 15m/30m/45m，绝不出 1h 的大空轴
    expect(html).toContain(">45m</span>");
    expect(html).toContain(">30m</span>");
    expect(html).toContain(">15m</span>");
    expect(html).not.toContain(">1h</span>");
  });

  it("峰值超 1h 时整小时对齐（2h10m → 3h 轴）", () => {
    const peak = 2 * 3600 + 10 * 60;
    const hours = [
      ...Array.from({ length: 9 }, (_, i) => HOUR(i, [])),
      HOUR(9, [CAT("code", peak)]),
      ...Array.from({ length: 14 }, (_, i) => HOUR(i + 10, [])),
    ];
    const html = renderToStaticMarkup(<HourStackChart hours={hours} />);
    expect(html).toContain(">3h</span>");
    expect(html).not.toContain(">4h</span>");
  });
});
