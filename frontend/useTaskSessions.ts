import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import * as service from "./service";
import type {
  ManualTaskSessionInput,
  StartTaskSessionInput,
  TaskSession,
  TaskSessionIdleResolution,
  TaskSessionSettings,
  UpdateTaskSessionInput,
} from "./types";

function errorMessage(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error && error.message) return error.message;
  return "任务计时操作失败";
}

export type TaskSessionResult = { ok: boolean; error?: string };

export type TaskSessionsController = {
  sessions: TaskSession[];
  settings: TaskSessionSettings;
  loading: boolean;
  busy: boolean;
  error: string;
  desktop: boolean;
  activeSession: TaskSession | null;
  reload: () => Promise<void>;
  dismissError: () => void;
  start: (input: StartTaskSessionInput) => Promise<TaskSessionResult>;
  pause: (id: string) => Promise<TaskSessionResult>;
  resume: (id: string) => Promise<TaskSessionResult>;
  stop: (id: string) => Promise<TaskSessionResult>;
  addManual: (input: ManualTaskSessionInput) => Promise<TaskSessionResult>;
  update: (
    id: string,
    patch: UpdateTaskSessionInput,
  ) => Promise<TaskSessionResult>;
  remove: (id: string) => Promise<TaskSessionResult>;
  resolveIdle: (
    sessionId: string,
    segmentId: string,
    resolution: TaskSessionIdleResolution,
  ) => Promise<TaskSessionResult>;
  resolveRecovered: (
    id: string,
    action: "continue" | "stop",
    endAtMs?: number,
  ) => Promise<TaskSessionResult>;
  saveSettings: (idleThresholdSeconds: number) => Promise<TaskSessionResult>;
};

/**
 * Task timing state for the to-do page. Loads once on mount and after explicit
 * mutations only — no polling timer; closing the window destroys the WebView
 * and stops all of this work.
 */
export function useTaskSessions({
  onError,
}: { onError?: (message: string) => void } = {}): TaskSessionsController {
  const [sessions, setSessions] = useState<TaskSession[]>([]);
  const [settings, setSettings] = useState<TaskSessionSettings>({
    idleThresholdSeconds: service.DEFAULT_IDLE_THRESHOLD_SECONDS,
  });
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const onErrorRef = useRef(onError);
  onErrorRef.current = onError;
  const mountedRef = useRef(true);
  const busyRef = useRef(false);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const reload = useCallback(async () => {
    try {
      const [nextSessions, nextSettings] = await Promise.all([
        service.listTaskSessions(),
        service.getTaskSessionSettings(),
      ]);
      if (!mountedRef.current) return;
      setSessions(nextSessions);
      setSettings(nextSettings);
    } catch (caught) {
      if (!mountedRef.current) return;
      const message = errorMessage(caught);
      setError(message);
      onErrorRef.current?.(message);
    } finally {
      if (mountedRef.current) setLoading(false);
    }
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);

  const run = useCallback(
    async (
      action: () => Promise<unknown>,
      fallback?: string,
    ): Promise<TaskSessionResult> => {
      if (busyRef.current) return { ok: false, error: "正在处理中" };
      busyRef.current = true;
      setBusy(true);
      setError("");
      try {
        await action();
        await reload();
        return { ok: true };
      } catch (caught) {
        const message = errorMessage(caught) || fallback || "任务计时操作失败";
        if (mountedRef.current) {
          setError(message);
          onErrorRef.current?.(message);
        }
        return { ok: false, error: message };
      } finally {
        busyRef.current = false;
        if (mountedRef.current) setBusy(false);
      }
    },
    [reload],
  );

  const start = useCallback(
    (input: StartTaskSessionInput) =>
      run(() => service.startTaskSession(input)),
    [run],
  );
  const pause = useCallback(
    (id: string) => run(() => service.pauseTaskSession(id)),
    [run],
  );
  const resume = useCallback(
    (id: string) => run(() => service.resumeTaskSession(id)),
    [run],
  );
  const stop = useCallback(
    (id: string) => run(() => service.stopTaskSession(id)),
    [run],
  );
  const addManual = useCallback(
    (input: ManualTaskSessionInput) =>
      run(() => service.addManualTaskSession(input)),
    [run],
  );
  const update = useCallback(
    (id: string, patch: UpdateTaskSessionInput) =>
      run(() => service.updateTaskSession(id, patch)),
    [run],
  );
  const remove = useCallback(
    (id: string) => run(() => service.deleteTaskSession(id)),
    [run],
  );
  const resolveIdle = useCallback(
    (
      sessionId: string,
      segmentId: string,
      resolution: TaskSessionIdleResolution,
    ) =>
      run(() =>
        service.resolveTaskSessionIdle(sessionId, segmentId, resolution),
      ),
    [run],
  );
  const resolveRecovered = useCallback(
    (id: string, action: "continue" | "stop", endAtMs?: number) =>
      run(() => service.resolveRecoveredTaskSession(id, action, endAtMs)),
    [run],
  );
  const saveSettings = useCallback(
    (idleThresholdSeconds: number) =>
      run(async () => {
        const next = await service.setTaskSessionSettings(idleThresholdSeconds);
        if (mountedRef.current) setSettings(next);
      }),
    [run],
  );
  const dismissError = useCallback(() => setError(""), []);

  const activeSession = useMemo(
    () => sessions.find((session) => session.status !== "completed") ?? null,
    [sessions],
  );

  return {
    sessions,
    settings,
    loading,
    busy,
    error,
    desktop: service.desktop,
    activeSession,
    reload,
    dismissError,
    start,
    pause,
    resume,
    stop,
    addManual,
    update,
    remove,
    resolveIdle,
    resolveRecovered,
    saveSettings,
  };
}
