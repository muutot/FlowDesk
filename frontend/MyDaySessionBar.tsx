import { useState } from "react";
import type { TodoItem } from "./types";
import {
  formatTaskClock,
  formatTaskDuration,
  liveTaskConfirmedSeconds,
  liveTaskRawSeconds,
  sessionSummaryForTodo,
  taskSessionEstimateLabel,
  taskSessionStatusLabel,
} from "./taskSessions";
import { TaskSessionStartControl } from "./TaskSessionStartControl";
import type { TaskSessionsController } from "./useTaskSessions";
import { useVisibleNow } from "./useVisibleNow";

/**
 * Inline timing controls for one 「我的今天」 row. The timer lives in this
 * leaf component and only ticks while a session is running and the document
 * is visible; the workbench itself stays free of timers.
 */
export function MyDaySessionBar({
  item,
  controller,
}: {
  item: TodoItem;
  controller?: TaskSessionsController;
}) {
  if (!controller) return null;
  return <MyDaySessionBarInner item={item} controller={controller} />;
}

function MyDaySessionBarInner({
  item,
  controller,
}: {
  item: TodoItem;
  controller: TaskSessionsController;
}) {
  const summary = sessionSummaryForTodo(
    controller.sessions,
    item.id,
    Date.now(),
  );
  const active = summary.activeSession;
  const running = active?.status === "running";
  const nowMs = useVisibleNow(running);
  const [error, setError] = useState("");
  const raw = active ? liveTaskRawSeconds(active, nowMs) : 0;
  const confirmed = active ? liveTaskConfirmedSeconds(active, nowMs) : 0;
  const summaryNow = sessionSummaryForTodo(controller.sessions, item.id, nowMs);
  const liveConfirmed = summaryNow.confirmedSeconds;

  const act = async (
    action: () => Promise<{ ok: boolean; error?: string }>,
  ) => {
    setError("");
    const result = await action();
    if (!result.ok) setError(result.error ?? "操作失败");
  };

  return (
    <div className="todo-my-day-session" data-todo-session={item.id}>
      <small className="todo-my-day-session-summary">
        {taskSessionEstimateLabel(
          item.duration_minutes,
          liveConfirmed,
          summary.sessions.length > 0,
        )}
      </small>
      {active ? (
        active.status === "interrupted" ? (
          <span className="todo-my-day-session-state" role="status">
            {taskSessionStatusLabel(active.status)} · 打开详情处理
          </span>
        ) : (
          <>
            <span className="todo-my-day-session-state" role="status">
              {taskSessionStatusLabel(active.status)} · {formatTaskClock(raw)}
              {active.status === "running"
                ? `（已确认 ${formatTaskDuration(confirmed)}）`
                : `（已确认 ${formatTaskDuration(liveConfirmed)}）`}
            </span>
            {active.status === "running" ? (
              <button
                type="button"
                aria-label="暂停计时"
                disabled={controller.busy || !controller.desktop}
                onClick={() => void act(() => controller.pause(active.id))}
              >
                暂停
              </button>
            ) : (
              <button
                type="button"
                aria-label="继续计时"
                disabled={controller.busy || !controller.desktop}
                onClick={() => void act(() => controller.resume(active.id))}
              >
                继续
              </button>
            )}
            <button
              type="button"
              aria-label="结束计时"
              disabled={controller.busy || !controller.desktop}
              onClick={() => void act(() => controller.stop(active.id))}
            >
              结束
            </button>
          </>
        )
      ) : (
        <TaskSessionStartControl
          todoId={item.id}
          controller={controller}
          compact
        />
      )}
      {error && (
        <span className="task-session-error" role="alert">
          {error}
        </span>
      )}
    </div>
  );
}
