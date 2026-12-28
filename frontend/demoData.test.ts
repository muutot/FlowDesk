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
import { myDayEstimatedMinutes, reconcileMyDay } from "./myDay";
import { matchesSavedFilter } from "./savedFilters";
import { weeklyReview } from "./weeklyReview";
import {
  draftToMeetingInput,
  meetingCalendarWindow,
  meetingEventsForRange,
  meetingToDraft,
  weekdayOfDate,
} from "./meetings";
import { shiftDate } from "./lib";

async function loadService(search: string) {
  vi.stubGlobal("location", new URL("http://127.0.0.1:1420/" + search));
  vi.stubGlobal("window", {
    __TODO_FIXTURE__: undefined,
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

afterEach(() => {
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
    expect(archived.every((item) => item.done && item.archived && item.done_at)).toBe(
      true,
    );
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
    const now = new Date();
    const byId = new Map(items.map((item) => [item.id, item]));
    const myDay = service.demoMyDayState(now);
    expect(myDay.day).toBe(todayKeyOf(now));
    expect(myDay.selectedIds.length).toBeGreaterThan(0);
    for (const id of myDay.selectedIds)
      expect(canJoinMyDay(byId.get(id)!)).toBe(true);
    expect(myDay.focusIds.every((id) => myDay.selectedIds.includes(id))).toBe(
      true,
    );
    expect(myDay.focusIds.length).toBeGreaterThan(0);
    expect(myDay.leftoverIds.length).toBeGreaterThan(0);
    for (const id of myDay.leftoverIds) {
      expect(canJoinMyDay(byId.get(id)!)).toBe(true);
      expect(myDay.selectedIds).not.toContain(id);
    }
    expect(
      myDayEstimatedMinutes(myDay.selectedIds.map((id) => byId.get(id)!)),
    ).toBeGreaterThan(0);
    expect(reconcileMyDay(myDay, items, now).changed).toBe(false);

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
    expect(
      completedAfterDone.find((item) => item.id === child.id)?.done,
    ).toBe(true);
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
});
