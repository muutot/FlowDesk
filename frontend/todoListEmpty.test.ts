import { describe, expect, it } from "vitest";
import { listEmptyCopy } from "./todoListEmpty";

describe("待办列表空状态文案", () => {
  it("非空列表 + 空搜索 + 智能视图无结果，不显示空搜索词", () => {
    const today = listEmptyCopy({
      completedView: false,
      query: "   ",
      hasFilter: false,
      smartView: "today",
    });
    expect(today.text).toBe("今天没有待办");
    expect(today.detail).toContain("我的今天");
    expect(today.detail).not.toContain("没有内容包含");

    const important = listEmptyCopy({
      completedView: false,
      query: "",
      hasFilter: false,
      smartView: "important",
    });
    expect(important.text).toBe("没有重要的待办");
    expect(important.detail).not.toContain("没有内容包含");

    const planned = listEmptyCopy({
      completedView: false,
      query: "",
      hasFilter: false,
      smartView: "planned",
    });
    expect(planned.text).toBe("没有已安排日期的待办");
    expect(planned.detail).not.toContain("没有内容包含");
  });

  it("非空列表 + 空搜索 + 启用保存筛选，提示筛选而非搜索", () => {
    const active = listEmptyCopy({
      completedView: false,
      query: "",
      hasFilter: true,
      smartView: "all",
      filterName: "本周重点",
    });
    expect(active.text).toBe("当前筛选没有符合条件的待办");
    expect(active.detail).toContain("「本周重点」");
    expect(active.detail).toContain("不限筛选");
    expect(active.detail).not.toContain("「」");
    expect(active.detail).not.toContain("没有内容包含");

    const completed = listEmptyCopy({
      completedView: true,
      query: "",
      hasFilter: true,
      smartView: "completed",
      filterName: "本周重点",
    });
    expect(completed.text).toBe("当前筛选没有符合条件的已完成待办");
    expect(completed.detail).toContain("已完成待办");
  });

  it("有搜索词时保留搜索无匹配文案并裁剪首尾空白", () => {
    const all = listEmptyCopy({
      completedView: false,
      query: "  周报  ",
      hasFilter: true,
      smartView: "important",
      filterName: "本周重点",
    });
    expect(all).toEqual({
      text: "没有匹配的待办",
      detail: "没有内容包含「周报」",
    });
    const completed = listEmptyCopy({
      completedView: true,
      query: "周报",
      hasFilter: false,
      smartView: "completed",
    });
    expect(completed.text).toBe("没有匹配的已完成待办");
    expect(completed.detail).toBe("没有内容包含「周报」");
  });

  it("空列表由调用方单独处理，其余视图回退通用文案", () => {
    const all = listEmptyCopy({
      completedView: false,
      query: "",
      hasFilter: false,
      smartView: "all",
    });
    expect(all.text).toBe("没有符合条件的待办");
    expect(all.detail).toContain("切换视图或清除筛选条件");
    const completed = listEmptyCopy({
      completedView: true,
      query: "",
      hasFilter: false,
      smartView: "completed",
    });
    expect(completed.text).toBe("没有符合条件的已完成待办");
  });
});
