import { invoke } from "@tauri-apps/api/core";
import type {
  ManualTaskSessionInput,
  StartTaskSessionInput,
  TaskSession,
  TaskSessionIdleResolution,
  TaskSessionSettings,
  UpdateTaskSessionInput,
} from "../types";
import { desktop } from "./runtime";

export const DEFAULT_IDLE_THRESHOLD_SECONDS = 300;

function requireDesktop(): void {
  if (!desktop) throw new Error("任务计时仅桌面版可用");
}

/** All sessions (optionally one todo). The browser preview shows no sessions. */
export async function listTaskSessions(
  todoId?: string,
): Promise<TaskSession[]> {
  if (!desktop) return [];
  return invoke<TaskSession[]>("list_task_sessions", {
    todoId: todoId ?? null,
  });
}

export async function getTaskSessionSettings(): Promise<TaskSessionSettings> {
  if (!desktop) {
    return { idleThresholdSeconds: DEFAULT_IDLE_THRESHOLD_SECONDS };
  }
  return invoke<TaskSessionSettings>("get_task_session_settings");
}

export async function setTaskSessionSettings(
  idleThresholdSeconds: number,
): Promise<TaskSessionSettings> {
  requireDesktop();
  return invoke<TaskSessionSettings>("set_task_session_settings", {
    idleThresholdSeconds,
  });
}

export async function startTaskSession(
  input: StartTaskSessionInput,
): Promise<TaskSession> {
  requireDesktop();
  return invoke<TaskSession>("start_task_session", { input });
}

export async function pauseTaskSession(id: string): Promise<TaskSession> {
  requireDesktop();
  return invoke<TaskSession>("pause_task_session", { id });
}

export async function resumeTaskSession(id: string): Promise<TaskSession> {
  requireDesktop();
  return invoke<TaskSession>("resume_task_session", { id });
}

export async function stopTaskSession(id: string): Promise<TaskSession> {
  requireDesktop();
  return invoke<TaskSession>("stop_task_session", { id });
}

export async function resolveRecoveredTaskSession(
  id: string,
  action: "continue" | "stop",
  endAtMs?: number,
): Promise<TaskSession> {
  requireDesktop();
  return invoke<TaskSession>("resolve_recovered_task_session", {
    id,
    action,
    endAtMs: endAtMs ?? null,
  });
}

export async function addManualTaskSession(
  input: ManualTaskSessionInput,
): Promise<TaskSession> {
  requireDesktop();
  return invoke<TaskSession>("add_manual_task_session", { input });
}

export async function updateTaskSession(
  id: string,
  patch: UpdateTaskSessionInput,
): Promise<TaskSession> {
  requireDesktop();
  return invoke<TaskSession>("update_task_session", { id, patch });
}

export async function resolveTaskSessionIdle(
  sessionId: string,
  segmentId: string,
  resolution: TaskSessionIdleResolution,
): Promise<TaskSession> {
  requireDesktop();
  return invoke<TaskSession>("resolve_task_session_idle", {
    sessionId,
    segmentId,
    resolution,
  });
}

export async function deleteTaskSession(id: string): Promise<void> {
  requireDesktop();
  return invoke<void>("delete_task_session", { id });
}
