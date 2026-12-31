import { afterEach, describe, expect, it, vi } from "vitest";
import {
  canJoinMyDay,
  dueState,
  isImportantTodo,
  todoDepthOf,
  todoStats,
  todayKeyOf,
  buildTodoTree,
  buildTodoTreeNested,
  findTodoNode,
  quadrantRowsForRoot,
  validateDueDate,
  validateDueTime,
  validateTags,
  validateTodoNotes,
  validateTodoTitle,
} from "./todos";
import {
  myDayEstimatedMinutes,
  myDayLeftovers,
  orderedMyDayItems,
  plannedTodayItems,
  reconcileMyDay,
} from "./myDay";
import { matchesSavedFilter } from "./savedFilters";
import { completedInRange, weeklyReview } from "./weeklyReview";
import type { ForegroundReport, MeetingInput, TodoItem } from "./types";
import {
  draftToMeetingInput,
  meetingCalendarWindow,
  meetingEventsForRange,
  meetingToDraft,
  weekdayOfDate,
} from "./meetings";
import { demoReport, shiftDate } from "./lib";
import { appSource } from "./appSource.mjs";

async function loadService(search: string, fixture?: TodoItem[]) {
  vi.stubGlobal("location", new URL("http://127.0.0.1:1420/" + search));
  vi.stubGlobal("window", {
    __TODO_FIXTURE__: fixture,
    localStorage: {
      getItem: () => null,
      setItem: () => {
        throw new Error("demo mode must not write localStorage");
      },
    },
  });
  vi.resetModules();
  return import("./service");
}

function fixtureTodo(overrides: Partial<TodoItem> = {}): TodoItem {
  return {
    id: "fixture-1",
    title: "外部待办",
    notes: "外部备注",
    done: false,
    archived: false,
    created_at: "2026-12-15T07:00:00+08:00",
    done_at: null,
    due_date: null,
    due_time: null,
    repeat_rule: null,
    duration_minutes: null,
    reminder_lead_seconds: null,
    priority: 0,
    tags: ["外部"],
    parent_id: null,
    progress: [],
    ...overrides,
  };
}

function baseMeeting(): MeetingInput {
  return {
    title: "校验会议",
    date: "2026-12-07",
    start_time: "09:00",
    duration_minutes: 30,
    repeat: "none",
  };
}

function meetingInput(overrides: Record<string, unknown> = {}): MeetingInput {
  return { ...baseMeeting(), ...overrides } as MeetingInput;
}

const reportSeconds = (report: ForegroundReport) =>
  report.by_hour.reduce(
    (total, hour) =>
      total + hour.categories.reduce((sum, cat) => sum + cat.seconds, 0),
    0,
  );

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.resetModules();
});

describe("演示模式：待办与会议演示数据", () => {
  it("?demo=1 同时启用统计与待办/会议演示数据", async () => {
    const service = await loadService("?demo=1");
    expect(service.initialDemo).toBe(true);
    expect(service.todosDemo).toBe(true);
    expect((await service.listTodos()).length).toBeGreaterThan(0);
    expect((await service.listMeetings()).length).toBeGreaterThan(0);
  }, 30000);

  it("待办演示数据覆盖全部字段、状态、层级与视图", async () => {
    const service = await loadService("?demo=1");
    const active = await service.listTodos();
    const completed = await service.listCompletedTodos();
    const archived = await service.listArchivedTodos();
    const items = [...active, ...completed, ...archived];
    const now = new Date();
    const today = todayKeyOf(now);

    // Normal views only load open rows; completed and archived rows load on
    // demand through their own views.
    expect(active.length).toBeGreaterThan(0);
    expect(completed.length).toBeGreaterThan(0);
    expect(archived.length).toBeGreaterThan(0);
    expect(active.every((item) => !item.done && !item.archived)).toBe(true);
    expect(completed.every((item) => item.done && !item.archived)).toBe(true);
    expect(
      archived.every((item) => item.done && item.archived && item.done_at),
    ).toBe(true);
    const summary = await service.getTodoSummary();
    expect(summary.active).toBe(active.length);
    expect(summary.completed).toBe(completed.length);
    expect(summary.archived).toBe(archived.length);
    expect(summary.done_today).toBe(todoStats(items, now).doneToday);
    expect(summary.children["demo-torch"]).toEqual({ total: 3, done: 1 });

    const resolvedParent = await service.getTodoSubtrees(["demo-done-parent"]);
    expect(resolvedParent.map((item) => item.id).sort()).toEqual(
      [
        "demo-done-parent",
        "demo-done-parent-changelog",
        "demo-done-parent-smoke",
      ].sort(),
    );
    const resolvedChild = await service.getTodoSubtrees(["demo-torch-mxfp8"]);
    expect(resolvedChild.some((item) => item.id === "demo-torch")).toBe(true);
    expect(resolvedChild.some((item) => item.id === "demo-torch-mxfp8")).toBe(
      true,
    );
    // Opening an active parent's detail resolves its finished children too, so
    // the subs tab can list every direct child and drag all siblings.
    const resolvedTorch = await service.getTodoSubtrees(["demo-torch"]);
    expect(
      resolvedTorch
        .filter((item) => item.parent_id === "demo-torch")
        .map((item) => item.id)
        .sort(),
    ).toEqual(["demo-torch-hif8", "demo-torch-mxfp8", "demo-torch-w4a8"]);
    const torchDoneChild = resolvedTorch.find(
      (item) => item.id === "demo-torch-mxfp8",
    );
    expect(torchDoneChild?.done).toBe(true);
    expect(torchDoneChild?.archived).toBe(false);

    expect(new Set(items.map((item) => item.id)).size).toBe(items.length);
    expect(items.some((item) => item.notes.trim())).toBe(true);
    expect([0, 1, 2, 3].every((p) => items.some((i) => i.priority === p))).toBe(
      true,
    );
    expect(items.some((item) => item.tags.length > 0)).toBe(true);
    expect(items.some((item) => item.due_date && item.due_time)).toBe(true);
    expect(items.some((item) => item.done && item.done_at)).toBe(true);
    expect(
      items.some((item) => item.duration_minutes && item.duration_minutes > 0),
    ).toBe(true);
    expect(
      items.some(
        (item) => item.reminder_lead_seconds && item.reminder_lead_seconds > 0,
      ),
    ).toBe(true);
    expect(items.some((item) => item.progress.length > 0)).toBe(true);
    expect(
      ["daily", "weekly", "monthly"].every((rule) =>
        items.some((item) => item.repeat_rule === rule),
      ),
    ).toBe(true);

    for (const item of items) {
      expect(validateTodoTitle(item.title)).toBeNull();
      expect(validateTodoNotes(item.notes)).toBeNull();
      expect(validateDueDate(item.due_date ?? "")).toBeNull();
      expect(validateDueTime(item.due_time ?? "")).toBeNull();
      expect(validateTags(item.tags)).toBeNull();
      expect(item.progress.length).toBeLessThanOrEqual(500);
    }

    // Five nested levels and a completed parent whose children are all done.
    expect(todoDepthOf(items, "demo-paper-pangu-notes-check")).toBe(5);
    expect(
      Math.max(...items.map((item) => todoDepthOf(items, item.id) ?? 0)),
    ).toBe(5);
    const doneParent = items.find((item) => item.id === "demo-done-parent");
    expect(doneParent?.done).toBe(true);
    expect(
      items
        .filter((item) => item.parent_id === doneParent?.id)
        .every((item) => item.done),
    ).toBe(true);

    const stats = todoStats(items, now);
    expect(stats.active).toBeGreaterThan(0);
    expect(stats.overdue).toBeGreaterThan(0);
    expect(stats.dueToday).toBeGreaterThan(0);
    expect(stats.doneToday).toBeGreaterThan(0);
    expect(stats.progressToday).toBeGreaterThan(0);

    const roots = buildTodoTree(items).map((entry) => entry.parent);
    const activeRoots = roots.filter((item) => !item.done);
    const states = new Set(activeRoots.map((item) => dueState(item, now)));
    expect(states.has("overdue")).toBe(true);
    expect(states.has("today")).toBe(true);
    expect(states.has("soon") || states.has("later")).toBe(true);
    expect(states.has("none")).toBe(true);

    // Every quadrant has a top-level task.
    const quadrants = new Set(
      activeRoots.map(
        (item) =>
          `${Boolean(item.due_date && item.due_date <= today)}-${isImportantTodo(item)}`,
      ),
    );
    expect(quadrants.size).toBe(4);

    // Calendar bounds: past, today and future due dates on several days.
    const datedRoots = activeRoots.filter((item) => item.due_date);
    expect(datedRoots.some((item) => item.due_date! < today)).toBe(true);
    expect(datedRoots.some((item) => item.due_date! > today)).toBe(true);
    expect(
      new Set(datedRoots.map((item) => item.due_date)).size,
    ).toBeGreaterThanOrEqual(6);
    expect(activeRoots.some((item) => !item.due_date)).toBe(true);

    // Weekly review has inbox (undated), overdue, stale, load and next week.
    const review = weeklyReview(items, now);
    expect(review.completed.length).toBeGreaterThan(0);
    expect(review.overdue.length).toBeGreaterThan(0);
    expect(review.stale.length).toBeGreaterThan(0);
    expect(review.load.taskCount).toBeGreaterThan(0);
    expect(review.load.totalMinutes).toBeGreaterThan(0);
    expect(activeRoots.some((item) => isImportantTodo(item))).toBe(true);
  }, 30000);

  it("四象限演示数据展开到最深子项并省略已完成子项", async () => {
    const service = await loadService("?demo=1");
    const items = await service.listTodos();
    const forest = buildTodoTreeNested(items);
    const labels = (id: string) => {
      const node = findTodoNode(forest, id);
      return node
        ? quadrantRowsForRoot(node).map((row) => row.path.join("-"))
        : [];
    };

    expect(labels("demo-paper")).toEqual([
      "论文阅读-Pangu-整理三条结论-制作对比表格-核对表格数据",
      "论文阅读-Attention",
      "论文阅读-MegaMoe",
      "论文阅读-KVU",
    ]);
    expect(labels("demo-torch")).toEqual([
      "Torchtitan-deepseek v4.1 HiF8",
      "Torchtitan-deepseek v4.1 W4a8",
    ]);
    expect(labels("demo-profile")).toEqual(["Profile 分析-Deepseek 4P"]);
    expect(labels("demo-review")).toEqual(["CodeReview-custom_gemm"]);
  }, 30000);

  it("我的今天与保存筛选带有可直接查看/匹配的演示内容", async () => {
    const service = await loadService("?demo=1");
    const items = await service.listTodos();
    const all = await service.listAllTodos();
    const planned = await service.listPlannedTodos();
    const now = new Date();
    const today = todayKeyOf(now);
    const byId = new Map(all.map((item) => [item.id, item]));
    const myDay = service.demoMyDayState(now);
    expect(myDay.version).toBe(3);
    expect(myDay.day).toBe(today);
    expect(myDay.order.length).toBeGreaterThan(0);
    expect(myDay.focusIds.length).toBeGreaterThan(0);
    expect(myDay.focusIds.every((id) => myDay.order.includes(id))).toBe(true);
    for (const id of myDay.focusIds)
      expect(canJoinMyDay(byId.get(id)!)).toBe(true);

    // Today's plan is derived from each row's planned_date, in manual order.
    const plannedToday = orderedMyDayItems(
      plannedTodayItems(planned, today),
      myDay.order,
    );
    expect(plannedToday.map((item) => item.id)).toEqual(myDay.order);
    expect(plannedToday.some((item) => item.done)).toBe(true);
    expect(
      plannedToday.some((item) => item.id === "demo-clean-deps" && item.done),
    ).toBe(true);
    // Completed planned rows are not in listTodos, only in listPlannedTodos.
    expect(
      (await service.listTodos()).some((item) => item.id === "demo-clean-deps"),
    ).toBe(false);

    const leftovers = myDayLeftovers(planned, today);
    expect(leftovers.items.map((item) => item.id)).toEqual(["demo-profile"]);
    expect(leftovers.from).toBe(shiftDate(today, -1));
    for (const item of leftovers.items) {
      expect(canJoinMyDay(item)).toBe(true);
      expect(myDay.order).not.toContain(item.id);
    }
    expect(myDayEstimatedMinutes(plannedToday)).toBeGreaterThan(0);
    expect(reconcileMyDay(myDay, plannedToday, now).changed).toBe(false);

    // planned_date round-trips through updateTodo/listPlannedTodos and
    // rejects impossible calendar days like the Rust store.
    const cleared = await service.updateTodo("demo-review", {
      planned_date: null,
    });
    expect(cleared.planned_date).toBeNull();
    expect(
      (await service.listPlannedTodos()).some(
        (item) => item.id === "demo-review",
      ),
    ).toBe(false);
    await expect(
      service.updateTodo("demo-review", { planned_date: "2026-02-30" }),
    ).rejects.toThrow("计划日期格式应为 YYYY-MM-DD");
    const replanned = await service.updateTodo("demo-review", {
      planned_date: today,
    });
    expect(replanned.planned_date).toBe(today);
    expect(
      (await service.listPlannedTodos()).some(
        (item) => item.id === "demo-review",
      ),
    ).toBe(true);
    const createdPlanned = await service.createTodo({
      title: "新计划",
      planned_date: today,
    });
    expect(createdPlanned.planned_date).toBe(today);
    const createdPlain = await service.createTodo({ title: "未计划" });
    expect(createdPlain.planned_date).toBeNull();

    const filters = service.demoSavedFilters();
    expect(filters.length).toBeGreaterThanOrEqual(2);
    for (const filter of filters) {
      expect(items.some((item) => matchesSavedFilter(filter, item, now))).toBe(
        true,
      );
    }
  }, 30000);

  it("会议演示数据覆盖全部重复类型、间隔、周几与结束日期", async () => {
    const service = await loadService("?demo=1");
    const meetings = await service.listMeetings();
    const now = new Date();
    const today = todayKeyOf(now);

    expect(
      [...new Set(meetings.map((meeting) => meeting.repeat))].sort(),
    ).toEqual(["daily", "monthly", "none", "weekly"]);
    expect(meetings.some((meeting) => meeting.repeat_interval > 1)).toBe(true);
    expect(
      meetings.some(
        (meeting) =>
          meeting.repeat === "weekly" && meeting.repeat_weekdays.length > 1,
      ),
    ).toBe(true);
    expect(
      meetings.some(
        (meeting) =>
          meeting.repeat === "weekly" && meeting.repeat_weekdays.length === 1,
      ),
    ).toBe(true);
    expect(meetings.some((meeting) => meeting.repeat_until !== null)).toBe(
      true,
    );
    expect(
      meetings.some(
        (meeting) =>
          meeting.repeat_until !== null && meeting.repeat_until < today,
      ),
    ).toBe(true);
    const occurrencesOf = (meeting: (typeof meetings)[number]) =>
      Object.values(meeting.occurrences);
    expect(
      meetings.some((meeting) =>
        occurrencesOf(meeting).some((data) => data.location.trim()),
      ),
    ).toBe(true);
    expect(
      meetings.some((meeting) =>
        occurrencesOf(meeting).some((data) => data.notes.trim()),
      ),
    ).toBe(true);
    expect(
      meetings.some((meeting) =>
        occurrencesOf(meeting).some((data) => data.summary.trim()),
      ),
    ).toBe(true);
    // 至少一个周期会议在不同日期保存了不同内容，用来演示“互不共享”。
    const multiOccurrence = meetings.find(
      (meeting) =>
        Object.keys(meeting.occurrences).length >= 2 &&
        new Set(occurrencesOf(meeting).map((data) => JSON.stringify(data)))
          .size >= 2,
    );
    expect(multiOccurrence).toBeTruthy();
    expect(
      new Set(meetings.map((meeting) => meeting.duration_minutes)).size,
    ).toBeGreaterThanOrEqual(4);

    for (const meeting of meetings) {
      const result = draftToMeetingInput(meetingToDraft(meeting));
      expect(result.ok).toBe(true);
    }

    const todoIds = new Set(
      (await service.listAllTodos()).map((item) => item.id),
    );
    const allLinks = meetings.flatMap((meeting) =>
      occurrencesOf(meeting).flatMap((data) => data.todo_ids),
    );
    expect(allLinks.length).toBeGreaterThan(0);
    for (const id of allLinks) expect(todoIds.has(id)).toBe(true);
    expect(
      meetings.some((meeting) =>
        occurrencesOf(meeting).some((data) => data.todo_ids.length === 0),
      ),
    ).toBe(true);

    for (const scale of ["day", "week", "month"] as const) {
      const { start, end } = meetingCalendarWindow(scale, today);
      const buckets = meetingEventsForRange(meetings, start, end, now);
      const count = [...buckets.values()].reduce(
        (total, entries) => total + entries.length,
        0,
      );
      expect(count).toBeGreaterThan(0);
    }
    const todayWindow = meetingCalendarWindow("day", today);
    const todayEntries = meetingEventsForRange(
      meetings,
      todayWindow.start,
      todayWindow.end,
      now,
    ).get(todayWindow.start);
    expect((todayEntries ?? []).length).toBeGreaterThanOrEqual(2);
  }, 30000);

  it("演示模式新增子项排在同级最前，已有子项顺延", async () => {
    const service = await loadService("?demo=1");
    const parent = await service.createTodo({ title: "演示父项" });
    const first = await service.createTodo({
      title: "先加子项",
      parent_id: parent.id,
    });
    const second = await service.createTodo({
      title: "后加子项",
      parent_id: parent.id,
    });
    const tree = buildTodoTreeNested(await service.listTodos());
    const node = findTodoNode(tree, parent.id);
    expect(node?.children.map((child) => child.item.id)).toEqual([
      second.id,
      first.id,
    ]);
    expect(second.sort_order).toBe(0);
    const storedFirst = (await service.listTodos()).find(
      (item) => item.id === first.id,
    );
    expect(storedFirst?.sort_order).toBe(1);
  });

  it("演示模式修改父项：移到新父项顶部、移回顶层并拒绝循环", async () => {
    const service = await loadService("?demo=1");
    const source = await service.createTodo({ title: "来源" });
    const target = await service.createTodo({ title: "目标" });
    const moved = await service.createTodo({
      title: "待移动",
      parent_id: source.id,
    });
    const grandchild = await service.createTodo({
      title: "孙项",
      parent_id: moved.id,
    });
    const b = await service.createTodo({ title: "B", parent_id: target.id });
    const c = await service.createTodo({ title: "C", parent_id: target.id });

    const movedResult = await service.updateTodo(moved.id, {
      parent_id: target.id,
    });
    expect(movedResult.parent_id).toBe(target.id);
    expect(movedResult.sort_order).toBe(0);
    let forest = buildTodoTreeNested(await service.listTodos());
    expect(
      findTodoNode(forest, target.id)?.children.map((node) => node.item.id),
    ).toEqual([moved.id, c.id, b.id]);
    expect(
      findTodoNode(forest, moved.id)?.children.map((node) => node.item.id),
    ).toEqual([grandchild.id]);

    await expect(
      service.updateTodo(target.id, { parent_id: grandchild.id }),
    ).rejects.toThrow("不能把待办移到它自己或它的子项下");
    await expect(
      service.updateTodo(source.id, { parent_id: source.id }),
    ).rejects.toThrow("不能把待办移到它自己或它的子项下");

    const rooted = await service.updateTodo(moved.id, { parent_id: null });
    expect(rooted.parent_id).toBeNull();
    expect(rooted.sort_order).toBeNull();
    forest = buildTodoTreeNested(await service.listTodos());
    expect(
      findTodoNode(forest, target.id)?.children.map((node) => node.item.id),
    ).toEqual([c.id, b.id]);
  });

  it("演示模式支持内存中新增/修改/删除待办与会议，退出后不再可见", async () => {
    const service = await loadService("?demo=1");
    const before = await service.listTodos();
    const created = await service.createTodo({
      title: "演示新增待办",
      notes: "只保存在内存中",
      due_date: todayKeyOf(new Date()),
      priority: 2,
      tags: ["演示"],
      duration_minutes: 25,
    });
    let items = await service.listTodos();
    expect(items.length).toBe(before.length + 1);
    expect(items).not.toBe(before);
    expect(items.some((item) => item.id === created.id)).toBe(true);

    await service.updateTodo(created.id, {
      title: "演示新增待办（已改）",
      priority: 3,
    });
    await service.addTodoProgress(created.id, "新增一条进展");
    const updated = (await service.listTodos()).find(
      (item) => item.id === created.id,
    )!;
    expect(updated.title).toBe("演示新增待办（已改）");
    expect(updated.priority).toBe(3);
    expect(updated.progress.map((entry) => entry.text)).toContain(
      "新增一条进展",
    );

    const parent = await service.createTodo({ title: "演示父项" });
    const child = await service.createTodo({
      title: "演示子项",
      parent_id: parent.id,
    });
    expect(new Set([created.id, parent.id, child.id]).size).toBe(3);
    const nowSpy = vi.spyOn(Date, "now").mockReturnValue(1_700_000_000_000);
    try {
      const first = await service.createTodo({ title: "同毫秒待办 A" });
      const second = await service.createTodo({ title: "同毫秒待办 B" });
      expect(first.id).not.toBe(second.id);
      await service.deleteTodo(first.id);
      await service.deleteTodo(second.id);
    } finally {
      nowSpy.mockRestore();
    }
    await service.setTodoDone(parent.id, true);
    items = await service.listTodos();
    expect(items.some((item) => item.id === parent.id)).toBe(false);
    const completedAfterDone = await service.listCompletedTodos();
    expect(completedAfterDone.find((item) => item.id === child.id)?.done).toBe(
      true,
    );
    expect(
      completedAfterDone.find((item) => item.id === child.id)?.archived,
    ).toBe(false);
    expect(
      (await service.listArchivedTodos()).some((item) => item.id === child.id),
    ).toBe(false);

    // Only an explicit archive action moves completed rows into the archive.
    expect(await service.archiveCompletedTodos()).toBeGreaterThan(0);
    expect(
      (await service.listCompletedTodos()).some((item) => item.id === child.id),
    ).toBe(false);
    expect(
      (await service.listArchivedTodos()).some(
        (item) => item.id === child.id && item.archived,
      ),
    ).toBe(true);
    expect(await service.deleteTodo(parent.id)).toBe(2);

    const extra = await service.createTodo({ title: "稍后清空" });
    await service.setTodoDone(extra.id, true);
    const removedDone = await service.clearDoneTodosWithSnapshot();
    expect(removedDone).toBe(1);
    items = await service.listTodos();
    expect(items.some((item) => item.done)).toBe(false);
    expect(await service.listCompletedTodos()).toEqual([]);
    expect((await service.listArchivedTodos()).length).toBeGreaterThan(0);
    expect(await service.clearArchivedTodosWithSnapshot()).toBeGreaterThan(0);
    expect(await service.listArchivedTodos()).toEqual([]);

    const todayKey = todayKeyOf(new Date());
    const nextWeekKey = shiftDate(todayKey, 7);
    const meetingInput = {
      title: "演示会议",
      date: todayKey,
      start_time: "13:00",
      duration_minutes: 30,
      repeat: "weekly" as const,
      repeat_interval: 1,
      repeat_weekdays: [weekdayOfDate(todayKey)],
      repeat_until: null,
      occurrence: {
        location: "线上",
        notes: "只保存在内存中",
        summary: "演示总结",
        todo_ids: [],
      },
    };
    const meeting = await service.createMeeting(meetingInput);
    expect(
      (await service.listMeetings()).some((item) => item.id === meeting.id),
    ).toBe(true);
    expect(meeting.occurrences[todayKey]).toEqual({
      location: "线上",
      notes: "只保存在内存中",
      summary: "演示总结",
      todo_ids: [],
    });

    // 每次会议独立保存：修改下一周的内容不影响本周。
    const second = await service.updateMeeting(meeting.id, {
      ...meetingInput,
      occurrence_date: nextWeekKey,
      occurrence: {
        location: "会议室",
        notes: "",
        summary: "第二周总结",
        todo_ids: [],
      },
    });
    expect(second.occurrences[todayKey].summary).toBe("演示总结");
    expect(second.occurrences[nextWeekKey].summary).toBe("第二周总结");

    // 省略的字段保留原值，只更新传入的部分。
    const merged = await service.updateMeeting(meeting.id, {
      ...meetingInput,
      occurrence_date: nextWeekKey,
      occurrence: { todo_ids: ["t-demo"] },
    });
    expect(merged.occurrences[nextWeekKey]).toEqual({
      location: "会议室",
      notes: "",
      summary: "第二周总结",
      todo_ids: ["t-demo"],
    });
    expect(merged.occurrences[todayKey].summary).toBe("演示总结");

    // 系列级更新不会改动各周期的内容。
    const renamed = await service.updateMeeting(meeting.id, {
      ...meetingInput,
      title: "演示会议（已改）",
    });
    expect(renamed.title).toBe("演示会议（已改）");
    expect(renamed.occurrences[todayKey].summary).toBe("演示总结");
    expect(renamed.occurrences[nextWeekKey].summary).toBe("第二周总结");

    // 任意不在周期内的显式日期会被拒绝，避免产生隐藏记录。
    await expect(
      service.updateMeeting(meeting.id, {
        ...meetingInput,
        occurrence_date: shiftDate(todayKey, 1),
        occurrence: { summary: "隐藏记录" },
      }),
    ).rejects.toThrow("会议周期日期不在该会议的日程内");

    await service.deleteMeeting(meeting.id);
    expect(
      (await service.listMeetings()).some((item) => item.id === meeting.id),
    ).toBe(false);

    vi.stubGlobal("location", new URL("http://127.0.0.1:1420/"));
    expect(service.syncTodosDemoMode()).toBe(false);
    expect(service.todosDemo).toBe(false);
    expect(await service.listTodos()).toEqual([]);
    expect(await service.listCompletedTodos()).toEqual([]);
    expect(await service.listArchivedTodos()).toEqual([]);
    expect(await service.getTodoSummary()).toEqual({
      active: 0,
      completed: 0,
      archived: 0,
      done_today: 0,
      top_level: 0,
      children: {},
    });
    expect(await service.listMeetings()).toEqual([]);
  }, 30000);

  it("保留 ?todos-demo=1 旧入口，普通浏览器预览仍为空", async () => {
    const legacy = await loadService("?todos-demo=1");
    expect(legacy.todosDemo).toBe(true);
    expect((await legacy.listTodos()).length).toBeGreaterThan(0);
    expect((await legacy.listArchivedTodos()).length).toBeGreaterThan(0);
    expect((await legacy.listMeetings()).length).toBeGreaterThan(0);

    const plain = await loadService("");
    expect(plain.initialDemo).toBe(false);
    expect(plain.todosDemo).toBe(false);
    expect(await plain.listTodos()).toEqual([]);
    expect(await plain.listCompletedTodos()).toEqual([]);
    expect(await plain.listArchivedTodos()).toEqual([]);
    expect(await plain.listMeetings()).toEqual([]);
  }, 30000);

  it("演示会议创建逐项校验字段、关联与空白结束日期", async () => {
    const service = await loadService("?demo=1");
    const create = (overrides: Record<string, unknown> = {}) =>
      service.createMeeting(meetingInput(overrides));
    await expect(create({ title: "   " })).rejects.toThrow("会议主题不能为空");
    await expect(create({ title: "会".repeat(201) })).rejects.toThrow(
      "会议主题最多 200 个字符",
    );
    await expect(create({ date: "2026-02-30" })).rejects.toThrow(
      "会议日期格式应为 YYYY-MM-DD",
    );
    await expect(create({ start_time: "25:00" })).rejects.toThrow(
      "开始时间格式应为 HH:MM",
    );
    await expect(create({ duration_minutes: 0 })).rejects.toThrow(
      "会议时长必须是 1 到 1440 分钟的整数",
    );
    await expect(create({ duration_minutes: 1441 })).rejects.toThrow(
      "会议时长必须是 1 到 1440 分钟的整数",
    );
    await expect(create({ reminder_lead_seconds: 86401 })).rejects.toThrow(
      "提前提醒不能超过 1 天",
    );
    await expect(create({ reminder_lead_seconds: -1 })).rejects.toThrow(
      "提前提醒不能超过 1 天",
    );
    await expect(create({ reminder_lead_seconds: 1.5 })).rejects.toThrow(
      "提前提醒不能超过 1 天",
    );
    await expect(create({ repeat: "yearly" })).rejects.toThrow(
      "重复规则只能是每天/每周/每月/不重复",
    );
    await expect(
      create({ repeat: "daily", repeat_interval: 0 }),
    ).rejects.toThrow("重复间隔必须是 1 到 99 的整数");
    await expect(
      create({ repeat: "daily", repeat_interval: 100 }),
    ).rejects.toThrow("重复间隔必须是 1 到 99 的整数");
    await expect(
      create({ repeat: "weekly", repeat_weekdays: [] }),
    ).rejects.toThrow("每周重复至少选择一天");
    await expect(
      create({ repeat: "weekly", repeat_weekdays: [8] }),
    ).rejects.toThrow("每周重复日期必须是周一到周日");
    await expect(
      create({ repeat: "daily", repeat_until: "2026-13-01" }),
    ).rejects.toThrow("结束日期格式应为 YYYY-MM-DD");
    await expect(
      create({ repeat: "daily", repeat_until: "2026-12-06" }),
    ).rejects.toThrow("结束日期不能早于会议日期");
    await expect(
      create({
        repeat: "weekly",
        repeat_weekdays: [2],
        repeat_until: "2026-12-07",
      }),
    ).rejects.toThrow("结束日期前没有符合条件的会议日期");
    await expect(create({ occurrence_date: "2026-12-32" })).rejects.toThrow(
      "会议周期日期格式应为 YYYY-MM-DD",
    );
    await expect(create({ occurrence: { todo_ids: ["  "] } })).rejects.toThrow(
      "待办 ID 不能为空且最多 128 个字符",
    );
    await expect(
      create({ occurrence: { todo_ids: ["x".repeat(129)] } }),
    ).rejects.toThrow("待办 ID 不能为空且最多 128 个字符");
    await expect(
      create({
        occurrence: {
          todo_ids: Array.from({ length: 51 }, (_, index) => `t-${index}`),
        },
      }),
    ).rejects.toThrow("单次会议最多关联 50 条待办");
    await expect(
      create({ occurrence: { location: "地".repeat(201) } }),
    ).rejects.toThrow("地点最多 200 个字符");
    await expect(
      create({ occurrence: { notes: "备".repeat(2001) } }),
    ).rejects.toThrow("备注最多 2000 个字符");
    await expect(
      create({ occurrence: { summary: "总".repeat(10001) } }),
    ).rejects.toThrow("会议总结最多 10000 个字符");

    const blankUntil = await create({
      title: "  空白结束日期  ",
      repeat: "daily",
      repeat_until: "   ",
    });
    expect(blankUntil.title).toBe("空白结束日期");
    expect(blankUntil.repeat_until).toBeNull();
    expect("occurrence_date" in blankUntil).toBe(false);
    expect("occurrence" in blankUntil).toBe(false);
    const trimmedUntil = await create({
      title: "带空格的结束日期",
      repeat: "daily",
      repeat_until: " 2026-12-10 ",
    });
    expect(trimmedUntil.repeat_until).toBe("2026-12-10");

    await expect(
      service.updateMeeting(
        blankUntil.id,
        meetingInput({ occurrence_date: "bad" }),
      ),
    ).rejects.toThrow("会议周期日期格式应为 YYYY-MM-DD");
    await expect(
      service.updateMeeting(blankUntil.id, meetingInput({ title: "" })),
    ).rejects.toThrow("会议主题不能为空");
  }, 30000);

  it("演示会议保留会议级提前提醒，支持创建、修改与清空", async () => {
    const service = await loadService("?demo=1");
    const fixtures = await service.listMeetings();
    const weekly = fixtures.find((item) => item.id === "demo-meeting-weekly");
    expect(weekly?.reminder_lead_seconds).toBe(900);
    expect(
      fixtures
        .filter((item) => item.id !== "demo-meeting-weekly")
        .every((item) => item.reminder_lead_seconds === null),
    ).toBe(true);
    const roundtrip = draftToMeetingInput(meetingToDraft(weekly!));
    expect(roundtrip).toMatchObject({
      ok: true,
      input: { reminder_lead_seconds: 900 },
    });

    const created = await service.createMeeting(
      meetingInput({ reminder_lead_seconds: 1800 }),
    );
    expect(created.reminder_lead_seconds).toBe(1800);
    const updated = await service.updateMeeting(
      created.id,
      meetingInput({ reminder_lead_seconds: 0 }),
    );
    expect(updated.reminder_lead_seconds).toBe(0);
    const cleared = await service.updateMeeting(
      created.id,
      meetingInput({ reminder_lead_seconds: null }),
    );
    expect(cleared.reminder_lead_seconds).toBeNull();
    const omitted = await service.updateMeeting(created.id, meetingInput());
    expect(omitted.reminder_lead_seconds).toBeNull();
  }, 30000);

  it("演示会议达到 500 条上限后拒绝创建", async () => {
    const service = await loadService("?demo=1");
    const input = meetingInput();
    const existing = (await service.listMeetings()).length;
    for (let index = existing; index < 500; index += 1) {
      await service.createMeeting(input);
    }
    expect((await service.listMeetings()).length).toBe(500);
    await expect(service.createMeeting(input)).rejects.toThrow(
      "会议数量已达上限 500 个",
    );
  }, 30000);

  it("演示会议单个周期内容超过 1000 条时拒绝更新", async () => {
    const service = await loadService("?demo=1");
    const input = meetingInput({ title: "每日上限会议", repeat: "daily" });
    const created = await service.createMeeting(input);
    for (let index = 0; index < 1000; index += 1) {
      await service.updateMeeting(created.id, {
        ...input,
        occurrence_date: shiftDate("2026-12-07", index),
        occurrence: { summary: `第 ${index + 1} 天` },
      });
    }
    const filled = (await service.listMeetings()).find(
      (meeting) => meeting.id === created.id,
    );
    expect(Object.keys(filled?.occurrences ?? {}).length).toBe(1000);
    await expect(
      service.updateMeeting(created.id, {
        ...input,
        occurrence_date: shiftDate("2026-12-07", 1000),
        occurrence: { summary: "第 1001 天" },
      }),
    ).rejects.toThrow("单个会议最多保存 1000 个周期的内容");
  }, 30000);

  it("演示待办创建与修改裁剪并按 Rust 规则校验", async () => {
    const service = await loadService("?demo=1");
    const created = await service.createTodo({
      title: "  带空格标题  ",
      notes: "  备注  ",
      due_date: "2026-12-10",
      due_time: "09:30",
      tags: [" 工作 ", "工作", "  "],
    });
    expect(created.title).toBe("带空格标题");
    expect(created.notes).toBe("备注");
    expect(created.tags).toEqual(["工作"]);
    expect(created.due_date).toBe("2026-12-10");
    expect(created.due_time).toBe("09:30");

    const cleared = await service.updateTodo(created.id, { due_date: null });
    expect(cleared.due_date).toBeNull();
    expect(cleared.due_time).toBeNull();

    const planned = await service.createTodo({
      title: "计划任务",
      planned_date: "2026-12-20",
    });
    expect(planned.planned_date).toBe("2026-12-20");
    expect(
      (await service.listPlannedTodos()).some((item) => item.id === planned.id),
    ).toBe(true);
    const replanned = await service.updateTodo(planned.id, {
      planned_date: " 2026-12-21 ",
    });
    expect(replanned.planned_date).toBe("2026-12-21");
    const unplanned = await service.updateTodo(planned.id, {
      planned_date: "   ",
    });
    expect(unplanned.planned_date).toBeNull();
    expect(
      (await service.listPlannedTodos()).some((item) => item.id === planned.id),
    ).toBe(false);
    await expect(
      service.createTodo({ title: "坏计划日期", planned_date: "2026-02-30" }),
    ).rejects.toThrow("计划日期格式应为 YYYY-MM-DD");
    await expect(
      service.updateTodo(planned.id, { planned_date: "2026-13-01" }),
    ).rejects.toThrow("计划日期格式应为 YYYY-MM-DD");

    await expect(service.createTodo({ title: "   " })).rejects.toThrow(
      "待办内容不能为空",
    );
    await expect(
      service.createTodo({ title: "a".repeat(201) }),
    ).rejects.toThrow("待办内容最多 200 个字符");
    await expect(
      service.createTodo({ title: "备注超长", notes: "a".repeat(2001) }),
    ).rejects.toThrow("备注最多 2000 个字符");
    await expect(
      service.createTodo({
        title: "标签过多",
        tags: Array.from({ length: 9 }, (_, index) => `t${index}`),
      }),
    ).rejects.toThrow("标签最多 8 个");
    await expect(
      service.createTodo({ title: "标签超长", tags: ["a".repeat(25)] }),
    ).rejects.toThrow("单个标签最多 24 个字符");
    await expect(
      service.createTodo({ title: "坏日期", due_date: "2026-02-30" }),
    ).rejects.toThrow("截止日期格式应为 YYYY-MM-DD");
    await expect(
      service.createTodo({
        title: "坏时间",
        due_date: "2026-12-10",
        due_time: "25:00",
      }),
    ).rejects.toThrow("截止时间格式应为 HH:MM 或 HH:MM:SS");
    await expect(
      service.createTodo({ title: "孤立时间", due_time: "09:00" }),
    ).rejects.toThrow("截止时间必须配合截止日期");
    await expect(
      service.createTodo({
        title: "坏重复",
        due_date: "2026-12-10",
        repeat_rule: "yearly",
      }),
    ).rejects.toThrow("重复规则只能是每天/每周/每月");
    await expect(
      service.createTodo({ title: "无日期重复", repeat_rule: "daily" }),
    ).rejects.toThrow("重复任务必须有截止日期");
    const parent = await service.createTodo({ title: "父" });
    await expect(
      service.createTodo({
        title: "子重复",
        parent_id: parent.id,
        due_date: "2026-12-10",
        repeat_rule: "daily",
      }),
    ).rejects.toThrow("子项不支持独立重复规则");
    await expect(
      service.updateTodo(created.id, { notes: "a".repeat(2001) }),
    ).rejects.toThrow("备注最多 2000 个字符");
    await expect(service.addTodoProgress(created.id, "   ")).rejects.toThrow(
      "进展内容不能为空",
    );
  }, 30000);

  it("演示待办完成级联返回实际变更，重复根生成下一次并校验重排", async () => {
    const service = await loadService("?demo=1");
    const root = await service.createTodo({
      title: "每日重复",
      due_date: "2026-12-10",
      repeat_rule: "daily",
      planned_date: "2026-12-10",
      // New items default to manual completion; this test covers the
      // auto-completion cascade when it is explicitly turned off.
      manual_complete: false,
    });
    const childA = await service.createTodo({
      title: "A",
      parent_id: root.id,
    });
    const childB = await service.createTodo({
      title: "B",
      parent_id: root.id,
    });
    const firstDone = await service.setTodoDone(childA.id, true);
    expect(firstDone.cascaded).toEqual([]);
    expect(
      (await service.listTodos()).find((item) => item.id === root.id)?.done,
    ).toBe(false);
    const secondDone = await service.setTodoDone(childB.id, true);
    expect(secondDone.cascaded.map((item) => item.id)).toContain(root.id);
    expect(secondDone.cascaded.find((item) => item.id === root.id)?.done).toBe(
      true,
    );
    const afterDone = await service.listAllTodos();
    const occurrences = afterDone.filter(
      (item) => item.title === "每日重复" && item.parent_id === null,
    );
    expect(occurrences.length).toBe(2);
    const next = occurrences.find((item) => !item.done);
    expect(next?.id).not.toBe(root.id);
    expect(next?.due_date).toBe("2026-12-11");
    // The finished occurrence keeps its planned day; the next one is unplanned.
    expect(occurrences.find((item) => item.id === root.id)?.planned_date).toBe(
      "2026-12-10",
    );
    expect(next?.planned_date).toBeNull();

    const again = await service.setTodoDone(root.id, true);
    expect(again.cascaded).toEqual([]);
    expect(
      (await service.listAllTodos()).filter(
        (item) => item.title === "每日重复" && item.parent_id === null,
      ).length,
    ).toBe(2);

    const orderParent = await service.createTodo({ title: "排序父" });
    const otherParent = await service.createTodo({ title: "其他父" });
    const oa = await service.createTodo({
      title: "O-A",
      parent_id: orderParent.id,
    });
    const ob = await service.createTodo({
      title: "O-B",
      parent_id: orderParent.id,
    });
    const oc = await service.createTodo({
      title: "O-C",
      parent_id: orderParent.id,
    });
    const foreign = await service.createTodo({
      title: "外部",
      parent_id: otherParent.id,
    });
    await expect(
      service.reorderTodoChildren(orderParent.id, [oc.id, oa.id, oa.id, ob.id]),
    ).rejects.toThrow("子项顺序必须包含该父项下的全部子项，且不重复");
    await expect(
      service.reorderTodoChildren(orderParent.id, [oc.id, oa.id]),
    ).rejects.toThrow("子项顺序必须包含该父项下的全部子项，且不重复");
    await expect(
      service.reorderTodoChildren(orderParent.id, [oc.id, oa.id, foreign.id]),
    ).rejects.toThrow("子项顺序必须包含该父项下的全部子项，且不重复");
    await expect(
      service.reorderTodoChildren("missing-parent", []),
    ).rejects.toThrow("父待办不存在");
    const sorted = await service.reorderTodoChildren(orderParent.id, [
      oc.id,
      oa.id,
      ob.id,
    ]);
    expect(sorted.map((item) => item.id)).toEqual([oc.id, oa.id, ob.id]);
    expect(sorted.map((item) => item.sort_order)).toEqual([0, 1, 2]);
    expect(
      (await service.listTodos())
        .filter((item) => item.parent_id === orderParent.id)
        .map((item) => item.id),
    ).toEqual([oc.id, oa.id, ob.id]);
  }, 30000);

  it("演示待办复用外部 fixture 时只克隆一次且不回写原数组", async () => {
    const fixture = [fixtureTodo()];
    const service = await loadService("?demo=1", fixture);
    const listed = await service.listTodos();
    expect(listed.map((item) => item.id)).toEqual(["fixture-1"]);
    const updated = await service.updateTodo("fixture-1", {
      title: "内部改名",
      tags: [" 内部 "],
    });
    expect(updated.title).toBe("内部改名");
    expect(updated.tags).toEqual(["内部"]);
    await service.createTodo({ title: "内部新增" });
    expect(fixture).toHaveLength(1);
    expect(fixture[0].title).toBe("外部待办");
    expect(fixture[0].tags).toEqual(["外部"]);
    const windowStub = (
      globalThis as unknown as {
        window: { __TODO_FIXTURE__?: TodoItem[] };
      }
    ).window;
    windowStub.__TODO_FIXTURE__ = [
      fixtureTodo({ id: "fixture-2", title: "替换后" }),
    ];
    const again = await service.listTodos();
    expect(again.some((item) => item.id === "fixture-2")).toBe(false);
    expect(again.find((item) => item.id === "fixture-1")?.title).toBe(
      "内部改名",
    );
  }, 30000);

  it("演示待办时间戳按本地墙上时间归属今天与本周", async () => {
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(new Date(2026, 11, 15, 7, 0, 0));
    const morning = new Date();
    const morningService = await loadService("?demo=1");
    const morningTodo = await morningService.createTodo({
      title: "早间进展待办",
    });
    const beforeProgress = todoStats(
      await morningService.listTodos(),
      morning,
    ).progressToday;
    await morningService.addTodoProgress(morningTodo.id, "早上完成一段");
    const morningItems = await morningService.listTodos();
    const entry = morningItems.find((item) => item.id === morningTodo.id)
      ?.progress[0];
    expect(entry?.at).toMatch(/^2026-12-15T07:00:00[+-]\d{2}:\d{2}$/);
    expect(entry?.at.slice(0, 10)).toBe(todayKeyOf(morning));
    expect(todoStats(morningItems, morning).progressToday).toBe(
      beforeProgress + 1,
    );

    vi.setSystemTime(new Date(2026, 11, 15, 23, 0, 0));
    const evening = new Date();
    const eveningService = await loadService("?demo=1");
    const eveningTodo = await eveningService.createTodo({ title: "晚间完成" });
    const done = await eveningService.setTodoDone(eveningTodo.id, true);
    expect(done.item.done_at).toMatch(/^2026-12-15T23:00:00[+-]\d{2}:\d{2}$/);
    expect(done.item.done_at?.slice(0, 10)).toBe(todayKeyOf(evening));
    expect(
      completedInRange([done.item], todayKeyOf(evening), todayKeyOf(evening)),
    ).toHaveLength(1);
    expect(
      weeklyReview(await eveningService.listAllTodos(), evening).completed.some(
        (item) => item.id === eveningTodo.id,
      ),
    ).toBe(true);
  }, 30000);

  it("普通浏览器预览 JSON 备份报错且不调用 Tauri invoke", async () => {
    const service = await loadService("");
    const invokeSpy = vi.fn();
    const windowStub = (
      globalThis as unknown as {
        window: { __TAURI_INTERNALS__?: { invoke: typeof invokeSpy } };
      }
    ).window;
    windowStub.__TAURI_INTERNALS__ = { invoke: invokeSpy };
    const report = demoReport("2026-12-01", "2026-12-02");
    await expect(service.exportFile(report, false, "json")).rejects.toThrow(
      "JSON 备份仅在桌面端或演示预览中可用；普通浏览器预览请导出 CSV。",
    );
    expect(invokeSpy).not.toHaveBeenCalled();
    expect(appSource).toMatch(
      /disabled=\{\s*!report \|\| busy \|\| \(!service\.desktop && !demo\)\s*\}/,
    );
  }, 30000);

  it("演示前台按小时数据与按日期、总量守恒且周末更低", async () => {
    const service = await loadService("?demo=1");
    const friday = await service.getForegroundTime(
      "2026-12-04",
      "2026-12-04",
      true,
    );
    const saturday = await service.getForegroundTime(
      "2026-12-05",
      "2026-12-05",
      true,
    );
    const range = await service.getForegroundTime(
      "2026-12-04",
      "2026-12-05",
      true,
    );
    const daySeconds = (report: ForegroundReport) =>
      report.by_date.reduce(
        (total, day) =>
          total + day.categories.reduce((sum, cat) => sum + cat.seconds, 0),
        0,
      );
    expect(weekdayOfDate("2026-12-04")).toBe(5);
    expect(weekdayOfDate("2026-12-05")).toBe(6);
    expect(friday.by_hour.length).toBe(24);
    expect(reportSeconds(friday)).toBe(friday.total_seconds);
    expect(daySeconds(friday)).toBe(friday.total_seconds);
    expect(reportSeconds(saturday)).toBe(saturday.total_seconds);
    expect(daySeconds(saturday)).toBe(saturday.total_seconds);
    expect(friday.total_seconds).toBeGreaterThan(0);
    expect(reportSeconds(saturday)).toBeLessThan(reportSeconds(friday));
    expect(reportSeconds(range)).toBe(range.total_seconds);
    expect(daySeconds(range)).toBe(range.total_seconds);
    expect(reportSeconds(range)).toBe(
      reportSeconds(friday) + reportSeconds(saturday),
    );
    expect(reportSeconds(range)).toBeGreaterThan(reportSeconds(friday));
  }, 30000);
});
