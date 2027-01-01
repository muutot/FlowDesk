import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import TodoDetail from "./TodoDetail";
import TodoWorkbench from "./TodoWorkbench";
import { TaskSessionPanel } from "./TaskSessionPanel";
import { TaskSessionRecoveryNotice } from "./TaskSessionRecoveryNotice";
import { archiveModuleLabel } from "./archive";
import type { TaskSession, TodoItem } from "./types";
import type { TaskSessionsController } from "./useTaskSessions";

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date(2026, 11, 15, 10, 30, 0));
});
afterEach(() => {
  vi.useRealTimers();
});

const at = (hour: number, minute = 0) =>
  new Date(2026, 11, 15, hour, minute, 0).getTime();

const session = (patch: Partial<TaskSession> = {}): TaskSession => ({
  id: "s1",
  todoId: "todo-1",
  status: "completed",
  source: "timer",
  startedAtMs: at(9),
  endedAtMs: at(9, 20),
  updatedAtMs: at(9, 20),
  note: "",
  rawSeconds: 1200,
  confirmedSeconds: 600,
  pendingIdleSeconds: 600,
  inputActiveSeconds: 300,
  idleThresholdSeconds: 300,
  segmentStartedAtMs: null,
  computedAtMs: at(9, 20),
  idleSegments: [
    {
      id: "idle-1",
      startMs: at(9, 5),
      endMs: at(9, 15),
      seconds: 600,
      status: "pending",
      resolvedAtMs: null,
    },
  ],
  ...patch,
});

const todo = (id: string, patch: Partial<TodoItem> = {}): TodoItem => ({
  id,
  title: id,
  notes: "",
  done: false,
  archived: false,
  created_at: "2026-12-01T09:00:00+08:00",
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
  ...patch,
});

function controller(sessions: TaskSession[]): TaskSessionsController {
  const ok = async () => ({ ok: true });
  return {
    sessions,
    settings: { idleThresholdSeconds: 300 },
    loading: false,
    busy: false,
    error: "",
    desktop: true,
    activeSession:
      sessions.find((entry) => entry.status !== "completed") ?? null,
    reload: async () => {},
    dismissError: () => {},
    start: async () => ({ ok: true }),
    pause: ok,
    resume: ok,
    stop: ok,
    addManual: ok,
    update: ok,
    remove: ok,
    resolveIdle: ok,
    resolveRecovered: ok,
    saveSettings: ok,
  };
}

describe("任务计时面板", () => {
  it("展示预估 vs 已确认实际，并把计时与输入活跃分列", () => {
    const manual = session({
      id: "s2",
      source: "manual",
      note: "会议后补录",
      startedAtMs: at(8),
      endedAtMs: at(8, 30),
      rawSeconds: 1800,
      confirmedSeconds: 1800,
      pendingIdleSeconds: 0,
      inputActiveSeconds: 300,
      idleSegments: [],
    });
    const html = renderToStaticMarkup(
      <TaskSessionPanel
        todoId="todo-1"
        estimateMinutes={90}
        controller={controller([session(), manual])}
      />,
    );
    expect(html).toContain("任务计时");
    expect(html).toContain("预估 90 分钟 vs 已确认实际 40 分钟");
    expect(html).toContain("待确认空闲 10 分钟");
    expect(html).toContain("<th>计时时长</th>");
    expect(html).toContain("<th>已确认实际</th>");
    expect(html).toContain("<th>待确认空闲</th>");
    expect(html).toContain(">输入活跃</th>");
    expect(html).toContain("输入活跃 ≠ 任务时长/专注");
    expect(html).toContain("计入任务");
    expect(html).toContain("归为休息");
    expect(html).toContain("扣除");
    expect(html).toContain("手动补录");
    expect(html).toContain("会议后补录");
    expect(html).toContain('aria-label="补录开始时间"');
    expect(html).toContain('aria-label="空闲确认阈值（分钟）"');
    expect(html).toContain('value="5"');
    expect(html).toContain("编辑");
    expect(html).toContain("删除");
    // Manual 30 min and independent input-active 5 min render separately.
    expect(html).toContain("30 分钟");
    expect(html).toContain("5 分钟");
  });

  it("中断会话提示继续或结束，并预填最后计时段开始时间避免计入关机时间", () => {
    const interrupted = session({
      id: "interrupted",
      status: "interrupted",
      endedAtMs: null,
      rawSeconds: 0,
      confirmedSeconds: 0,
      pendingIdleSeconds: 0,
      inputActiveSeconds: 0,
      segmentStartedAtMs: at(9),
      idleSegments: [],
    });
    const html = renderToStaticMarkup(
      <TaskSessionPanel
        todoId="todo-1"
        estimateMinutes={30}
        controller={controller([interrupted])}
      />,
    );
    expect(html).toContain("发现上次未结束的会话");
    expect(html).toContain("不会把关机时间静默计入任务");
    expect(html).toContain("继续计时");
    expect(html).toContain("结束并校正时间");
    expect(html).toContain("不计停机时间直接结束");
    expect(html).toContain('value="2026-12-15T09:00:00"');
  });

  it("进行中的会话显示暂停与结束，其他待办只显示开始计时", () => {
    const running = session({
      id: "running",
      status: "running",
      endedAtMs: null,
      rawSeconds: 60,
      confirmedSeconds: 60,
      pendingIdleSeconds: 0,
      inputActiveSeconds: 30,
      segmentStartedAtMs: at(10, 29),
      computedAtMs: at(10, 30),
      idleSegments: [],
    });
    const html = renderToStaticMarkup(
      <TaskSessionPanel
        todoId="todo-1"
        estimateMinutes={60}
        controller={controller([running])}
      />,
    );
    expect(html).toContain("计时中");
    expect(html).toContain("01:00");
    expect(html).toContain("暂停");
    expect(html).toContain("结束");
  });
});

describe("详情与我的今天入口", () => {
  it("TodoDetail 详情页签内展示任务计时，同时保留四个页签", () => {
    const item = todo("todo-1", { title: "写方案", duration_minutes: 60 });
    const html = renderToStaticMarkup(
      <TodoDetail
        item={item}
        items={[item]}
        meetings={[]}
        parent={null}
        children={[]}
        onClose={() => {}}
        onChanged={async () => {}}
        onOpenMeeting={() => {}}
        onOpenParent={() => {}}
        onOpenChild={() => {}}
        onDelete={() => {}}
        onNavigate={() => {}}
        canNavigatePrev={false}
        canNavigateNext={false}
        taskSessions={controller([
          session({
            todoId: "todo-1",
            confirmedSeconds: 1800,
            rawSeconds: 1800,
            pendingIdleSeconds: 0,
            idleSegments: [],
          }),
        ])}
      />,
    );
    expect((html.match(/role="tab"/g) ?? []).length).toBe(4);
    expect(html).toContain("任务计时");
    expect(html).toContain("预估 60 分钟 vs 已确认实际 30 分钟");
  });

  it("我的今天每一行显示预估 vs 确认实际和行内计时操作", () => {
    const focus = todo("todo-1", { title: "重点任务", duration_minutes: 45 });
    const plain = todo("todo-2", { title: "普通任务", duration_minutes: 20 });
    const running = session({
      id: "running",
      todoId: "todo-1",
      status: "running",
      endedAtMs: null,
      rawSeconds: 60,
      confirmedSeconds: 60,
      pendingIdleSeconds: 0,
      inputActiveSeconds: 30,
      segmentStartedAtMs: at(10, 29),
      computedAtMs: at(10, 30),
      idleSegments: [],
    });
    const html = renderToStaticMarkup(
      <TodoWorkbench
        items={[focus, plain]}
        onOpen={() => {}}
        selectedIds={["todo-1", "todo-2"]}
        selectedItems={[focus, plain]}
        taskSessions={controller([running])}
      />,
    );
    expect(html).toContain('data-todo-session="todo-1"');
    expect(html).toContain("预估 45 分钟 vs 已确认实际 1 分钟");
    expect(html).toContain("暂停");
    expect(html).toContain("结束");
    expect(html).toContain('data-todo-session="todo-2"');
    expect(html).toContain("预估 20 分钟 vs 已确认实际 暂无记录");
    expect(html).toContain("开始计时");
  });

  it("主待办页恢复提示与归档模块标签接线", () => {
    const interrupted = session({
      id: "interrupted",
      todoId: "todo-1",
      status: "interrupted",
      endedAtMs: null,
      rawSeconds: 0,
      confirmedSeconds: 0,
      pendingIdleSeconds: 0,
      inputActiveSeconds: 0,
      segmentStartedAtMs: at(9),
      idleSegments: [],
    });
    const html = renderToStaticMarkup(
      <TaskSessionRecoveryNotice
        controller={controller([interrupted])}
        todoTitle="写方案"
      />,
    );
    expect(html).toContain('aria-label="恢复中断的任务会话"');
    expect(html).toContain("写方案");
    expect(html).toContain("继续计时");
    expect(html).toContain("结束并校正时间");
    expect(html).toContain('value="2026-12-15T09:00:00"');
    expect(archiveModuleLabel("task_sessions")).toBe("任务会话");
  });
});
