import { useState } from "react";
import type { TaskSessionsController } from "./useTaskSessions";

/**
 * Starts a timer for one todo. If another task is active it asks for an
 * explicit switch; the backend finishes the current session first. An
 * interrupted session must be recovered before starting anything else.
 */
export function TaskSessionStartControl({
  todoId,
  controller,
  compact = false,
  onStarted,
}: {
  todoId: string;
  controller: TaskSessionsController;
  compact?: boolean;
  onStarted?: () => void;
}) {
  const [confirming, setConfirming] = useState(false);
  const [error, setError] = useState("");
  const otherActive =
    controller.activeSession && controller.activeSession.todoId !== todoId
      ? controller.activeSession
      : null;

  const begin = async (replaceActive: boolean) => {
    setError("");
    const result = await controller.start({
      todoId,
      ...(replaceActive ? { replaceActive: true } : {}),
    });
    if (!result.ok) {
      setError(result.error ?? "开始计时失败");
      return;
    }
    setConfirming(false);
    onStarted?.();
  };

  const onClickStart = () => {
    if (controller.busy) return;
    if (otherActive) {
      if (otherActive.status === "interrupted") {
        setError("请先处理中断的会话，再开始新的计时");
        return;
      }
      setConfirming(true);
      return;
    }
    void begin(false);
  };

  return (
    <>
      <button
        type="button"
        className={compact ? "task-session-start-compact" : undefined}
        aria-label="开始计时"
        data-tip="按实际投入计时，不会自动开始或计入键鼠活跃"
        disabled={controller.busy || !controller.desktop}
        onClick={onClickStart}
      >
        开始计时
      </button>
      {confirming && (
        <div
          className="task-session-switch"
          role="alertdialog"
          aria-label="切换任务计时"
        >
          <span>当前已有活动会话，切换会先结束当前会话，再开始本任务。</span>
          <span className="task-session-switch-actions">
            <button
              type="button"
              disabled={controller.busy}
              onClick={() => void begin(true)}
            >
              结束当前并开始新任务
            </button>
            <button
              type="button"
              disabled={controller.busy}
              onClick={() => setConfirming(false)}
            >
              取消
            </button>
          </span>
        </div>
      )}
      {error && (
        <span className="task-session-error" role="alert">
          {error}
        </span>
      )}
    </>
  );
}
