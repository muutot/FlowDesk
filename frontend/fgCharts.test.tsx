import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import {
  DayStackChart,
  CategoryDonut,
  ForegroundRanking,
  ForegroundCategories,
} from "./components";
import type { ForegroundDay, ForegroundApp } from "./types";
import { fgColor, fgLabel } from "./fgTheme";
import chartsSource from "./components/foreground/ForegroundCharts.tsx?raw";

const CAT = (category: string, seconds: number) => ({ category, seconds });

const DAYS: ForegroundDay[] = [
  {
    date: "2026-11-23",
    categories: [CAT("code", 3600), CAT("browse", 1200)],
  },
  {
    date: "2026-11-25",
    categories: [CAT("browse", 600)],
  },
  // 24 与 27 无数据：周视图应渲染空柱
];

describe("前台周/月视图", () => {
  it("DayStackChart 渲染区间内每一天（无数据日为空柱）", () => {
    const html = renderToStaticMarkup(
      <DayStackChart
        days={DAYS}
        start="2026-11-23"
        end="2026-11-29"
        labelMode="weekday"
      />,
    );
    // 周一到周日共 7 列
    expect((html.match(/fg-bar-col/g) ?? []).length).toBe(7);
    // 有数据的两列出现堆叠段（提示卡片 hover 才渲染，SSR 只看段内 <i>）
    expect((html.match(/<i style="height:/g) ?? []).length).toBe(3);
    // 稀疏 X 轴：周一打标（一），其余天不打标
    expect(html).toContain(">一</span>");
    expect(html).not.toContain(">二</span>");
  });

  it("DayStackChart 月视图用日期作标签", () => {
    const html = renderToStaticMarkup(
      <DayStackChart
        days={[]}
        start="2026-02-01"
        end="2026-02-05"
        labelMode="date"
      />,
    );
    expect(html).toContain(">1</span>");
    expect(html).toContain(">5</span>");
    // 2/1-2/5 只有 5 列
    expect((html.match(/fg-bar-col/g) ?? []).length).toBe(5);
  });

  it("CategoryDonut 弧段占比与中心总量", () => {
    const html = renderToStaticMarkup(
      <CategoryDonut
        categories={[CAT("code", 7500), CAT("browse", 2500)]}
        total={10000}
      />,
    );
    // 中心显示总时长
    expect(html).toContain("2.8 小时");
    // 两个非零分类 → 两个填充弧段（走主题 CSS 变量，深浅主题各自取色）
    expect((html.match(/fill="var\(--fg-code\)"/g) ?? []).length).toBe(1);
    expect((html.match(/fill="var\(--fg-browse\)"/g) ?? []).length).toBe(1);
    // 零秒分类不渲染弧段
    expect(html).not.toContain("var(--fg-game)");
  });

  it("CategoryDonut 全空时只渲染底轨", () => {
    const html = renderToStaticMarkup(
      <CategoryDonut categories={[]} total={0} />,
    );
    expect(html).toContain("0 秒");
    expect((html.match(/<path /g) ?? []).length).toBe(0);
  });

  it("ForegroundRanking 单行标题：应用名+分类并排，同名省略分类", () => {
    const apps: ForegroundApp[] = [
      { app: "DeepSeek Harness.exe", seconds: 600, category: "design" },
      { app: "设计.exe", seconds: 300, category: "design" },
    ];
    const html = renderToStaticMarkup(
      <ForegroundRanking apps={apps} total={900} />,
    );
    // 标题行并排：b 在前 small 在后，不再各占一行
    expect(html).toMatch(
      /<span class="fg-rank-title"><b>DeepSeek Harness<\/b><small>设计<\/small>/,
    );
    // appName 显示名与分类同名时省略分类标签
    expect(html).toMatch(/<span class="fg-rank-title"><b>设计<\/b><\/span>/);
    // 不同名时不显示中点分隔
    expect(html).not.toContain(" · ");
    // 进度条仍在标题行之后
    expect(html.indexOf("fg-rank-title")).toBeLessThan(
      html.indexOf("fg-rank-track"),
    );
  });

  it("ForegroundRanking 隐藏内置「其它」分类的应用，分类筛选也不显示", () => {
    const apps: ForegroundApp[] = [
      { app: "Tauri Window.exe", seconds: 600, category: "other" },
      { app: "code.exe", seconds: 300, category: "code" },
      { app: "chrome.exe", seconds: 200, category: "browse" },
    ];
    const html = renderToStaticMarkup(
      <ForegroundRanking apps={apps} total={1100} />,
    );
    expect(html).not.toContain("Tauri Window");
    expect(html).not.toContain("其它");
    expect(html).toContain("Visual Studio Code");
    expect(html).toContain("Google Chrome");
    // 序号按过滤后的列表连续排列
    expect(html).toContain('<span class="fg-rank-no">1</span>');
    expect(html).toContain('<span class="fg-rank-no">2</span>');
    expect(html).not.toContain('<span class="fg-rank-no">3</span>');

    // 按分类筛选时同样不显示「其它」应用，筛选分母也只计排行内的应用
    const byCategory = renderToStaticMarkup(
      <ForegroundRanking apps={apps} total={1100} filterCategory="browse" />,
    );
    expect(byCategory).toContain("<small>1 / 2 个应用</small>");
    expect(byCategory).not.toContain("Tauri Window");
    expect(byCategory).toContain("Google Chrome");
    expect(byCategory).not.toContain("Visual Studio Code");

    const otherFilter = renderToStaticMarkup(
      <ForegroundRanking apps={apps} total={1100} filterCategory="other" />,
    );
    expect(otherFilter).not.toContain("Tauri Window");
    expect(otherFilter).toContain("暂无应用记录");
  });

  it("ForegroundRanking 全部应用都属「其它」时说明已隐藏而不是没有记录", () => {
    const html = renderToStaticMarkup(
      <ForegroundRanking
        apps={[{ app: "Tauri Window.exe", seconds: 600, category: "other" }]}
        total={600}
      />,
    );
    expect(html).toContain("仅记录到归入「其它」分类的应用");
    expect(html).toContain("可在「偏好设置 → 应用分类」中调整归类");
    expect(html).not.toContain("暂无应用记录");
    expect(html).not.toContain("fg-rank-item");
  });

  it("ForegroundCategories 内置「其它」保留占比但不可筛选", () => {
    const categories = [CAT("code", 600), CAT("other", 300)];
    const html = renderToStaticMarkup(
      <ForegroundCategories
        categories={categories}
        total={900}
        onSelect={() => {}}
      />,
    );
    // 「其它」仍显示占比行，但筛选按钮标记为不可用并说明原因
    expect(html).toContain("<b>其它</b>");
    expect(html).toMatch(
      /<button[^>]*aria-disabled="true"[^>]*data-tip="内置「其它」分类的应用不显示在排行中"/,
    );
    // 保持可聚焦（不用原生 disabled），键盘聚焦时由 data-tip 说明原因
    expect(html).not.toContain('disabled=""');
    // 其他分类仍可点击筛选
    expect(html).toMatch(
      /<button(?![^>]*aria-disabled="true")[^>]*data-tip="只看 开发 的应用"/,
    );
    // 图例（无 onSelect）里的「其它」行不宣称可筛选
    const legend = renderToStaticMarkup(
      <ForegroundCategories categories={categories} total={900} />,
    );
    expect(legend).toContain('data-tip="内置「其它」分类的应用不显示在排行中"');
    expect(legend).not.toContain("只看 其它 的应用");
    expect(legend).not.toContain('disabled=""');
  });

  it("ForegroundRanking 有图标用 img，无图标回退字母头像", () => {
    const apps: ForegroundApp[] = [
      { app: "code.exe", seconds: 600, category: "code" },
      { app: "winword.exe", seconds: 300, category: "office" },
    ];
    const withIcons = renderToStaticMarkup(
      <ForegroundRanking
        apps={apps}
        total={900}
        icons={{ "code.exe": "data:image/png;base64,AAA" }}
      />,
    );
    expect(withIcons).toContain("<img");
    expect(withIcons).toContain('src="data:image/png;base64,AAA"');
    // 无图标的仍是字母头像
    expect(withIcons).toContain(">W</span>");
    const noIcons = renderToStaticMarkup(
      <ForegroundRanking apps={apps} total={900} />,
    );
    expect(noIcons).not.toContain("<img");
    expect(noIcons).toContain("code");
    expect(noIcons).toContain("fg-rank-icon");
    expect(noIcons).not.toContain("<img");
  });

  it("柱图每列可聚焦，aria-label 含标题、合计与分类明细", () => {
    const html = renderToStaticMarkup(
      <DayStackChart
        days={DAYS}
        start="2026-11-23"
        end="2026-11-29"
        labelMode="weekday"
      />,
    );
    expect(
      (html.match(/class="fg-bar-col" role="img" tabindex="0"/g) ?? []).length,
    ).toBe(7);
    expect(html).toContain(
      'aria-label="2026-11-23 周一，合计 1.3 小时，开发 1.0 小时，浏览 20 分钟"',
    );
    expect(html).toContain('aria-label="2026-11-28 周六，合计 0 秒"');
    // 聚焦/失焦/Enter/Escape 与悬停共用同一提示状态
    expect(chartsSource).toMatch(/onFocus=\{\(e\) => showTip\(/);
    expect(chartsSource).toMatch(/onBlur=\{/);
    expect(chartsSource).toContain('e.key === "Enter"');
    expect(chartsSource).toContain('e.key === "Escape"');
  });

  it("分类名称和颜色来自本次报表的 categories_meta，互不影响", () => {
    const metaA = [{ id: "custom", name: "写作", color: "#aa0000" }];
    const metaB = [{ id: "custom", name: "剪辑", color: "#00bb00" }];
    const categories = [CAT("custom", 600)];
    const a = renderToStaticMarkup(
      <CategoryDonut
        categories={categories}
        total={600}
        categoriesMeta={metaA}
      />,
    );
    const b = renderToStaticMarkup(
      <CategoryDonut
        categories={categories}
        total={600}
        categoriesMeta={metaB}
      />,
    );
    expect(a).toContain('fill="#aa0000"');
    expect(a).toContain('data-tip="写作 · 10 分钟"');
    expect(b).toContain('fill="#00bb00"');
    expect(b).toContain('data-tip="剪辑 · 10 分钟"');
    expect(a).not.toContain("#00bb00");
    expect(b).not.toContain("#aa0000");

    const list = renderToStaticMarkup(
      <ForegroundCategories
        categories={categories}
        total={600}
        onSelect={() => {}}
        categoriesMeta={metaA}
      />,
    );
    expect(list).toContain("<b>写作</b>");
    expect(list).toContain("background:#aa0000");
    expect(list).toContain('data-tip="只看 写作 的应用"');

    const chart = renderToStaticMarkup(
      <DayStackChart
        days={[{ date: "2026-11-23", categories }]}
        start="2026-11-23"
        end="2026-11-23"
        labelMode="weekday"
        categoriesMeta={metaB}
      />,
    );
    expect(chart).toContain("background:#00bb00");
    expect(chart).toContain("2026-11-23 周一，合计 10 分钟，剪辑 10 分钟");

    const ranking = renderToStaticMarkup(
      <ForegroundRanking
        apps={[{ app: "writer.exe", seconds: 600, category: "custom" }]}
        total={600}
        categoriesMeta={metaA}
      />,
    );
    expect(ranking).toContain("<small>写作</small>");
    expect(ranking).toContain("background:#aa0000");
  });

  it("缺失 categories_meta 时回退内置名称与颜色，且不残留上一份报表", () => {
    const customMeta = [{ id: "code", name: "写代码", color: "#123456" }];
    expect(fgLabel("code", customMeta)).toBe("写代码");
    expect(fgColor("code", customMeta)).toBe("#123456");
    // 纯函数：不传 meta 时立即回到内置值，没有模块级状态残留
    expect(fgLabel("code")).toBe("开发");
    expect(fgColor("code")).toBe("var(--fg-code)");
    expect(fgColor("unknown")).toBe("var(--fg-other)");
    expect(fgLabel("unknown")).toBe("unknown");

    const donut = renderToStaticMarkup(
      <CategoryDonut categories={[CAT("browse", 600)]} total={600} />,
    );
    expect(donut).toContain('fill="var(--fg-browse)"');
    expect(donut).toContain('data-tip="浏览 · 10 分钟"');
  });
});
