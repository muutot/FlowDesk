import { describe, it, expect, vi } from "vitest";
import { createLiveCountStore, createKeyCountDisplay } from "./liveKeyCounts";
import type { LiveCountUpdate } from "./types";
import hookSource from "./useLiveKeyCounts.ts?raw";
import nativeSource from "../src-tauri/src/ui_events.rs?raw";
const date = "2026-11-29";
const update = (
  key: string,
  count: number,
  revision: number,
  day = date,
): LiveCountUpdate => ({ key, count, revision, date: day });
function fixture() {
  const store = createLiveCountStore();
  store.rebase(
    { a: 107, menu: 0 },
    { revision: 10, days: { [date]: { a: 7 } } },
    "2026-11-23",
    date,
  );
  return store;
}
describe("键位数字轻量实时显示", () => {
  it("收到权威释放计数后同步 +1，不等待报表，也不猜测 key-down", () => {
    const store = fixture();
    expect(store.get("a")).toBe(107);
    expect([...store.apply([update("a", 8, 11)])]).toEqual(["a"]);
    expect(store.get("a")).toBe(108);
    expect(store.get("menu")).toBe(0);
  });
  it("同一批次/重复/乱序不会累加两次", () => {
    const store = fixture();
    store.apply([update("a", 9, 12), update("a", 8, 11), update("a", 9, 12)]);
    expect(store.get("a")).toBe(109);
  });
  it("慢报表和选中重绘不能回退更新过的数字", () => {
    const store = fixture();
    store.apply([update("a", 9, 12)]);
    store.rebase(
      { a: 108 },
      { revision: 11, days: { [date]: { a: 8 } } },
      "2026-11-23",
      date,
    );
    expect(store.get("a")).toBe(109);
    store.rebase(
      { a: 107 },
      { revision: 10, days: { [date]: { a: 7 } } },
      "2026-11-23",
      date,
    );
    expect(store.get("a")).toBe(109);
  });
  it("报表/落盘追上之后精确对齐，不重复 +1", () => {
    const store = fixture();
    store.apply([update("a", 9, 12)]);
    store.rebase(
      { a: 109 },
      { revision: 13, days: { [date]: { a: 9 } } },
      "2026-11-23",
      date,
    );
    expect(store.get("a")).toBe(109);
    store.apply([update("a", 9, 12), update("a", 10, 14)]);
    expect(store.get("a")).toBe(110);
  });
  it("历史区间和演示模式不混入今天的输入", () => {
    const store = fixture();
    store.rebase(
      { a: 100 },
      { revision: 10, days: {} },
      "2026-11-23",
      "2026-11-28",
    );
    store.apply([update("a", 8, 11)]);
    expect(store.get("a")).toBe(100);
    store.rebase({ a: 100 }, undefined, "2026-11-23", date);
    store.apply([update("a", 8, 11)]);
    expect(store.get("a")).toBe(100);
  });
  it("跨日及多日范围基于各日绝对值，不丢失历史部分", () => {
    const store = fixture();
    store.rebase(
      { a: 107 },
      { revision: 10, days: { [date]: { a: 7 } } },
      "2026-11-23",
      "2026-11-30",
    );
    store.apply([update("a", 8, 11), update("a", 1, 12, "2026-11-30")]);
    expect(store.get("a")).toBe(109);
  });
  it("只修改目标文本、tooltip 和无障碍标签，不重复查询 DOM", () => {
    const a = {
      dataset: { liveCount: "a", zeroDash: "true" },
      textContent: "—",
    };
    const menu = {
      dataset: { liveCount: "menu", zeroDash: "true" },
      textContent: "—",
    };
    const buttonAttrs = new Map<string, string>();
    const button = {
      dataset: { inputKey: "a", inputLabel: "A" },
      tagName: "BUTTON",
      title: "",
      hasAttribute: vi.fn((name: string) => name === "aria-label"),
      getAttribute: vi.fn((name: string) => buttonAttrs.get(name) ?? null),
      setAttribute: vi.fn((name: string, value: string) => {
        buttonAttrs.set(name, value);
      }),
    };
    const root = {
      querySelectorAll: vi.fn((selector: string) =>
        selector === "[data-live-count]" ? [a, menu] : [button],
      ),
    };
    const display = createKeyCountDisplay(
      [root as unknown as HTMLElement],
      String,
    );
    const store = fixture();
    display.patch(store.apply([update("a", 8, 11)]), (key) => store.get(key));
    expect(a.textContent).toBe("108");
    expect(menu.textContent).toBe("—");
    expect(button.setAttribute).toHaveBeenCalledWith("data-tip", "A · 108 次");
    expect(button.setAttribute).toHaveBeenCalledWith(
      "aria-label",
      "A 键，108 次",
    );
    display.patch(["a"], () => 109);
    expect(root.querySelectorAll).toHaveBeenCalledTimes(2);
  });
  it("相同值不重复写 DOM，React 复位或数值变化仍会纠正", () => {
    let textValue = "—";
    const textWrites: string[] = [];
    const a = {
      dataset: { liveCount: "a", zeroDash: "true" },
      get textContent() {
        return textValue;
      },
      set textContent(next: string) {
        textWrites.push(next);
        textValue = next;
      },
    };
    const attrs = new Map<string, string>();
    const button = {
      dataset: { inputKey: "a", inputLabel: "A" },
      tagName: "BUTTON",
      title: "",
      hasAttribute: (name: string) => name === "aria-label",
      getAttribute: (name: string) => attrs.get(name) ?? null,
      setAttribute: vi.fn((name: string, value: string) => {
        attrs.set(name, value);
      }),
    };
    const root = {
      querySelectorAll: vi.fn((selector: string) =>
        selector === "[data-live-count]" ? [a] : [button],
      ),
    };
    const display = createKeyCountDisplay(
      [root as unknown as HTMLElement],
      String,
    );
    display.patch(["a"], () => 108);
    expect(textWrites).toEqual(["108"]);
    expect(button.setAttribute).toHaveBeenCalledTimes(2);

    textWrites.length = 0;
    button.setAttribute.mockClear();
    display.patch(["a"], () => 108);
    expect(textWrites).toEqual([]);
    expect(button.setAttribute).not.toHaveBeenCalled();

    // React may reset the SSR text between renders; the next layout effect
    // still corrects it, while unchanged label attributes stay untouched.
    a.textContent = "—";
    textWrites.length = 0;
    attrs.delete("data-tip");
    display.patch(["a"], () => 108);
    expect(textWrites).toEqual(["108"]);
    expect(button.setAttribute).toHaveBeenCalledTimes(1);
    expect(button.setAttribute).toHaveBeenCalledWith("data-tip", "A · 108 次");

    button.setAttribute.mockClear();
    display.patch(["a"], () => 109);
    expect(textWrites).toEqual(["108", "109"]);
    expect(button.setAttribute).toHaveBeenCalledWith("data-tip", "A · 109 次");
    expect(button.setAttribute).toHaveBeenCalledWith(
      "aria-label",
      "A 键，109 次",
    );
  });
  it("实时数字与动画/减少动态开关独立，托盘订阅会停止", () => {
    expect(hookSource).not.toMatch(
      /animateInput|prefers-reduced-motion|setTimeout|setInterval|useState/,
    );
    expect(hookSource).toContain("formatRef.current = formatCount");
    expect(hookSource).toMatch(
      /createKeyCountDisplay\(roots, \(n\) =>\s*formatRef\.current\(n\),?\s*\)/,
    );
    expect(hookSource).toContain("setEnabled(false)");
    expect(hookSource).toContain("document.hidden");
    expect(nativeSource).toContain("if !sub.wants_counts");
    expect(nativeSource).toContain("self.counts.take()");
    expect(nativeSource).toContain('window.emit("input-counts"');
  });
});
