import { describe, expect, it } from "vitest";
import {
  buildQuickCaptureInput,
  createQuickCaptureDraft,
  quickCaptureCharCount,
  validateQuickCaptureDraft,
  type QuickCaptureDraft,
} from "./quickCapture";

const draft = (
  overrides: Partial<QuickCaptureDraft> = {},
): QuickCaptureDraft => ({
  ...createQuickCaptureDraft(),
  ...overrides,
});

describe("快速捕获草稿", () => {
  it("折叠时按字面量保存标题为无日期顶层待办，不解析自然语言", () => {
    const input = buildQuickCaptureInput(
      draft({ title: "  明天 15:00 !高 #工作  ", expanded: false }),
    );
    expect(input).toEqual({ title: "明天 15:00 !高 #工作" });
  });

  it("折叠时即使隐藏字段有内容或格式问题也只保存字面量标题", () => {
    const hidden = draft({
      title: "买牛奶",
      notes: "x".repeat(2100),
      plannedDate: "bad",
      dueDate: "bad",
      dueTime: "99:99",
      priority: 3,
      expanded: false,
    });
    expect(validateQuickCaptureDraft(hidden)).toEqual({});
    expect(buildQuickCaptureInput(hidden)).toEqual({ title: "买牛奶" });
  });

  it("展开后带上计划、截止、优先级和备注", () => {
    const input = buildQuickCaptureInput(
      draft({
        title: "  写周报  ",
        notes: "  汇总本周进展  ",
        plannedDate: "2026-12-09",
        dueDate: "2026-12-11",
        dueTime: "18:00",
        priority: 3,
        expanded: true,
      }),
    );
    expect(input).toEqual({
      title: "写周报",
      notes: "汇总本周进展",
      planned_date: "2026-12-09",
      due_date: "2026-12-11",
      due_time: "18:00",
      priority: 3,
    });
  });

  it("展开后留空的可选字段不出现在创建参数中", () => {
    expect(
      buildQuickCaptureInput(draft({ title: "收件箱", expanded: true })),
    ).toEqual({ title: "收件箱" });
    expect(
      buildQuickCaptureInput(
        draft({
          title: "无时间截止",
          dueDate: "2026-12-11",
          dueTime: "",
          expanded: true,
        }),
      ),
    ).toEqual({ title: "无时间截止", due_date: "2026-12-11" });
  });

  it("展开字段沿用标题、备注、日期与时间校验", () => {
    expect(validateQuickCaptureDraft(draft({ title: "   " })).title).toBe(
      "待办内容不能为空",
    );
    expect(
      validateQuickCaptureDraft(draft({ title: "标".repeat(201) })).title,
    ).toBe("待办内容最多 200 个字符");
    const errors = validateQuickCaptureDraft(
      draft({
        title: "校验",
        notes: "备".repeat(2001),
        plannedDate: "2026-02-30",
        dueDate: "2026-13-01",
        dueTime: "25:00",
        expanded: true,
      }),
    );
    expect(errors.notes).toBe("备注最多 2000 个字符");
    expect(errors.plannedDate).toBe("计划日期格式应为 YYYY-MM-DD");
    expect(errors.dueDate).toBe("截止日期格式应为 YYYY-MM-DD");
    expect(errors.dueTime).toBe("截止时间格式应为 HH:MM 或 HH:MM:SS");
    expect(
      buildQuickCaptureInput(
        draft({ title: "校验", expanded: true, dueTime: "18:00" }),
      ),
    ).toBeNull();
    expect(
      validateQuickCaptureDraft(
        draft({ title: "时间", dueDate: "", dueTime: "18:00", expanded: true }),
      ).dueTime,
    ).toBe("填写截止时间前请先选择截止日期");
  });

  it("字符计数按 Unicode 码点而不是 UTF-16 长度", () => {
    expect(quickCaptureCharCount("a😀中")).toBe(3);
    expect(quickCaptureCharCount("")).toBe(0);
  });
});
