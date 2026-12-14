import { describe, expect, it } from "vitest";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { compactCount, floatingKeyCapCount, keyCapCount } from "./compactCount";
import { KeyboardMap } from "./components";

describe("悬浮键位计数缩写", () => {
  it.each([
    [0, "0"],
    [7, "7"],
    [100, "100"],
    [999, "999"],
    [1000, "1K"],
    [1001, "1K"],
    [1200, "1.2K"],
    [1235, "1.24K"],
    [9994, "9.99K"],
    [9995, "10K"],
    [1234, "1.23K"],
    [9999, "10K"],
    [10000, "10K"],
    [12345, "12.3K"],
    [99994, "100K"],
    [99995, "100K"],
    [123456, "123K"],
    [999499, "999K"],
    [999500, "1M"],
    [999949, "1M"],
    [999950, "1M"],
    [1000000, "1M"],
    [1234000, "1.23M"],
    [12345000, "12.3M"],
    [999950000, "1B"],
    [1000000000, "1B"],
    [1234500000, "1.23B"],
    [1235000000, "1.24B"],
    [-12345, "-12.3K"],
    [999950000000, "1T"],
    [1000000000000000, "1Q"],
  ])("%i → %s", (input, expected) => {
    expect(compactCount(input)).toBe(expected);
  });
  it("整数和小数合计至多三位，不补尾零", () => {
    for (const n of [
      999,
      1000,
      1010,
      1099,
      12345,
      99995,
      999950,
      1100000,
      999950000,
      ...Array.from({ length: 1000 }, (_, i) => i * 9007199254740),
      Number.MAX_SAFE_INTEGER,
    ]) {
      const text = compactCount(n);
      expect(text.replace(/[^0-9]/g, "").length).toBeLessThanOrEqual(3);
      expect(text).not.toMatch(/\.\d*0[KMBTQ]$/);
    }
  });
  it("非法值不挤占布局", () => {
    expect(compactCount(NaN)).toBe("—");
    expect(compactCount(Infinity)).toBe("—");
  });
  it("键面默认四位有效数字，整数优先、小数补足", () => {
    expect(keyCapCount(12305)).toBe("12.31K");
    expect(keyCapCount(1234567)).toBe("1.235M");
    expect(keyCapCount(123456)).toBe("123.5K");
    expect(keyCapCount(999)).toBe("999");
    expect(keyCapCount(1000)).toBe("1K");
    expect(keyCapCount(999500)).toBe("999.5K");
    expect(keyCapCount(NaN)).toBe("—");
  });
  it("keyCapCount 支持 1–4 位有效数字，整数位优先", () => {
    expect(keyCapCount(12345, 2)).toBe("12K");
    expect(keyCapCount(12345, 3)).toBe("12.3K");
    expect(keyCapCount(12345, 4)).toBe("12.35K");
    expect(keyCapCount(12345, 0)).toBe("10K"); // clamped to 1 digit
    expect(keyCapCount(12345, 9)).toBe("12.35K"); // clamped to 4
    // 整数位占满预算时不再显示小数（如 1234K、123456M）
    expect(keyCapCount(1234000, 4)).toBe("1.234M");
    expect(keyCapCount(1234000, 2)).toBe("1.2M");
  });
  it("悬浮面板用两位有效数字，保持四字符键面", () => {
    expect(floatingKeyCapCount(1010)).toBe("1K");
    expect(floatingKeyCapCount(1099)).toBe("1.1K");
    expect(floatingKeyCapCount(12345)).toBe("12K");
    expect(floatingKeyCapCount(1234000)).toBe("1.2M");
    expect(floatingKeyCapCount(12345000)).toBe("12M");
    for (const n of [0, 999, 1010, 12345, 999499, 1234000, 12345000]) {
      expect(floatingKeyCapCount(n).length).toBeLessThanOrEqual(4);
    }
  });
  it("只有显式开启的悬浮键盘缩写，完整提示仍保留真实数值", () => {
    const props = {
      counts: {
        a: 12345,
        m_left: 1000000,
        m_x2: 2,
        m_x1: 15,
      },
      mainOnly: true,
      hideFunctionRow: true,
      showMouseButtons: true,
    };
    const floating = renderToStaticMarkup(
      createElement(KeyboardMap, { ...props, formatCount: compactCount }),
    );
    expect(floating).toMatch(/<small\b[^>]*>12\.3K<\/small>/);
    expect(floating).toMatch(/<b\b[^>]*>1M<\/b>/);
    expect(floating).toContain("A · 12,345 次");
    expect(floating).toContain("左键 · 1,000,000 次");
    // Compact labels must match the full side-key names; the old 侧1/侧2
    // labels inverted the front/back naming used by the mouse zones.
    expect(floating).toContain(">左前</span>");
    expect(floating).toContain(">左后</span>");
    expect(floating).not.toContain("侧1");
    expect(floating).not.toContain("侧2");
    const full = renderToStaticMarkup(createElement(KeyboardMap, props));
    expect(full).toMatch(/<small\b[^>]*>12,345<\/small>/);
    expect(full).toMatch(/<b\b[^>]*>1,000,000<\/b>/);
  });
});
