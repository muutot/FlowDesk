import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { readModuleSources } from "./sourceFiles.mjs";
import { appSource } from "./appSource.mjs";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import {
  DropdownSelect,
  filterDropdownOptions,
  nextOptionIndex,
} from "./components.jsx";

const componentSource = readModuleSources(
  new URL("./components.tsx", import.meta.url),
);
const styles = readFileSync(new URL("./styles.css", import.meta.url), "utf8");

describe("应用排序/数量下拉", () => {
  it("组件在 components.tsx 中经 portal 挂到 body，逃出面板 overflow 裁剪", () => {
    expect(componentSource).toContain("createPortal(menu, document.body)");
    const menuRule = styles.match(/\.app-sort-menu\s*\{([^}]+)\}/)?.[1];
    expect(menuRule).toContain("position: fixed");
    // 面板容器仍是裁剪上下文，菜单绝不能留在里面
    expect(menuRule).not.toContain("position: absolute");
    // portal 菜单带 .portal 类，可与旧静态定位区分
    expect(componentSource).toContain('"app-sort-menu portal"');
  });
  it("长菜单在视口内滚动，锚点按上下空间选择并夹在窗口内", () => {
    const menuRule = styles.match(/\.app-sort-menu\s*\{([^}]+)\}/)?.[1];
    expect(menuRule).toContain("position: fixed");
    expect(menuRule).toMatch(/overflow-y:\s*auto/);
    expect(menuRule).toMatch(/overscroll-behavior:\s*contain/);
    expect(componentSource).toContain("const DROPDOWN_MAX_HEIGHT = 320;");
    expect(componentSource).toContain(
      "const up = below < Math.min(fullHeight, above);",
    );
    expect(componentSource).toContain(
      "window.innerWidth - width - viewportPad",
    );
    expect(componentSource).toContain(
      "top: up ? box.top - viewportPad - maxHeight : box.bottom + 6",
    );
    expect(componentSource).toContain(
      "maxHeight: menuPos?.maxHeight ?? DROPDOWN_MAX_HEIGHT",
    );
  });
  it("排行支持前 N 个限制，图表仍用全量筛选结果", () => {
    expect(appSource).toContain(
      "const [limit, setLimit] = useState<LimitValue>(5);",
    );
    expect(appSource).toContain("const limitOptions = [5, 10, 20, 50, 0]");
    // 排行吃 rankedApps（排序副本 + slice），构成/强度图保持 visibleApps
    expect(appSource).toContain("return limit ? apps.slice(0, limit) : apps;");
    expect(appSource).toContain("{rankedApps");
    expect(appSource).toContain(
      "<AppComposition apps={visibleApps} icons={appIcons} />",
    );
    expect(appSource).toContain(
      "<AppIntensity apps={visibleApps} icons={appIcons} />",
    );
    // 不再原地 sort 污染 memo 数组
    expect(appSource).not.toContain("visibleApps\n.sort(");
    expect(appSource).not.toContain("visibleApps.sort(");
  });
  it("触发器渲染选项标签与展开标记", () => {
    const html = renderToStaticMarkup(
      createElement(DropdownSelect, {
        value: 10,
        options: [
          { value: 5, label: "前 5 个" },
          { value: 10, label: "前 10 个" },
          { value: 0, label: "全部" },
        ],
        onChange: () => {},
        ariaLabel: "显示数量",
      }),
    );
    expect(html).toContain('aria-label="显示数量"');
    expect(html).toContain("前 10 个");
    expect(html).toContain('role="combobox"');
    expect(html).toContain('aria-haspopup="listbox"');
    expect(html).toContain('aria-expanded="false"');
    expect(html).toMatch(/aria-controls="[^"]+"/);
    expect(html).not.toContain("app-sort-menu");
  });
  it("键盘导航索引循环并支持 Home/End 与空列表", () => {
    expect(nextOptionIndex(0, 1, 3)).toBe(1);
    expect(nextOptionIndex(2, 1, 3)).toBe(0);
    expect(nextOptionIndex(0, -1, 3)).toBe(2);
    expect(nextOptionIndex(1, 2, 3)).toBe(0);
    expect(nextOptionIndex(1, -2, 3)).toBe(2);
    expect(nextOptionIndex(1, "home", 3)).toBe(0);
    expect(nextOptionIndex(1, "end", 3)).toBe(2);
    expect(nextOptionIndex(-1, 1, 3)).toBe(0);
    expect(nextOptionIndex(-1, -1, 3)).toBe(2);
    expect(nextOptionIndex(5, -1, 3)).toBe(2);
    expect(nextOptionIndex(0, 1, 0)).toBe(-1);
    expect(nextOptionIndex(0, "home", 0)).toBe(-1);
    expect(nextOptionIndex(0, "end", 0)).toBe(-1);
  });
  it("下拉支持方向键、Home/End、Enter/Escape 与 ARIA 活动项", () => {
    expect(componentSource).toContain('case "ArrowDown":');
    expect(componentSource).toContain('case "ArrowUp":');
    expect(componentSource).toContain('case "Home":');
    expect(componentSource).toContain('case "End":');
    expect(componentSource).toContain('case "Enter":');
    expect(componentSource).toContain('case "Escape":');
    expect(componentSource).toContain("onKeyDown={onTriggerKeyDown}");
    expect(componentSource).toContain("onKeyDown={handleMenuKeyDown}");
    expect(componentSource).toContain("triggerRef.current?.focus()");
    expect(componentSource).toContain("aria-activedescendant={activeOptionId}");
    expect(componentSource).toContain("aria-controls={listboxId}");
    expect(componentSource).toContain("id={listboxId}");
    expect(componentSource).toContain("id={optionId(index)}");
    expect(componentSource).toContain('role="presentation"');
    expect(componentSource).toContain('role="option"');
    expect(componentSource).toContain("aria-selected={option.value === value}");
    expect(componentSource).toContain(
      "onMouseEnter={() => setActiveIndex(index)}",
    );
  });
  it("可搜索下拉按标签和原始值过滤，空查询返回全部", () => {
    const options = [
      { value: "chrome.exe", label: "Google Chrome" },
      { value: "code.exe", label: "Visual Studio Code" },
      { value: "steam.exe", label: "steam" },
    ];
    expect(filterDropdownOptions(options, "  ")).toHaveLength(3);
    expect(
      filterDropdownOptions(options, "chrome").map((o) => o.value),
    ).toEqual(["chrome.exe"]);
    expect(filterDropdownOptions(options, "CODE").map((o) => o.value)).toEqual([
      "code.exe",
    ]);
    expect(
      filterDropdownOptions(options, "steam.exe").map((o) => o.value),
    ).toEqual(["steam.exe"]);
    expect(filterDropdownOptions(options, "zzz")).toEqual([]);
  });
  it("长选项在菜单固定轨道内省略，不撑宽网格造成横向滚动", () => {
    const menuRule = styles.match(/\.app-sort-menu\s*\{([^}]+)\}/)?.[1] ?? "";
    expect(menuRule).toMatch(/grid-template-columns:\s*minmax\(0,\s*1fr\)/);
    const listRule = styles.match(/\.app-sort-list\s*\{([^}]+)\}/)?.[1] ?? "";
    expect(listRule).toMatch(/grid-template-columns:\s*minmax\(0,\s*1fr\)/);
    expect(listRule).toMatch(/min-width:\s*0/);
    const labelRule = styles.match(/\.app-sort-label\s*\{([^}]+)\}/)?.[1] ?? "";
    expect(labelRule).toMatch(/min-width:\s*0/);
    expect(labelRule).toMatch(/text-overflow:\s*ellipsis/);
    expect(labelRule).toMatch(/overflow:\s*hidden/);
    expect(componentSource).toContain(
      '<span className="app-sort-label">{option.label}</span>',
    );
    expect(componentSource).toContain("menuMinWidth = 180");
    expect(componentSource).toContain("window.innerWidth - viewportPad * 2");
  });
  it("搜索框渲染在下拉菜单顶部并支持回车选中高亮项或首项", () => {
    expect(componentSource).toContain("filterDropdownOptions(options, query)");
    expect(componentSource).toContain('className="app-sort-search"');
    expect(componentSource).toContain(
      "visibleOptions[effectiveActiveIndex] ?? visibleOptions[0]",
    );
    expect(componentSource).not.toContain("visibleOptions[0].value");
    expect(styles).toMatch(/\.app-sort-search\s*\{[^}]*position:\s*sticky/);
  });
});
