import { afterEach, describe, expect, it, vi } from "vitest";
import {
  TODO_CYCLE_ERROR,
  TODO_DEPTH_ERROR,
  TODO_FULL_ERROR,
  TODO_MAX_CHILDREN,
  TODO_MAX_DEPTH,
  TODO_MAX_ITEMS,
  TODO_PARENT_LOOP_ERROR,
  TODO_PARENT_MISSING_ERROR,
  TODO_REPEAT_CHILD_ERROR,
  TODO_TITLE_MAX,
  TODO_TOO_MANY_CHILDREN_ERROR,
  CALENDAR_SCALES,
  bucketByDay,
  buildTodoPatch,
  buildTodoTree,
  buildTodoTreeNested,
  calendarWeekColumns,
  calendarWindow,
  canToggleTodoChildren,
  childProgress,
  descendantStats,
  dueState,
  filterTodoParentTree,
  filterTodos,
  findTodoNode,
  findTodoParentNode,
  flattenTodoParentRows,
  formatDueLabel,
  formatTodoTime,
  formatTodosMarkdown,
  formatWeeklyList,
  isTodoDescendant,
  isTodoRowDoubleClickTarget,
  isTodoRowDragTarget,
  monthGrid,
  normalizeDueDraft,
  reorderIdsByPosition,
  reparentTodoError,
  resolveTodoParentDrop,
  todoParentAncestorIds,
  todoParentCounts,
  todoParentOptions,
  todoParentTopBlockedReason,
  todoParentTree,
  todoRowDropZone,
  todoSubtreeHeight,
  parseChildView,
  parseTags,
  quadrantRowsForRoot,
  shiftAnchor,
  splitTodos,
  selectWeeklyTodos,
  todoDepthOf,
  todoStats,
  todoSubtree,
  todayKeyOf,
  validateDueDate,
  validateDueTime,
  formatChildView,
  leadDraftFor,
  leadUnitFor,
  validateTodoDuration,
  validateTodoRepeat,
  leadToSeconds,
  validateTags,
  validateTodoTitle,
  visibleTodoChildren,
  type TodoDetailDraft,
} from "./todos";
import type { TodoItem } from "./types";

afterEach(() => {
  vi.unstubAllGlobals();
  vi.resetModules();
});

const item = (over: Partial<TodoItem> & { id: string }): TodoItem => ({
  title: over.id,
  notes: "",
  done: false,
  archived: false,
  created_at: "2026-12-09T09:00:00+08:00",
  done_at: null,
  due_date: null,
  due_time: null,
  repeat_rule: null,
  duration_minutes: null,
  reminder_lead_seconds: null,
  priority: 0,
  tags: [],
  parent_id: null,
  progress: [],
  ...over,
});

describe("待办 Markdown 导出", () => {
  // Stamps carry a zone offset, so derive expected display times from the same
  // Date in the runner's local zone: CI runs UTC, local development runs UTC+8.
  const localClock = (iso: string) => {
    const at = new Date(iso);
    const pad = (value: number, width = 2) =>
      String(value).padStart(width, "0");
    return `${pad(at.getFullYear(), 4)}-${pad(at.getMonth() + 1)}-${pad(at.getDate())} ${pad(at.getHours())}:${pad(at.getMinutes())}`;
  };
  const doneClock = localClock("2026-12-10T10:30:00+08:00");
  const progressClock = localClock("2026-12-09T10:00:00+08:00");
  // The padded fixture intentionally uses a loose local stamp (no offset) to
  // exercise zero-filling; the other stamps carry +08:00 and shift with TZ.
  const paddedClock = "2021-01-01 01:01";
  const items = [
    item({ id: "p", title: "主项", created_at: "2026-12-08T09:00:00+08:00" }),
    item({
      id: "c1",
      title: "子项",
      parent_id: "p",
      sort_order: 0,
      created_at: "2026-12-09T09:00:00+08:00",
      done: true,
      done_at: "2026-12-10T10:30:00+08:00",
      progress: [
        { at: "2026-12-09T10:00:00+08:00", text: "进展一" },
        { at: "2026-12-08T10:00:00+08:00", text: "旧进展" },
      ],
    }),
    item({ id: "old", title: "旧项", created_at: "2026-11-01T09:00:00+08:00" }),
    item({
      id: "short-pad",
      title: "补零测试",
      created_at: "2021-1-1T1:1:00+08:00",
      done: true,
      done_at: "2021-1-1T1:1:00+08:00",
      progress: [{ at: "2021-1-1T1:1:00+08:00", text: "单数字时间" }],
    }),
  ];

  it("每行一项，按层级缩进，仅显示完成时间属性", () => {
    const text = formatTodosMarkdown(items);
    const lines = text.split("\n");
    expect(lines[0]).toBe("# 待办清单");
    expect(lines).toContain("- 主项");
    expect(lines).toContain(`  - 子项（完成时间：${doneClock}）`);
    expect(lines).toContain(`    - ${progressClock}：进展一`);
    expect(lines).not.toContain("优先级");
    expect(lines).not.toContain("截止");
    expect(lines).toContain(`- 补零测试（完成时间：${paddedClock}）`);
    expect(lines).toContain(`  - ${paddedClock}：单数字时间`);
  });

  it("日期范围按创建、完成与进展活动过滤", () => {
    const text = formatTodosMarkdown(items, {
      start: "2026-12-09",
      end: "2026-12-10",
    });
    expect(text).toContain("范围：2026-12-09 ~ 2026-12-10");
    expect(text).toContain(`  - 子项（完成时间：${doneClock}）`);
    expect(text).toContain(`    - ${progressClock}：进展一`);
    expect(text).not.toContain("旧项");
    expect(text).not.toContain("旧进展");
  });
});

describe("待办字段校验（与 Rust 侧同规则）", () => {
  it("标题去空白后为空则拒绝", () => {
    expect(validateTodoTitle("   ")).toBe("待办内容不能为空");
    expect(validateTodoTitle("")).toBe("待办内容不能为空");
  });

  it("标题按字符计数，200 可以、201 拒绝", () => {
    expect(validateTodoTitle("待".repeat(TODO_TITLE_MAX))).toBeNull();
    expect(validateTodoTitle("待".repeat(TODO_TITLE_MAX + 1))).toBe(
      "待办内容最多 200 个字符",
    );
  });

  it("截止日期必须是真实日历日", () => {
    expect(validateDueDate("2026-12-10")).toBeNull();
    expect(validateDueDate("")).toBeNull();
    expect(validateDueDate("2026-02-30")).toBe("截止日期格式应为 YYYY-MM-DD");
    expect(validateDueDate("2026-1-1")).toBe("截止日期格式应为 YYYY-MM-DD");
  });

  it("截止时间接受 HH:MM 与 HH:MM:SS（均两位补零 24 小时制）", () => {
    expect(validateDueTime("")).toBeNull();
    expect(validateDueTime("00:00")).toBeNull();
    expect(validateDueTime("23:59")).toBeNull();
    expect(validateDueTime("09:30:15")).toBeNull();
    expect(validateDueTime("9:00")).toBe("截止时间格式应为 HH:MM 或 HH:MM:SS");
    expect(validateDueTime("24:00")).toBe("截止时间格式应为 HH:MM 或 HH:MM:SS");
    expect(validateDueTime("12:60")).toBe("截止时间格式应为 HH:MM 或 HH:MM:SS");
    expect(validateDueTime("12:30:60")).toBe(
      "截止时间格式应为 HH:MM 或 HH:MM:SS",
    );
  });

  it("标签拆分去重并保留首次出现顺序", () => {
    expect(parseTags(" 工作, 本周 ，工作 ")).toEqual(["工作", "本周"]);
    expect(parseTags("")).toEqual([]);
    expect(parseTags("a b\tc")).toEqual(["a", "b", "c"]);
  });

  it("标签数量与单个长度有上限", () => {
    expect(validateTags(["a", "b"])).toBeNull();
    expect(validateTags(Array.from({ length: 9 }, (_, i) => `t${i}`))).toBe(
      "标签最多 8 个",
    );
    expect(validateTags(["标".repeat(25)])).toBe("单个标签最多 24 个字符");
  });
});

describe("到期状态", () => {
  // Local calendar fields keep these assertions timezone-independent: CI runs
  // in UTC while local development runs in UTC+8, and due dates/timestamps are
  // deliberately interpreted in the machine's local zone.
  const now = new Date(2026, 11, 9, 12, 0);

  it("无截止日期不算到期", () => {
    expect(dueState(item({ id: "a" }), now)).toBe("none");
  });

  it("过去的日子是逾期，今天到期是 today，明天是 soon", () => {
    expect(dueState(item({ id: "a", due_date: "2026-12-08" }), now)).toBe(
      "overdue",
    );
    expect(dueState(item({ id: "b", due_date: "2026-12-09" }), now)).toBe(
      "today",
    );
    expect(dueState(item({ id: "c", due_date: "2026-12-10" }), now)).toBe(
      "soon",
    );
    expect(dueState(item({ id: "d", due_date: "2026-12-20" }), now)).toBe(
      "later",
    );
  });

  it("今天到期但填了已过的时间算逾期", () => {
    expect(
      dueState(
        item({ id: "a", due_date: "2026-12-09", due_time: "09:00" }),
        now,
      ),
    ).toBe("overdue");
    expect(
      dueState(
        item({ id: "b", due_date: "2026-12-09", due_time: "18:00" }),
        now,
      ),
    ).toBe("today");
  });

  it("截止标签对今天/明天用相对说法，并只显示到分钟", () => {
    expect(formatDueLabel(item({ id: "a", due_date: "2026-12-09" }), now)).toBe(
      "今天",
    );
    expect(
      formatDueLabel(
        item({ id: "b", due_date: "2026-12-09", due_time: "18:00:00" }),
        now,
      ),
    ).toBe("今天 18:00");
    expect(formatDueLabel(item({ id: "c", due_date: "2026-12-10" }), now)).toBe(
      "明天",
    );
    expect(
      formatDueLabel(
        item({ id: "c2", due_date: "2026-12-10", due_time: "18:00:00" }),
        now,
      ),
    ).toBe("明天 18:00");
    expect(formatDueLabel(item({ id: "d", due_date: "2025-01-02" }), now)).toBe(
      "2025-01-02",
    );
    expect(
      formatDueLabel(
        item({ id: "e", due_date: "2025-01-02", due_time: "18:00:00" }),
        now,
      ),
    ).toBe("2025-01-02 18:00");
  });
});

describe("截止草稿与时长校验", () => {
  it("日期为空时 normalizeDueDraft 清空残留时间，patch 同时清空日期与时间", () => {
    expect(normalizeDueDraft("", "09:00")).toEqual({ date: "", time: "" });
    expect(normalizeDueDraft("2026-12-25", "09:00")).toEqual({
      date: "2026-12-25",
      time: "09:00",
    });
    const draft: TodoDetailDraft = {
      title: "x",
      parent_id: "",
      notes: "",
      due_date: "",
      due_time: "09:00:00",
      repeat_rule: "",
      repeat_interval: "1",
      repeat_weekdays: [],
      repeat_month_mode: "day",
      repeat_month_nth: "",
      repeat_month_weekday: "",
      repeat_basis: "due",
      repeat_catch_up: "keep_all",
      repeat_until: "",
      repeat_count: "",
      repeat_paused: false,
      recurrence_scope: "future",
      duration_minutes: "",
      lead: "",
      lead_unit: "second",
      priority: 0,
      tags: "",
      manual_complete: false,
    };
    const patch = buildTodoPatch(
      item({
        id: "x",
        due_date: "2026-12-25",
        due_time: "09:00:00",
      }),
      draft,
    );
    expect(patch.due_date).toBeNull();
    expect(patch.due_time).toBeNull();
  });

  it("buildTodoPatch 把纯空白时长与提前提醒视为空，不产生脏补丁", () => {
    const target = item({ id: "blank" });
    const clean: TodoDetailDraft = {
      title: target.title,
      parent_id: "",
      notes: "",
      due_date: "",
      due_time: "",
      repeat_rule: "",
      repeat_interval: "1",
      repeat_weekdays: [],
      repeat_month_mode: "day",
      repeat_month_nth: "",
      repeat_month_weekday: "",
      repeat_basis: "due",
      repeat_catch_up: "keep_all",
      repeat_until: "",
      repeat_count: "",
      repeat_paused: false,
      recurrence_scope: "future",
      duration_minutes: "",
      lead: "",
      lead_unit: "second",
      priority: 0,
      tags: "",
      manual_complete: false,
    };
    expect(buildTodoPatch(target, clean)).toEqual({});
    expect(
      buildTodoPatch(target, {
        ...clean,
        duration_minutes: "   ",
        lead: "   ",
      }),
    ).toEqual({});
  });

  it("validateTodoDuration 接受空值/0/90/1440，拒绝小数与越界", () => {
    for (const raw of ["", "  ", "0", "90", "1440"])
      expect(validateTodoDuration(raw)).toBeNull();
    for (const raw of ["1.5", "0.5", "-1", "1441", "abc", "1e2.5"])
      expect(validateTodoDuration(raw)).not.toBeNull();
  });

  it("演示 updateTodo 拒绝小数/越界时长并接受整数与 null", async () => {
    vi.stubGlobal("location", new URL("http://127.0.0.1:1420/?demo=1"));
    vi.stubGlobal("window", {
      localStorage: {
        getItem: () => null,
        setItem: () => {},
      },
    });
    vi.resetModules();
    const service = await import("./service");
    const target = (await service.listTodos())[0];
    await expect(
      service.updateTodo(target.id, { duration_minutes: 1.5 }),
    ).rejects.toThrow("时长需为整数分钟");
    await expect(
      service.updateTodo(target.id, { duration_minutes: 1441 }),
    ).rejects.toThrow("时长需在 0 到 1440 分钟之间");
    const updated = await service.updateTodo(target.id, {
      duration_minutes: 90,
    });
    expect(updated.duration_minutes).toBe(90);
    const cleared = await service.updateTodo(target.id, {
      duration_minutes: null,
    });
    expect(cleared.duration_minutes).toBeNull();
  }, 30000);
});

describe("重复规则资格校验", () => {
  it("仅允许有截止日期的顶层任务携带重复规则", () => {
    expect(validateTodoRepeat("", null, false)).toBeNull();
    expect(validateTodoRepeat("daily", "2026-12-09", false)).toBeNull();
    expect(validateTodoRepeat("yearly", "2026-12-09", false)).toBe(
      "重复规则只能是每天/每周/每月",
    );
    expect(validateTodoRepeat("daily", "2026-12-09", true)).toBe(
      "子项不支持独立重复规则",
    );
    expect(validateTodoRepeat("weekly", null, false)).toBe(
      "重复任务必须有截止日期",
    );
    expect(validateTodoRepeat("monthly", "", false)).toBe(
      "重复任务必须有截止日期",
    );
  });
});

describe("提前提醒单位换算", () => {
  it("存储秒反推最大整数单位", () => {
    expect(leadUnitFor(90)).toEqual({ value: "90", unit: "second" });
    expect(leadUnitFor(180)).toEqual({ value: "3", unit: "minute" });
    expect(leadUnitFor(7200)).toEqual({ value: "2", unit: "hour" });
    expect(leadUnitFor(172800)).toEqual({ value: "2", unit: "day" });
  });

  it("数值+单位换算成存储的秒", () => {
    expect(leadToSeconds("30", "second")).toBe(30);
    expect(leadToSeconds("3", "minute")).toBe(180);
    expect(leadToSeconds("2", "hour")).toBe(7200);
    expect(leadToSeconds("1", "day")).toBe(86400);
    expect(leadToSeconds("", "hour")).toBeNull();
    expect(leadToSeconds("   ", "minute")).toBeNull();
    expect(leadToSeconds(" 30 ", "minute")).toBe(1800);
    expect(leadToSeconds("0", "minute")).toBe(0);
  });

  it("三态提前量在编辑器与存储之间往返保持 null/0/正数", () => {
    expect(leadDraftFor(null)).toEqual({ lead: "", lead_unit: "second" });
    expect(leadDraftFor(undefined)).toEqual({ lead: "", lead_unit: "second" });
    expect(leadDraftFor(0)).toEqual({ lead: "0", lead_unit: "second" });
    expect(leadDraftFor(900)).toEqual({
      lead: "15",
      lead_unit: "minute",
    });
    const toSeconds = (seconds: number | null | undefined) => {
      const draft = leadDraftFor(seconds);
      return leadToSeconds(draft.lead, draft.lead_unit);
    };
    expect(toSeconds(null)).toBeNull();
    expect(toSeconds(0)).toBe(0);
    expect(toSeconds(900)).toBe(900);
  });
});

describe("父子结构与统计", () => {
  const parent = item({ id: "p", title: "写周报" });
  const kidA = item({
    id: "a",
    parent_id: "p",
    done: true,
    done_at: "2026-12-09T10:00:00+08:00",
  });
  const kidB = item({ id: "b", parent_id: "p" });
  const orphan = item({ id: "o", parent_id: "gone" });

  it("按 parent_id 组装成一层树", () => {
    const tree = buildTodoTree([parent, kidA, kidB, orphan]);
    expect(tree).toHaveLength(2);
    expect(tree[0].parent.id).toBe("p");
    expect(tree[0].children.map((c) => c.id)).toEqual(["a", "b"]);
  });

  it("孤儿子项被提升为顶层行而不是被丢掉", () => {
    const tree = buildTodoTree([parent, orphan]);
    expect(tree.map((t) => t.parent.id)).toEqual(["p", "o"]);
  });

  it("子项完成比例", () => {
    expect(childProgress([kidA, kidB])).toBe(0.5);
    expect(childProgress([])).toBe(0);
  });

  it("统计待完成/已完成/过期/今日到期", () => {
    const now = new Date("2026-12-09T12:00:00+08:00");
    const stats = todoStats(
      [
        item({ id: "x", due_date: "2026-12-08" }),
        item({ id: "y", due_date: "2026-12-09" }),
        item({ id: "z", done: true, done_at: "2026-12-09T11:00:00+08:00" }),
        item({ id: "w" }),
      ],
      now,
    );
    expect(stats).toEqual({
      active: 3,
      done: 1,
      doneToday: 1,
      overdue: 1,
      dueToday: 1,
      progressToday: 0,
    });
  });

  it("今天写入的进展计入 progressToday", () => {
    const now = new Date();
    const stats = todoStats(
      [
        item({
          id: "x",
          progress: [{ at: `${todayKeyOf(now)}T09:00:00`, text: "一条" }],
        }),
      ],
      now,
    );
    expect(stats.progressToday).toBe(1);
  });

  it("进展统计按本地日历日判断，UTC Z 与带偏移时间戳都兼容", () => {
    const now = new Date("2025-12-31T16:30:00Z");
    const stats = todoStats(
      [
        item({
          id: "x",
          progress: [
            { at: "2025-12-31T16:30:00Z", text: "utc" },
            { at: "2026-01-01T00:30:00+08:00", text: "offset" },
            { at: "2025-12-30T16:30:00Z", text: "yesterday" },
          ],
        }),
      ],
      now,
    );
    expect(stats.progressToday).toBe(2);
  });

  it("未完成与已完成分组保留原顺序", () => {
    const groups = splitTodos([parent, kidA]);
    expect(groups.active.map((i) => i.id)).toEqual(["p"]);
    expect(groups.done.map((i) => i.id)).toEqual(["a"]);
  });
});

describe("多层子项树", () => {
  const root = item({ id: "r", title: "根" });
  const a = item({ id: "a", parent_id: "r", sort_order: 1 });
  const b = item({ id: "b", parent_id: "r", sort_order: 0 });
  const a1 = item({ id: "a1", parent_id: "a", sort_order: 1 });
  const a2 = item({ id: "a2", parent_id: "a", sort_order: 0 });
  const a1x = item({ id: "a1x", parent_id: "a1", sort_order: 0 });
  const all = [root, a, b, a1, a2, a1x];

  it("按 parent_id 递归成树，各层按 sort_order 排序并记录层级", () => {
    const forest = buildTodoTreeNested(all);
    expect(forest).toHaveLength(1);
    const rootNode = forest[0];
    expect(rootNode.item.id).toBe("r");
    expect(rootNode.depth).toBe(1);
    expect(rootNode.children.map((n) => n.item.id)).toEqual(["b", "a"]);
    const aNode = rootNode.children[1];
    expect(aNode.depth).toBe(2);
    expect(aNode.children.map((n) => n.item.id)).toEqual(["a2", "a1"]);
    expect(aNode.children[1].depth).toBe(3);
    expect(aNode.children[1].children[0].item.id).toBe("a1x");
    expect(aNode.children[1].children[0].depth).toBe(4);
  });

  it("一层分组只返回直接子项，保持旧调用方形状", () => {
    const tree = buildTodoTree(all);
    expect(tree).toHaveLength(1);
    expect(tree[0].parent.id).toBe("r");
    expect(tree[0].children.map((c) => c.id)).toEqual(["b", "a"]);
  });

  it("孤儿子项、自指与父链成环都提升为根，每条只出现一次", () => {
    const orphan = item({ id: "o", parent_id: "gone" });
    const self = item({ id: "s", parent_id: "s" });
    const c1 = item({ id: "c1", parent_id: "c2" });
    const c2 = item({ id: "c2", parent_id: "c1" });
    const forest = buildTodoTreeNested([root, orphan, self, c1, c2]);
    const ids: string[] = [];
    const walk = (nodes: ReturnType<typeof buildTodoTreeNested>) => {
      for (const node of nodes) {
        ids.push(node.item.id);
        walk(node.children);
      }
    };
    walk(forest);
    expect([...ids].sort()).toEqual(["c1", "c2", "o", "r", "s"]);
    expect(new Set(ids).size).toBe(ids.length);
    expect(
      forest.some((node) => node.item.id === "c1" || node.item.id === "c2"),
    ).toBe(true);
  });

  it("层级、子树与后代统计可按节点查询", () => {
    expect(todoDepthOf(all, "r")).toBe(1);
    expect(todoDepthOf(all, "a2")).toBe(3);
    expect(todoDepthOf(all, "a1x")).toBe(4);
    expect(todoDepthOf(all, "missing")).toBeNull();
    expect(todoSubtree(all, "a")?.children.map((n) => n.item.id)).toEqual([
      "a2",
      "a1",
    ]);
    const rootNode = buildTodoTreeNested(all)[0];
    expect(descendantStats(rootNode)).toEqual({ total: 5, done: 0 });
    const doneForest = buildTodoTreeNested(
      all.map((entry) =>
        entry.id === "a1x" ? { ...entry, done: true } : entry,
      ),
    );
    expect(descendantStats(doneForest[0])).toEqual({ total: 5, done: 1 });
    expect(findTodoNode(doneForest, "a1x")?.item.title).toBe("a1x");
    expect(findTodoNode(doneForest, "missing")).toBeNull();
  });

  it("深度上限常量与错误文案一致", () => {
    expect(TODO_MAX_DEPTH).toBe(5);
    expect(TODO_DEPTH_ERROR).toContain(String(TODO_MAX_DEPTH));
  });

  it("Markdown 导出按层级缩进，并保留匹配子项的祖先上下文", () => {
    const range = { start: "2026-12-09", end: "2026-12-09" };
    const nested = [
      item({
        id: "r",
        title: "根",
        created_at: "2026-12-01T09:00:00",
        progress: [{ at: "2026-12-09T09:00:00", text: "根进展" }],
      }),
      item({
        id: "a",
        title: "子",
        parent_id: "r",
        created_at: "2026-12-01T09:00:00",
      }),
      item({
        id: "a1",
        title: "孙",
        parent_id: "a",
        created_at: "2026-12-09T09:00:00",
      }),
      item({
        id: "quiet",
        title: "上周的树",
        created_at: "2026-12-01T09:00:00",
      }),
      item({
        id: "quiet-kid",
        title: "上周的子项",
        parent_id: "quiet",
        created_at: "2026-12-01T09:00:00",
      }),
    ];
    const text = formatTodosMarkdown(nested, range);
    expect(text).toContain("- 根\n");
    expect(text).toContain("  - 子\n");
    expect(text).toContain("    - 孙\n");
    expect(text).toContain("  - 2026-12-09 09:00：根进展");
    expect(text).not.toContain("上周的树");
    expect(text).not.toContain("上周的子项");
  });

  it("周清单任一后代命中时整棵子树一起导出并按层缩进", () => {
    const now = new Date(2026, 11, 9, 20, 0);
    const nested: TodoItem[] = [
      item({
        id: "p",
        title: "主项",
        progress: [{ at: "2026-12-09T09:05:00", text: "主项今日进展" }],
      }),
      item({
        id: "c",
        title: "子项",
        parent_id: "p",
        progress: [{ at: "2026-12-09T10:00:00", text: "子项进展" }],
      }),
      item({
        id: "g",
        title: "孙项",
        parent_id: "c",
        progress: [{ at: "2026-12-09T11:30:00", text: "孙项进展" }],
      }),
      item({ id: "old", title: "过期主项", due_date: "2026-12-01" }),
      item({ id: "old-kid", title: "过期主项的孩子", parent_id: "old" }),
    ];
    const doneNested = nested.map((entry) =>
      entry.id === "g"
        ? { ...entry, done: true, done_at: "2026-12-09T11:00:00" }
        : entry,
    );
    // Only the grandchild finished this week; its whole subtree is exported.
    expect(
      selectWeeklyTodos(doneNested, "done", now).map((entry) => entry.id),
    ).toEqual(["p", "c", "g"]);
    // The overdue parent is inactive, but its open child pulls the pair in.
    expect(
      selectWeeklyTodos(nested, "active", now).map((entry) => entry.id),
    ).toEqual(["p", "c", "g", "old", "old-kid"]);

    const text = formatWeeklyList(nested.slice(0, 3), "active", now, 4);
    const lines = text.split("\n");
    expect(lines[1]).toContain("每层子项 4 空格");
    expect(lines).toContain("- 主项");
    expect(lines).toContain("    - 子项");
    expect(lines).toContain("        - 孙项");
    expect(lines).toContain("            (12-09 11:30) 孙项进展");
    expect(lines).toContain("        (12-09 10:00) 子项进展");
    expect(lines).toContain("    (12-09 09:05) 主项今日进展");
  });
});

describe("修改父项（重新挂载）", () => {
  const root = item({ id: "r", title: "根" });
  const a = item({ id: "a", title: "A", parent_id: "r", sort_order: 1 });
  const b = item({ id: "b", title: "B", parent_id: "r", sort_order: 0 });
  const a1 = item({ id: "a1", title: "A1", parent_id: "a", sort_order: 1 });
  const a2 = item({ id: "a2", title: "A2", parent_id: "a", sort_order: 0 });
  const a1x = item({
    id: "a1x",
    title: "A1X",
    parent_id: "a1",
    sort_order: 0,
  });
  const all = [root, a, b, a1, a2, a1x];

  it("计算子树高度、后代关系与常量", () => {
    expect(TODO_MAX_CHILDREN).toBe(100);
    expect(todoSubtreeHeight(all, "r")).toBe(4);
    expect(todoSubtreeHeight(all, "a")).toBe(3);
    expect(todoSubtreeHeight(all, "a1")).toBe(2);
    expect(todoSubtreeHeight(all, "a1x")).toBe(1);
    expect(todoSubtreeHeight(all, "missing")).toBe(0);
    expect(isTodoDescendant(all, "r", "a1x")).toBe(true);
    expect(isTodoDescendant(all, "a", "a1x")).toBe(true);
    expect(isTodoDescendant(all, "a", "a")).toBe(false);
    expect(isTodoDescendant(all, "a1x", "r")).toBe(false);
    expect(isTodoDescendant(all, "r", "missing")).toBe(false);
    // Parent loops stay finite and treat each member as below the other.
    const loop = [
      item({ id: "c1", parent_id: "c2" }),
      item({ id: "c2", parent_id: "c1" }),
    ];
    expect(todoSubtreeHeight(loop, "c1")).toBe(2);
    expect(isTodoDescendant(loop, "c1", "c2")).toBe(true);
    expect(isTodoDescendant(loop, "c2", "c1")).toBe(true);
    expect(TODO_PARENT_LOOP_ERROR).toContain("自己");
    expect(TODO_PARENT_MISSING_ERROR).toBe("父待办不存在");
    expect(TODO_TOO_MANY_CHILDREN_ERROR).toContain(String(TODO_MAX_CHILDREN));
    expect(TODO_REPEAT_CHILD_ERROR).toBe("子项不支持独立重复规则");
  });

  it("拒绝自指、后代、缺失父项与不存在的条目", () => {
    expect(reparentTodoError(all, "missing", "r")).toBe("待办不存在");
    expect(reparentTodoError(all, "r", "r")).toBe(TODO_PARENT_LOOP_ERROR);
    expect(reparentTodoError(all, "r", "a")).toBe(TODO_PARENT_LOOP_ERROR);
    expect(reparentTodoError(all, "a", "a1")).toBe(TODO_PARENT_LOOP_ERROR);
    expect(reparentTodoError(all, "a1", "a1x")).toBe(TODO_PARENT_LOOP_ERROR);
    expect(reparentTodoError(all, "a", "gone")).toBe(TODO_PARENT_MISSING_ERROR);
    // Staying under the same parent, or clearing to the top level, is valid.
    expect(reparentTodoError(all, "a", "r")).toBeNull();
    expect(reparentTodoError(all, "a", null)).toBeNull();
  });

  it("整棵子树计入 5 层上限", () => {
    const target = item({ id: "t1", title: "目标 1" });
    const t2 = item({ id: "t2", parent_id: "t1", sort_order: 0 });
    const t3 = item({ id: "t3", parent_id: "t2", sort_order: 0 });
    const t4 = item({ id: "t4", parent_id: "t3", sort_order: 0 });
    const moving = item({ id: "m", title: "待移动" });
    const leaf = item({ id: "m1", parent_id: "m", sort_order: 0 });
    const depthItems = [target, t2, t3, t4, moving, leaf];
    // Target is level 4, the moved subtree is 2 levels tall -> 6 > 5.
    expect(reparentTodoError(depthItems, "m", "t4")).toBe(TODO_DEPTH_ERROR);
    // A leaf fits exactly at level 5; moving the pair under a level-3 parent fits.
    expect(reparentTodoError(depthItems, "m1", "t4")).toBeNull();
    expect(reparentTodoError(depthItems, "m", "t3")).toBeNull();
    // The existing 4-level chain can be moved under a root with its whole height.
    expect(reparentTodoError(all, "a", "b")).toBeNull();
  });

  it("重复任务、子项数量上限与完成/归档状态", () => {
    const repeating = item({
      id: "rep",
      repeat_rule: "daily",
      due_date: "2026-12-09",
    });
    const items = [...all, repeating];
    expect(reparentTodoError(items, "rep", "r")).toBe(TODO_REPEAT_CHILD_ERROR);
    expect(reparentTodoError(items, "rep", null)).toBeNull();
    // Clearing the repeat rule in the same edit makes the move legal.
    expect(reparentTodoError(items, "rep", "r", null)).toBeNull();

    const capParent = item({ id: "p", title: "满员父项" });
    const kids = Array.from({ length: TODO_MAX_CHILDREN }, (_, index) =>
      item({ id: `k${index}`, parent_id: "p", sort_order: index }),
    );
    const extra = item({ id: "x", title: "额外" });
    const capped = [capParent, ...kids, extra];
    expect(reparentTodoError(capped, "x", "p")).toBe(
      TODO_TOO_MANY_CHILDREN_ERROR,
    );
    // Moving a child within its own full parent is a no-op, not an error.
    expect(reparentTodoError(capped, "k0", "p")).toBeNull();
    // A parent with one free slot accepts a move.
    expect(
      reparentTodoError(capped.slice(0, -2).concat(extra), "x", "p"),
    ).toBeNull();
  });

  it("父项候选按树顺序列出，排除自己、后代、超深与已满父项", () => {
    const optionsForA1 = todoParentOptions(all, "a1");
    expect(optionsForA1.map((option) => option.id)).toEqual([
      "r",
      "b",
      "a",
      "a2",
    ]);
    expect(optionsForA1.map((option) => option.depth)).toEqual([1, 2, 2, 3]);
    expect(optionsForA1.find((option) => option.id === "a2")?.path).toEqual([
      "根",
      "A",
      "A2",
    ]);
    // A is 3 levels tall, so level-3/4 candidates would push its subtree past 5.
    expect(todoParentOptions(all, "a").map((option) => option.id)).toEqual([
      "r",
      "b",
    ]);
    // The root's subtree is 4 levels tall; no other active row fits below it.
    expect(todoParentOptions(all, "r")).toEqual([]);

    const repeating = item({
      id: "rep",
      repeat_rule: "daily",
      due_date: "2026-12-09",
    });
    expect(todoParentOptions([...all, repeating], "rep")).toEqual([]);
    expect(
      todoParentOptions([...all, repeating], "rep", null).map((o) => o.id),
    ).toContain("r");
    const done = item({ id: "done", done: true, parent_id: "r" });
    const archived = item({ id: "arch", archived: true, parent_id: "r" });
    const hidden = [...all, done, archived];
    // Finished rows are neither listed nor offered as parents.
    expect(todoParentOptions(hidden, "done")).toEqual([]);
    expect(todoParentOptions(hidden, "arch")).toEqual([]);
    expect(todoParentOptions(hidden, "a1").map((o) => o.id)).toEqual([
      "r",
      "b",
      "a",
      "a2",
    ]);

    const capParent = item({ id: "p", title: "满员父项" });
    const kids = Array.from({ length: TODO_MAX_CHILDREN }, (_, index) =>
      item({ id: `k${index}`, parent_id: "p", sort_order: index }),
    );
    const extra = item({ id: "x", title: "额外" });
    const capped = [capParent, ...kids, extra];
    expect(todoParentOptions(capped, "x").map((o) => o.id)).not.toContain("p");
    // The current parent stays selectable even when the group is full.
    expect(todoParentOptions(capped, "k0").map((o) => o.id)).toContain("p");
  });

  it("父项候选按树层级组织，默认只显示顶层并逐级展开", () => {
    const tree = todoParentTree(all, "a1");
    expect(tree.map((node) => node.id)).toEqual(["r"]);
    expect(tree[0].selectable).toBe(true);
    expect(tree[0].children.map((node) => node.id)).toEqual(["b", "a"]);
    expect(tree[0].children[1].children.map((node) => node.id)).toEqual(["a2"]);
    expect(tree[0].children[1].children[0].depth).toBe(3);
    expect(tree[0].children[1].children[0].path).toEqual(["根", "A", "A2"]);
    expect(findTodoParentNode(tree, "a2")?.title).toBe("A2");
    expect(findTodoParentNode(tree, "a1")).toBeNull();
    expect(todoParentAncestorIds(tree, "a2")).toEqual(["r", "a"]);
    expect(todoParentAncestorIds(tree, "r")).toEqual([]);
    expect(todoParentAncestorIds(tree, "missing")).toEqual([]);
    // Default collapsed: only the root is visible, not its descendants.
    expect(
      flattenTodoParentRows(tree, () => false).map((row) => row.node.id),
    ).toEqual(["r"]);
    // Expanding one level reveals only direct children.
    expect(
      flattenTodoParentRows(tree, (id) => id === "r").map((row) => row.node.id),
    ).toEqual(["r", "b", "a"]);
    expect(
      flattenTodoParentRows(tree, (id) => id === "r" || id === "a").map(
        (row) => row.node.id,
      ),
    ).toEqual(["r", "b", "a", "a2"]);
    expect(todoParentTree(all, "r")).toEqual([]);
    expect(todoParentTree(all, "missing")).toEqual([]);
  });

  it("超出深度上限的父项分支从候选树中剪除", () => {
    const t1 = item({ id: "t1", title: "目标 1" });
    const t2 = item({ id: "t2", parent_id: "t1", sort_order: 0 });
    const t3 = item({ id: "t3", parent_id: "t2", sort_order: 0 });
    const t4 = item({ id: "t4", parent_id: "t3", sort_order: 0 });
    const moving = item({ id: "m", title: "待移动" });
    const leaf = item({ id: "m1", parent_id: "m", sort_order: 0 });
    const depthItems = [t1, t2, t3, t4, moving, leaf];
    // m is two levels tall: level 3 + 2 fits exactly, level 4 would exceed 5.
    const tree = todoParentTree(depthItems, "m");
    expect(tree.map((node) => node.id)).toEqual(["t1"]);
    expect(tree[0].children.map((node) => node.id)).toEqual(["t2"]);
    expect(tree[0].children[0].children.map((node) => node.id)).toEqual(["t3"]);
    expect(tree[0].children[0].children[0].children).toEqual([]);
    expect(todoParentOptions(depthItems, "m").map((o) => o.id)).toEqual([
      "t1",
      "t2",
      "t3",
    ]);
    // The leaf fits under t4 (4 + 1 = 5), so the full chain stays available.
    expect(todoParentOptions(depthItems, "m1").map((o) => o.id)).toEqual([
      "t1",
      "t2",
      "t3",
      "t4",
      "m",
    ]);
  });

  it("已满父项作为不可选分组保留，仍可展开选择其子项", () => {
    const capParent = item({ id: "p", title: "满员父项" });
    const kids = Array.from({ length: TODO_MAX_CHILDREN }, (_, index) =>
      item({ id: `k${index}`, parent_id: "p", sort_order: index }),
    );
    const extra = item({ id: "x", title: "额外" });
    const capped = [capParent, ...kids, extra];
    const tree = todoParentTree(capped, "x");
    expect(tree).toHaveLength(1);
    expect(tree[0].id).toBe("p");
    expect(tree[0].selectable).toBe(false);
    expect(tree[0].reason).toBe(TODO_TOO_MANY_CHILDREN_ERROR);
    expect(tree[0].children).toHaveLength(TODO_MAX_CHILDREN);
    expect(tree[0].children[0].selectable).toBe(true);
    expect(todoParentOptions(capped, "x").map((o) => o.id)).not.toContain("p");
    expect(todoParentOptions(capped, "x")).toHaveLength(TODO_MAX_CHILDREN);
    const current = todoParentTree(capped, "k0");
    expect(current[0].id).toBe("p");
    expect(current[0].selectable).toBe(true);
    expect(current[0].children).toHaveLength(TODO_MAX_CHILDREN - 1);
    // Searching the group title still exposes its branches: the group itself
    // cannot be chosen, but its selectable children must stay reachable.
    const found = filterTodoParentTree(tree, "满员父项");
    expect(found).toHaveLength(1);
    expect(found[0].matched).toBe(true);
    expect(found[0].selectable).toBe(false);
    expect(found[0].children).toHaveLength(TODO_MAX_CHILDREN);
    expect(found[0].children[0].matched).toBe(false);
  });

  it("搜索父项保留祖先路径并标记真正匹配的行", () => {
    const tree = todoParentTree(all, "a1");
    const found = filterTodoParentTree(tree, "A2");
    expect(found).toHaveLength(1);
    expect(found[0].id).toBe("r");
    expect(found[0].matched).toBe(false);
    expect(found[0].children.map((node) => node.id)).toEqual(["a"]);
    expect(found[0].children[0].matched).toBe(false);
    expect(found[0].children[0].children.map((node) => node.id)).toEqual([
      "a2",
    ]);
    expect(found[0].children[0].children[0].matched).toBe(true);
    expect(filterTodoParentTree(tree, "zzz")).toEqual([]);
    expect(filterTodoParentTree(tree, "  ")).toBe(tree);
    const broad = filterTodoParentTree(tree, "A");
    expect(broad[0].matched).toBe(false);
    expect(broad[0].children.map((node) => node.id)).toEqual(["a"]);
    expect(broad[0].children[0].matched).toBe(true);
    expect(broad[0].children[0].children.map((node) => node.id)).toEqual([
      "a2",
    ]);
    const rootMatch = filterTodoParentTree(tree, "根");
    expect(rootMatch.map((node) => node.id)).toEqual(["r"]);
    expect(rootMatch[0].matched).toBe(true);
  });

  it("拖动落点解析：设子项、设顶层、无效与无变化", () => {
    expect(resolveTodoParentDrop(all, "a1", "b")).toEqual({
      itemId: "a1",
      parentId: "b",
    });
    expect(resolveTodoParentDrop(all, "a1", null)).toEqual({
      itemId: "a1",
      parentId: null,
    });
    expect(resolveTodoParentDrop(all, "r", null)).toBeNull();
    expect(resolveTodoParentDrop(all, "a", "r")).toBeNull();
    expect(resolveTodoParentDrop(all, "a", "a")).toBeNull();
    expect(resolveTodoParentDrop(all, "a", "a1")).toBeNull();
    expect(resolveTodoParentDrop(all, "a", "missing")).toBeNull();
    expect(resolveTodoParentDrop(all, "missing", "b")).toBeNull();
    // Moving the 4-level root under a level-2 row would exceed the depth cap.
    expect(resolveTodoParentDrop(all, "r", "b")).toBeNull();
    const leaf = item({ id: "x", title: "叶子" });
    expect(resolveTodoParentDrop([...all, leaf], "x", "b")).toEqual({
      itemId: "x",
      parentId: "b",
    });
  });
});

describe("四象限子项路径", () => {
  // a -> b -> d, a -> c
  const base = (): TodoItem[] => [
    item({ id: "a", title: "a" }),
    item({ id: "b", title: "b", parent_id: "a", sort_order: 0 }),
    item({ id: "c", title: "c", parent_id: "a", sort_order: 1 }),
    item({ id: "d", title: "d", parent_id: "b", sort_order: 0 }),
  ];
  const rowsFor = (items: TodoItem[], id: string) => {
    const node = findTodoNode(buildTodoTreeNested(items), id);
    return node ? quadrantRowsForRoot(node) : [];
  };
  const labels = (rows: ReturnType<typeof quadrantRowsForRoot>) =>
    rows.map((row) => row.path.join("-"));

  it("最深层子项显示完整路径 a-b-d 与 a-c", () => {
    const rows = rowsFor(base(), "a");
    expect(labels(rows)).toEqual(["a-b-d", "a-c"]);
    expect(rows.map((row) => row.item.id)).toEqual(["d", "c"]);
    expect(rows.every((row) => row.root.id === "a")).toBe(true);
  });

  it("完成子项省略；某节点子项全部完成时只显示该父项", () => {
    const dDone = base().map((row) =>
      row.id === "d" ? { ...row, done: true } : row,
    );
    const partial = rowsFor(dDone, "a");
    expect(labels(partial)).toEqual(["a-b", "a-c"]);
    expect(partial.map((row) => row.item.id)).toEqual(["b", "c"]);

    const allDone = base().map((row) =>
      row.id === "b" || row.id === "c" || row.id === "d"
        ? { ...row, done: true }
        : row,
    );
    const collapsed = rowsFor(allDone, "a");
    expect(labels(collapsed)).toEqual(["a"]);
    expect(collapsed[0].item.id).toBe("a");
  });

  it("已完成分支整棵跳过，顶层自身完成时不显示", () => {
    const bDone = base().map((row) =>
      row.id === "b" ? { ...row, done: true } : row,
    );
    // d 仍为未完成的手改数据也跟随已完成的父项隐藏。
    expect(labels(rowsFor(bDone, "a"))).toEqual(["a-c"]);

    const rootDone = base().map((row) =>
      row.id === "a" ? { ...row, done: true } : row,
    );
    expect(rowsFor(rootDone, "a")).toEqual([]);
  });

  it("无子项顶层与多层中间父项按层级和排序展开", () => {
    const items = [
      item({ id: "leaf", title: "单条" }),
      item({ id: "r", title: "r" }),
      item({ id: "x", title: "x", parent_id: "r", sort_order: 1 }),
      item({ id: "y", title: "y", parent_id: "r", sort_order: 0 }),
      item({ id: "z", title: "z", parent_id: "x", sort_order: 0 }),
    ];
    expect(labels(rowsFor(items, "leaf"))).toEqual(["单条"]);
    expect(labels(rowsFor(items, "r"))).toEqual(["r-y", "r-x-z"]);
  });
});

describe("子项显示方式", () => {
  const children = ["c1", "c2", "c3", "c4"].map((id) => item({ id }));

  it("折叠/隐藏不改变树中的子项数量", () => {
    expect(visibleTodoChildren(children, { mode: "collapsed" }, false)).toEqual(
      [],
    );
    expect(
      visibleTodoChildren(children, { mode: "collapsed" }, true),
    ).toHaveLength(4);
    expect(visibleTodoChildren(children, { mode: "hidden" }, true)).toEqual([]);
    expect(
      buildTodoTree([
        item({ id: "p" }),
        ...children.map((c) => ({ ...c, parent_id: "p" })),
      ])[0].children,
    ).toHaveLength(4);
  });

  it("前 N 项默认收起只看前 N 个，展开后看全部", () => {
    expect(
      visibleTodoChildren(children, { mode: "first", limit: 2 }, false).map(
        (c) => c.id,
      ),
    ).toEqual(["c1", "c2"]);
    expect(
      visibleTodoChildren(children, { mode: "first", limit: 2 }, true).map(
        (c) => c.id,
      ),
    ).toEqual(["c1", "c2", "c3", "c4"]);
    expect(
      visibleTodoChildren(children, { mode: "all" }, false).map((c) => c.id),
    ).toEqual(["c1", "c2", "c3", "c4"]);
  });

  it("本地偏好往返解析，缺失或损坏值回退到折叠", () => {
    const view = { mode: "first" as const, limit: 3 };
    expect(parseChildView(formatChildView(view))).toEqual(view);
    expect(parseChildView('{"mode":"hidden"}')).toEqual({ mode: "hidden" });
    expect(parseChildView('{"mode":"all"}')).toEqual({ mode: "all" });
    expect(parseChildView(null)).toEqual({ mode: "collapsed" });
    expect(parseChildView("{oops")).toEqual({ mode: "collapsed" });
    expect(parseChildView('{"mode":"first","limit":0}')).toEqual({
      mode: "first",
      limit: 1,
    });
  });
  it("隐藏模式只保留父项计数，不显示展开按钮", () => {
    expect(visibleTodoChildren(children, { mode: "hidden" }, true)).toEqual([]);
  });
});

describe("条目行双击展开", () => {
  const parent = item({ id: "p" });
  const children = ["c1", "c2", "c3"].map((id) => item({ id }));

  it("折叠/前 N 项模式下有子项的行都可以切换（含已完成的嵌套行）", () => {
    expect(canToggleTodoChildren(parent, children, { mode: "collapsed" })).toBe(
      true,
    );
    expect(
      canToggleTodoChildren(parent, children, { mode: "first", limit: 2 }),
    ).toBe(true);
    expect(canToggleTodoChildren(parent, children, { mode: "hidden" })).toBe(
      false,
    );
    expect(canToggleTodoChildren(parent, children, { mode: "all" })).toBe(
      false,
    );
    // 已完成的嵌套行仍可展开查看自己的已完成子项。
    expect(
      canToggleTodoChildren({ ...parent, done: true }, children, {
        mode: "collapsed",
      }),
    ).toBe(true);
    // 归档行没有子项（传空 children），自然不响应双击。
    expect(canToggleTodoChildren(parent, [], { mode: "collapsed" })).toBe(
      false,
    );
  });

  it("可切换行切换后确实改变可见子项", () => {
    const view = { mode: "first" as const, limit: 2 };
    expect(
      canToggleTodoChildren(parent, children, view) &&
        visibleTodoChildren(children, view, false).length,
    ).toBe(2);
    expect(visibleTodoChildren(children, view, true).length).toBe(3);
  });

  it("按钮和表单上的双击交给控件本身，标题与空白落在行上", () => {
    const control = (closest: (selector: string) => Element | null) =>
      ({ closest }) as unknown as Element;
    const selector =
      "button, input, select, textarea, a, form, [contenteditable], [role='button']";
    expect(isTodoRowDoubleClickTarget(null)).toBe(true);
    expect(isTodoRowDoubleClickTarget({} as EventTarget)).toBe(true);
    expect(isTodoRowDoubleClickTarget(control(() => null))).toBe(true);
    expect(
      isTodoRowDoubleClickTarget(
        control((query) => (query === selector ? control(() => null) : null)),
      ),
    ).toBe(false);
  });
});

describe("清单行拖动排序", () => {
  it("reorderIdsByPosition 把拖动项插到目标行前后", () => {
    const ids = ["a", "b", "c", "d"];
    expect(reorderIdsByPosition(ids, "a", "c", "after")).toEqual([
      "b",
      "c",
      "a",
      "d",
    ]);
    expect(reorderIdsByPosition(ids, "d", "b", "before")).toEqual([
      "a",
      "d",
      "b",
      "c",
    ]);
    // 反向拖动和相邻位置也保持完整列表。
    expect(reorderIdsByPosition(ids, "c", "a", "before")).toEqual([
      "c",
      "a",
      "b",
      "d",
    ]);
    expect(reorderIdsByPosition(ids, "b", "a", "after")).toEqual(ids);
    // 拖到自己、目标不在同一组或列表不完整时原样返回，由调用方判为无变化。
    expect(reorderIdsByPosition(ids, "b", "b", "before")).toEqual(ids);
    expect(reorderIdsByPosition(ids, "x", "b", "before")).toEqual(ids);
    expect(reorderIdsByPosition(ids, "b", "x", "after")).toEqual(ids);
  });

  it("todoRowDropZone 上/下边缘插入、中间设为子项", () => {
    // 行高 40，top=100：ratio 0.3 与 0.7 属于中间区，边缘只认更靠外的部分。
    expect(todoRowDropZone(100, 100, 40)).toBe("before");
    expect(todoRowDropZone(111, 100, 40)).toBe("before");
    expect(todoRowDropZone(112, 100, 40)).toBe("child");
    expect(todoRowDropZone(120, 100, 40)).toBe("child");
    expect(todoRowDropZone(128, 100, 40)).toBe("child");
    expect(todoRowDropZone(129, 100, 40)).toBe("after");
    expect(todoRowDropZone(140, 100, 40)).toBe("after");
    // 折叠或尚未布局的行没有高度，退回子项落点。
    expect(todoRowDropZone(100, 100, 0)).toBe("child");
  });

  it("只在行的空白和标题区域开始拖动，控件不触发", () => {
    const control = (closest: (selector: string) => Element | null) =>
      ({ closest }) as unknown as Element;
    const selector =
      "button, input, select, textarea, a, form, label, [contenteditable], [role='button'], .todo-actions, .todo-edit";
    expect(isTodoRowDragTarget(null)).toBe(true);
    expect(isTodoRowDragTarget({} as EventTarget)).toBe(true);
    expect(isTodoRowDragTarget(control(() => null))).toBe(true);
    expect(
      isTodoRowDragTarget(
        control((query) => (query === selector ? control(() => null) : null)),
      ),
    ).toBe(false);
  });
});

describe("搜索", () => {
  const items = [
    item({ id: "a", title: "写周报" }),
    item({ id: "b", title: "Review PR", notes: "看看 周报 相关改动" }),
    item({ id: "c", title: "整理", tags: ["周报"] }),
  ];

  it("匹配标题、备注与标签，且不改顺序", () => {
    expect(filterTodos(items, "").map((i) => i.id)).toEqual(["a", "b", "c"]);
    expect(filterTodos(items, "周报").map((i) => i.id)).toEqual([
      "a",
      "b",
      "c",
    ]);
    expect(filterTodos(items, "review").map((i) => i.id)).toEqual(["b"]);
    expect(filterTodos(items, "zzz")).toEqual([]);
  });
});

describe("日历分桶", () => {
  it("一周从周一开始", () => {
    expect(calendarWindow("week", "2026-12-09")).toEqual({
      start: "2026-12-07",
      end: "2026-12-13",
    });
  });

  it("周视图分为四列：周一单列，周二三、周四五、周六日各占一列", () => {
    expect(calendarWeekColumns("2026-12-07")).toEqual([
      ["2026-12-07"],
      ["2026-12-08", "2026-12-09"],
      ["2026-12-10", "2026-12-11"],
      ["2026-12-12", "2026-12-13"],
    ]);
    expect(calendarWeekColumns("2026-12-28")).toEqual([
      ["2026-12-28"],
      ["2026-12-29", "2026-12-30"],
      ["2026-12-31", "2027-01-01"],
      ["2027-01-02", "2027-01-03"],
    ]);
  });

  it("月窗口覆盖整月", () => {
    expect(calendarWindow("month", "2026-12-09")).toEqual({
      start: "2026-12-01",
      end: "2026-12-31",
    });
    expect(calendarWindow("month", "2026-02-15")).toEqual({
      start: "2026-02-01",
      end: "2026-02-28",
    });
  });

  it("日/周/月都能前后移动", () => {
    expect(shiftAnchor("day", "2026-12-09", 1)).toBe("2026-12-10");
    expect(shiftAnchor("week", "2026-12-09", -1)).toBe("2026-12-02");
    expect(shiftAnchor("month", "2026-12-09", 1)).toBe("2027-01-09");
  });

  it("按截止日期落格，无截止日期落在创建当天", () => {
    const buckets = bucketByDay(
      [
        item({ id: "a", due_date: "2026-12-09" }),
        item({ id: "b", created_at: "2026-12-10T09:00:00+08:00" }),
        item({ id: "c", due_date: "2026-12-20" }),
      ],
      "2026-12-09",
      "2026-12-13",
    );
    expect([...buckets.keys()].sort()).toEqual(["2026-12-09", "2026-12-10"]);
    expect(buckets.get("2026-12-09")?.map((i) => i.id)).toEqual(["a"]);
    expect(buckets.get("2026-12-10")?.map((i) => i.id)).toEqual(["b"]);
  });

  it("日历只保留日/周/月三个尺度，不再提供日程尺度", () => {
    expect(CALENDAR_SCALES).toEqual([
      { value: "day", label: "日" },
      { value: "week", label: "周" },
      { value: "month", label: "月" },
    ]);
  });

  it("月网格是整周对齐的格子", () => {
    const cells = monthGrid("2026-12-09");
    expect(cells[0]).toBe("2026-11-30");
    expect(cells.length % 7).toBe(0);
    expect(cells).toContain("2026-12-31");
  });

  it("todayKeyOf 用本机时区", () => {
    expect(todayKeyOf(new Date(2026, 11, 9))).toBe("2026-12-09");
  });
});

describe("时间戳渲染", () => {
  const now = new Date(2026, 11, 9, 20, 0);

  it("今天只显示时刻", () => {
    // Build both stamps from local calendar fields so the "same day" case
    // holds in any runner timezone (CI uses UTC, local dev uses UTC+8).
    const today = new Date(2026, 11, 9, 9, 5);
    const iso = `${today.getFullYear()}-${String(today.getMonth() + 1).padStart(2, "0")}-${String(today.getDate()).padStart(2, "0")}T09:05:00`;
    expect(formatTodoTime(iso, new Date(2026, 11, 9, 20, 0))).toBe(
      "今天 09:05",
    );
  });

  it("跨年保留年份，空值与坏值为空串", () => {
    // The stamp is rendered in the machine's local zone, so derive the
    // expectation from the same Date rather than hard-coding UTC+8 (CI runs UTC).
    const old = new Date("2025-01-02T07:08:00+08:00");
    const clock = `${String(old.getHours()).padStart(2, "0")}:${String(old.getMinutes()).padStart(2, "0")}`;
    expect(formatTodoTime("2025-01-02T07:08:00+08:00", now)).toBe(
      `${old.getFullYear()}-${String(old.getMonth() + 1).padStart(2, "0")}-${String(old.getDate()).padStart(2, "0")} ${clock}`,
    );
    expect(formatTodoTime(null, now)).toBe("");
    expect(formatTodoTime("not-a-date", now)).toBe("");
  });
});

describe("按周导出清单", () => {
  const now = new Date(2026, 11, 9, 20, 0); // Tue of the Dec 7–13 week
  const items: TodoItem[] = [
    item({
      id: "p-done",
      title: "完成主项",
      done: true,
      done_at: "2026-12-08T16:30:00+08:00",
      progress: [{ at: "2026-12-08T15:00:00+08:00", text: "主项进展" }],
    }),
    item({
      id: "p-active",
      title: "进行主项",
      due_date: "2026-12-20",
      progress: [{ at: "2026-12-09T09:05:00+08:00", text: "主项今日进展" }],
    }),
    item({
      id: "p-old",
      title: "过期主项",
      done: false,
      due_date: "2026-12-01",
    }),
    item({
      id: "c-done",
      title: "完成子项",
      parent_id: "p-done",
      done: true,
      done_at: "2026-12-09T10:00:00+08:00",
      progress: [{ at: "2026-12-09T10:30:00+08:00", text: "子项进展" }],
    }),
    item({
      id: "c-active",
      title: "进行子项",
      parent_id: "p-active",
      progress: [{ at: "2026-12-06T10:30:00+08:00", text: "上周进展" }],
    }),
  ];

  it("完成项按完成日期筛选，子项跟随", () => {
    const ids = selectWeeklyTodos(items, "done", now).map((i) => i.id);
    expect(ids).toEqual(["p-done", "c-done"]);
  });

  it("进行中项按无完成时间或截止日期不早于本周一筛选", () => {
    const ids = selectWeeklyTodos(items, "active", now).map((i) => i.id);
    expect(ids).toEqual(["p-active", "c-active"]);
  });

  it("分级缩进与进展时间戳正确", () => {
    const text = formatWeeklyList(
      items.filter((i) => i.id === "p-active" || i.id === "c-active"),
      "active",
      now,
      4,
    );
    const lines = text.split("\n");
    expect(lines[0]).toContain("2026-12-07 ~ 2026-12-13");
    expect(lines).toContain("- 进行主项");
    expect(lines).toContain("    - 进行子项");
    expect(lines).toContain("    (12-09 09:05) 主项今日进展");
    expect(text).not.toContain("上周进展");
  });
});

describe("父项数量上限与循环校验", () => {
  const summary = {
    active: 3,
    completed: 99,
    archived: 0,
    done_today: 0,
    top_level: 2,
    children: { p: { total: 100, done: 99 } },
  };

  it("摘要计数覆盖已完成子项与顶层数量", () => {
    expect(todoParentCounts(null)).toBeNull();
    const counts = todoParentCounts(summary);
    expect(counts?.childTotals?.p?.total).toBe(100);
    expect(counts?.topLevelCount).toBe(2);
    expect(
      todoParentCounts({ ...summary, top_level: TODO_MAX_ITEMS })
        ?.topLevelCount,
    ).toBe(TODO_MAX_ITEMS);
  });

  it("归档根条目不计入顶层配额", () => {
    const counts = todoParentCounts({
      ...summary,
      active: 3,
      completed: 0,
      archived: 600,
      top_level: 3,
    });
    expect(counts?.topLevelCount).toBe(3);
    const child = item({ id: "child", parent_id: "p" });
    expect(todoParentTopBlockedReason(child, counts)).toBeNull();
    expect(
      reparentTodoError([child], "child", null, undefined, counts),
    ).toBeNull();
    expect(resolveTodoParentDrop([child], "child", null, counts)).toEqual({
      itemId: "child",
      parentId: null,
    });
  });

  it("已完成子项也计入满员父项", () => {
    const p = item({ id: "p", title: "满员父项" });
    const k = item({ id: "k", parent_id: "p", sort_order: 0 });
    const x = item({ id: "x", title: "额外" });
    const partial = [p, k, x];
    const counts = todoParentCounts(summary);
    const tree = todoParentTree(partial, "x", undefined, counts);
    expect(tree).toHaveLength(1);
    expect(tree[0].id).toBe("p");
    expect(tree[0].selectable).toBe(false);
    expect(tree[0].reason).toBe(TODO_TOO_MANY_CHILDREN_ERROR);
    expect(reparentTodoError(partial, "x", "p", undefined, counts)).toBe(
      TODO_TOO_MANY_CHILDREN_ERROR,
    );
    // Staying under the same full parent is still a no-op.
    expect(todoParentTree(partial, "k", undefined, counts)[0].selectable).toBe(
      true,
    );
    expect(reparentTodoError(partial, "k", "p", undefined, counts)).toBeNull();
    expect(resolveTodoParentDrop(partial, "x", "p", counts)).toBeNull();
    expect(resolveTodoParentDrop(partial, "x", "p")).toEqual({
      itemId: "x",
      parentId: "p",
    });
  });

  it("顶层达到 500 条时拒绝移到顶层但顶层条目本身不受影响", () => {
    const tops = Array.from({ length: TODO_MAX_ITEMS }, (_, index) =>
      item({ id: `t${index}` }),
    );
    const child = item({ id: "child", parent_id: "t0" });
    const items = [...tops, child];
    const counts = {
      childTotals: { t0: { total: 1 } },
      topLevelCount: TODO_MAX_ITEMS,
    };
    expect(todoParentTopBlockedReason(child, counts)).toBe(TODO_FULL_ERROR);
    expect(reparentTodoError(items, "child", null, undefined, counts)).toBe(
      TODO_FULL_ERROR,
    );
    expect(resolveTodoParentDrop(items, "child", null, counts)).toBeNull();
    expect(todoParentTopBlockedReason(tops[0], counts)).toBeNull();
    expect(reparentTodoError(items, "t0", null, undefined, counts)).toBeNull();
    const room = { ...counts, topLevelCount: TODO_MAX_ITEMS - 1 };
    expect(todoParentTopBlockedReason(child, room)).toBeNull();
    expect(reparentTodoError(items, "child", null, undefined, room)).toBeNull();
    expect(resolveTodoParentDrop(items, "child", null, room)).toEqual({
      itemId: "child",
      parentId: null,
    });
  });

  it("父项链接成环时与后端一样拒绝作为父项", () => {
    const names = ["a", "b", "c", "d", "e"];
    const cyclic = names.map((id, index) =>
      item({ id, parent_id: names[(index + 1) % names.length], title: id }),
    );
    const x = item({ id: "x", title: "额外" });
    const items = [...cyclic, x];
    // Every loop member (and anything under it) would fail Rust's item_depth
    // cycle check, so none is offered; no selectable rows remain to expand.
    expect(todoParentTree(items, "x")).toEqual([]);
    expect(todoParentOptions(items, "x")).toEqual([]);
    for (const target of names) {
      expect(reparentTodoError(items, "x", target)).toBe(TODO_CYCLE_ERROR);
    }
  });

  it("很深的父项链只保留可容纳的层级", () => {
    const chain = Array.from({ length: 2000 }, (_, index) =>
      item({
        id: `c${index}`,
        title: `层 ${index}`,
        parent_id: index === 0 ? null : `c${index - 1}`,
      }),
    );
    const tree = todoParentTree(chain, "c1999");
    let node = tree[0];
    const ids: string[] = [];
    while (node) {
      ids.push(node.id);
      node = node.children[0];
    }
    expect(ids).toEqual(["c0", "c1", "c2", "c3"]);
    expect(findTodoParentNode(tree, "c3")?.path).toEqual([
      "层 0",
      "层 1",
      "层 2",
      "层 3",
    ]);
  });
});
