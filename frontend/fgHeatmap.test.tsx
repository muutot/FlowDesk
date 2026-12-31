import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { FgHeatLegend, YearHeatmap } from "./components";
import type { ForegroundDay } from "./types";

const day = (date: string, secs: number): ForegroundDay => ({
  date,
  categories: [{ category: "code", seconds: secs }],
});

describe("年热力图着色", () => {
  it("有数据的日子用多段彩色变量着色，不是单一蓝色", () => {
    const days = [
      day("2026-01-05", 3600),
      day("2026-01-06", 7200),
      day("2026-03-10", 10800),
      day("2026-06-01", 14400),
    ];
    const html = renderToStaticMarkup(<YearHeatmap days={days} />);
    // 4 档彩色都来自 --heat-l* 变量（多段色带），不是写死的蓝色
    const levels = ["--heat-l1", "--heat-l2", "--heat-l3", "--heat-l4"];
    for (const v of levels) expect(html).toContain(v);
    // 不再出现旧的单一蓝色阶
    for (const blue of ["#c7d2e8", "#9fb3d9", "#6f8fc9", "#3f5f9f"]) {
      expect(html).not.toContain(blue);
    }
  });

  it("无数据的日子不设内联背景，交给主题 CSS 底色", () => {
    const html = renderToStaticMarkup(
      <YearHeatmap days={[day("2026-01-05", 3600)]} />,
    );
    // 网格组件里只渲染格子：365 天里仅 1 天有数据
    expect((html.match(/background-color:var\(--heat-l/g) ?? []).length).toBe(
      1,
    );
    expect(html).not.toContain("fg-heat-legend"); // 图例已移到标题行组件
    // 单一 grid：没有列容器，格子总数是 7 的整数倍（首尾补齐）
    expect(html).not.toMatch(/fg-heat-week(?![a-z])/); // 精确匹配旧列容器类名
    const allCells = html.match(/class="fg-heat-cell/g) ?? [];
    expect(allCells.length % 7).toBe(0);
    expect(allCells.length).toBeGreaterThanOrEqual(364);
    // blank 只允许来自：11 条月份分隔占位列（7×11）+ 首尾对齐 padding
    expect((html.match(/fg-heat-cell blank/g) ?? []).length).toBeLessThan(100);
    // 分隔列是 1px 竖线元素，数量 = 月份边界数（≤11）
    expect((html.match(/fg-heat-sep/g) ?? []).length).toBeLessThanOrEqual(11);
  });

  it("图例是独立组件：空格底色 + 4 档彩色共 5 个色块", () => {
    const html = renderToStaticMarkup(<FgHeatLegend />);
    expect(html).toContain('class="blank"');
    expect(html.match(/--heat-l\d/g)?.length).toBe(4);
  });

  it("网格有分组标签，有数据的格子可聚焦并带日期与时长", () => {
    const html = renderToStaticMarkup(
      <YearHeatmap days={[day("2026-01-05", 3600), day("2026-01-06", 7200)]} />,
    );
    expect(html).toMatch(
      /role="group" aria-label="2026 年前台时长热力图，2 天有记录，合计 3\.0 小时"/,
    );
    expect(html).toContain(
      'class="fg-heat-cell" role="img" tabindex="0" aria-label="2026-01-05 · 1.0 小时"',
    );
    expect(html).toContain('data-tip="2026-01-06 · 2.0 小时"');
    // 全年 365 个日期格均可聚焦（含零时长日），密码/占位格不可聚焦且对读屏隐藏
    const real = html.match(/class="fg-heat-cell" role="img"/g) ?? [];
    expect(real.length).toBe(365);
    const blank =
      html.match(/class="fg-heat-cell blank" aria-hidden="true"/g) ?? [];
    expect(blank.length).toBeGreaterThan(0);
    expect((html.match(/tabindex="0"/g) ?? []).length).toBe(365);
  });
});
