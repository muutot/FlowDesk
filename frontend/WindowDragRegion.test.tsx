import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import WindowDragRegion from "./WindowDragRegion";
import FloatingOverview from "./FloatingOverview";
import panelStyles from "./floating-panel.css?raw";

describe("空白区域拖动布局", () => {
  it("复用容器并保留子内容，不增加手柄或按钮", () => {
    const html = renderToStaticMarkup(
      <WindowDragRegion className="layout">
        <button>原有操作</button>
        <p>可以选择的文字</p>
      </WindowDragRegion>,
    );
    expect(html).toBe(
      '<div class="layout" data-window-drag-blank="true"><button>原有操作</button><p>可以选择的文字</p></div>',
    );
  });
  it("悬浮窗标题与控件之间保持空白，时段和关闭控件不变", () => {
    const html = renderToStaticMarkup(
      <FloatingOverview
        report={null}
        status={null}
        loading={false}
        error=""
        demo={false}
        rangePreset={"7d"}
        onRangeChange={() => {}}
        onClose={() => {}}
        onOpenMain={() => {}}
      />,
    );
    for (const area of [
      "floating-panel-stage",
      "floating-top-row",
      "floating-panel-tools",
      "floating-panel-scroll",
    ]) {
      expect(html).toContain(
        'class="' + area + '" data-window-drag-blank="true"',
      );
    }
    expect(html).not.toContain("drag-handle");
    expect(html).toContain('aria-label="关闭悬浮总览"');
    expect(html).toContain('aria-pressed="true"');
    // 加载占位时段跟随当前选中的快捷预设，而不是写死“最近 7 天”。
    expect(html).toContain('<span class="floating-period">近 7 天</span>');
    expect(panelStyles).toContain(
      'grid-template-areas: "brand . tools" "range range period"',
    );
    expect(panelStyles).not.toContain(".floating-drag-handle");
  });
});
