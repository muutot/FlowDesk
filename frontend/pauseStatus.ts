import type { Status } from "./types";

export type PauseKind =
  "running" | "manual" | "legacy" | "session" | "operation";

export type PauseSummary = {
  kind: PauseKind;
  paused: boolean;
  /** Manual pause source; legacy statuses without source fields treat paused as manual. */
  manual: boolean;
  session: boolean;
  locked: boolean;
  disconnected: boolean;
  canToggle: boolean;
  /** Main corner-tools status text. */
  statusLabel: string;
  /** Floating overview / compact status text. */
  floatingLabel: string;
  actionLabel: string;
  /** Visible button text; equals the auto-pause label when disabled. */
  buttonLabel: string;
  toggleSuccess: string;
  /** Detailed pause source for storage and privacy status rows. */
  reasonText: string;
};

/**
 * Map the desktop status into user-facing pause copy while remaining
 * compatible with older builds that only expose `paused`.
 */
export function pauseSummary(status: Status | null | undefined): PauseSummary {
  if (!status) {
    return {
      kind: "running",
      paused: false,
      manual: false,
      session: false,
      locked: false,
      disconnected: false,
      canToggle: false,
      statusLabel: "未连接",
      floatingLabel: "正在连接",
      actionLabel: "暂停采集",
      buttonLabel: "暂停采集",
      toggleSuccess: "采集已暂停",
      reasonText: "未连接",
    };
  }
  if (!status.paused) {
    return {
      kind: "running",
      paused: false,
      manual: false,
      session: false,
      locked: false,
      disconnected: false,
      canToggle: true,
      statusLabel: "采集运行中",
      floatingLabel: "正在采集",
      actionLabel: "暂停采集",
      buttonLabel: "暂停采集",
      toggleSuccess: "采集已暂停",
      reasonText: "正在采集",
    };
  }

  const hasSources = typeof status.manual_paused === "boolean";
  if (!hasSources) {
    // Older desktop builds only report a single manual pause boolean.
    return {
      kind: "legacy",
      paused: true,
      manual: true,
      session: false,
      locked: false,
      disconnected: false,
      canToggle: true,
      statusLabel: "采集已暂停",
      floatingLabel: "采集已暂停",
      actionLabel: "继续采集",
      buttonLabel: "继续采集",
      toggleSuccess: "采集已继续",
      reasonText: "手动暂停",
    };
  }

  const manual = Boolean(status.manual_paused);
  const locked = Boolean(status.session_locked);
  const disconnected = Boolean(status.session_disconnected);
  const session = Boolean(status.session_paused) || locked || disconnected;

  if (manual) {
    const bothLocked = locked;
    const bothDisconnected = !locked && disconnected;
    const bothSession = !bothLocked && !bothDisconnected && session;
    return {
      kind: "manual",
      paused: true,
      manual: true,
      session,
      locked,
      disconnected,
      canToggle: true,
      statusLabel: "已手动暂停",
      floatingLabel: "已手动暂停",
      actionLabel: "继续采集",
      buttonLabel: "继续采集",
      toggleSuccess: bothLocked
        ? "已取消手动暂停，锁屏自动暂停仍生效"
        : bothDisconnected
          ? "已取消手动暂停，会话断开自动暂停仍生效"
          : bothSession
            ? "已取消手动暂停，自动暂停仍生效"
            : "采集已继续",
      reasonText: bothLocked
        ? "手动暂停 · 锁屏自动暂停"
        : bothDisconnected
          ? "手动暂停 · 会话断开自动暂停"
          : bothSession
            ? "手动暂停 · 自动暂停"
            : "手动暂停",
    };
  }

  if (session) {
    const label = locked
      ? "锁屏自动暂停"
      : disconnected
        ? "会话断开自动暂停"
        : "自动暂停";
    return {
      kind: "session",
      paused: true,
      manual: false,
      session: true,
      locked,
      disconnected,
      canToggle: false,
      statusLabel: label,
      floatingLabel: label,
      actionLabel: "自动暂停中",
      buttonLabel: "自动暂停中",
      toggleSuccess: "",
      reasonText: label,
    };
  }

  // An internal operation (import/stop) is pausing collection without a user
  // pause source; the manual button must not silently flip the wrong flag.
  return {
    kind: "operation",
    paused: true,
    manual: false,
    session: false,
    locked: false,
    disconnected: false,
    canToggle: false,
    statusLabel: "自动暂停中",
    floatingLabel: "自动暂停中",
    actionLabel: "自动暂停中",
    buttonLabel: "自动暂停中",
    toggleSuccess: "",
    reasonText: "自动暂停中",
  };
}
