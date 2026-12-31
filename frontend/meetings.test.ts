import { describe, expect, it } from "vitest";
import {
  MEETING_SUMMARY_MAX,
  MEETING_TODO_LINKS_MAX,
  cleanMeetingTodoLinks,
  draftToMeetingInput,
  emptyMeetingDraft,
  firstMeetingOccurrences,
  firstOccurrenceDate,
  formatMeetingDateLabel,
  formatMeetingShortDate,
  isMeetingOccurrenceDate,
  linkedMeetingsForTodo,
  meetingCalendarTitle,
  meetingCalendarWindow,
  meetingCollapsePlan,
  meetingCollapseWarning,
  meetingDefaultOccurrenceDate,
  meetingDraftHasContent,
  meetingDurationLabel,
  meetingEditedOccurrenceWarning,
  meetingEndTimeLabel,
  meetingEventsForRange,
  meetingKind,
  meetingKindLabel,
  meetingMonthGrid,
  meetingOccurrenceData,
  meetingOccurrenceDates,
  meetingOccurrenceLabel,
  meetingOccurrenceOptions,
  meetingRepeatLabel,
  meetingTimeRange,
  meetingToDraft,
  meetingToInput,
  meetingTodoLinkState,
  meetingValidTodoIds,
  meetingVisibleRange,
  meetingWeekdayLabel,
  setMeetingTodoLink,
  setTodoLink,
  shiftMeetingAnchor,
  upcomingMeetingOccurrences,
  weekdayOfDate,
  type MeetingDraft,
} from "./meetings";
import type {
  MeetingItem,
  MeetingOccurrenceData,
  MeetingRepeat,
} from "./types";

function occurrence(
  location = "",
  notes = "",
  summary = "",
  todoIds: string[] = [],
): MeetingOccurrenceData {
  return { location, notes, summary, todo_ids: todoIds };
}

function meeting(overrides: Partial<MeetingItem> = {}): MeetingItem {
  return {
    id: "m1",
    title: "项目周会",
    date: "2026-12-17",
    start_time: "10:00",
    duration_minutes: 60,
    reminder_lead_seconds: null,
    repeat: "none",
    repeat_interval: 1,
    repeat_weekdays: [],
    repeat_until: null,
    occurrences: {},
    created_at: "2026-12-01T00:00:00Z",
    updated_at: "2026-12-01T00:00:00Z",
    ...overrides,
  };
}

function draft(overrides: Partial<MeetingDraft> = {}): MeetingDraft {
  return {
    title: "项目周会",
    date: "2026-12-17",
    occurrence_date: "",
    start_time: "10:00",
    duration_minutes: "60",
    lead: "",
    lead_unit: "second",
    location: "",
    notes: "",
    summary: "",
    repeat: "none",
    repeat_interval: "1",
    repeat_weekdays: [],
    repeat_until: "",
    todo_ids: [],
    ...overrides,
  };
}

function series(
  overrides: Partial<MeetingItem> & { repeat: MeetingRepeat },
): MeetingItem {
  return meeting(overrides);
}

describe("会议表单校验与规范化", () => {
  it("空草稿默认在当天 10:00 开始 60 分钟，并预选当天星期", () => {
    const now = new Date(2026, 11, 17, 9, 0);
    const result = emptyMeetingDraft(now);
    expect(result.date).toBe("2026-12-17");
    expect(result.occurrence_date).toBe("");
    expect(result.start_time).toBe("10:00");
    expect(result.duration_minutes).toBe("60");
    expect(result.lead).toBe("");
    expect(result.lead_unit).toBe("second");
    expect(result.repeat).toBe("none");
    expect(result.repeat_interval).toBe("1");
    expect(result.repeat_weekdays).toEqual([4]);
    expect(result.repeat_until).toBe("");
    expect(result.summary).toBe("");
    expect(result.todo_ids).toEqual([]);
  });

  it("裁剪字符串并规范化非周期会议", () => {
    const result = draftToMeetingInput(
      draft({
        title: "  项目周会  ",
        location: "  A 会议室 ",
        notes: "  同步进度 ",
        summary: "  结论  ",
        repeat: "none",
        repeat_interval: "5",
        repeat_weekdays: [1, 3],
        repeat_until: "2026-12-18",
      }),
    );
    expect(result).toEqual({
      ok: true,
      input: {
        title: "项目周会",
        date: "2026-12-17",
        start_time: "10:00",
        duration_minutes: 60,
        reminder_lead_seconds: null,
        repeat: "none",
        repeat_interval: 1,
        repeat_weekdays: [],
        repeat_until: null,
        occurrence_date: "2026-12-17",
        occurrence: {
          location: "A 会议室",
          notes: "同步进度",
          summary: "结论",
          todo_ids: [],
        },
      },
    });
  });

  it("校验会议总结长度上限", () => {
    expect(draftToMeetingInput(draft({ summary: "总".repeat(10001) }))).toEqual(
      { ok: false, error: "会议总结最多 10000 个字符" },
    );
    const atMax = draftToMeetingInput(
      draft({ summary: "总".repeat(MEETING_SUMMARY_MAX) }),
    );
    expect(atMax.ok).toBe(true);
    if (atMax.ok)
      expect(atMax.input.occurrence?.summary).toHaveLength(MEETING_SUMMARY_MAX);
  });

  it("周期草稿默认写入首次实际发生日，并保留显式指定的周期日期", () => {
    const defaulted = draftToMeetingInput(
      draft({
        date: "2026-12-17",
        repeat: "weekly",
        repeat_weekdays: [1],
      }),
    );
    expect(defaulted.ok).toBe(true);
    if (defaulted.ok)
      expect(defaulted.input.occurrence_date).toBe("2026-12-21");

    const explicit = draftToMeetingInput(
      draft({
        date: "2026-12-17",
        occurrence_date: "2026-12-28",
        repeat: "weekly",
        repeat_weekdays: [1],
      }),
    );
    expect(explicit.ok).toBe(true);
    if (explicit.ok) expect(explicit.input.occurrence_date).toBe("2026-12-28");

    expect(
      draftToMeetingInput(draft({ occurrence_date: "2026-13-01" })),
    ).toEqual({ ok: false, error: "会议周期日期格式应为 YYYY-MM-DD" });

    // 一次性会议的内容始终跟随会议日期，忽略残留的周期日期。
    const once = draftToMeetingInput(
      draft({ date: "2026-12-17", occurrence_date: "2026-12-25" }),
    );
    expect(once.ok).toBe(true);
    if (once.ok) expect(once.input.occurrence_date).toBe("2026-12-17");
  });

  it("标题按字符计数，空白标题与其他字段上限会报错", () => {
    const noTitle = draftToMeetingInput(draft({ title: "   " }));
    expect(noTitle).toEqual({ ok: false, error: "会议主题不能为空" });

    const longTitle = draftToMeetingInput(draft({ title: "会".repeat(201) }));
    expect(longTitle).toEqual({
      ok: false,
      error: "会议主题最多 200 个字符",
    });

    const paddedMax = draftToMeetingInput(
      draft({ title: "  " + "会".repeat(200) + "  " }),
    );
    expect(paddedMax.ok).toBe(true);

    expect(draftToMeetingInput(draft({ location: "地".repeat(201) }))).toEqual({
      ok: false,
      error: "地点最多 200 个字符",
    });
    expect(draftToMeetingInput(draft({ notes: "注".repeat(2001) }))).toEqual({
      ok: false,
      error: "备注最多 2000 个字符",
    });
  });

  it("拒绝非法日期、时间与时长", () => {
    expect(draftToMeetingInput(draft({ date: "2026-02-30" }))).toEqual({
      ok: false,
      error: "会议日期格式应为 YYYY-MM-DD",
    });
    expect(draftToMeetingInput(draft({ date: "2026-2-3" }))).toEqual({
      ok: false,
      error: "会议日期格式应为 YYYY-MM-DD",
    });
    for (const time of ["24:00", "9:00", "10:60", "10:00:00", ""]) {
      expect(draftToMeetingInput(draft({ start_time: time }))).toEqual({
        ok: false,
        error: "开始时间格式应为 HH:MM",
      });
    }
    for (const duration of ["0", "1441", "-5", "1.5", "abc", ""]) {
      expect(
        draftToMeetingInput(draft({ duration_minutes: duration })),
      ).toEqual({ ok: false, error: "会议时长必须是 1 到 1440 分钟的整数" });
    }
    for (const duration of ["1", "1440", " 90 "]) {
      const result = draftToMeetingInput(draft({ duration_minutes: duration }));
      expect(result.ok).toBe(true);
    }
  });

  it("校验重复间隔、每周日期与结束日期", () => {
    expect(
      draftToMeetingInput(draft({ repeat: "daily", repeat_interval: "0" })),
    ).toEqual({ ok: false, error: "重复间隔必须是 1 到 99 的整数" });
    expect(
      draftToMeetingInput(draft({ repeat: "daily", repeat_interval: "100" })),
    ).toEqual({ ok: false, error: "重复间隔必须是 1 到 99 的整数" });
    expect(
      draftToMeetingInput(draft({ repeat: "weekly", repeat_weekdays: [] })),
    ).toEqual({ ok: false, error: "每周重复至少选择一天" });
    expect(
      draftToMeetingInput(draft({ repeat: "weekly", repeat_weekdays: [0] })),
    ).toEqual({ ok: false, error: "每周重复日期必须是周一到周日" });
    expect(
      draftToMeetingInput(
        draft({ repeat: "daily", repeat_until: "2026-13-01" }),
      ),
    ).toEqual({ ok: false, error: "结束日期格式应为 YYYY-MM-DD" });
    expect(
      draftToMeetingInput(
        draft({ repeat: "daily", repeat_until: "2026-12-16" }),
      ),
    ).toEqual({ ok: false, error: "结束日期不能早于会议日期" });
  });

  it("每周会议去重排序，并拒绝结束日期早于首次发生日", () => {
    const sorted = draftToMeetingInput(
      draft({
        repeat: "weekly",
        repeat_interval: "2",
        repeat_weekdays: [5, 1, 5],
        repeat_until: "2026-12-25",
      }),
    );
    expect(sorted.ok).toBe(true);
    if (sorted.ok) {
      expect(sorted.input.repeat_weekdays).toEqual([1, 5]);
      expect(sorted.input.repeat_interval).toBe(2);
      expect(sorted.input.repeat_until).toBe("2026-12-25");
    }

    // 2026-12-17 是周四；只选周一，下一次是 12-21。
    const tooEarly = draftToMeetingInput(
      draft({
        date: "2026-12-17",
        repeat: "weekly",
        repeat_weekdays: [1],
        repeat_until: "2026-12-18",
      }),
    );
    expect(tooEarly).toEqual({
      ok: false,
      error: "结束日期前没有符合条件的会议日期",
    });
    const exact = draftToMeetingInput(
      draft({
        date: "2026-12-17",
        repeat: "weekly",
        repeat_weekdays: [1],
        repeat_until: "2026-12-21",
      }),
    );
    expect(exact.ok).toBe(true);
  });

  it("编辑草稿往返保留原值", () => {
    const item = meeting({
      title: "评审",
      duration_minutes: 90,
      repeat: "weekly",
      repeat_interval: 2,
      repeat_weekdays: [1, 4],
      repeat_until: "2027-01-31",
      occurrences: {
        "2026-12-17": occurrence("3F", "备注", "总结", ["t1", "t2"]),
      },
    });
    expect(meetingToDraft(item)).toEqual({
      title: "评审",
      date: "2026-12-17",
      occurrence_date: "2026-12-17",
      start_time: "10:00",
      duration_minutes: "90",
      lead: "",
      lead_unit: "second",
      location: "3F",
      notes: "备注",
      summary: "总结",
      repeat: "weekly",
      repeat_interval: "2",
      repeat_weekdays: [1, 4],
      repeat_until: "2027-01-31",
      todo_ids: ["t1", "t2"],
    });
    const input = draftToMeetingInput(draft({ todo_ids: ["t1", "t2"] }));
    expect(input.ok).toBe(true);
    if (input.ok)
      expect(input.input.occurrence?.todo_ids).toEqual(["t1", "t2"]);
  });

  it("meetingToDraft / meetingToInput 按周期日期读取内容，默认取首次实际发生日", () => {
    // 周四锚点只选周一：锚点不是发生日，首次实际发生日是 12-21。
    const item = meeting({
      id: "weekly",
      repeat: "weekly",
      date: "2026-12-17",
      repeat_interval: 1,
      repeat_weekdays: [1],
      occurrences: {
        "2026-12-21": occurrence("A", "第一周", "总结一", ["t1"]),
        "2026-12-28": occurrence("B", "", "总结二"),
      },
    });
    expect(meetingDefaultOccurrenceDate(item)).toBe("2026-12-21");
    expect(meetingToDraft(item)).toMatchObject({
      occurrence_date: "2026-12-21",
      location: "A",
      notes: "第一周",
      summary: "总结一",
      todo_ids: ["t1"],
    });
    expect(meetingToDraft(item, "2026-12-28")).toMatchObject({
      occurrence_date: "2026-12-28",
      location: "B",
      notes: "",
      summary: "总结二",
      todo_ids: [],
    });
    // 没有内容的周期日期读到空内容，而不是其他日期的内容。
    expect(meetingToDraft(item, "2027-01-04")).toMatchObject({
      occurrence_date: "2027-01-04",
      location: "",
      notes: "",
      summary: "",
      todo_ids: [],
    });
    expect(meetingToInput(item)).toMatchObject({
      occurrence_date: "2026-12-21",
      occurrence: occurrence("A", "第一周", "总结一", ["t1"]),
    });
    expect(meetingToInput(item, "2026-12-28")).toMatchObject({
      occurrence_date: "2026-12-28",
      occurrence: occurrence("B", "", "总结二"),
    });
    // 一次性会议始终读取自身日期的内容。
    const once = meeting({
      id: "once",
      date: "2026-12-17",
      occurrences: { "2026-12-17": occurrence("3F", "备注", "总结", ["t9"]) },
    });
    expect(meetingDefaultOccurrenceDate(once)).toBe("2026-12-17");
    expect(meetingToDraft(once, "2026-12-25")).toMatchObject({
      date: "2026-12-17",
      occurrence_date: "",
      location: "3F",
      notes: "备注",
      summary: "总结",
      todo_ids: ["t9"],
    });
    expect(meetingToInput(once, "2026-12-25")).toMatchObject({
      occurrence_date: null,
      occurrence: occurrence("3F", "备注", "总结", ["t9"]),
    });
  });

  it("会议级提前提醒留空跟随全局，支持秒/分钟/小时/天并限制 1 天", () => {
    const empty = draftToMeetingInput(draft());
    expect(empty).toMatchObject({
      ok: true,
      input: { reminder_lead_seconds: null },
    });
    expect(draftToMeetingInput(draft({ lead: "   " }))).toMatchObject({
      ok: true,
      input: { reminder_lead_seconds: null },
    });

    const cases = [
      ["0", "second", 0],
      ["30", "second", 30],
      ["15", "minute", 900],
      ["2", "hour", 7200],
      ["1", "day", 86400],
      [" 30 ", "minute", 1800],
      ["1.5", "hour", 5400],
    ] as const;
    for (const [lead, lead_unit, seconds] of cases) {
      expect(draftToMeetingInput(draft({ lead, lead_unit }))).toMatchObject({
        ok: true,
        input: { reminder_lead_seconds: seconds },
      });
    }
    for (const [lead, lead_unit] of [
      ["-1", "second"],
      ["abc", "second"],
      ["86401", "second"],
      ["2", "day"],
    ] as const) {
      expect(draftToMeetingInput(draft({ lead, lead_unit }))).toEqual({
        ok: false,
        error: "提前提醒不能超过 1 天",
      });
    }
  });

  it("meetingToDraft / meetingToInput 往返保留会议级提前提醒", () => {
    for (const [seconds, lead, lead_unit] of [
      [null, "", "second"],
      [0, "0", "second"],
      [900, "15", "minute"],
      [86400, "1", "day"],
    ] as const) {
      const item = meeting({ reminder_lead_seconds: seconds });
      expect(meetingToDraft(item)).toMatchObject({ lead, lead_unit });
      expect(meetingToInput(item).reminder_lead_seconds).toBe(seconds);
    }
  });

  it("校验并清理关联待办 ID，限制最多 50 条", () => {
    const cleaned = draftToMeetingInput(
      draft({ todo_ids: [" t1 ", "t2", "t1", "t2"] }),
    );
    expect(cleaned.ok).toBe(true);
    if (cleaned.ok)
      expect(cleaned.input.occurrence?.todo_ids).toEqual(["t1", "t2"]);

    expect(draftToMeetingInput(draft({ todo_ids: [" "] }))).toEqual({
      ok: false,
      error: "待办 ID 不能为空且最多 128 个字符",
    });
    expect(draftToMeetingInput(draft({ todo_ids: ["t".repeat(129)] }))).toEqual(
      { ok: false, error: "待办 ID 不能为空且最多 128 个字符" },
    );
    const tooMany = Array.from(
      { length: MEETING_TODO_LINKS_MAX + 1 },
      (_, index) => `t${index}`,
    );
    expect(draftToMeetingInput(draft({ todo_ids: tooMany }))).toEqual({
      ok: false,
      error: "单次会议最多关联 50 条待办",
    });
    // Duplicates do not count toward the 50-link cap.
    const atCap = Array.from(
      { length: MEETING_TODO_LINKS_MAX },
      (_, index) => `t${index}`,
    );
    const atCapResult = draftToMeetingInput(
      draft({ todo_ids: [...atCap, ...atCap] }),
    );
    expect(atCapResult.ok).toBe(true);
    if (atCapResult.ok)
      expect(atCapResult.input.occurrence?.todo_ids).toHaveLength(50);
  });
});

describe("待办与会议双向关联", () => {
  it("meetingToInput 保留全部字段并复制数组", () => {
    const item = meeting({
      title: "评审",
      reminder_lead_seconds: 900,
      repeat: "weekly",
      repeat_interval: 2,
      repeat_weekdays: [1, 4],
      repeat_until: "2027-01-31",
      occurrences: {
        "2026-12-17": occurrence("3F", "备注", "总结", ["t1", "t2"]),
      },
    });
    const input = meetingToInput(item);
    expect(input).toEqual({
      title: "评审",
      date: "2026-12-17",
      start_time: "10:00",
      duration_minutes: 60,
      reminder_lead_seconds: 900,
      repeat: "weekly",
      repeat_interval: 2,
      repeat_weekdays: [1, 4],
      repeat_until: "2027-01-31",
      occurrence_date: "2026-12-17",
      occurrence: {
        location: "3F",
        notes: "备注",
        summary: "总结",
        todo_ids: ["t1", "t2"],
      },
    });
    input.repeat_weekdays?.push(6);
    input.occurrence?.todo_ids?.push("t3");
    expect(item.repeat_weekdays).toEqual([1, 4]);
    expect(item.occurrences["2026-12-17"].todo_ids).toEqual(["t1", "t2"]);
  });

  it("setTodoLink / setMeetingTodoLink 增加或移除关联且不重复", () => {
    expect(setTodoLink(["t1"], "t2", true)).toEqual(["t1", "t2"]);
    expect(setTodoLink(["t1", "t2"], "t1", true)).toEqual(["t2", "t1"]);
    expect(setTodoLink(["t1", "t2"], "t1", false)).toEqual(["t2"]);
    expect(setTodoLink(["t2"], "t1", false)).toEqual(["t2"]);

    const item = meeting({
      id: "m1",
      reminder_lead_seconds: 600,
      occurrences: { "2026-12-17": occurrence("A", "N", "S", ["t1"]) },
    });
    const linked = setMeetingTodoLink(item, "2026-12-17", "t2", true);
    expect(linked.occurrence_date).toBeNull();
    expect(linked.reminder_lead_seconds).toBe(600);
    expect(linked.occurrence).toEqual(occurrence("A", "N", "S", ["t1", "t2"]));
    const unlinked = setMeetingTodoLink(item, "2026-12-17", "t1", false);
    expect(unlinked.occurrence?.todo_ids).toEqual([]);
    expect(unlinked.occurrence?.summary).toBe("S");
    expect(unlinked.reminder_lead_seconds).toBe(600);
    expect(unlinked.title).toBe(item.title);
    expect(unlinked.date).toBe(item.date);
    const cleaned = cleanMeetingTodoLinks(item, "2026-12-17", ["t1"]);
    expect(cleaned.reminder_lead_seconds).toBe(600);
    expect(cleaned.occurrence?.todo_ids).toEqual(["t1"]);
  });

  it("setMeetingTodoLink 只修改指定周期日期的关联，不影响同系列其他日期", () => {
    const weekly = meeting({
      id: "w",
      repeat: "weekly",
      date: "2026-12-17",
      repeat_interval: 1,
      repeat_weekdays: [4],
      occurrences: {
        "2026-12-17": occurrence("A", "", "S1", ["t1"]),
        "2026-12-24": occurrence("B", "", "S2"),
      },
    });
    const linked = setMeetingTodoLink(weekly, "2026-12-24", "t9", true);
    expect(linked.occurrence_date).toBe("2026-12-24");
    expect(linked.occurrence).toEqual(occurrence("B", "", "S2", ["t9"]));
    expect(weekly.occurrences["2026-12-24"].todo_ids).toEqual([]);

    const unlinked = setMeetingTodoLink(weekly, "2026-12-17", "t1", false);
    expect(unlinked.occurrence_date).toBe("2026-12-17");
    // 取消关联只清空 todo_ids，该日期的地点/备注/总结保持不变。
    expect(unlinked.occurrence).toEqual(occurrence("A", "", "S1"));
    expect(unlinked.occurrence?.todo_ids).toEqual([]);
  });

  it("linkedMeetingsForTodo 按周期日期反向推导且兼容缺失字段", () => {
    const a = meeting({
      id: "a",
      occurrences: { "2026-12-17": occurrence("", "", "", ["t1"]) },
    });
    const b = meeting({
      id: "b",
      occurrences: {
        "2026-12-20": occurrence("", "", "", ["t1"]),
        "2026-12-18": occurrence("", "", "", ["t2", "t1"]),
      },
    });
    const c = meeting({ id: "c", occurrences: {} });
    expect(
      linkedMeetingsForTodo([a, b, c], "t1").map(
        (entry) => `${entry.meeting.id}::${entry.occurrenceDate}`,
      ),
    ).toEqual(["a::2026-12-17", "b::2026-12-18", "b::2026-12-20"]);
    expect(linkedMeetingsForTodo([a, b, c], "missing")).toEqual([]);
    const legacy = meeting({ id: "legacy" });
    delete (legacy as Partial<MeetingItem>).occurrences;
    expect(linkedMeetingsForTodo([legacy], "t1")).toEqual([]);
    expect(
      setMeetingTodoLink(legacy, "2026-12-17", "t1", true).occurrence?.todo_ids,
    ).toEqual(["t1"]);
  });

  it("meetingTodoLinkState 只统计有效关联，setMeetingTodoLink 在保存前清理失效 id", () => {
    const known = Array.from({ length: 45 }, (_, index) => `t${index + 1}`);
    const stale = Array.from({ length: 5 }, (_, index) => `gone-${index + 1}`);
    const stored = [...known, ...stale];
    const knownSet = new Set([...known, "new-todo"]);
    expect(meetingValidTodoIds(stored, knownSet)).toEqual(known);
    expect(meetingTodoLinkState(stored, knownSet)).toEqual({
      valid: known,
      stale,
      atLimit: false,
    });

    const item = meeting({
      id: "m1",
      occurrences: { "2026-12-17": occurrence("A", "N", "S", stored) },
    });
    const linked = setMeetingTodoLink(
      item,
      "2026-12-17",
      "new-todo",
      true,
      knownSet,
    );
    expect(linked.occurrence?.todo_ids).toEqual([...known, "new-todo"]);
    expect(linked.occurrence?.location).toBe("A");
    expect(linked.occurrence?.summary).toBe("S");
    const cleaned = cleanMeetingTodoLinks(item, "2026-12-17", knownSet);
    expect(cleaned.occurrence?.todo_ids).toEqual(known);
    expect(cleaned.occurrence?.notes).toBe("N");
  });

  it("有效关联已满 50 条时仍视为超限并拒绝新增", () => {
    const full = Array.from(
      { length: MEETING_TODO_LINKS_MAX },
      (_, index) => `t${index + 1}`,
    );
    const known = new Set([...full, "t-extra"]);
    expect(meetingValidTodoIds(full, known)).toHaveLength(
      MEETING_TODO_LINKS_MAX,
    );
    expect(meetingTodoLinkState(full, known).atLimit).toBe(true);
    const item = meeting({
      id: "full",
      occurrences: { "2026-12-17": occurrence("", "", "", full) },
    });
    expect(() =>
      setMeetingTodoLink(item, "2026-12-17", "t-extra", true, known),
    ).toThrow(`单次会议最多关联 ${MEETING_TODO_LINKS_MAX} 条待办`);
    expect(
      setMeetingTodoLink(item, "2026-12-17", "t1", false, known).occurrence
        ?.todo_ids,
    ).toHaveLength(MEETING_TODO_LINKS_MAX - 1);
  });
});

describe("日期与周期展开", () => {
  it("星期计算符合周一到周日编号", () => {
    expect(weekdayOfDate("2026-12-14")).toBe(1);
    expect(weekdayOfDate("2026-12-17")).toBe(4);
    expect(weekdayOfDate("2026-12-20")).toBe(7);
    expect(meetingWeekdayLabel("2026-12-20")).toBe("周日");
  });

  it("首次发生日按锚点所在周的重复间隔对齐", () => {
    expect(firstOccurrenceDate("2026-12-17", "none", 1, [])).toBe("2026-12-17");
    expect(firstOccurrenceDate("2026-12-17", "daily", 5, [])).toBe(
      "2026-12-17",
    );
    expect(firstOccurrenceDate("2026-12-17", "monthly", 2, [])).toBe(
      "2026-12-17",
    );
    // 周四锚点只选周一：本周一已过，下一次在本周 + 间隔周。
    expect(firstOccurrenceDate("2026-12-17", "weekly", 1, [1])).toBe(
      "2026-12-21",
    );
    expect(firstOccurrenceDate("2026-12-17", "weekly", 2, [1])).toBe(
      "2026-12-28",
    );
    expect(firstOccurrenceDate("2026-12-17", "weekly", 2, [4])).toBe(
      "2026-12-17",
    );
    expect(firstOccurrenceDate("2026-12-17", "weekly", 1, [5])).toBe(
      "2026-12-18",
    );
    expect(firstOccurrenceDate("2026-12-17", "weekly", 1, [])).toBeNull();
  });

  it("首次发生日跨 0-99 年不偏移，并在 9999 年末返回 null", () => {
    expect(weekdayOfDate("0100-01-01")).toBe(5);
    expect(firstOccurrenceDate("0100-01-01", "weekly", 1, [1])).toBe(
      "0100-01-04",
    );
    expect(firstOccurrenceDate("9999-12-31", "weekly", 1, [1])).toBeNull();
    expect(firstOccurrenceDate("9999-12-31", "weekly", 1, [5])).toBe(
      "9999-12-31",
    );
    expect(
      meetingOccurrenceDates(
        series({ repeat: "daily", date: "0099-12-28" }),
        "0099-12-28",
        "0100-01-02",
      ),
    ).toEqual([
      "0099-12-28",
      "0099-12-29",
      "0099-12-30",
      "0099-12-31",
      "0100-01-01",
      "0100-01-02",
    ]);
  });

  it("0001 年与 0-99 年的发生时间保留真实年份", () => {
    const now = new Date(0);
    now.setFullYear(1, 0, 1);
    now.setHours(9, 0, 0, 0);
    const once = series({
      repeat: "none",
      date: "0001-01-01",
      start_time: "10:00",
      duration_minutes: 60,
    });
    const upcoming = upcomingMeetingOccurrences(once, now);
    expect(upcoming.map((entry) => entry.date)).toEqual(["0001-01-01"]);
    expect(upcoming[0].start.getFullYear()).toBe(1);
    expect(upcoming[0].start.getMonth()).toBe(0);
    expect(upcoming[0].start.getDate()).toBe(1);
    expect(upcoming[0].start.getHours()).toBe(10);
    expect(upcoming[0].end.getHours()).toBe(11);

    const lowYear = firstMeetingOccurrences(
      {
        date: "0099-12-31",
        start_time: "10:00",
        duration_minutes: 60,
        repeat: "daily",
        repeat_interval: 1,
        repeat_weekdays: [],
        repeat_until: null,
      },
      2,
    );
    expect(lowYear.map((entry) => entry.date)).toEqual([
      "0099-12-31",
      "0100-01-01",
    ]);
    expect(lowYear[0].start.getFullYear()).toBe(99);
    expect(lowYear[1].start.getFullYear()).toBe(100);
  });

  it("9999-12-31 的日/周/月周期快速结束，不生成五位年份", () => {
    const daily = series({ repeat: "daily", date: "9999-12-31" });
    expect(meetingOccurrenceDates(daily, "9999-12-01", "9999-12-31")).toEqual([
      "9999-12-31",
    ]);
    expect(
      firstMeetingOccurrences({
        date: "9999-12-31",
        start_time: "10:00",
        duration_minutes: 60,
        repeat: "daily",
        repeat_interval: 1,
        repeat_weekdays: [],
        repeat_until: null,
      }).map((entry) => entry.date),
    ).toEqual(["9999-12-31"]);

    const weeklyFriday = series({
      repeat: "weekly",
      date: "9999-12-31",
      repeat_weekdays: [5],
    });
    expect(
      meetingOccurrenceDates(weeklyFriday, "9999-12-01", "9999-12-31"),
    ).toEqual(["9999-12-31"]);

    const weeklyMonday = series({
      repeat: "weekly",
      date: "9999-12-31",
      repeat_weekdays: [1],
    });
    expect(
      meetingOccurrenceDates(weeklyMonday, "9999-12-01", "9999-12-31"),
    ).toEqual([]);
    expect(
      firstMeetingOccurrences({
        date: "9999-12-31",
        start_time: "10:00",
        duration_minutes: 60,
        repeat: "weekly",
        repeat_interval: 1,
        repeat_weekdays: [1],
        repeat_until: null,
      }),
    ).toEqual([]);

    const monthly = series({ repeat: "monthly", date: "9999-12-31" });
    expect(meetingOccurrenceDates(monthly, "9999-12-01", "9999-12-31")).toEqual(
      ["9999-12-31"],
    );
  });

  it("每周重复没有合法首 occurrence 时草稿校验报错", () => {
    expect(
      draftToMeetingInput(
        draft({
          date: "9999-12-31",
          repeat: "weekly",
          repeat_weekdays: [1],
        }),
      ),
    ).toEqual({ ok: false, error: "结束日期前没有符合条件的会议日期" });
    expect(
      draftToMeetingInput(
        draft({
          date: "9999-12-31",
          occurrence_date: "9999-12-31",
          repeat: "weekly",
          repeat_weekdays: [1],
        }),
      ),
    ).toEqual({ ok: false, error: "结束日期前没有符合条件的会议日期" });
  });

  it("一次性会议只落在锚点当天", () => {
    const spec = series({ repeat: "none", date: "2026-12-17" });
    expect(meetingOccurrenceDates(spec, "2026-12-01", "2026-12-31")).toEqual([
      "2026-12-17",
    ]);
    expect(meetingOccurrenceDates(spec, "2026-12-18", "2026-12-31")).toEqual(
      [],
    );
  });

  it("每天重复支持间隔与中途开始的范围", () => {
    const spec = series({
      repeat: "daily",
      date: "2026-12-17",
      repeat_interval: 3,
    });
    expect(meetingOccurrenceDates(spec, "2026-12-15", "2026-12-28")).toEqual([
      "2026-12-17",
      "2026-12-20",
      "2026-12-23",
      "2026-12-26",
    ]);
    expect(meetingOccurrenceDates(spec, "2026-12-19", "2026-12-28")).toEqual([
      "2026-12-20",
      "2026-12-23",
      "2026-12-26",
    ]);
  });

  it("每周重复按锚点周对齐间隔，并跳过锚点之前的日期", () => {
    const spec = series({
      repeat: "weekly",
      date: "2026-12-17",
      repeat_interval: 2,
      repeat_weekdays: [1, 4],
    });
    // 第 0 周：周一 12-14 在锚点前跳过，周四 12-17 保留；第 2 周：12-28、12-31。
    expect(meetingOccurrenceDates(spec, "2026-12-14", "2027-01-05")).toEqual([
      "2026-12-17",
      "2026-12-28",
      "2026-12-31",
    ]);

    const sundayAnchor = series({
      repeat: "weekly",
      date: "2026-12-20",
      repeat_interval: 1,
      repeat_weekdays: [1, 7],
    });
    expect(
      meetingOccurrenceDates(sundayAnchor, "2026-12-14", "2026-12-27"),
    ).toEqual(["2026-12-20", "2026-12-21", "2026-12-27"]);
  });

  it("每月重复保留原始锚点日，短月取当月最后一天", () => {
    const monthEnd = series({
      repeat: "monthly",
      date: "2026-01-31",
      repeat_interval: 1,
    });
    expect(
      meetingOccurrenceDates(monthEnd, "2026-01-01", "2026-05-31"),
    ).toEqual([
      "2026-01-31",
      "2026-02-28",
      "2026-03-31",
      "2026-04-30",
      "2026-05-31",
    ]);
    expect(
      meetingOccurrenceDates(monthEnd, "2026-03-01", "2026-04-30"),
    ).toEqual(["2026-03-31", "2026-04-30"]);

    const leap = series({
      repeat: "monthly",
      date: "2024-01-31",
      repeat_interval: 1,
    });
    expect(meetingOccurrenceDates(leap, "2024-02-01", "2024-03-31")).toEqual([
      "2024-02-29",
      "2024-03-31",
    ]);

    const everyOther = series({
      repeat: "monthly",
      date: "2026-01-31",
      repeat_interval: 2,
    });
    expect(
      meetingOccurrenceDates(everyOther, "2026-01-01", "2026-06-30"),
    ).toEqual(["2026-01-31", "2026-03-31", "2026-05-31"]);
  });

  it("结束日期包含当天，并支持数量上限", () => {
    const spec = series({
      repeat: "daily",
      date: "2026-12-14",
      repeat_until: "2026-12-16",
    });
    expect(meetingOccurrenceDates(spec, "2026-12-01", "2026-12-31")).toEqual([
      "2026-12-14",
      "2026-12-15",
      "2026-12-16",
    ]);
    expect(
      meetingOccurrenceDates(
        series({ repeat: "daily", date: "2026-12-14" }),
        "2026-12-14",
        "2026-12-31",
        2,
      ),
    ).toEqual(["2026-12-14", "2026-12-15"]);
  });

  it("编辑预览从锚点日期开始，即使开始时间已经过去", () => {
    const result = firstMeetingOccurrences(
      {
        date: "2026-12-10",
        start_time: "10:00",
        duration_minutes: 60,
        repeat: "daily",
        repeat_interval: 1,
        repeat_weekdays: [],
        repeat_until: null,
      },
      3,
      new Date(2026, 11, 17, 12, 0),
    );
    expect(result.map((entry) => entry.date)).toEqual([
      "2026-12-10",
      "2026-12-11",
      "2026-12-12",
    ]);
    expect(result.every((entry) => !entry.active)).toBe(true);
  });
});

describe("进行中、下一次与已结束判断", () => {
  it("进行中按本地开始/结束时间判断，并包含跨午夜会议", () => {
    const item = series({
      repeat: "daily",
      date: "2026-12-10",
      start_time: "10:00",
      duration_minutes: 60,
    });
    const activeNow = new Date(2026, 11, 17, 10, 30);
    const active = upcomingMeetingOccurrences(item, activeNow);
    expect(active[0].date).toBe("2026-12-17");
    expect(active[0].active).toBe(true);
    expect(active.map((entry) => entry.date)).toEqual([
      "2026-12-17",
      "2026-12-18",
      "2026-12-19",
    ]);

    const after = upcomingMeetingOccurrences(
      item,
      new Date(2026, 11, 17, 11, 0),
    );
    expect(after[0].date).toBe("2026-12-18");
    expect(after[0].active).toBe(false);

    const night = series({
      repeat: "none",
      date: "2026-12-16",
      start_time: "23:30",
      duration_minutes: 90,
    });
    const midnight = upcomingMeetingOccurrences(
      night,
      new Date(2026, 11, 17, 0, 30),
    );
    expect(midnight).toHaveLength(1);
    expect(midnight[0].date).toBe("2026-12-16");
    expect(midnight[0].active).toBe(true);
    expect(
      upcomingMeetingOccurrences(night, new Date(2026, 11, 17, 1, 0)),
    ).toEqual([]);
  });

  it("已结束系列不返回下一次", () => {
    const ended = series({
      repeat: "none",
      date: "2026-12-01",
      start_time: "09:00",
      duration_minutes: 30,
    });
    expect(
      upcomingMeetingOccurrences(ended, new Date(2026, 11, 17, 9, 0)),
    ).toEqual([]);
  });
});

describe("日历窗口、分桶与文案", () => {
  it("日/周/月窗口把日期落在周一开头", () => {
    expect(meetingCalendarWindow("day", "2026-12-17")).toEqual({
      start: "2026-12-17",
      end: "2026-12-17",
    });
    expect(meetingCalendarWindow("week", "2026-12-17")).toEqual({
      start: "2026-12-14",
      end: "2026-12-20",
    });
    expect(meetingCalendarWindow("month", "2026-12-17")).toEqual({
      start: "2026-12-01",
      end: "2026-12-31",
    });
  });

  it("翻页保留月内日期，短月自动收敛到月末", () => {
    expect(shiftMeetingAnchor("day", "2026-12-31", 1)).toBe("2027-01-01");
    expect(shiftMeetingAnchor("day", "2026-12-14", -1)).toBe("2026-12-13");
    expect(shiftMeetingAnchor("week", "2026-12-17", 1)).toBe("2026-12-24");
    expect(shiftMeetingAnchor("week", "2026-12-17", -1)).toBe("2026-12-10");
    expect(shiftMeetingAnchor("month", "2026-12-31", 1)).toBe("2027-01-31");
    expect(shiftMeetingAnchor("month", "2026-01-31", 1)).toBe("2026-02-28");
    expect(shiftMeetingAnchor("month", "2024-01-31", 1)).toBe("2024-02-29");
    expect(shiftMeetingAnchor("month", "2026-03-31", -1)).toBe("2026-02-28");
    expect(shiftMeetingAnchor("month", "2026-12-15", 1)).toBe("2027-01-15");
  });

  it("翻页在 0001..9999 边界钳制", () => {
    expect(shiftMeetingAnchor("day", "0001-01-01", -1)).toBe("0001-01-01");
    expect(shiftMeetingAnchor("week", "0001-01-01", -1)).toBe("0001-01-01");
    expect(shiftMeetingAnchor("month", "0001-01-15", -1)).toBe("0001-01-01");
    expect(shiftMeetingAnchor("month", "0001-01-15", 0)).toBe("0001-01-15");
    expect(shiftMeetingAnchor("day", "9999-12-31", 1)).toBe("9999-12-31");
    expect(shiftMeetingAnchor("week", "9999-12-31", 1)).toBe("9999-12-31");
    expect(shiftMeetingAnchor("month", "9999-12-15", 1)).toBe("9999-12-31");
    expect(shiftMeetingAnchor("month", "9999-11-15", 1)).toBe("9999-12-15");
    expect(shiftMeetingAnchor("month", "9999-12-15", 0)).toBe("9999-12-15");
    expect(meetingCalendarWindow("week", "9999-12-31")).toEqual({
      start: "9999-12-27",
      end: "9999-12-31",
    });
  });

  it("0100-01-01 周边网格与跨 99 年边界正确", () => {
    expect(meetingCalendarWindow("week", "0100-01-01")).toEqual({
      start: "0099-12-28",
      end: "0100-01-03",
    });
    expect(meetingVisibleRange("week", "0100-01-01")).toEqual({
      start: "0099-12-28",
      end: "0100-01-03",
    });
    const grid = meetingMonthGrid("0100-01-01");
    expect(grid).toHaveLength(35);
    expect(grid[0]).toBe("0099-12-28");
    expect(grid[grid.length - 1]).toBe("0100-01-31");
    expect(grid).toContain("0100-01-01");
    const endGrid = meetingMonthGrid("9999-12-31");
    expect(endGrid).toHaveLength(33);
    expect(endGrid[endGrid.length - 1]).toBe("9999-12-31");
  });

  it("月网格从周一开始补齐整周", () => {
    const december = meetingMonthGrid("2026-12-17");
    expect(december).toHaveLength(35);
    expect(december[0]).toBe("2026-11-30");
    expect(december[december.length - 1]).toBe("2027-01-03");
    expect(december).toContain("2026-12-31");

    const march = meetingMonthGrid("2026-03-15");
    expect(march).toHaveLength(42);
    expect(march[0]).toBe("2026-02-23");
    expect(march[march.length - 1]).toBe("2026-04-05");
  });

  it("月视图可见范围覆盖补位日，日/周沿用日历窗口", () => {
    expect(meetingVisibleRange("month", "2026-12-17")).toEqual({
      start: "2026-11-30",
      end: "2027-01-03",
    });
    expect(meetingVisibleRange("day", "2026-12-17")).toEqual({
      start: "2026-12-17",
      end: "2026-12-17",
    });
    expect(meetingVisibleRange("week", "2026-12-17")).toEqual({
      start: "2026-12-14",
      end: "2026-12-20",
    });
    expect(meetingVisibleRange("month", "bad")).toEqual({
      start: "bad",
      end: "bad",
    });
  });

  it("标题随尺度变化，并在当天标明今天", () => {
    const now = new Date(2026, 11, 17, 9, 0);
    expect(meetingCalendarTitle("day", "2026-12-17", now)).toBe(
      "今天 · 2026.12.17 周四",
    );
    expect(meetingCalendarTitle("day", "2026-12-18", now)).toBe(
      "2026.12.18 周五",
    );
    expect(meetingCalendarTitle("week", "2026-12-17", now)).toBe(
      "2026.12.14 — 2026.12.20",
    );
    expect(meetingCalendarTitle("month", "2026-12-17", now)).toBe(
      "2026 年 12 月",
    );
  });

  it("按范围展开成日期分桶，按开始时间排序并保留已结束会议", () => {
    const weekly = series({
      id: "weekly",
      title: "项目周会",
      date: "2026-12-17",
      start_time: "10:00",
      duration_minutes: 60,
      repeat: "weekly",
      repeat_interval: 1,
      repeat_weekdays: [4],
    });
    const once = series({
      id: "once",
      title: "需求评审",
      date: "2026-12-17",
      start_time: "14:30",
      duration_minutes: 90,
      repeat: "none",
    });
    const monthly = series({
      id: "monthly",
      title: "月度复盘",
      date: "2026-12-31",
      start_time: "09:00",
      duration_minutes: 30,
      repeat: "monthly",
      repeat_interval: 1,
    });
    const outside = series({
      id: "outside",
      title: "下月",
      date: "2027-02-01",
      repeat: "none",
    });
    const now = new Date(2026, 11, 17, 10, 30);
    const buckets = meetingEventsForRange(
      [once, weekly, monthly, outside],
      "2026-12-14",
      "2027-01-03",
      now,
    );
    expect([...buckets.keys()].sort()).toEqual([
      "2026-12-17",
      "2026-12-24",
      "2026-12-31",
    ]);
    const dec17 = buckets.get("2026-12-17") ?? [];
    expect(dec17.map((entry) => entry.meeting.id)).toEqual(["weekly", "once"]);
    expect(dec17[0].occurrence.active).toBe(true);
    expect(dec17[1].occurrence.active).toBe(false);
    const dec31 = buckets.get("2026-12-31") ?? [];
    expect(dec31.map((entry) => entry.meeting.id)).toEqual([
      "monthly",
      "weekly",
    ]);
    expect(dec31[1].occurrence.active).toBe(false);
    expect(
      [...buckets.values()].reduce((sum, list) => sum + list.length, 0),
    ).toBe(5);
  });

  it("非法范围返回空映射", () => {
    expect(
      meetingEventsForRange([meeting()], "2026-12-20", "2026-12-14").size,
    ).toBe(0);
    expect(meetingEventsForRange([meeting()], "bad", "2026-12-14").size).toBe(
      0,
    );
  });

  it("周期与一次性会议的标签和颜色分类", () => {
    expect(meetingKind(meeting({ repeat: "none" }))).toBe("once");
    expect(meetingKind(meeting({ repeat: "daily" }))).toBe("recurring");
    expect(meetingKindLabel("once")).toBe("一次性会议");
    expect(meetingKindLabel("recurring")).toBe("周期会议");
  });

  it("时间范围、跨午夜结束时间与时长文案", () => {
    expect(meetingEndTimeLabel("09:00", 90)).toBe("10:30");
    expect(meetingEndTimeLabel("23:30", 120)).toBe("次日 01:30");
    expect(meetingEndTimeLabel("10:00", 1440)).toBe("次日 10:00");
    expect(
      meetingTimeRange({ start_time: "23:30", duration_minutes: 120 }),
    ).toBe("23:30–次日 01:30");
    expect(meetingDurationLabel(45)).toBe("45 分钟");
    expect(meetingDurationLabel(60)).toBe("1 小时");
    expect(meetingDurationLabel(90)).toBe("1 小时 30 分钟");
  });

  it("重复规则摘要覆盖不重复、间隔、星期与结束日期", () => {
    expect(
      meetingRepeatLabel({
        date: "2026-12-17",
        repeat: "none",
        repeat_interval: 1,
        repeat_weekdays: [],
        repeat_until: null,
      }),
    ).toBe("单次会议");
    expect(
      meetingRepeatLabel({
        date: "2026-12-17",
        repeat: "daily",
        repeat_interval: 1,
        repeat_weekdays: [],
        repeat_until: null,
      }),
    ).toBe("每天");
    expect(
      meetingRepeatLabel({
        date: "2026-12-17",
        repeat: "daily",
        repeat_interval: 3,
        repeat_weekdays: [],
        repeat_until: "2026-12-31",
      }),
    ).toBe("每 3 天 · 至 2026.12.31");
    expect(
      meetingRepeatLabel({
        date: "2026-12-17",
        repeat: "weekly",
        repeat_interval: 1,
        repeat_weekdays: [3, 1, 3],
        repeat_until: null,
      }),
    ).toBe("每周一、周三");
    expect(
      meetingRepeatLabel({
        date: "2026-12-17",
        repeat: "weekly",
        repeat_interval: 2,
        repeat_weekdays: [5, 1],
        repeat_until: null,
      }),
    ).toBe("每 2 周 · 周一、周五");
    expect(
      meetingRepeatLabel({
        date: "2026-01-31",
        repeat: "monthly",
        repeat_interval: 1,
        repeat_weekdays: [],
        repeat_until: null,
      }),
    ).toBe("每月 31 日");
    expect(
      meetingRepeatLabel({
        date: "2026-01-31",
        repeat: "monthly",
        repeat_interval: 2,
        repeat_weekdays: [],
        repeat_until: "2026-12-31",
      }),
    ).toBe("每 2 个月 · 每月 31 日 · 至 2026.12.31");
  });

  it("日期标签在跨年与相对日期时保持明确", () => {
    const now = new Date(2026, 11, 17, 9, 0);
    expect(formatMeetingDateLabel("2026-12-17", now)).toBe(
      "今天 · 12月17日 周四",
    );
    expect(formatMeetingDateLabel("2026-12-18", now)).toBe(
      "明天 · 12月18日 周五",
    );
    expect(formatMeetingDateLabel("2026-12-20", now)).toBe("12月20日 周日");
    expect(formatMeetingDateLabel("2027-01-01", now)).toBe("2027年1月1日 周五");
    expect(formatMeetingShortDate("2026-12-17", now)).toBe("12.17 周四");
    expect(formatMeetingShortDate("2027-01-01", now)).toBe("2027.1.1 周五");
  });
});

describe("墙钟时长与防御性结束日期", () => {
  it("跨午夜和 1440 分钟时长按本地日历字段计算结束时间", () => {
    const allDay = series({
      repeat: "none",
      date: "2026-12-16",
      start_time: "23:30",
      duration_minutes: 1440,
    });
    const beforeEnd = new Date(2026, 11, 17, 23, 0);
    const atEnd = new Date(2026, 11, 17, 23, 30);
    // 结束时间与文案“次日 HH:MM”一致：12-17 23:30（本地墙钟）。
    expect(meetingEndTimeLabel("23:30", 1440)).toBe("次日 23:30");
    const upcoming = upcomingMeetingOccurrences(allDay, beforeEnd);
    expect(upcoming.map((entry) => entry.date)).toEqual(["2026-12-16"]);
    expect(upcoming[0].end.getHours()).toBe(23);
    expect(upcoming[0].end.getMinutes()).toBe(30);
    expect(upcoming[0].active).toBe(true);
    expect(upcomingMeetingOccurrences(allDay, atEnd)).toEqual([]);

    const exactStart = new Date(2026, 11, 16, 23, 30);
    expect(upcomingMeetingOccurrences(allDay, exactStart)[0].active).toBe(true);
  });

  it("不重复会议忽略残留的结束日期，空的结束日期不会清空系列", () => {
    const staleOnce = series({
      repeat: "none",
      date: "2026-12-20",
      repeat_until: "2020-01-01",
    });
    const now = new Date(2026, 11, 17, 9, 0);
    expect(
      meetingOccurrenceDates(staleOnce, "2026-12-17", "2026-12-25"),
    ).toEqual(["2026-12-20"]);
    expect(
      upcomingMeetingOccurrences(staleOnce, now).map((entry) => entry.date),
    ).toEqual(["2026-12-20"]);
    expect(
      firstMeetingOccurrences(staleOnce, 3, now).map((entry) => entry.date),
    ).toEqual(["2026-12-20"]);

    const emptyUntil = series({
      repeat: "daily",
      date: "2026-12-17",
      repeat_until: "",
      repeat_interval: 1,
    });
    expect(
      meetingOccurrenceDates(emptyUntil, "2026-12-17", "2026-12-20"),
    ).toEqual(["2026-12-17", "2026-12-18", "2026-12-19", "2026-12-20"]);
    expect(
      upcomingMeetingOccurrences(emptyUntil, now).map((entry) => entry.date),
    ).toEqual(["2026-12-17", "2026-12-18", "2026-12-19"]);
    expect(
      firstMeetingOccurrences(emptyUntil, 2, now).map((entry) => entry.date),
    ).toEqual(["2026-12-17", "2026-12-18"]);
  });
});

describe("夏令时跳变下的发生时间", () => {
  // 模拟 America/New_York 2027-03-14 02:00 EST 跳到 03:00 EDT：02:xx 的本地
  // 墙钟被 Date 顺延到 03:xx，偏移从 -5 变为 -4。通过注入构造器覆盖，不依赖
  // 测试进程所在时区。
  const buildNyLocal = (
    year: number,
    monthIndex: number,
    day: number,
    hour: number,
    minute: number,
  ): Date => {
    let localHour = hour;
    if (year === 2027 && monthIndex === 2 && day === 14 && localHour === 2)
      localHour += 1;
    const offsetHours =
      year === 2027 && monthIndex === 2 && day === 14 && localHour >= 3
        ? -4
        : -5;
    const timestamp =
      Date.UTC(year, monthIndex, day, localHour, minute) -
      offsetHours * 3_600_000;
    return {
      getTime: () => timestamp,
      getFullYear: () => year,
      getMonth: () => monthIndex,
      getDate: () => day,
      getHours: () => localHour,
      getMinutes: () => minute,
    } as unknown as Date;
  };

  it("春季跳变时结束时间保持有效时长，会议仍可进行中且不提前结束", () => {
    const cases = [
      {
        item: series({
          repeat: "none",
          date: "2027-03-14",
          start_time: "02:30",
          duration_minutes: 30,
        }),
        minutes: 30,
      },
      {
        item: series({
          repeat: "none",
          date: "2027-03-14",
          start_time: "02:30",
          duration_minutes: 60,
        }),
        minutes: 60,
      },
    ];
    const beforeStart = new Date(Date.UTC(2027, 2, 14, 6, 55)); // 01:55 EST
    const afterGap = new Date(Date.UTC(2027, 2, 14, 7, 5)); // 03:05 EDT
    const during = new Date(Date.UTC(2027, 2, 14, 7, 35)); // 03:35 EDT
    for (const { item, minutes } of cases) {
      for (const now of [beforeStart, afterGap]) {
        const upcoming = upcomingMeetingOccurrences(item, now, 3, buildNyLocal);
        expect(upcoming).toHaveLength(1);
        expect(upcoming[0].date).toBe("2027-03-14");
        expect(upcoming[0].start.getHours()).toBe(3);
        expect(upcoming[0].start.getMinutes()).toBe(30);
        expect(upcoming[0].end.getTime()).toBeGreaterThan(
          upcoming[0].start.getTime(),
        );
        expect(upcoming[0].end.getTime() - upcoming[0].start.getTime()).toBe(
          minutes * 60_000,
        );
        expect(upcoming[0].active).toBe(false);
      }
      const current = upcomingMeetingOccurrences(item, during, 3, buildNyLocal);
      expect(current).toHaveLength(1);
      expect(current[0].active).toBe(true);
    }
  });
});

describe("周期会议折叠为单次时的保存计划与提示", () => {
  const recurring = () =>
    series({
      repeat: "weekly",
      date: "2026-12-17",
      repeat_interval: 1,
      repeat_weekdays: [4],
      occurrences: {
        "2026-12-17": occurrence("A 会议室", "备注 A"),
        "2026-12-24": occurrence("B 会议室", "备注 B"),
      },
    });

  it("切不重复不改日期：保留当前日期并删除其他有内容周期", () => {
    const plan = meetingCollapsePlan(
      recurring(),
      draft({
        repeat: "none",
        date: "2026-12-17",
        occurrence_date: "",
        location: "A 会议室",
        notes: "备注 A",
      }),
      "2026-12-17",
    );
    expect(plan).toEqual({
      targetDate: "2026-12-17",
      sourceDate: "2026-12-17",
      hasContent: true,
      sourceHadContent: true,
      overwrittenDates: [],
      droppedDates: ["2026-12-24"],
    });
    const warning = meetingCollapseWarning(plan);
    expect(warning).toContain("当前编辑的内容将保存到 2026-12-17");
    expect(warning).toContain("其余 1 个周期（2026-12-24）");
    expect(warning).toContain("将被删除");
    expect(warning).not.toContain("将被覆盖");
  });

  it("改到已有内容的日期：列出被覆盖的目标日，不把源日算作删除", () => {
    const plan = meetingCollapsePlan(
      recurring(),
      draft({
        repeat: "none",
        date: "2026-12-24",
        location: "A 会议室",
        notes: "备注 A",
      }),
      "2026-12-17",
    );
    expect(plan).toEqual({
      targetDate: "2026-12-24",
      sourceDate: "2026-12-17",
      hasContent: true,
      sourceHadContent: true,
      overwrittenDates: ["2026-12-24"],
      droppedDates: [],
    });
    const warning = meetingCollapseWarning(plan);
    expect(warning).toContain("原 2026-12-17 编辑的内容将保存到 2026-12-24");
    expect(warning).toContain("目标日期 2026-12-24");
    expect(warning).toContain("将被覆盖");
    expect(warning).not.toContain("将被删除");
  });

  it("改到无内容日期：只提示其他有内容日期将被删除", () => {
    const plan = meetingCollapsePlan(
      recurring(),
      draft({
        repeat: "none",
        date: "2026-12-25",
        location: "A 会议室",
        notes: "备注 A",
      }),
      "2026-12-17",
    );
    expect(plan).toEqual({
      targetDate: "2026-12-25",
      sourceDate: "2026-12-17",
      hasContent: true,
      sourceHadContent: true,
      overwrittenDates: [],
      droppedDates: ["2026-12-24"],
    });
    const warning = meetingCollapseWarning(plan);
    expect(warning).toContain("原 2026-12-17 编辑的内容将保存到 2026-12-25");
    expect(warning).toContain("其余 1 个周期（2026-12-24）");
    expect(warning).not.toContain("将被覆盖");
  });

  it("清空四字段：提示内容为空与已有记录被清除", () => {
    const empty = draft({
      repeat: "none",
      date: "2026-12-17",
      location: "  ",
      notes: "",
      summary: "",
      todo_ids: [],
    });
    expect(meetingDraftHasContent(empty)).toBe(false);
    expect(meetingDraftHasContent(draft({ todo_ids: ["t1"] }))).toBe(true);
    const plan = meetingCollapsePlan(recurring(), empty, "2026-12-17");
    expect(plan).toEqual({
      targetDate: "2026-12-17",
      sourceDate: "2026-12-17",
      hasContent: false,
      sourceHadContent: true,
      overwrittenDates: [],
      droppedDates: ["2026-12-24"],
    });
    const warning = meetingCollapseWarning(plan);
    expect(warning).toContain("当前编辑的内容为空");
    expect(warning).toContain(
      "2026-12-17 原有的地点、备注、会议总结和关联待办将被清除",
    );
    expect(warning).toContain("其余 1 个周期（2026-12-24）");
  });

  it("改到已有内容日期且清空内容时提示目标记录被清除", () => {
    const plan = meetingCollapsePlan(
      recurring(),
      draft({ repeat: "none", date: "2026-12-24" }),
      "2026-12-17",
    );
    expect(plan.overwrittenDates).toEqual(["2026-12-24"]);
    expect(plan.droppedDates).toEqual([]);
    const warning = meetingCollapseWarning(plan);
    expect(warning).toContain("当前编辑的内容为空");
    expect(warning).toContain("原 2026-12-17 的日程内容将被清除");
    expect(warning).toContain(
      "目标日期 2026-12-24 原有的地点、备注、会议总结和关联待办将被清除",
    );
  });

  it("不再属于周期的编辑日按草稿是否为空给出保留或清除提示", () => {
    expect(meetingEditedOccurrenceWarning("2026-12-21", true)).toContain(
      "这次填写的内容仍会保留为该日期的独立记录",
    );
    expect(meetingEditedOccurrenceWarning("2026-12-21", true)).not.toContain(
      "将被清除",
    );
    const emptyWarning = meetingEditedOccurrenceWarning("2026-12-21", false);
    expect(emptyWarning).toContain("当前没有填写内容");
    expect(emptyWarning).toContain("该日期的独立记录将被清除");
  });
});

describe("单次内容与关联选择器", () => {
  it("meetingOccurrenceData 对缺失记录返回空内容并复制关联数组", () => {
    const data = meetingOccurrenceData(meeting(), "2026-12-17");
    expect(data).toEqual(occurrence());
    data.todo_ids.push("t1");
    expect(meetingOccurrenceData(meeting(), "2026-12-17").todo_ids).toEqual([]);
  });

  it("isMeetingOccurrenceDate 判断日期是否属于当前周期", () => {
    const weekly = series({
      repeat: "weekly",
      date: "2026-12-17",
      repeat_interval: 1,
      repeat_weekdays: [4],
    });
    expect(isMeetingOccurrenceDate(weekly, "2026-12-17")).toBe(true);
    expect(isMeetingOccurrenceDate(weekly, "2026-12-24")).toBe(true);
    expect(isMeetingOccurrenceDate(weekly, "2026-12-16")).toBe(false);
    expect(isMeetingOccurrenceDate(weekly, "2026-12-10")).toBe(false);
    expect(isMeetingOccurrenceDate(weekly, "bad")).toBe(false);

    const ended = series({
      repeat: "weekly",
      date: "2026-12-17",
      repeat_interval: 1,
      repeat_weekdays: [4],
      repeat_until: "2026-12-31",
    });
    expect(isMeetingOccurrenceDate(ended, "2026-12-31")).toBe(true);
    expect(isMeetingOccurrenceDate(ended, "2027-01-07")).toBe(false);

    const monthly = series({
      repeat: "monthly",
      date: "2026-01-31",
      repeat_interval: 1,
    });
    expect(isMeetingOccurrenceDate(monthly, "2026-02-28")).toBe(true);
    expect(isMeetingOccurrenceDate(monthly, "2026-02-27")).toBe(false);

    const once = series({ repeat: "none", date: "2026-12-17" });
    expect(isMeetingOccurrenceDate(once, "2026-12-17")).toBe(true);
    expect(isMeetingOccurrenceDate(once, "2026-12-18")).toBe(false);
  });

  it("meetingOccurrenceLabel 为周期会议的日期加注日期", () => {
    expect(
      meetingOccurrenceLabel(meeting({ repeat: "none" }), "2026-12-17"),
    ).toBe("项目周会");
    expect(
      meetingOccurrenceLabel(meeting({ repeat: "weekly" }), "2026-12-17"),
    ).toBe("项目周会（2026-12-17）");
  });

  it("meetingOccurrenceOptions 合并最近已结束、即将开始与有内容的日期", () => {
    const weekly = series({
      id: "weekly",
      title: "项目周会",
      repeat: "weekly",
      date: "2026-11-19",
      repeat_interval: 1,
      repeat_weekdays: [4],
      start_time: "10:00",
      duration_minutes: 60,
      occurrences: {
        "2026-11-26": occurrence("旧地", "", "旧总结"),
        "2026-12-16": occurrence("孤儿", "", "不在周期"),
        "2026-12-17": occurrence("", "", "今天总结"),
        "2026-12-24": occurrence("", "", "下周总结"),
      },
    });
    const options = meetingOccurrenceOptions(
      [weekly],
      new Date(2026, 11, 17, 9, 0),
    );
    expect(options.map((option) => option.date)).toEqual([
      "2026-11-26",
      "2026-12-03",
      "2026-12-10",
      "2026-12-17",
      "2026-12-24",
      "2026-12-31",
    ]);
    expect(options[0].data.summary).toBe("旧总结");
    expect(options[0].data.location).toBe("旧地");
    expect(
      options.find((option) => option.date === "2026-12-17")?.data.summary,
    ).toBe("今天总结");
    // 不在周期内的孤儿记录不会出现在选择器里。
    expect(options.some((option) => option.date === "2026-12-16")).toBe(false);
  });

  it("meetingOccurrenceOptions 在当天日程已结束时把它计入最近过去且不重复", () => {
    const weekly = series({
      id: "weekly",
      repeat: "weekly",
      date: "2026-12-03",
      repeat_interval: 1,
      repeat_weekdays: [4],
      start_time: "10:00",
      duration_minutes: 60,
    });
    const options = meetingOccurrenceOptions(
      [weekly],
      new Date(2026, 11, 17, 12, 0),
    );
    expect(options.map((option) => option.date)).toEqual([
      "2026-12-10",
      "2026-12-17",
      "2026-12-24",
      "2026-12-31",
      "2027-01-07",
    ]);
  });

  it("meetingOccurrenceOptions 对已结束系列从结束日期回看", () => {
    const ended = series({
      id: "ended",
      repeat: "weekly",
      date: "2026-01-05",
      repeat_interval: 1,
      repeat_weekdays: [1],
      repeat_until: "2026-02-23",
      start_time: "10:00",
      duration_minutes: 60,
    });
    const options = meetingOccurrenceOptions(
      [ended],
      new Date(2026, 11, 17, 9, 0),
    );
    expect(options.map((option) => option.date)).toEqual([
      "2026-02-16",
      "2026-02-23",
    ]);
  });

  it("meetingOccurrenceOptions 包含一次性会议并按日期与时间排序", () => {
    const weekly = series({
      id: "weekly",
      title: "项目周会",
      repeat: "weekly",
      date: "2026-12-03",
      repeat_interval: 1,
      repeat_weekdays: [4],
      start_time: "10:00",
      duration_minutes: 60,
    });
    const once = series({
      id: "once",
      title: "需求评审",
      repeat: "none",
      date: "2026-12-17",
      start_time: "14:00",
      duration_minutes: 30,
    });
    const options = meetingOccurrenceOptions(
      [once, weekly],
      new Date(2026, 11, 17, 9, 0),
      1,
      1,
    );
    expect(
      options.map((option) => `${option.meeting.id}::${option.date}`),
    ).toEqual(["weekly::2026-12-10", "weekly::2026-12-17", "once::2026-12-17"]);
  });

  it("meetingOccurrenceOptions 最多补充 12 个离今天最近的有内容日期", () => {
    const occurrences: Record<string, MeetingOccurrenceData> = {};
    for (let day = 1; day <= 20; day += 1) {
      const date = `2026-03-${String(day).padStart(2, "0")}`;
      occurrences[date] = occurrence("", "", `总结 ${date}`);
    }
    const daily = series({
      id: "daily",
      repeat: "daily",
      date: "2026-01-01",
      repeat_interval: 1,
      start_time: "10:00",
      duration_minutes: 60,
      occurrences,
    });
    const options = meetingOccurrenceOptions(
      [daily],
      new Date(2026, 11, 17, 9, 0),
    );
    const annotated = options
      .map((option) => option.date)
      .filter((date) => date.startsWith("2026-03"));
    expect(annotated).toEqual([
      "2026-03-09",
      "2026-03-10",
      "2026-03-11",
      "2026-03-12",
      "2026-03-13",
      "2026-03-14",
      "2026-03-15",
      "2026-03-16",
      "2026-03-17",
      "2026-03-18",
      "2026-03-19",
      "2026-03-20",
    ]);
    expect(options.map((option) => option.date).slice(-5)).toEqual([
      "2026-12-15",
      "2026-12-16",
      "2026-12-17",
      "2026-12-18",
      "2026-12-19",
    ]);
    expect(options).toHaveLength(17);
  });
});
