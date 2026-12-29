import { describe, it, expect } from "vitest";
import source from "./components/keyboardLayout.ts?raw";
describe("完整主键盘布局", () => {
  it("右 Win、Menu、右 Ctrl 顺序一致，保留总行宽", () => {
    expect(source).toMatch(
      /key: "meta_r"[^}]*}[^]*?key: "menu"[^}]*}[^]*?key: "ctrl_r"/,
    );
    const bottom = source.slice(
      source.indexOf('{ key: "ctrl_l"'),
      source.indexOf("const functionKeys"),
    );
    const widths = [...bottom.matchAll(/size: ([\d.]+)/g)].map((m) =>
      Number(m[1]),
    );
    expect(widths).toHaveLength(8);
    expect(widths.reduce((a, b) => a + b, 0)).toBeCloseTo(13.8);
  });
});
