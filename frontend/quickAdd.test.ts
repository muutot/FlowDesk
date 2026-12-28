import { describe, expect, it } from "vitest";
import type { TodoInput } from "./types";
import {
  type QuickAddToken,
  formatQuickAddPreview,
  parseQuickAdd,
  quickAddToTodoInput,
} from "./quickAdd";
import {
  TODO_TAG_MAX,
  TODO_TAGS_MAX,
  formatDueLabel,
  validateDueDate,
  validateDueTime,
  validateTags,
  validateTodoTitle,
} from "./todos";

const now = new Date(2026, 11, 9, 10, 30); // Wednesday, local time

const ok = (raw: string) => {
  const result = parseQuickAdd(raw, now);
  if (!result.ok) throw new Error(`expected ok for ${raw}: ${result.error}`);
  return result;
};

describe("本地自然语言快速添加", () => {
  it("纯标题与空输入", () => {
    expect(ok("写周报").patch).toEqual({ title: "写周报" });
    expect(parseQuickAdd("明天", now)).toEqual({
      ok: false,
      error: "待办内容不能为空",
      preview: null,
    });
  });

  it("中英文相对日期", () => {
    for (const [text, date] of [
      ["今天", "2026-12-09"],
      ["今日", "2026-12-09"],
      ["tomorrow", "2026-12-10"],
      ["明天", "2026-12-10"],
      ["后天", "2026-12-11"],
    ] as const) {
      expect(ok(`${text} 写周报`).patch.due_date).toBe(date);
    }
  });

  it("星期与下周", () => {
    for (const [text, date] of [
      ["周三", "2026-12-09"],
      ["周五", "2026-12-11"],
      ["周一", "2026-12-14"],
      ["星期天", "2026-12-13"],
      ["下周一", "2026-12-14"],
      ["下周五", "2026-12-18"],
      ["Monday", "2026-12-14"],
    ] as const) {
      expect(ok(`${text} 写周报`).patch.due_date).toBe(date);
    }
  });

  it("绝对日期与无效日期保留在标题", () => {
    expect(ok("2026-12-20 演示").patch.due_date).toBe("2026-12-20");
    expect(ok("12-20 演示").patch.due_date).toBe("2026-12-20");
    expect(ok("01-15 演示").patch.due_date).toBe("2027-01-15");
    const invalid = ok("2026-02-30 演示");
    expect(invalid.patch.due_date).toBeUndefined();
    expect(invalid.patch.title).toContain("2026-02-30");
    expect(invalid.preview.warnings).toContain("日期无效，已保留在标题中");
  });

  it("中文时间与 24 小时时间", () => {
    for (const [text, time] of [
      ["15:00", "15:00"],
      ["下午3点", "15:00"],
      ["下午3点半", "15:30"],
      ["上午9点", "09:00"],
      ["晚上8点", "20:00"],
      ["中午12点", "12:00"],
      ["3pm", "15:00"],
      ["12am", "00:00"],
      ["15点", "15:00"],
    ] as const) {
      expect(ok(`${text} 写周报`).patch.due_time).toBe(time);
    }
    expect(ok("3点 写周报").preview.warnings).toContain(
      "未指定上午/下午，按 24 小时制解释",
    );
    const invalid = ok("24:00 写周报");
    expect(invalid.patch.due_time).toBeUndefined();
    expect(invalid.patch.title).toContain("24:00");
  });

  it("无空格中文与 am/pm 后缀不会被切片吞字或产生 NaN 时间", () => {
    expect(ok("9:30复盘").patch).toMatchObject({
      title: "复盘",
      due_time: "09:30",
    });
    expect(ok("9:00开会").patch).toMatchObject({
      title: "开会",
      due_time: "09:00",
    });
    expect(ok("1:30pm 复盘").patch).toMatchObject({
      title: "复盘",
      due_time: "13:30",
    });
    expect(ok("9:30-10:30 复盘").patch).toMatchObject({
      title: "10:30 复盘",
      due_time: "09:30",
    });
    expect(ok("12:15am 复盘").patch.due_time).toBe("00:15");
    expect(ok("12:15pm 复盘").patch.due_time).toBe("12:15");

    const invalid = ok("25:99x");
    expect(invalid.patch.due_time).toBeUndefined();
    expect(invalid.patch.title).toContain("25:99x");
    expect(invalid.preview.dueLabel).toBeNull();
    expect(ok("13pm 复盘").patch.due_time).toBeUndefined();
  });

  it("组合输入解析并清理标题", () => {
    for (const [text, date, time, title] of [
      ["明天 15:00 提交报告", "2026-12-10", "15:00", "提交报告"],
      ["明天下午3点提交", "2026-12-10", "15:00", "提交"],
      ["12-10 9:30 复盘", "2026-12-10", "09:30", "复盘"],
      ["买菜，明天", "2026-12-10", undefined, "买菜"],
      ["  明天   下午3点  写周报  !高  ", "2026-12-10", "15:00", "写周报"],
    ] as const) {
      const result = ok(text);
      expect(result.patch).toMatchObject({ title, due_date: date });
      if (time) expect(result.patch.due_time).toBe(time);
    }
  });

  it("优先级采用 TickTick 数字习惯，!1 为高", () => {
    for (const [text, priority] of [
      ["!高", 3],
      ["!!", 3],
      ["!1", 3],
      ["!high", 3],
      ["!中", 2],
      ["!2", 2],
      ["!低", 1],
      ["!3", 1],
    ] as const) {
      expect(ok(`写周报 ${text}`).patch.priority).toBe(priority);
    }
    expect(ok("写周报!").patch.priority).toBeUndefined();
    expect(ok("写周报!").patch.title).toBe("写周报!");
  });

  it("优先级标记要求词边界，不吞掉英文单词或数字后缀", () => {
    for (const [text, title] of [
      ["!highway 写周报", "!highway 写周报"],
      ["!lowest 写周报", "!lowest 写周报"],
      ["!10 写周报", "!10 写周报"],
      ["!1st 写周报", "!1st 写周报"],
    ] as const) {
      const result = ok(text);
      expect(result.patch.priority).toBeUndefined();
      expect(result.patch.title).toBe(title);
    }
    const comma = ok("!high, 写周报");
    expect(comma.patch.priority).toBe(3);
    expect(comma.patch.title).toBe("写周报");
    const suffix = ok("写周报!1");
    expect(suffix.patch.priority).toBe(3);
    expect(suffix.patch.title).toBe("写周报");
  });

  it("时间警告按目标日期判断而非一律按今天", () => {
    for (const [prefix, expected] of [
      ["今天", "时间已过，仍按今天设置"],
      ["今日", "时间已过，仍按今天设置"],
      ["today", "时间已过，仍按今天设置"],
      ["明天", null],
      ["明日", null],
      ["tomorrow", null],
      ["后天", null],
    ] as const) {
      const result = ok(`${prefix} 9:30 复盘`);
      if (expected) {
        expect(result.preview.warnings).toContain(expected);
        expect(result.preview.warnings).not.toContain("时间已过");
      } else {
        expect(result.preview.warnings).not.toContain("时间已过");
        expect(result.preview.warnings).not.toContain("时间已过，仍按今天设置");
      }
    }
    for (const text of ["明天 9:30 复盘", "12-10 9:30 复盘"]) {
      const result = ok(text);
      expect(result.preview.warnings).not.toContain("时间已过");
      expect(result.preview.warnings).not.toContain("时间已过，仍按今天设置");
    }
    const past = ok("2026-12-01 9:00 复盘");
    expect(past.patch.due_date).toBe("2026-12-01");
    expect(past.preview.warnings).toContain("时间已过");
    expect(past.preview.warnings).not.toContain("时间已过，仍按今天设置");
    const todayPast = ok("2026-12-09 9:00 复盘");
    expect(todayPast.preview.warnings).toContain("时间已过，仍按今天设置");
    const timeOnly = ok("9:30 复盘");
    expect(timeOnly.patch.due_date).toBe("2026-12-09");
    expect(timeOnly.preview.warnings).toContain("时间已过，仍按今天设置");
    const exactNow = ok("2026-12-09 10:30 复盘");
    expect(exactNow.preview.warnings).not.toContain("时间已过，仍按今天设置");
    const minuteBefore = ok("2026-12-09 10:29 复盘");
    expect(minuteBefore.preview.warnings).toContain("时间已过，仍按今天设置");
    const tomorrowSameClock = ok("2026-12-10 10:30 复盘");
    expect(tomorrowSameClock.preview.warnings).not.toContain("时间已过");
    expect(tomorrowSameClock.preview.warnings).not.toContain(
      "时间已过，仍按今天设置",
    );
  });

  it("标签去重并受后端规则约束", () => {
    expect(ok("写周报 #工作 #本周").patch.tags).toEqual(["工作", "本周"]);
    expect(ok("写周报 #工作#本周").patch.tags).toEqual(["工作", "本周"]);
    expect(ok("写周报 #Work #work").patch.tags).toEqual(["Work"]);
    const many = ok(
      `写周报 ${Array.from({ length: TODO_TAGS_MAX + 1 }, (_, i) => `#t${i + 1}`).join(" ")}`,
    );
    expect(many.patch.tags).toHaveLength(TODO_TAGS_MAX);
    expect(many.patch.title).toContain(`#t${TODO_TAGS_MAX + 1}`);
    expect(many.preview.warnings).toContain("标签超过 8 个");
    const long = ok(`写周报 #${"字".repeat(TODO_TAG_MAX + 1)}`);
    expect(long.patch.tags).toBeUndefined();
    expect(long.preview.warnings).toContain(
      "标签超过 24 个字符，已保留在标题中",
    );
  });

  it("重复规则从今天开始并写入现有规则", () => {
    for (const [text, rule] of [
      ["每天", "daily"],
      ["每日", "daily"],
      ["daily", "daily"],
      ["every day", "daily"],
      ["每周", "weekly"],
      ["weekly", "weekly"],
      ["每月", "monthly"],
      ["monthly", "monthly"],
    ] as const) {
      expect(ok(`${text} 写周报`).patch.repeat_rule).toBe(rule);
      expect(ok(`${text} 写周报`).patch.due_date).toBe("2026-12-09");
    }
    expect(ok("每周一 写周报").patch.due_date).toBe("2026-12-14");
    expect(ok("每年 写周报").patch.repeat_rule).toBeUndefined();
  });

  it("冲突标记只取第一个并给出提示", () => {
    const result = ok("明天 后天 15:00 16:00 !高 !低 写周报 #a #b");
    expect(result.patch.due_date).toBe("2026-12-10");
    expect(result.patch.due_time).toBe("15:00");
    expect(result.patch.priority).toBe(3);
    expect(result.patch.tags).toEqual(["a", "b"]);
    expect(result.patch.title).toBe("后天 16:00 !低 写周报");
    expect(result.preview.warnings).toContain("已忽略额外的日期");
    expect(result.preview.warnings).toContain("已忽略额外的时间");
    expect(result.preview.warnings).toContain("已忽略额外的优先级");
  });

  it("输出符合现有 TodoInput 与后端校验", () => {
    for (const text of [
      "明天下午3点提交 !高 #工作",
      "2026-12-20 20:00 演示 每月",
      "12-10 9:30 复盘 #a #b",
    ]) {
      const patch = ok(text).patch;
      const input: TodoInput = quickAddToTodoInput(patch);
      expect(
        Object.keys(input).every((key) => key in patch || key === "parent_id"),
      ).toBe(true);
      if (input.due_date) expect(validateDueDate(input.due_date)).toBeNull();
      if (input.due_time) expect(validateDueTime(input.due_time)).toBeNull();
      if (input.tags) expect(validateTags(input.tags)).toBeNull();
    }
  });

  it("预览使用规范标签并避免输出被消费的标记", () => {
    const result = ok("明天下午3点提交 !高 #工作 #本周");
    const preview = formatQuickAddPreview(result.preview);
    expect(preview).toContain("标题：提交");
    expect(preview).toContain("截止：明天 15:00");
    expect(preview).toContain("优先级：高");
    expect(preview).toContain("标签：#工作 #本周");
    expect(preview).not.toContain("明天下午3点提交");
  });

  it("预览截止标签与列表行使用同一套规则", () => {
    const result = ok("2026-12-20 20:00 演示");
    expect(result.preview.dueLabel).toBe(
      formatDueLabel(
        {
          id: "p",
          title: "p",
          notes: "",
          done: false,
          archived: false,
          created_at: "2026-12-09T10:00:00+08:00",
          done_at: null,
          due_date: "2026-12-20",
          due_time: "20:00",
          repeat_rule: null,
          duration_minutes: null,
          reminder_lead_seconds: null,
          priority: 0,
          tags: [],
          parent_id: null,
          progress: [],
        },
        now,
      ),
    );
  });
});

describe("快速添加识别结果可逐项取消", () => {
  const cancel = (raw: string, kind: QuickAddToken["kind"]) => {
    const first = parseQuickAdd(raw, now);
    if (!first.ok) throw new Error(`expected ok for ${raw}: ${first.error}`);
    const token = first.tokens.find((item) => item.kind === kind);
    if (!token) throw new Error(`missing ${kind} token for ${raw}`);
    const result = parseQuickAdd(raw, now, [token.id]);
    if (!result.ok)
      throw new Error(`expected ok after cancel: ${result.error}`);
    return result;
  };

  it("暴露识别片段及稳定 ID", () => {
    const result = ok("明天下午3点提交 !高 #工作");
    expect(result.tokens.map((token) => token.kind)).toEqual([
      "date",
      "time",
      "priority",
      "tag",
    ]);
    expect(
      result.tokens.every((token) => token.id.startsWith(`${token.kind}:`)),
    ).toBe(true);
    expect(result.tokens.every((token) => !token.cancelled)).toBe(true);
  });

  it("取消日期与时间后字段不再写入且原文回到标题", () => {
    const date = cancel("明天下午3点提交", "date");
    expect(date.patch.due_date).toBeUndefined();
    expect(date.patch.due_time).toBeUndefined();
    expect(date.patch.title).toBe("明天下午3点提交");
    expect(date.tokens.find((token) => token.kind === "date")?.cancelled).toBe(
      true,
    );
    expect(date.tokens.find((token) => token.kind === "time")?.cancelled).toBe(
      true,
    );
    expect(date.preview.dueLabel).toBeNull();
    expect(date.preview.warnings).not.toContain("已忽略额外的日期");
    expect(date.preview.warnings).toContain("缺少截止日期，时间已保留在标题中");

    const spaced = cancel("明天 15:00 提交报告", "date");
    expect(spaced.patch).toEqual({ title: "明天 15:00 提交报告" });
    expect(spaced.preview.dueLabel).toBeNull();

    const time = cancel("明天下午3点提交", "time");
    expect(time.patch.due_time).toBeUndefined();
    expect(time.patch.title).toContain("下午3点");
  });

  it("任意取消子集都不会产生无日期的 due_time 且预览与补丁一致", () => {
    for (const raw of [
      "明天下午3点提交 !高 #工作",
      "明天 15:00 复盘 #a",
      "每天 9:00 写周报",
    ]) {
      const first = parseQuickAdd(raw, now);
      if (!first.ok) throw new Error(`expected ok for ${raw}: ${first.error}`);
      const count = first.tokens.length;
      expect(count).toBeGreaterThan(0);
      for (let mask = 0; mask < 1 << count; mask++) {
        const cancelled = first.tokens
          .filter((_, index) => (mask & (1 << index)) !== 0)
          .map((token) => token.id);
        const result = parseQuickAdd(raw, now, cancelled);
        if (!result.ok)
          throw new Error(`expected ok for ${raw}: ${result.error}`);
        if (result.patch.due_time != null)
          expect(result.patch.due_date).toBeTruthy();
        if (result.patch.due_date)
          expect(result.preview.dueLabel).not.toBeNull();
        else expect(result.preview.dueLabel).toBeNull();
      }
    }
  });

  it("取消优先级与标签保留用户原始字形", () => {
    const priority = cancel("明天提交 ！高", "priority");
    expect(priority.patch.priority).toBeUndefined();
    expect(priority.patch.title).toContain("！高");
    expect(priority.patch.title).not.toContain("!高");

    const tag = cancel("写周报 #工作 #本周", "tag");
    expect(tag.patch.tags).toEqual(["本周"]);
    expect(tag.patch.title).toContain("#工作");
    expect(tag.patch.title).not.toContain("#本周");
  });

  it("取消每周一不会再次识别其中的周一", () => {
    const result = cancel("每周一开会", "repeat");
    expect(result.patch.repeat_rule).toBeUndefined();
    expect(result.patch.due_date).toBeUndefined();
    expect(result.patch.title).toBe("每周一开会");
    expect(result.preview.warnings).toEqual([]);
  });

  it("取消后仍遵守标题校验和 TodoInput 契约", () => {
    const first = parseQuickAdd("明天写周报 !高", now);
    if (!first.ok) throw new Error("expected ok before cancel");
    const result = parseQuickAdd(
      "明天写周报 !高",
      now,
      first.tokens.map((token) => token.id),
    );
    expect(result.ok).toBe(true);
    if (result.ok) {
      expect(result.patch.title).toContain("明天写周报");
      expect(result.patch.priority).toBeUndefined();
    }

    const patch = cancel("明天下午3点提交 !高 #工作", "tag").patch;
    const input: TodoInput = quickAddToTodoInput(patch);
    expect(validateTodoTitle(input.title)).toBeNull();
    expect(
      Object.keys(input).every((key) => key in patch || key === "parent_id"),
    ).toBe(true);
  });
});
