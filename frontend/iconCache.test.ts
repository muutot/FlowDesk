import { describe, expect, it } from "vitest";
import { IconCache, MAX_ICON_CACHE_ENTRIES, mergeIconState } from "./iconCache";

describe("bounded icon memory", () => {
  it("evicts the least recently used icon when the count is reached", () => {
    const cache = new IconCache(2, 100);
    cache.set("a", "one");
    cache.set("b", "two");
    expect(cache.get("a")).toBe("one");
    cache.set("c", "three");
    expect(cache.snapshot()).toEqual({ a: "one", c: "three" });
  });

  it("accounts for replacements and evicts by bytes without retaining oversize icons", () => {
    const cache = new IconCache(10, 20);
    cache.set("a", "123");
    cache.set("b", "123");
    cache.set("a", "1234567");
    expect(cache.snapshot()).toEqual({ a: "1234567" });
    cache.set("big", "123456789012345");
    expect(cache.snapshot()).toEqual({ a: "1234567" });
    cache.clear();
    expect(cache.snapshot()).toEqual({});
    cache.set("c", "123456789");
    expect(cache.snapshot()).toEqual({ c: "123456789" });
  });

  it("bounds React state and preserves the newly supplied icons", () => {
    const previous = Object.fromEntries(
      Array.from({ length: MAX_ICON_CACHE_ENTRIES }, (_, i) => [
        `app${i}`,
        "icon",
      ]),
    );
    const next = mergeIconState(previous, { newest: "new" });
    expect(Object.keys(next)).toHaveLength(MAX_ICON_CACHE_ENTRIES);
    expect(next.app0).toBeUndefined();
    expect(next.newest).toBe("new");
  });
});
