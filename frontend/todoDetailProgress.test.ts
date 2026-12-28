import { describe, expect, it } from "vitest";
import {
  resolveProgressEditIndex,
  type ProgressEditTarget,
} from "./TodoDetail";

const a = { at: "2026-12-01T09:00:00+08:00", text: "a" };
const b = { at: "2026-12-02T09:00:00+08:00", text: "b" };
const c = { at: "2026-12-03T09:00:00+08:00", text: "c" };
const d = { at: "2026-12-04T09:00:00+08:00", text: "d" };

describe("resolveProgressEditIndex", () => {
  it("4 条中编辑 c 删除更早的 a 后仍指向 c（新下标 1）", () => {
    const target: ProgressEditTarget = { at: c.at, text: c.text };
    expect(resolveProgressEditIndex([a, b, c, d], target)).toBe(2);
    const afterDeleteA = [b, c, d];
    expect(resolveProgressEditIndex(afterDeleteA, target)).toBe(1);
    expect(afterDeleteA[1]).toBe(c);
    const afterDeleteB = [c, d];
    expect(resolveProgressEditIndex(afterDeleteB, target)).toBe(0);
    expect(afterDeleteB[0]).toBe(c);
  });

  it("3 条中删除正在编辑的 a 后返回 null 且不抛异常", () => {
    const target: ProgressEditTarget = { at: a.at, text: a.text };
    const remaining = [b, c];
    expect(() => resolveProgressEditIndex(remaining, target)).not.toThrow();
    expect(resolveProgressEditIndex(remaining, target)).toBeNull();
  });

  it("无编辑目标、缺失条目或仅部分字段相同返回 null", () => {
    expect(resolveProgressEditIndex([a, b, c], null)).toBeNull();
    expect(resolveProgressEditIndex([], { at: a.at, text: a.text })).toBeNull();
    expect(
      resolveProgressEditIndex([a, b, c], { at: a.at, text: "changed" }),
    ).toBeNull();
    expect(
      resolveProgressEditIndex([a, b, c], { at: d.at, text: a.text }),
    ).toBeNull();
  });

  it("解析结果保持原数组不变，重复身份时取首个匹配", () => {
    const entries = [a, b, c];
    const snapshot = [...entries];
    expect(resolveProgressEditIndex(entries, { at: b.at, text: b.text })).toBe(
      1,
    );
    expect(entries).toEqual(snapshot);
    const duplicate = { ...a };
    expect(
      resolveProgressEditIndex([a, duplicate, b], { at: a.at, text: a.text }),
    ).toBe(0);
  });
});
