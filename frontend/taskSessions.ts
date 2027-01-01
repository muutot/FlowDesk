import type {
  ManualTaskSessionInput,
  TaskSession,
  TaskSessionIdleSegment,
  TaskSessionSettings,
} from "./types";

export const MIN_IDLE_THRESHOLD_MINUTES = 1;
export const MAX_IDLE_THRESHOLD_MINUTES = 120;
export const MAX_SESSION_NOTE_CHARS = 500;
export const MAX_MANUAL_SESSION_MS = 31 * 24 * 60 * 60 * 1000;

const pad = (n: number) => String(n).padStart(2, "0");

/** Compact Chinese duration text for confirmed/raw summaries. */
export function formatTaskDuration(seconds: number): string {
  const total = Math.max(0, Math.floor(seconds));
  if (total < 60) return `${total} 秒`;
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  if (hours > 0)
    return minutes > 0 ? `${hours} 小时 ${minutes} 分钟` : `${hours} 小时`;
  return `${minutes} 分钟`;
}

/** Running timer text (`H:MM:SS` or `MM:SS`). */
export function formatTaskClock(seconds: number): string {
  const total = Math.max(0, Math.floor(seconds));
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const secs = total % 60;
  return hours > 0
    ? `${hours}:${pad(minutes)}:${pad(secs)}`
    : `${pad(minutes)}:${pad(secs)}`;
}

export function taskSessionStatusLabel(status: TaskSession["status"]): string {
  switch (status) {
    case "running":
      return "计时中";
    case "paused":
      return "已暂停";
    case "interrupted":
      return "待恢复";
    case "completed":
      return "已结束";
  }
}

export function taskSessionSourceLabel(source: TaskSession["source"]): string {
  return source === "manual" ? "手动补录" : "计时器";
}

export function idleStatusLabel(
  status: TaskSessionIdleSegment["status"],
): string {
  switch (status) {
    case "pending":
      return "待确认空闲";
    case "counted":
      return "计入任务";
    case "rest":
      return "归为休息";
    case "deducted":
      return "扣除";
  }
}

export function sessionExcludedIdleSeconds(session: TaskSession): number {
  return session.idleSegments
    .filter((segment) => segment.status !== "counted")
    .reduce((total, segment) => total + Math.max(0, segment.seconds), 0);
}

/** Raw wall time including the live portion of an open running segment. */
export function liveTaskRawSeconds(
  session: TaskSession,
  nowMs: number,
): number {
  if (session.status !== "running") return Math.max(0, session.rawSeconds);
  const deltaSeconds = Math.max(
    0,
    Math.floor((nowMs - session.computedAtMs) / 1000),
  );
  return Math.max(0, session.rawSeconds) + deltaSeconds;
}

/** Confirmed actual time: pending/rest/deducted idle stays excluded. */
export function liveTaskConfirmedSeconds(
  session: TaskSession,
  nowMs: number,
): number {
  return Math.max(
    0,
    liveTaskRawSeconds(session, nowMs) - sessionExcludedIdleSeconds(session),
  );
}

export type TodoSessionSummary = {
  sessions: TaskSession[];
  confirmedSeconds: number;
  rawSeconds: number;
  pendingIdleSeconds: number;
  inputActiveSeconds: number;
  activeSession: TaskSession | null;
};

/** Aggregate one todo's sessions without mixing input activity into task time. */
export function sessionSummaryForTodo(
  sessions: TaskSession[],
  todoId: string,
  nowMs: number,
): TodoSessionSummary {
  const own = sessions.filter((session) => session.todoId === todoId);
  let confirmedSeconds = 0;
  let rawSeconds = 0;
  let pendingIdleSeconds = 0;
  let inputActiveSeconds = 0;
  let activeSession: TaskSession | null = null;
  for (const session of own) {
    rawSeconds += liveTaskRawSeconds(session, nowMs);
    confirmedSeconds += liveTaskConfirmedSeconds(session, nowMs);
    pendingIdleSeconds += session.pendingIdleSeconds;
    inputActiveSeconds += session.inputActiveSeconds;
    if (session.status !== "completed") {
      // There is at most one active session globally; prefer the newest if
      // stale data briefly contains two.
      if (!activeSession || session.startedAtMs > activeSession.startedAtMs)
        activeSession = session;
    }
  }
  return {
    sessions: own,
    confirmedSeconds,
    rawSeconds,
    pendingIdleSeconds,
    inputActiveSeconds,
    activeSession,
  };
}

export function taskSessionEstimateLabel(
  estimateMinutes: number | null | undefined,
  confirmedSeconds: number,
  hasSessions: boolean,
): string {
  const estimate =
    estimateMinutes && estimateMinutes > 0
      ? `${estimateMinutes} 分钟`
      : "未填写";
  const actual = hasSessions
    ? formatTaskDuration(confirmedSeconds)
    : "暂无记录";
  return `预估 ${estimate} vs 已确认实际 ${actual}`;
}

export function taskSessionDayKey(ms: number): string {
  const date = new Date(ms);
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

/** Local `YYYY-MM-DDTHH:mm:ss` value for datetime-local inputs. */
export function formatLocalDateTimeInput(ms: number): string {
  const date = new Date(ms);
  return `${taskSessionDayKey(ms)}T${pad(date.getHours())}:${pad(
    date.getMinutes(),
  )}:${pad(date.getSeconds())}`;
}

/** Parse datetime-local values (with optional seconds) in local time. */
export function parseLocalDateTimeInput(value: string): number | null {
  const match = value
    .trim()
    .match(/^(\d{4})-(\d{2})-(\d{2})[T ](\d{2}):(\d{2})(?::(\d{2}))?$/);
  if (!match) return null;
  const [, y, m, d, h, min, sec] = match;
  const date = new Date(
    Number(y),
    Number(m) - 1,
    Number(d),
    Number(h),
    Number(min),
    Number(sec ?? 0),
    0,
  );
  if (
    date.getFullYear() !== Number(y) ||
    date.getMonth() !== Number(m) - 1 ||
    date.getDate() !== Number(d) ||
    date.getHours() !== Number(h) ||
    date.getMinutes() !== Number(min) ||
    date.getSeconds() !== Number(sec ?? 0)
  ) {
    return null;
  }
  return date.getTime();
}

export type ManualSessionDraftResult =
  { ok: true; input: ManualTaskSessionInput } | { ok: false; error: string };

export function buildManualSessionInput(
  todoId: string,
  startValue: string,
  endValue: string,
  note: string,
  nowMs: number = Date.now(),
): ManualSessionDraftResult {
  if (!todoId.trim()) return { ok: false, error: "缺少任务 ID" };
  const startedAtMs = parseLocalDateTimeInput(startValue);
  if (startedAtMs === null) return { ok: false, error: "请填写有效的开始时间" };
  const endedAtMs = parseLocalDateTimeInput(endValue);
  if (endedAtMs === null) return { ok: false, error: "请填写有效的结束时间" };
  if (endedAtMs <= startedAtMs)
    return { ok: false, error: "结束时间必须晚于开始时间" };
  if (endedAtMs - startedAtMs > MAX_MANUAL_SESSION_MS)
    return { ok: false, error: "单次会话不能超过 31 天" };
  if (endedAtMs > nowMs + 5_000)
    return { ok: false, error: "结束时间不能晚于当前时间" };
  const trimmed = note.trim();
  if (trimmed.length > MAX_SESSION_NOTE_CHARS)
    return {
      ok: false,
      error: `会话备注最多 ${MAX_SESSION_NOTE_CHARS} 字`,
    };
  return {
    ok: true,
    input: {
      todoId,
      startedAtMs,
      endedAtMs,
      ...(trimmed ? { note: trimmed } : {}),
    },
  };
}

export type ThresholdResult =
  | { ok: true; settings: TaskSessionSettings; minutes: number }
  | { ok: false; error: string };

export function parseIdleThresholdMinutes(value: string): ThresholdResult {
  const text = value.trim();
  if (!/^\d+$/.test(text)) return { ok: false, error: "请输入整数分钟" };
  const minutes = Number(text);
  if (
    minutes < MIN_IDLE_THRESHOLD_MINUTES ||
    minutes > MAX_IDLE_THRESHOLD_MINUTES
  ) {
    return {
      ok: false,
      error: `空闲阈值需在 ${MIN_IDLE_THRESHOLD_MINUTES}–${MAX_IDLE_THRESHOLD_MINUTES} 分钟之间`,
    };
  }
  return {
    ok: true,
    minutes,
    settings: { idleThresholdSeconds: minutes * 60 },
  };
}

export function formatIdleThresholdMinutes(seconds: number): string {
  const minutes = seconds / 60;
  return Number.isInteger(minutes) ? String(minutes) : minutes.toFixed(1);
}
