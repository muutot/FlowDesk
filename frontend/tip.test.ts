import { describe, expect, it } from "vitest";
import { hitDisabledTip, tipHidesOnFocusOut, tipMoveNeedsSync } from "./tip";

describe("禁用控件命中测试", () => {
  const boxes = [
    { id: "first", left: 0, top: 0, right: 10, bottom: 10 },
    { id: "second", left: 20, top: 20, right: 30, bottom: 30 },
  ];

  it("命中包含坐标的控件，边界也算命中", () => {
    expect(hitDisabledTip({ x: 5, y: 5 }, boxes)?.id).toBe("first");
    expect(hitDisabledTip({ x: 0, y: 0 }, boxes)?.id).toBe("first");
    expect(hitDisabledTip({ x: 10, y: 10 }, boxes)?.id).toBe("first");
    expect(hitDisabledTip({ x: 20, y: 30 }, boxes)?.id).toBe("second");
  });

  it("坐标在盒子外或列表为空时返回 null", () => {
    expect(hitDisabledTip({ x: 11, y: 5 }, boxes)).toBeNull();
    expect(hitDisabledTip({ x: 5, y: -1 }, boxes)).toBeNull();
    expect(hitDisabledTip({ x: 15, y: 15 }, boxes)).toBeNull();
    expect(hitDisabledTip({ x: 0, y: 0 }, [])).toBeNull();
  });

  it("重叠时返回先命中的控件", () => {
    const overlap = [
      { id: "top", left: 0, top: 0, right: 10, bottom: 10 },
      { id: "bottom", left: 5, top: 5, right: 15, bottom: 15 },
    ];
    expect(hitDisabledTip({ x: 7, y: 7 }, overlap)?.id).toBe("top");
  });
});

describe("提示可见性状态转移", () => {
  const trigger = {} as HTMLElement;
  const other = {} as HTMLElement;

  it("click 打开的提示在焦点移出触发器后触发隐藏", () => {
    // 隐藏路径统一由 hide() 调用 describe(null) 移除 aria-describedby。
    expect(tipHidesOnFocusOut("click", false)).toBe(true);
    expect(tipHidesOnFocusOut("click", true)).toBe(false);
    expect(tipHidesOnFocusOut("focus", false)).toBe(true);
    expect(tipHidesOnFocusOut("focus", true)).toBe(true);
    expect(tipHidesOnFocusOut("hover", false)).toBe(false);
    expect(tipHidesOnFocusOut(null, false)).toBe(false);
  });

  it("hover 提示在 Escape/scroll 隐藏后于同一元素移动时重新同步", () => {
    // 可见且仍命中当前悬停项时，mousemove 在触发器内部无需重同步。
    expect(tipMoveNeedsSync(trigger, "hover", true, trigger)).toBe(false);
    // Escape/scroll/pointerdown 调用 hide() 后 source、visible、hovered 清空。
    expect(tipMoveNeedsSync(trigger, null, false, null)).toBe(true);
    expect(tipMoveNeedsSync(trigger, "hover", false, trigger)).toBe(true);
    expect(tipMoveNeedsSync(trigger, "hover", true, other)).toBe(true);
    expect(tipMoveNeedsSync(trigger, "focus", true, trigger)).toBe(true);
    expect(tipMoveNeedsSync(trigger, "click", true, trigger)).toBe(true);
    expect(tipMoveNeedsSync(null, "hover", true, trigger)).toBe(true);
  });
});
