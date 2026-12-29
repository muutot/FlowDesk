import type { TodoItem } from "../../types";
import { dateKey } from "../../lib";
import {
  compareTodoBySavedOrder,
  validateDueDate,
  validateDueTime,
  validatePlannedDate,
  validateTags,
  validateTodoRepeat,
} from "../../todos";
import type { MyDayState } from "../../myDay";
import type { TodoSavedFilter } from "../../savedFilters";

let demoItems: TodoItem[] | null = null;

/** Swap the in-memory demo store (used by browser todo import). */
export function replaceDemoTodos(items: TodoItem[]): void {
  demoItems = items;
}

/** Local wall-clock RFC 3339 timestamp (with numeric offset), matching the
 *  timestamps written by the Rust stores. */
export function localStamp(date: Date = new Date()): string {
  const offset = -date.getTimezoneOffset();
  const sign = offset >= 0 ? "+" : "-";
  const abs = Math.abs(offset);
  const pad2 = (value: number) => String(value).padStart(2, "0");
  return `${String(date.getFullYear()).padStart(4, "0")}-${pad2(
    date.getMonth() + 1,
  )}-${pad2(date.getDate())}T${pad2(date.getHours())}:${pad2(
    date.getMinutes(),
  )}:${pad2(date.getSeconds())}${sign}${pad2(Math.floor(abs / 60))}:${pad2(
    abs % 60,
  )}`;
}

export function cleanDemoTags(tags: string[]): string[] {
  const cleaned: string[] = [];
  const seen = new Set<string>();
  for (const raw of tags) {
    const tag = raw.trim();
    if (!tag || seen.has(tag)) continue;
    seen.add(tag);
    cleaned.push(tag);
  }
  const error = validateTags(cleaned);
  if (error) throw new Error(error);
  return cleaned;
}

/** Trim and validate a due date/time pair. Clearing the date clears the time;
 *  a non-empty time without a date is rejected like the Rust store. */
export function cleanDemoDue(
  rawDate: string | null | undefined,
  rawTime: string | null | undefined,
  currentDate: string | null = null,
  currentTime: string | null = null,
): { due_date: string | null; due_time: string | null } {
  let dueDate: string | null;
  if (rawDate === undefined) {
    dueDate = currentDate;
  } else {
    const trimmed = (rawDate ?? "").trim();
    dueDate = trimmed || null;
    if (dueDate !== null) {
      const error = validateDueDate(dueDate);
      if (error) throw new Error(error);
    }
  }
  let dueTime: string | null;
  if (rawTime === undefined) {
    dueTime = currentTime;
  } else {
    const trimmed = (rawTime ?? "").trim();
    dueTime = trimmed || null;
    if (dueTime !== null) {
      if (dueDate === null) throw new Error("截止时间必须配合截止日期");
      const error = validateDueTime(dueTime);
      if (error) throw new Error(error);
    }
  }
  if (dueDate === null) dueTime = null;
  return { due_date: dueDate, due_time: dueTime };
}

/** Trim and validate a planned calendar day. Absent or blank clears it; a
 *  non-empty value must be a real `YYYY-MM-DD` day like the Rust store. */
export function cleanDemoPlanned(
  raw: string | null | undefined,
  current: string | null = null,
): string | null {
  if (raw === undefined) return current;
  const trimmed = (raw ?? "").trim();
  if (!trimmed) return null;
  const error = validatePlannedDate(trimmed);
  if (error) throw new Error(error);
  return trimmed;
}

export function cleanDemoRepeat(
  raw: string | null | undefined,
  dueDate: string | null,
  isChild: boolean,
): string | null {
  const trimmed = (raw ?? "").trim();
  const rule = trimmed || null;
  const error = validateTodoRepeat(rule, dueDate, isChild);
  if (error) throw new Error(error);
  return rule;
}

function shiftDemoIsoDate(date: string, days: number): string | null {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(date);
  if (!match) return null;
  const probe = new Date(0);
  probe.setUTCFullYear(
    Number(match[1]),
    Number(match[2]) - 1,
    Number(match[3]) + days,
  );
  const year = probe.getUTCFullYear();
  if (year < 1 || year > 9999) return null;
  return `${String(year).padStart(4, "0")}-${String(
    probe.getUTCMonth() + 1,
  ).padStart(2, "0")}-${String(probe.getUTCDate()).padStart(2, "0")}`;
}

function demoDaysInMonth(year: number, month: number): number {
  if (month === 2) {
    const leap = (year % 4 === 0 && year % 100 !== 0) || year % 400 === 0;
    return leap ? 29 : 28;
  }
  return [31, 0, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][month - 1];
}

/** Next due date for a completed recurring root, mirroring `next_occurrence`
 *  in src/todo.rs (monthly uses the stored anchor day when available). */
export function nextDemoOccurrenceDate(
  date: string,
  rule: string,
  anchorDay: number | null,
): string | null {
  if (rule === "daily") return shiftDemoIsoDate(date, 1);
  if (rule === "weekly") return shiftDemoIsoDate(date, 7);
  if (rule !== "monthly") return null;
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(date);
  if (!match) return null;
  const year = Number(match[1]);
  const month = Number(match[2]);
  const day = Number(match[3]);
  const nextYear = month === 12 ? year + 1 : year;
  const nextMonth = month === 12 ? 1 : month + 1;
  if (nextYear > 9999) return null;
  const anchor =
    anchorDay !== null && anchorDay >= 1 && anchorDay <= 31 ? anchorDay : day;
  const nextDay = Math.min(anchor, demoDaysInMonth(nextYear, nextMonth));
  return `${String(nextYear).padStart(4, "0")}-${String(nextMonth).padStart(
    2,
    "0",
  )}-${String(nextDay).padStart(2, "0")}`;
}

export function demoItem(
  id: string,
  title: string,
  extra: Partial<TodoItem> = {},
): TodoItem {
  return {
    id,
    title,
    notes: "",
    done: false,
    archived: false,
    created_at: localStamp(),
    done_at: null,
    due_date: null,
    due_time: null,
    planned_date: null,
    repeat_rule: null,
    duration_minutes: null,
    reminder_lead_seconds: null,
    priority: 0,
    tags: [],
    parent_id: null,
    manual_complete: false,
    progress: [],
    ...extra,
  };
}
/**
 * Default demo todos: every field the todo feature supports (dates, times,
 * priorities 0-3, tags, notes, estimates, lead reminders, daily/weekly/monthly
 * repeats, progress notes and a five-level subtree) plus overdue, due-today,
 * upcoming and completed states. Dates stay relative to the local day the
 * fixture is built so every workbench, calendar and review view has content.
 * Browser-only: never read or written in desktop mode.
 */
export function demoFixtures(): TodoItem[] {
  if (demoItems) return demoItems;
  const supplied =
    typeof window !== "undefined" ? window.__TODO_FIXTURE__ : undefined;
  if (supplied) {
    // Clone once so writes stay in this store and never touch the caller's
    // fixture array or objects.
    demoItems = supplied.map((item) => ({
      ...item,
      tags: [...(item.tags ?? [])],
      progress: (item.progress ?? []).map((entry) => ({ ...entry })),
    }));
    return demoItems;
  }
  const now = new Date();
  const nowIso = localStamp(now);
  /** Local `YYYY-MM-DD` at noon `offset` days from today. */
  const day = (offset: number) => {
    const d = new Date(
      now.getFullYear(),
      now.getMonth(),
      now.getDate() + offset,
      12,
    );
    return dateKey(d);
  };
  /** Local-time stamp `offset` days from today at `hour:minute`. */
  const stamp = (offset: number, hour = 9, minute = 0) =>
    localStamp(
      new Date(
        now.getFullYear(),
        now.getMonth(),
        now.getDate() + offset,
        hour,
        minute,
      ),
    );
  demoItems = [
    demoItem("demo-release-fix", "修复发布阻断问题", {
      notes: "线上回归集中在批量导入后的索引刷新：先回滚，再补修复与回归用例。",
      created_at: stamp(-2, 9, 30),
      due_date: day(-1),
      due_time: "18:00",
      duration_minutes: 90,
      reminder_lead_seconds: 1800,
      priority: 3,
      tags: ["工作", "发布"],
      progress: [{ at: nowIso, text: "已定位到索引刷新时的空批次判断" }],
    }),
    demoItem("demo-weekly-materials", "准备周会材料", {
      notes: "汇总本周进度、风险与下周计划，提前发到项目群。",
      created_at: stamp(-1, 14, 0),
      due_date: day(0),
      planned_date: day(0),
      duration_minutes: 45,
      reminder_lead_seconds: 900,
      priority: 2,
      tags: ["会议", "准备"],
      progress: [{ at: stamp(-1, 16, 20), text: "已收集各组进展摘要" }],
    }),
    demoItem("demo-daily-review", "每日代码审查", {
      notes: "每天下班前清空待审 PR 队列。",
      created_at: stamp(-5, 10, 0),
      due_date: day(0),
      repeat_rule: "daily",
      duration_minutes: 30,
      reminder_lead_seconds: 600,
      priority: 1,
      tags: ["评审", "日常"],
    }),
    demoItem("demo-paper", "论文阅读", {
      notes: "精读长上下文注意力与 MoE 推理优化，整理成组内分享材料。",
      created_at: stamp(-6, 9, 0),
      due_date: day(2),
      due_time: "18:00",
      planned_date: day(0),
      duration_minutes: 90,
      reminder_lead_seconds: 3600,
      priority: 3,
      tags: ["研究", "论文"],
      progress: [{ at: stamp(-1, 15, 0), text: "梳理完引言与相关工作" }],
    }),
    demoItem("demo-torch", "Torchtitan", {
      notes: "跟进训练配置迁移，对比 HiF8 / mxfp8 / W4a8 三种量化方案。",
      created_at: stamp(-10, 9, 0),
      due_date: day(4),
      due_time: "17:00",
      duration_minutes: 180,
      reminder_lead_seconds: 86400,
      priority: 2,
      tags: ["工作", "训练"],
      progress: [{ at: stamp(-1, 16, 0), text: "确认训练配置与基线" }],
    }),
    demoItem("demo-profile", "Profile 分析", {
      notes: "分析训练吞吐瓶颈，定位注意力 kernel 的主要耗时。",
      created_at: stamp(-25, 10, 0),
      planned_date: day(-1),
      duration_minutes: 60,
      priority: 1,
      tags: ["性能"],
      progress: [
        { at: stamp(-20, 11, 0), text: "定位到注意力 kernel 为主要耗时" },
      ],
    }),
    demoItem("demo-review", "CodeReview", {
      notes: "本周待评审 PR 清单，重点看自定义算子与内存占用。",
      created_at: stamp(-4, 9, 0),
      planned_date: day(0),
      duration_minutes: 60,
      priority: 3,
      tags: ["评审", "团队"],
      progress: [{ at: stamp(-1, 18, 0), text: "已评审两个算子 PR" }],
    }),
    demoItem("demo-arch-doc", "提交架构评审文档", {
      notes: "补充容量评估、故障演练与回滚方案后提交评审。",
      created_at: stamp(-3, 11, 0),
      due_date: day(1),
      due_time: "16:00",
      duration_minutes: 120,
      reminder_lead_seconds: 3600,
      priority: 3,
      tags: ["工作", "文档"],
      progress: [{ at: stamp(-1, 10, 30), text: "完成容量评估章节" }],
    }),
    demoItem("demo-quarter-review", "季度规划复盘", {
      notes: "复盘本季度目标完成度，确定下季度重点方向。",
      created_at: stamp(-2, 10, 0),
      due_date: day(5),
      duration_minutes: 90,
      reminder_lead_seconds: 7200,
      priority: 3,
      tags: ["规划", "团队"],
    }),
    demoItem("demo-weekly-plan", "每周复盘与计划", {
      notes: "回顾本周完成事项，安排下周重点。",
      created_at: stamp(-7, 9, 0),
      due_date: day(2),
      repeat_rule: "weekly",
      duration_minutes: 45,
      reminder_lead_seconds: 1800,
      priority: 2,
      tags: ["规划", "日常"],
    }),
    demoItem("demo-monthly-bills", "月度账单核对", {
      notes: "核对订阅服务与云资源账单，记录异常项。",
      created_at: stamp(-22, 9, 0),
      due_date: day(7),
      repeat_rule: "monthly",
      duration_minutes: 30,
      priority: 1,
      tags: ["生活", "财务"],
      progress: [{ at: stamp(-18, 10, 0), text: "上次核对的异常项已记录" }],
    }),
    demoItem("demo-desktop-tidy", "整理桌面截图", {
      priority: 0,
    }),
    demoItem("demo-clean-deps", "清理过期依赖", {
      notes: "移除未使用的依赖并确认构建通过。",
      created_at: stamp(-2, 10, 0),
      due_date: day(0),
      planned_date: day(0),
      done: true,
      done_at: nowIso,
      duration_minutes: 20,
      priority: 1,
      tags: ["维护"],
      progress: [{ at: nowIso, text: "移除两个未使用的包" }],
    }),
    demoItem("demo-release-notes", "编写接入文档", {
      notes: "补充快速接入步骤与常见问题。",
      created_at: stamp(-8, 9, 0),
      due_date: day(-2),
      done: true,
      archived: true,
      done_at: stamp(-2, 16, 0),
      duration_minutes: 60,
      priority: 2,
      tags: ["文档"],
      progress: [{ at: stamp(-2, 15, 0), text: "完成初稿并校对" }],
    }),
    demoItem("demo-done-parent", "发布 3.6.0 检查清单", {
      notes: "发布前检查项已全部确认。",
      created_at: stamp(-5, 9, 0),
      due_date: day(-1),
      done: true,
      done_at: stamp(-1, 18, 30),
      priority: 2,
      tags: ["发布"],
    }),
    demoItem("demo-paper-pangu", "Pangu", {
      parent_id: "demo-paper",
      sort_order: 0,
      notes: "重点看 KV 压缩与长上下文评测部分。",
      created_at: stamp(-5, 10, 0),
      due_date: day(1),
      due_time: "16:00",
      duration_minutes: 45,
      reminder_lead_seconds: 1800,
      priority: 2,
      tags: ["论文", "长上下文"],
      progress: [{ at: stamp(-2, 11, 0), text: "读完摘要，整理三条结论" }],
    }),
    demoItem("demo-paper-minimax", "Minimax M4", {
      parent_id: "demo-paper",
      sort_order: 1,
      notes: "对比稀疏注意力实现细节。",
      created_at: stamp(-5, 10, 30),
      done: true,
      done_at: stamp(-1, 17, 30),
      priority: 1,
      tags: ["论文"],
    }),
    demoItem("demo-paper-attention", "Attention", {
      parent_id: "demo-paper",
      sort_order: 2,
      notes: "关注 FlashAttention 变体的显存访问模式。",
      created_at: stamp(-5, 11, 0),
      priority: 2,
      tags: ["论文"],
    }),
    demoItem("demo-paper-megamoe", "MegaMoe", {
      parent_id: "demo-paper",
      sort_order: 3,
      notes: "记录 MoE 路由与负载均衡实验结论。",
      created_at: stamp(-5, 11, 30),
      priority: 1,
      tags: ["论文"],
    }),
    demoItem("demo-paper-kvu", "KVU", {
      parent_id: "demo-paper",
      sort_order: 4,
      notes: "确认 KV 缓存复用方案的评测指标。",
      created_at: stamp(-5, 12, 0),
      priority: 2,
      tags: ["论文", "长上下文"],
    }),
    demoItem("demo-paper-pangu-notes", "整理三条结论", {
      parent_id: "demo-paper-pangu",
      sort_order: 0,
      notes: "三条结论同步到组内文档，并附上对比表格。",
      created_at: stamp(-2, 12, 0),
      due_date: day(1),
      duration_minutes: 30,
      priority: 1,
      tags: ["论文", "文档"],
    }),
    demoItem("demo-paper-pangu-notes-table", "制作对比表格", {
      parent_id: "demo-paper-pangu-notes",
      sort_order: 0,
      notes: "列出 Pangu 与基线在长上下文任务上的指标。",
      created_at: stamp(-1, 10, 0),
      due_date: day(1),
      duration_minutes: 20,
      priority: 1,
      tags: ["论文"],
    }),
    demoItem("demo-paper-pangu-notes-check", "核对表格数据", {
      parent_id: "demo-paper-pangu-notes-table",
      sort_order: 0,
      notes: "逐项核对数字与实验日志。",
      created_at: stamp(-1, 11, 0),
      due_date: day(1),
      duration_minutes: 10,
      priority: 0,
      tags: ["论文"],
    }),
    demoItem("demo-torch-hif8", "deepseek v4.1 HiF8", {
      parent_id: "demo-torch",
      sort_order: 0,
      notes: "复测吞吐与显存占用。",
      created_at: stamp(-8, 10, 0),
      due_date: day(3),
      duration_minutes: 60,
      priority: 2,
      tags: ["训练", "量化"],
      progress: [
        { at: stamp(-3, 14, 0), text: "完成量化方案对比" },
        { at: stamp(-1, 17, 0), text: "复测吞吐与显存" },
      ],
    }),
    demoItem("demo-torch-mxfp8", "deepseek v4.1 mxfp8", {
      parent_id: "demo-torch",
      sort_order: 1,
      notes: "精度达标，结果已归档。",
      created_at: stamp(-8, 10, 30),
      done: true,
      done_at: stamp(-1, 18, 0),
      priority: 2,
      tags: ["训练", "量化"],
      progress: [{ at: stamp(-2, 16, 0), text: "确认精度达标并归档结果" }],
    }),
    demoItem("demo-torch-w4a8", "deepseek v4.1 W4a8", {
      parent_id: "demo-torch",
      sort_order: 2,
      notes: "低比特精度损失评估，整理回退阈值。",
      created_at: stamp(-8, 11, 0),
      duration_minutes: 45,
      priority: 1,
      tags: ["训练", "量化"],
    }),
    demoItem("demo-profile-deepseek", "Deepseek 4P", {
      parent_id: "demo-profile",
      sort_order: 0,
      notes: "整理 4P 并行配置下的 profiler 时间线。",
      created_at: stamp(-12, 10, 0),
      due_date: day(3),
      duration_minutes: 45,
      priority: 2,
      tags: ["性能"],
    }),
    demoItem("demo-review-gemm", "custom_gemm", {
      parent_id: "demo-review",
      sort_order: 0,
      notes: "检查边界处理与显存对齐。",
      created_at: stamp(-3, 10, 0),
      due_date: day(1),
      duration_minutes: 30,
      priority: 2,
      tags: ["评审"],
    }),
    demoItem("demo-done-parent-smoke", "回归冒烟测试", {
      parent_id: "demo-done-parent",
      sort_order: 0,
      notes: "核心流程与升级路径均已验证。",
      created_at: stamp(-3, 10, 0),
      done: true,
      done_at: stamp(-1, 16, 0),
      priority: 2,
      tags: ["发布"],
    }),
    demoItem("demo-done-parent-changelog", "更新变更日志", {
      parent_id: "demo-done-parent",
      sort_order: 1,
      notes: "补充新功能与修复项。",
      created_at: stamp(-3, 11, 0),
      done: true,
      done_at: stamp(-1, 17, 30),
      priority: 1,
      tags: ["发布", "文档"],
    }),
  ];
  return demoItems;
}

/** Demo "My today" prefs: focus marks and manual order for the fixture rows
 *  whose `planned_date` is today (three active tasks plus one completed), with
 *  `demo-profile` planned yesterday so the carry-over panel and the calendar's
 *  past-day plan both have content in memory. */
export function demoMyDayState(now: Date = new Date()): MyDayState {
  return {
    version: 3,
    day: dateKey(now),
    focusIds: ["demo-weekly-materials", "demo-paper"],
    order: [
      "demo-weekly-materials",
      "demo-paper",
      "demo-review",
      "demo-clean-deps",
    ],
  };
}

/** Demo saved filters covering priority, tags, relative dates and status. */
export function demoSavedFilters(): TodoSavedFilter[] {
  return [
    {
      id: "demo-filter-important",
      name: "高优先级未完成",
      match: "all",
      conditions: [
        { field: "priority", operator: "gte", value: 3 },
        { field: "status", operator: "equals", value: "active" },
      ],
    },
    {
      id: "demo-filter-papers",
      name: "待读论文",
      match: "all",
      conditions: [
        { field: "tags", operator: "contains", value: "论文" },
        { field: "status", operator: "not_equals", value: "done" },
      ],
    },
    {
      id: "demo-filter-week",
      name: "本周到期",
      match: "all",
      conditions: [
        { field: "due_date", operator: "relative", value: "this_week" },
        { field: "status", operator: "equals", value: "active" },
      ],
    },
  ];
}

/** Every id below `id` in the demo fixtures, nearest level first. */
export function demoDescendantIds(items: TodoItem[], id: string): string[] {
  const out: string[] = [];
  const seen = new Set([id]);
  const queue = [id];
  for (let cursor = 0; cursor < queue.length; cursor++) {
    const parentId = queue[cursor];
    for (const item of items) {
      if (item.parent_id === parentId && !seen.has(item.id)) {
        seen.add(item.id);
        out.push(item.id);
        queue.push(item.id);
      }
    }
  }
  return out;
}

/** Stable saved-order view for demo rows: roots first (manual slots before
 *  rows without one), then children in saved sibling order, matching the Rust
 *  store's active list. Ties keep the fixture order like the backend fallback. */
export function demoActiveOrder(items: TodoItem[]): TodoItem[] {
  const roots = items.filter((item) => !item.parent_id);
  const children = items.filter((item) => item.parent_id);
  roots.sort(compareTodoBySavedOrder);
  children.sort(compareTodoBySavedOrder);
  return [...roots, ...children];
}
