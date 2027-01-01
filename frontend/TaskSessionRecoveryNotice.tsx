import { useEffect, useState } from "react";
import {
  formatLocalDateTimeInput,
  parseLocalDateTimeInput,
} from "./taskSessions";
import type { TaskSessionsController } from "./useTaskSessions";

/**
 * Shown at the top of the to-do page when a previous process left an
 * unfinished session. Never counts the shutdown gap without correction.
 */
export function TaskSessionRecoveryNotice({
  controller,
  todoTitle,
}: {
  controller: TaskSessionsController;
  todoTitle?: string;
}) {
  const session = controller.activeSession;
  const interrupted = session?.status === "interrupted" ? session : null;
  const key = interrupted?.id ?? "";
  const [endInput, setEndInput] = useState(() =>
    interrupted
      ? formatLocalDateTimeInput(
          interrupted.segmentStartedAtMs ?? interrupted.startedAtMs,
        )
      : "",
  );
  const [error, setError] = useState("");

  useEffect(() => {
    if (interrupted) {
      setEndInput(
        formatLocalDateTimeInput(
          interrupted.segmentStartedAtMs ?? interrupted.startedAtMs,
        ),
      );
      setError("");
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);

  if (!interrupted) return null;
  const disabled = controller.busy || !controller.desktop;

  const run = async (
    action: () => Promise<{ ok: boolean; error?: string }>,
  ) => {
    setError("");
    const result = await action();
    if (!result.ok) setError(result.error ?? "恢复会话失败");
  };

  const stopWithCorrection = async () => {
    const endMs = parseLocalDateTimeInput(endInput);
    if (endMs === null) {
      setError("请填写有效的校正结束时间");
      return;
    }
    if (endMs > Date.now() + 5_000) {
      setError("结束时间不能晚于当前时间");
      return;
    }
    await run(() => controller.resolveRecovered(interrupted.id, "stop", endMs));
  };

  return (
    <section
      className="task-session-recovery task-session-recovery-notice"
      role="alert"
      aria-label="恢复中断的任务会话"
    >
      <strong>
        发现上次未结束的计时会话{todoTitle ? `：${todoTitle}` : ""}
      </strong>
      <p>
        请选择继续计时，或结束并校正结束时间。默认停在最后开始计时的时刻，不会把关机时间静默计入任务。
      </p>
      <label>
        校正结束时间
        <input
          aria-label="中断会话校正结束时间"
          type="datetime-local"
          step={1}
          value={endInput}
          onChange={(event) => setEndInput(event.target.value)}
        />
      </label>
      {error && (
        <span className="task-session-error" role="alert">
          {error}
        </span>
      )}
      <span className="task-session-recovery-actions">
        <button
          type="button"
          disabled={disabled}
          onClick={() =>
            void run(() =>
              controller.resolveRecovered(interrupted.id, "continue"),
            )
          }
        >
          继续计时
        </button>
        <button
          type="button"
          disabled={disabled}
          onClick={() => void stopWithCorrection()}
        >
          结束并校正时间
        </button>
        <button
          type="button"
          disabled={disabled}
          onClick={() =>
            void run(() => controller.resolveRecovered(interrupted.id, "stop"))
          }
        >
          不计停机时间直接结束
        </button>
      </span>
    </section>
  );
}
