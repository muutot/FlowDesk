import { describe, expect, it } from "vitest";
import type { TaskSession } from "./types";
import {
  buildManualSessionInput,
  formatIdleThresholdMinutes,
  formatLocalDateTimeInput,
  formatTaskClock,
  formatTaskDuration,
  liveTaskConfirmedSeconds,
  liveTaskRawSeconds,
  parseIdleThresholdMinutes,
  parseLocalDateTimeInput,
  sessionExcludedIdleSeconds,
  sessionSummaryForTodo,
  taskSessionDayKey,
  taskSessionEstimateLabel,
} from "./taskSessions";

const baseSession = (patch: Partial<TaskSession> = {}): TaskSession => ({
  id: "s1",
  todoId: "todo-1",
  status: "completed",
  source: "timer",
  startedAtMs: 1_800_000_000_000,
  endedAtMs: 1_800_000_600_000,
  updatedAtMs: 1_800_000_600_000,
  note: "",
  rawSeconds: 600,
  confirmedSeconds: 600,
  pendingIdleSeconds: 0,
  inputActiveSeconds: 120,
  idleThresholdSeconds: 300,
  segmentStartedAtMs: null,
  computedAtMs: 1_800_000_600_000,
  idleSegments: [],
  ...patch,
});

describe("任务会话纯函数", () => {
  it("格式化时长与运行时钟", () => {
    expect(formatTaskDuration(0)).toBe("0 秒");
    expect(formatTaskDuration(59)).toBe("59 秒");
    expect(formatTaskDuration(60)).toBe("1 分钟");
    expect(formatTaskDuration(3600)).toBe("1 小时");
    expect(formatTaskDuration(3660)).toBe("1 小时 1 分钟");
    expect(formatTaskClock(0)).toBe("00:00");
    expect(formatTaskClock(65)).toBe("01:05");
    expect(formatTaskClock(3661)).toBe("1:01:01");
    expect(formatIdleThresholdMinutes(300)).toBe("5");
    expect(formatIdleThresholdMinutes(90)).toBe("1.5");
  });

  it("运行中的原始计时按 computedAtMs 累加，确认实际扣除未计入空闲", () => {
    const running = baseSession({
      status: "running",
      endedAtMs: null,
      segmentStartedAtMs: 1_800_000_000_000,
      computedAtMs: 1_800_000_100_000,
      rawSeconds: 100,
      confirmedSeconds: 100,
      pendingIdleSeconds: 40,
      idleSegments: [
        {
          id: "i1",
          startMs: 1_800_000_020_000,
          endMs: 1_800_000_060_000,
          seconds: 40,
          status: "pending",
          resolvedAtMs: null,
        },
      ],
    });
    expect(liveTaskRawSeconds(running, 1_800_000_130_000)).toBe(130);
    expect(liveTaskConfirmedSeconds(running, 1_800_000_130_000)).toBe(90);
    expect(liveTaskRawSeconds(running, 1_800_000_090_000)).toBe(100);
    expect(sessionExcludedIdleSeconds(running)).toBe(40);
    expect(liveTaskRawSeconds(baseSession(), 1_999_999_999_999)).toBe(600);
  });

  it("空闲段计入任务后不扣减，归为休息与扣除都扣减", () => {
    const counted = baseSession({
      rawSeconds: 1200,
      confirmedSeconds: 1200,
      pendingIdleSeconds: 0,
      idleSegments: [
        {
          id: "i1",
          startMs: 0,
          endMs: 600_000,
          seconds: 600,
          status: "counted",
          resolvedAtMs: 1,
        },
      ],
    });
    expect(liveTaskConfirmedSeconds(counted, counted.computedAtMs)).toBe(1200);
    for (const status of ["rest", "deducted"] as const) {
      const excluded = baseSession({
        rawSeconds: 1200,
        confirmedSeconds: 600,
        pendingIdleSeconds: 0,
        idleSegments: [
          {
            id: "i1",
            startMs: 0,
            endMs: 600_000,
            seconds: 600,
            status,
            resolvedAtMs: 1,
          },
        ],
      });
      expect(liveTaskConfirmedSeconds(excluded, excluded.computedAtMs)).toBe(
        600,
      );
    }
  });

  it("按待办汇总时输入活跃独立保留，不混入任务时长", () => {
    const sessions = [
      baseSession({
        id: "a",
        rawSeconds: 600,
        confirmedSeconds: 500,
        pendingIdleSeconds: 100,
        inputActiveSeconds: 80,
        idleSegments: [
          {
            id: "idle-a",
            startMs: 1_800_000_100_000,
            endMs: 1_800_000_200_000,
            seconds: 100,
            status: "pending",
            resolvedAtMs: null,
          },
        ],
      }),
      baseSession({
        id: "b",
        rawSeconds: 300,
        confirmedSeconds: 300,
        inputActiveSeconds: 20,
      }),
      baseSession({
        id: "c",
        todoId: "todo-2",
        rawSeconds: 999,
        confirmedSeconds: 999,
      }),
    ];
    const summary = sessionSummaryForTodo(
      sessions,
      "todo-1",
      1_900_000_000_000,
    );
    expect(summary.sessions.map((s) => s.id)).toEqual(["a", "b"]);
    expect(summary.rawSeconds).toBe(900);
    expect(summary.confirmedSeconds).toBe(800);
    expect(summary.pendingIdleSeconds).toBe(100);
    expect(summary.inputActiveSeconds).toBe(100);
    expect(summary.activeSession).toBeNull();

    const active = sessionSummaryForTodo(
      [
        baseSession({
          id: "paused",
          status: "paused",
          endedAtMs: null,
          segmentStartedAtMs: null,
        }),
      ],
      "todo-1",
      1_900_000_000_000,
    );
    expect(active.activeSession?.id).toBe("paused");
  });

  it("预估与实际标签同时展示，未填估时和暂无记录明确区分", () => {
    expect(taskSessionEstimateLabel(90, 3600, true)).toBe(
      "预估 90 分钟 vs 已确认实际 1 小时",
    );
    expect(taskSessionEstimateLabel(null, 0, false)).toBe(
      "预估 未填写 vs 已确认实际 暂无记录",
    );
    expect(taskSessionEstimateLabel(0, 600, true)).toBe(
      "预估 未填写 vs 已确认实际 10 分钟",
    );
  });

  it("本地时间输入格式可逆并校验日期", () => {
    const date = new Date(2026, 11, 1, 9, 4, 5);
    const formatted = formatLocalDateTimeInput(date.getTime());
    expect(formatted).toBe("2026-12-01T09:04:05");
    expect(parseLocalDateTimeInput(formatted)).toBe(date.getTime());
    expect(parseLocalDateTimeInput("2026-12-01T09:04")).toBe(
      new Date(2026, 11, 1, 9, 4, 0).getTime(),
    );
    expect(parseLocalDateTimeInput("2026-02-30T09:04:05")).toBeNull();
    expect(parseLocalDateTimeInput("not-a-date")).toBeNull();
    expect(taskSessionDayKey(date.getTime())).toBe("2026-12-01");
  });

  it("手动补录校验时间范围、未来时间与备注", () => {
    const start = "2026-12-01T09:00:00";
    const end = "2026-12-01T09:30:00";
    const now = new Date(2026, 11, 1, 12, 0, 0).getTime();
    const ok = buildManualSessionInput("todo-1", start, end, " 补录 ", now);
    expect(ok.ok).toBe(true);
    if (ok.ok) {
      expect(ok.input.todoId).toBe("todo-1");
      expect(ok.input.note).toBe("补录");
      expect(ok.input.endedAtMs - ok.input.startedAtMs).toBe(30 * 60 * 1000);
    }
    const bad = buildManualSessionInput("todo-1", end, start, "", now);
    expect(bad.ok).toBe(false);
    const future = buildManualSessionInput(
      "todo-1",
      "2026-12-01T11:50:00",
      "2026-12-01T12:10:00",
      "",
      now,
    );
    expect(future.ok).toBe(false);
    const tooLong = buildManualSessionInput(
      "todo-1",
      "2026-10-01T09:00:00",
      "2026-12-01T09:00:00",
      "",
      now,
    );
    expect(tooLong.ok).toBe(false);
    const longNote = buildManualSessionInput(
      "todo-1",
      start,
      end,
      "x".repeat(501),
      now,
    );
    expect(longNote.ok).toBe(false);
    expect(buildManualSessionInput("", start, end, "", now).ok).toBe(false);
  });

  it("阈值输入按分钟校验并转换为秒", () => {
    const ok = parseIdleThresholdMinutes("5");
    expect(ok.ok).toBe(true);
    if (ok.ok) expect(ok.settings.idleThresholdSeconds).toBe(300);
    expect(parseIdleThresholdMinutes("0").ok).toBe(false);
    expect(parseIdleThresholdMinutes("121").ok).toBe(false);
    expect(parseIdleThresholdMinutes("1.5").ok).toBe(false);
    expect(parseIdleThresholdMinutes("").ok).toBe(false);
  });
});
