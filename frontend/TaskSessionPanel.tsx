import { useEffect, useState } from "react";
import type { TaskSession } from "./types";
import {
  MAX_SESSION_NOTE_CHARS,
  buildManualSessionInput,
  formatIdleThresholdMinutes,
  formatLocalDateTimeInput,
  formatTaskClock,
  formatTaskDuration,
  idleStatusLabel,
  liveTaskConfirmedSeconds,
  liveTaskRawSeconds,
  parseIdleThresholdMinutes,
  parseLocalDateTimeInput,
  sessionSummaryForTodo,
  taskSessionEstimateLabel,
  taskSessionSourceLabel,
  taskSessionStatusLabel,
} from "./taskSessions";
import { TaskSessionStartControl } from "./TaskSessionStartControl";
import type { TaskSessionsController } from "./useTaskSessions";
import { useVisibleNow } from "./useVisibleNow";

function formatSpan(startMs: number, endMs: number): string {
  const format = (ms: number) =>
    formatLocalDateTimeInput(ms).replace("T", " ").slice(5, 16);
  return `${format(startMs)} – ${format(endMs)}`;
}

function sessionRange(session: TaskSession): string {
  const start = formatLocalDateTimeInput(session.startedAtMs)
    .replace("T", " ")
    .slice(5, 19);
  if (session.status === "running") return `${start} → 进行中`;
  if (session.status === "paused") return `${start} → 已暂停`;
  if (session.status === "interrupted") return `${start} → 待恢复`;
  const end = session.endedAtMs
    ? formatLocalDateTimeInput(session.endedAtMs).replace("T", " ").slice(5, 19)
    : "未记录";
  return `${start} → ${end}`;
}

export function TaskSessionPanel({
  todoId,
  estimateMinutes,
  controller,
}: {
  todoId: string;
  estimateMinutes: number | null;
  controller?: TaskSessionsController;
}) {
  if (!controller) return null;
  return (
    <TaskSessionPanelInner
      todoId={todoId}
      estimateMinutes={estimateMinutes}
      controller={controller}
    />
  );
}

function TaskSessionPanelInner({
  todoId,
  estimateMinutes,
  controller,
}: {
  todoId: string;
  estimateMinutes: number | null;
  controller: TaskSessionsController;
}) {
  const summaryAtStart = sessionSummaryForTodo(
    controller.sessions,
    todoId,
    Date.now(),
  );
  const initialInterrupted =
    summaryAtStart.activeSession?.status === "interrupted"
      ? summaryAtStart.activeSession
      : null;
  const [localError, setLocalError] = useState("");
  const [manualStart, setManualStart] = useState("");
  const [manualEnd, setManualEnd] = useState("");
  const [manualNote, setManualNote] = useState("");
  const [manualError, setManualError] = useState("");
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editStart, setEditStart] = useState("");
  const [editEnd, setEditEnd] = useState("");
  const [editNote, setEditNote] = useState("");
  const [editError, setEditError] = useState("");
  const [recoveryEnd, setRecoveryEnd] = useState(() =>
    initialInterrupted
      ? formatLocalDateTimeInput(
          initialInterrupted.segmentStartedAtMs ??
            initialInterrupted.startedAtMs,
        )
      : "",
  );
  const [recoveryError, setRecoveryError] = useState("");
  const [thresholdInput, setThresholdInput] = useState(() =>
    formatIdleThresholdMinutes(controller.settings.idleThresholdSeconds),
  );

  const runningNow = summaryAtStart.activeSession?.status === "running";
  const nowMs = useVisibleNow(runningNow);
  const summary = sessionSummaryForTodo(controller.sessions, todoId, nowMs);
  const ownActive = summary.activeSession;
  const ownInterrupted = ownActive?.status === "interrupted" ? ownActive : null;
  const ownRunning = ownActive?.status === "running" ? ownActive : null;
  const recoveryKey = ownInterrupted?.id ?? "";

  useEffect(() => {
    if (ownInterrupted) {
      setRecoveryEnd(
        formatLocalDateTimeInput(
          ownInterrupted.segmentStartedAtMs ?? ownInterrupted.startedAtMs,
        ),
      );
      setRecoveryError("");
    }
    // Only reset when the interrupted session itself changes.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [recoveryKey]);

  useEffect(() => {
    setThresholdInput(
      formatIdleThresholdMinutes(controller.settings.idleThresholdSeconds),
    );
  }, [controller.settings.idleThresholdSeconds]);

  const liveRaw = ownRunning ? liveTaskRawSeconds(ownRunning, nowMs) : 0;
  const liveConfirmed = ownRunning
    ? liveTaskConfirmedSeconds(ownRunning, nowMs)
    : summary.confirmedSeconds;

  const runAction = async (
    action: () => Promise<{ ok: boolean; error?: string }>,
    onError?: (message: string) => void,
  ): Promise<boolean> => {
    setLocalError("");
    const result = await action();
    if (!result.ok) {
      const message = result.error ?? "任务计时操作失败";
      if (onError) onError(message);
      else setLocalError(message);
      return false;
    }
    return true;
  };

  const saveThreshold = async () => {
    const parsed = parseIdleThresholdMinutes(thresholdInput);
    if (!parsed.ok) {
      setLocalError(parsed.error);
      return;
    }
    await runAction(() =>
      controller.saveSettings(parsed.settings.idleThresholdSeconds),
    );
  };

  const resolveRecoveryContinue = async () => {
    if (!ownInterrupted) return;
    setRecoveryError("");
    const ok = await runAction(
      () => controller.resolveRecovered(ownInterrupted.id, "continue"),
      setRecoveryError,
    );
    if (ok) setRecoveryError("");
  };

  const resolveRecoveryStop = async () => {
    if (!ownInterrupted) return;
    setRecoveryError("");
    const endMs = parseLocalDateTimeInput(recoveryEnd);
    if (endMs === null) {
      setRecoveryError("请填写有效的校正结束时间");
      return;
    }
    if (endMs > Date.now() + 5_000) {
      setRecoveryError("结束时间不能晚于当前时间");
      return;
    }
    await runAction(
      () => controller.resolveRecovered(ownInterrupted.id, "stop", endMs),
      setRecoveryError,
    );
  };

  const startEdit = (session: TaskSession) => {
    setEditingId(session.id);
    setEditStart(formatLocalDateTimeInput(session.startedAtMs));
    setEditEnd(
      formatLocalDateTimeInput(
        session.endedAtMs ?? session.segmentStartedAtMs ?? session.startedAtMs,
      ),
    );
    setEditNote(session.note);
    setEditError("");
  };

  const saveEdit = async (session: TaskSession) => {
    const note = editNote.trim();
    if (note.length > MAX_SESSION_NOTE_CHARS) {
      setEditError(`会话备注最多 ${MAX_SESSION_NOTE_CHARS} 字`);
      return;
    }
    if (session.status === "completed") {
      const startedAtMs = parseLocalDateTimeInput(editStart);
      const endedAtMs = parseLocalDateTimeInput(editEnd);
      if (startedAtMs === null || endedAtMs === null) {
        setEditError("请填写有效的开始与结束时间");
        return;
      }
      if (endedAtMs <= startedAtMs) {
        setEditError("结束时间必须晚于开始时间");
        return;
      }
      if (endedAtMs - startedAtMs > 31 * 24 * 60 * 60 * 1000) {
        setEditError("单次会话不能超过 31 天");
        return;
      }
      if (endedAtMs > Date.now() + 5_000) {
        setEditError("结束时间不能晚于当前时间");
        return;
      }
      const ok = await runAction(
        () =>
          controller.update(session.id, {
            startedAtMs,
            endedAtMs,
            note,
          }),
        setEditError,
      );
      if (ok) setEditingId(null);
    } else {
      const ok = await runAction(
        () => controller.update(session.id, { note }),
        setEditError,
      );
      if (ok) setEditingId(null);
    }
  };

  const submitManual = async () => {
    setManualError("");
    const draft = buildManualSessionInput(
      todoId,
      manualStart,
      manualEnd,
      manualNote,
      Date.now(),
    );
    if (!draft.ok) {
      setManualError(draft.error);
      return;
    }
    const ok = await runAction(
      () => controller.addManual(draft.input),
      setManualError,
    );
    if (ok) {
      setManualStart("");
      setManualEnd("");
      setManualNote("");
      setManualError("");
    }
  };

  return (
    <section className="task-session-panel" aria-label="任务计时">
      <div className="task-session-head">
        <h3>任务计时</h3>
        <span className="task-session-summary">
          {taskSessionEstimateLabel(
            estimateMinutes,
            liveConfirmed,
            summary.sessions.length > 0,
          )}
        </span>
      </div>
      {summary.pendingIdleSeconds > 0 && (
        <p className="task-session-pending">
          待确认空闲 {formatTaskDuration(summary.pendingIdleSeconds)}{" "}
          暂未计入已确认实际，请在下方逐段确认。
        </p>
      )}
      {controller.error && (
        <div className="error-banner" role="alert">
          <span>{controller.error}</span>
          <button type="button" onClick={controller.dismissError}>
            知道了
          </button>
        </div>
      )}
      {localError && (
        <div className="error-banner" role="alert">
          <span>{localError}</span>
          <button type="button" onClick={() => setLocalError("")}>
            知道了
          </button>
        </div>
      )}

      <div className="task-session-threshold">
        <label>
          空闲确认阈值（分钟）
          <input
            aria-label="空闲确认阈值（分钟）"
            inputMode="numeric"
            type="number"
            min={1}
            max={120}
            value={thresholdInput}
            onChange={(event) => setThresholdInput(event.target.value)}
          />
        </label>
        <button
          type="button"
          disabled={controller.busy || !controller.desktop}
          onClick={() => void saveThreshold()}
        >
          保存阈值
        </button>
        <small>
          连续无输入达到该时长会标为待确认空闲，默认 5
          分钟；只复用已有分钟活动数据。
        </small>
      </div>

      {ownInterrupted ? (
        <div className="task-session-recovery" role="alert">
          <strong>发现上次未结束的会话</strong>
          <p>
            请选择继续计时，或结束并校正结束时间。默认停在最后开始计时的时刻，不会把关机时间静默计入任务。
          </p>
          <label>
            校正结束时间
            <input
              aria-label="校正结束时间"
              type="datetime-local"
              step={1}
              value={recoveryEnd}
              onChange={(event) => setRecoveryEnd(event.target.value)}
            />
          </label>
          {recoveryError && (
            <span className="task-session-error" role="alert">
              {recoveryError}
            </span>
          )}
          <span className="task-session-recovery-actions">
            <button
              type="button"
              disabled={controller.busy || !controller.desktop}
              onClick={() => void resolveRecoveryContinue()}
            >
              继续计时
            </button>
            <button
              type="button"
              disabled={controller.busy || !controller.desktop}
              onClick={() => void resolveRecoveryStop()}
            >
              结束并校正时间
            </button>
            <button
              type="button"
              disabled={controller.busy || !controller.desktop}
              onClick={() =>
                void runAction(
                  () => controller.resolveRecovered(ownInterrupted.id, "stop"),
                  setRecoveryError,
                )
              }
            >
              不计停机时间直接结束
            </button>
          </span>
        </div>
      ) : ownActive ? (
        <div className="task-session-active">
          <span className="task-session-active-state" role="status">
            {taskSessionStatusLabel(ownActive.status)} ·{" "}
            {formatTaskClock(liveRaw)}
          </span>
          <span>
            原始计时 {formatTaskDuration(liveRaw)} · 已确认实际{" "}
            {formatTaskDuration(liveConfirmed)}
          </span>
          {ownActive.status === "running" ? (
            <button
              type="button"
              disabled={controller.busy || !controller.desktop}
              onClick={() =>
                void runAction(() => controller.pause(ownActive.id))
              }
            >
              暂停
            </button>
          ) : (
            <button
              type="button"
              disabled={controller.busy || !controller.desktop}
              onClick={() =>
                void runAction(() => controller.resume(ownActive.id))
              }
            >
              继续
            </button>
          )}
          <button
            type="button"
            disabled={controller.busy || !controller.desktop}
            onClick={() => void runAction(() => controller.stop(ownActive.id))}
          >
            结束
          </button>
        </div>
      ) : (
        <div className="task-session-active">
          <TaskSessionStartControl todoId={todoId} controller={controller} />
        </div>
      )}

      <div className="task-session-manual">
        <h4>手动补录</h4>
        <label>
          开始
          <input
            aria-label="补录开始时间"
            type="datetime-local"
            step={1}
            value={manualStart}
            onChange={(event) => setManualStart(event.target.value)}
          />
        </label>
        <label>
          结束
          <input
            aria-label="补录结束时间"
            type="datetime-local"
            step={1}
            value={manualEnd}
            onChange={(event) => setManualEnd(event.target.value)}
          />
        </label>
        <label>
          备注
          <input
            aria-label="补录备注"
            value={manualNote}
            maxLength={MAX_SESSION_NOTE_CHARS}
            onChange={(event) => setManualNote(event.target.value)}
          />
        </label>
        <button
          type="button"
          disabled={controller.busy || !controller.desktop}
          onClick={() => void submitManual()}
        >
          添加补录
        </button>
        {manualError && (
          <span className="task-session-error" role="alert">
            {manualError}
          </span>
        )}
      </div>

      <p className="task-session-hint">
        输入活跃 ≠
        任务时长/专注：输入活跃只来自已有分钟活动数据，是独立观察，不计入计时时长，也不参与评分或自动开始会话。
      </p>

      {summary.sessions.length === 0 ? (
        <p className="todo-hint">还没有任务会话；可以开始计时或手动补录。</p>
      ) : (
        <div className="task-session-table-wrap">
          <table className="task-session-table">
            <thead>
              <tr>
                <th>时段</th>
                <th>来源</th>
                <th>计时时长</th>
                <th>已确认实际</th>
                <th>待确认空闲</th>
                <th data-tip="输入活跃 ≠ 任务时长/专注">输入活跃</th>
                <th>备注</th>
                <th>操作</th>
              </tr>
            </thead>
            <tbody>
              {summary.sessions.map((session) => {
                const raw = liveTaskRawSeconds(session, nowMs);
                const confirmed = liveTaskConfirmedSeconds(session, nowMs);
                return (
                  <SessionRows
                    key={session.id}
                    session={session}
                    raw={raw}
                    confirmed={confirmed}
                    controller={controller}
                    editing={editingId === session.id}
                    editStart={editStart}
                    editEnd={editEnd}
                    editNote={editNote}
                    editError={editError}
                    setEditStart={setEditStart}
                    setEditEnd={setEditEnd}
                    setEditNote={setEditNote}
                    onStartEdit={() => startEdit(session)}
                    onSaveEdit={() => void saveEdit(session)}
                    onCancelEdit={() => setEditingId(null)}
                    onAction={(action, onError) =>
                      void runAction(action, onError)
                    }
                  />
                );
              })}
            </tbody>
          </table>
        </div>
      )}
    </section>
  );
}

function SessionRows({
  session,
  raw,
  confirmed,
  controller,
  editing,
  editStart,
  editEnd,
  editNote,
  editError,
  setEditStart,
  setEditEnd,
  setEditNote,
  onStartEdit,
  onSaveEdit,
  onCancelEdit,
  onAction,
}: {
  session: TaskSession;
  raw: number;
  confirmed: number;
  controller: TaskSessionsController;
  editing: boolean;
  editStart: string;
  editEnd: string;
  editNote: string;
  editError: string;
  setEditStart: (value: string) => void;
  setEditEnd: (value: string) => void;
  setEditNote: (value: string) => void;
  onStartEdit: () => void;
  onSaveEdit: () => void;
  onCancelEdit: () => void;
  onAction: (
    action: () => Promise<{ ok: boolean; error?: string }>,
    onError?: (message: string) => void,
  ) => void;
}) {
  const disabled = controller.busy || !controller.desktop;
  return (
    <>
      <tr data-session-id={session.id}>
        <td>
          <div>{sessionRange(session)}</div>
          <small className="task-session-status">
            {taskSessionStatusLabel(session.status)}
          </small>
        </td>
        <td>{taskSessionSourceLabel(session.source)}</td>
        <td>{formatTaskDuration(raw)}</td>
        <td>{formatTaskDuration(confirmed)}</td>
        <td>
          {session.pendingIdleSeconds > 0
            ? formatTaskDuration(session.pendingIdleSeconds)
            : "—"}
        </td>
        <td>{formatTaskDuration(session.inputActiveSeconds)}</td>
        <td>{session.note || "—"}</td>
        <td className="task-session-row-actions">
          {session.status === "running" && (
            <>
              <button
                type="button"
                disabled={disabled}
                onClick={() => onAction(() => controller.pause(session.id))}
              >
                暂停
              </button>
              <button
                type="button"
                disabled={disabled}
                onClick={() => onAction(() => controller.stop(session.id))}
              >
                结束
              </button>
            </>
          )}
          {session.status === "paused" && (
            <>
              <button
                type="button"
                disabled={disabled}
                onClick={() => onAction(() => controller.resume(session.id))}
              >
                继续
              </button>
              <button
                type="button"
                disabled={disabled}
                onClick={() => onAction(() => controller.stop(session.id))}
              >
                结束
              </button>
            </>
          )}
          {session.status === "interrupted" && <span>待恢复</span>}
          <button
            type="button"
            aria-label={`编辑会话：${sessionRange(session)}`}
            disabled={disabled}
            onClick={onStartEdit}
          >
            编辑
          </button>
          <button
            type="button"
            aria-label={`删除会话：${sessionRange(session)}`}
            disabled={disabled}
            onClick={() => onAction(() => controller.remove(session.id))}
          >
            删除
          </button>
        </td>
      </tr>
      {session.idleSegments.length > 0 && (
        <tr className="task-session-idle-row">
          <td colSpan={8}>
            <div className="task-session-idle-list">
              <span>
                空闲段（阈值 {session.idleThresholdSeconds}{" "}
                秒，未确认前不计入已确认实际）
              </span>
              <ul>
                {session.idleSegments.map((segment) => (
                  <li key={segment.id}>
                    <span>
                      {formatSpan(segment.startMs, segment.endMs)} ·{" "}
                      {formatTaskDuration(segment.seconds)} ·{" "}
                      {idleStatusLabel(segment.status)}
                    </span>
                    <span className="task-session-idle-actions">
                      <button
                        type="button"
                        aria-pressed={segment.status === "counted"}
                        disabled={disabled}
                        onClick={() =>
                          onAction(() =>
                            controller.resolveIdle(
                              session.id,
                              segment.id,
                              "counted",
                            ),
                          )
                        }
                      >
                        计入任务
                      </button>
                      <button
                        type="button"
                        aria-pressed={segment.status === "rest"}
                        disabled={disabled}
                        onClick={() =>
                          onAction(() =>
                            controller.resolveIdle(
                              session.id,
                              segment.id,
                              "rest",
                            ),
                          )
                        }
                      >
                        归为休息
                      </button>
                      <button
                        type="button"
                        aria-pressed={segment.status === "deducted"}
                        disabled={disabled}
                        onClick={() =>
                          onAction(() =>
                            controller.resolveIdle(
                              session.id,
                              segment.id,
                              "deducted",
                            ),
                          )
                        }
                      >
                        扣除
                      </button>
                    </span>
                  </li>
                ))}
              </ul>
            </div>
          </td>
        </tr>
      )}
      {editing && (
        <tr className="task-session-edit-row">
          <td colSpan={8}>
            <div className="task-session-edit">
              {session.status === "completed" && (
                <>
                  <label>
                    开始
                    <input
                      aria-label="编辑会话开始时间"
                      type="datetime-local"
                      step={1}
                      value={editStart}
                      onChange={(event) => setEditStart(event.target.value)}
                    />
                  </label>
                  <label>
                    结束
                    <input
                      aria-label="编辑会话结束时间"
                      type="datetime-local"
                      step={1}
                      value={editEnd}
                      onChange={(event) => setEditEnd(event.target.value)}
                    />
                  </label>
                </>
              )}
              <label>
                备注
                <input
                  aria-label="编辑会话备注"
                  value={editNote}
                  maxLength={MAX_SESSION_NOTE_CHARS}
                  onChange={(event) => setEditNote(event.target.value)}
                />
              </label>
              {editError && (
                <span className="task-session-error" role="alert">
                  {editError}
                </span>
              )}
              <button type="button" disabled={disabled} onClick={onSaveEdit}>
                保存修改
              </button>
              <button type="button" disabled={disabled} onClick={onCancelEdit}>
                取消编辑
              </button>
            </div>
          </td>
        </tr>
      )}
    </>
  );
}
