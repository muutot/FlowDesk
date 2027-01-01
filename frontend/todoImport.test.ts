import { describe, expect, it } from "vitest";
import { previewTodoImportText } from "./todoImport";

const item = (id: string, parent_id: string | null = null) => ({
  id,
  title: id,
  parent_id,
});

describe("待办导入预览", () => {
  it("统计版本、顶层、子项与总数，不修改输入", () => {
    const items = [
      item("a"),
      item("a-child", "a"),
      item("b"),
      item("b-child", "b"),
      item("b-child-2", "b"),
    ];
    const text = JSON.stringify({ version: 6, items });
    expect(previewTodoImportText(text)).toEqual({
      version: 6,
      top_level: 2,
      children: 3,
      total: 5,
    });
    expect(items).toHaveLength(5);
  });

  it("多层子项一律计入子项数，只有无父项的计为顶层", () => {
    const items = [
      item("a"),
      item("a-child", "a"),
      item("a-grandchild", "a-child"),
      item("a-great-grandchild", "a-grandchild"),
    ];
    const preview = previewTodoImportText(
      JSON.stringify({ version: 6, items }),
    );
    expect(preview).toEqual({
      version: 6,
      top_level: 1,
      children: 3,
      total: 4,
    });
  });

  it("空清单与旧版本可以预览", () => {
    expect(previewTodoImportText('{"version":1,"items":[]}')).toEqual({
      version: 1,
      top_level: 0,
      children: 0,
      total: 0,
    });
    expect(previewTodoImportText('{"version":8,"items":[]}')).toEqual({
      version: 8,
      top_level: 0,
      children: 0,
      total: 0,
    });
    expect(previewTodoImportText('{"version":9,"items":[]}')).toEqual({
      version: 9,
      top_level: 0,
      children: 0,
      total: 0,
    });
    expect(previewTodoImportText('{"version":10,"items":[]}')).toEqual({
      version: 10,
      top_level: 0,
      children: 0,
      total: 0,
    });
  });

  it("当前导出的 v10 含 archived 与 planned_date 字段也能预览", () => {
    const items = [
      { ...item("a"), archived: false, planned_date: "2026-12-31" },
      { ...item("a-child", "a"), archived: true, planned_date: null },
      { ...item("b"), archived: true },
    ];
    expect(
      previewTodoImportText(JSON.stringify({ version: 10, items })),
    ).toEqual({
      version: 10,
      top_level: 2,
      children: 1,
      total: 3,
    });
  });

  it("非 JSON 与错误结构给出中文原因", () => {
    expect(() => previewTodoImportText("not json")).toThrow(
      "待办 JSON 文件解析失败",
    );
    expect(() => previewTodoImportText("[]")).toThrow("格式不正确");
    expect(() => previewTodoImportText('{"version":6}')).toThrow(
      "items 必须是数组",
    );
  });

  it("版本缺失、非整数或超出支持范围都被拒绝", () => {
    expect(() => previewTodoImportText('{"items":[]}')).toThrow("版本不支持");
    expect(() => previewTodoImportText('{"version":"6","items":[]}')).toThrow(
      "版本不支持",
    );
    expect(() => previewTodoImportText('{"version":1.5,"items":[]}')).toThrow(
      "版本不支持",
    );
    expect(() => previewTodoImportText('{"version":12,"items":[]}')).toThrow(
      "版本不支持",
    );
    expect(previewTodoImportText('{"version":11,"items":[]}')).toEqual({
      version: 11,
      top_level: 0,
      children: 0,
      total: 0,
    });
  });
});
