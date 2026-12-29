import { describe, expect, it } from "vitest";
import { detailNavState } from "./todoDetailNav";
import { todoPageSource as page } from "./todoPageSource.mjs";

const detail = (
  id: string,
  extra: Partial<{ done: boolean; archived: boolean }> = {},
) => ({
  id,
  done: extra.done ?? false,
  archived: extra.archived ?? false,
});

describe("detailNavState", () => {
  const active = ["first", "middle", "last"];
  const completed = ["done-a", "done-b"];
  const archived = ["arc-a"];

  it("活跃根项在首、中、尾位置给出正确的上一条/下一条", () => {
    expect(detailNavState(detail("first"), active, completed, archived)).toEqual(
      {
        ids: active,
        index: 0,
        canPrev: false,
        canNext: true,
      },
    );
    expect(
      detailNavState(detail("middle"), active, completed, archived),
    ).toEqual({
      ids: active,
      index: 1,
      canPrev: true,
      canNext: true,
    });
    expect(detailNavState(detail("last"), active, completed, archived)).toEqual(
      {
        ids: active,
        index: 2,
        canPrev: true,
        canNext: false,
      },
    );
    expect(
      detailNavState(detail("only"), ["only"], completed, archived),
    ).toEqual({
      ids: ["only"],
      index: 0,
      canPrev: false,
      canNext: false,
    });
  });

  it("子项详情或筛选后详情不在列表时 index=-1 且两侧都禁用", () => {
    for (const missing of [
      detail("child-of-first"),
      detail("hidden-by-search"),
    ]) {
      expect(detailNavState(missing, active, completed, archived)).toEqual({
        ids: active,
        index: -1,
        canPrev: false,
        canNext: false,
      });
    }
  });

  it("已完成与归档详情按各自根列表导航", () => {
    expect(
      detailNavState(detail("done-a", { done: true }), active, completed, archived),
    ).toEqual({
      ids: completed,
      index: 0,
      canPrev: false,
      canNext: true,
    });
    expect(
      detailNavState(detail("done-b", { done: true }), active, completed, archived),
    ).toEqual({
      ids: completed,
      index: 1,
      canPrev: true,
      canNext: false,
    });
    expect(
      detailNavState(
        detail("arc-a", { done: true, archived: true }),
        active,
        completed,
        archived,
      ),
    ).toEqual({
      ids: archived,
      index: 0,
      canPrev: false,
      canNext: false,
    });
    expect(
      detailNavState(detail("done-a", { done: true }), active, [], archived),
    ).toEqual({ ids: [], index: -1, canPrev: false, canNext: false });
  });

  it("没有打开详情时导航为空", () => {
    expect(detailNavState(null, active, completed, archived)).toEqual({
      ids: [],
      index: -1,
      canPrev: false,
      canNext: false,
    });
  });
});

describe("TodoPage 详情导航接线", () => {
  it("使用 detailNavState 并在 index<0 时禁止跳转", () => {
    expect(page).toContain('import { detailNavState } from "./todoDetailNav";');
    expect(page).toContain("const detailNav = detailNavState(");
    expect(page).toContain("if (detailNav.index < 0) return;");
    expect(page).toContain(
      "const target = detailNav.ids[detailNav.index + delta];",
    );
    expect(page).toContain("canNavigatePrev={detailNav.canPrev}");
    expect(page).toContain("canNavigateNext={detailNav.canNext}");
    expect(page).not.toContain("detailNavIds");
    // The j/k list shortcut also stops on a negative index instead of
    // falling through to the first row.
    expect(page).toContain("const index = ordered.findIndex((i) => i.id === detailId);\n      if (index < 0) return;");
  });
});
