import { describe, expect, it } from "vitest";
import { CATEGORY_ID_MAX_LENGTH, nextCategoryId } from "./categoryId";

describe("分类 ID 生成", () => {
  it("同 slug 第三次创建得到 c-3 而不是重复的 c-2", () => {
    expect(nextCategoryId("c", [])).toBe("c");
    expect(nextCategoryId("c", ["c"])).toBe("c-2");
    expect(nextCategoryId("c", ["c", "c-2"])).toBe("c-3");
  });

  it("连续冲突时后缀持续递增，并跳过已被占用的候选", () => {
    const ids = ["c", "c-2", "c-3", "c-4"];
    expect(nextCategoryId("c", ids)).toBe("c-5");
    expect(nextCategoryId("c", new Set(ids))).toBe("c-5");
    expect(nextCategoryId("c", ["c", "c-3"])).toBe("c-2");
  });

  it("不冲突时保持原 slug", () => {
    expect(nextCategoryId("work", ["other", "c"])).toBe("work");
  });

  it("超长 base 截断到 32 字符，后缀也计入总长度", () => {
    const long = "a".repeat(40);
    expect(CATEGORY_ID_MAX_LENGTH).toBe(32);
    const first = nextCategoryId(long, []);
    expect(first).toBe("a".repeat(32));
    expect(first).toHaveLength(CATEGORY_ID_MAX_LENGTH);
    const second = nextCategoryId(long, [first]);
    expect(second).toBe(`${"a".repeat(30)}-2`);
    expect(second).toHaveLength(CATEGORY_ID_MAX_LENGTH);
    const third = nextCategoryId(long, [first, second]);
    expect(third).toBe(`${"a".repeat(30)}-3`);
    expect(third).toHaveLength(CATEGORY_ID_MAX_LENGTH);
  });

  it("超长 base 连续冲突的后缀仍唯一且不超长", () => {
    const base = `${"b".repeat(29)}-edge-tail`;
    const taken: string[] = [];
    for (let i = 0; i < 20; i++) {
      const id = nextCategoryId(base, taken);
      expect(id).not.toBe("");
      expect(id.length).toBeLessThanOrEqual(CATEGORY_ID_MAX_LENGTH);
      expect(id).toMatch(/^[a-z0-9-]+$/);
      expect(taken).not.toContain(id);
      taken.push(id);
    }
    expect(new Set(taken).size).toBe(20);
  });

  it("中文名回退的 hash slug 连续冲突也递增", () => {
    expect(nextCategoryId("cat-abc", ["cat-abc"])).toBe("cat-abc-2");
    expect(
      nextCategoryId("cat-abc", ["cat-abc", "cat-abc-2"]),
    ).toBe("cat-abc-3");
  });
});
