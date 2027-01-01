import { describe, expect, it } from "vitest";
import { pauseSummary } from "./pauseStatus";
import type { Status } from "./types";

function status(overrides: Partial<Status> = {}): Status {
  return {
    paused: false,
    backend: "sqlite",
    listener: "rawinput",
    data_dir: "C:\\FlowDesk",
    last_saved: null,
    save_error: null,
    save_interval_secs: 60,
    ...overrides,
  };
}

describe("pauseSummary", () => {
  it("keeps running labels and manual pause action", () => {
    const running = pauseSummary(status());
    expect(running.kind).toBe("running");
    expect(running.canToggle).toBe(true);
    expect(running.statusLabel).toBe("采集运行中");
    expect(running.floatingLabel).toBe("正在采集");
    expect(running.buttonLabel).toBe("暂停采集");
    expect(running.toggleSuccess).toBe("采集已暂停");
  });

  it("treats paused status from older builds as a manual pause", () => {
    const legacy = pauseSummary(status({ paused: true }));
    expect(legacy.kind).toBe("legacy");
    expect(legacy.manual).toBe(true);
    expect(legacy.canToggle).toBe(true);
    expect(legacy.statusLabel).toBe("采集已暂停");
    expect(legacy.buttonLabel).toBe("继续采集");
    expect(legacy.toggleSuccess).toBe("采集已继续");
  });

  it("explains lock auto-pause and disables the manual toggle", () => {
    const locked = pauseSummary(
      status({
        paused: true,
        manual_paused: false,
        session_paused: true,
        session_locked: true,
        session_disconnected: false,
        pause_reason: "session",
      }),
    );
    expect(locked.kind).toBe("session");
    expect(locked.locked).toBe(true);
    expect(locked.canToggle).toBe(false);
    expect(locked.statusLabel).toBe("锁屏自动暂停");
    expect(locked.floatingLabel).toBe("锁屏自动暂停");
    expect(locked.buttonLabel).toBe("自动暂停中");
    expect(locked.reasonText).toBe("锁屏自动暂停");
  });

  it("distinguishes disconnected sessions from lock screen", () => {
    const disconnected = pauseSummary(
      status({
        paused: true,
        manual_paused: false,
        session_paused: true,
        session_locked: false,
        session_disconnected: true,
        pause_reason: "session",
      }),
    );
    expect(disconnected.statusLabel).toBe("会话断开自动暂停");
    expect(disconnected.canToggle).toBe(false);
  });

  it("combines manual and session pause without hiding either source", () => {
    const both = pauseSummary(
      status({
        paused: true,
        manual_paused: true,
        session_paused: true,
        session_locked: true,
        pause_reason: "both",
      }),
    );
    expect(both.kind).toBe("manual");
    expect(both.manual).toBe(true);
    expect(both.session).toBe(true);
    expect(both.canToggle).toBe(true);
    expect(both.statusLabel).toBe("已手动暂停");
    expect(both.reasonText).toBe("手动暂停 · 锁屏自动暂停");
    expect(both.toggleSuccess).toBe("已取消手动暂停，锁屏自动暂停仍生效");
  });

  it("does not offer a manual toggle during an internal operation pause", () => {
    const operation = pauseSummary(
      status({
        paused: true,
        manual_paused: false,
        session_paused: false,
        pause_reason: null,
      }),
    );
    expect(operation.kind).toBe("operation");
    expect(operation.canToggle).toBe(false);
    expect(operation.statusLabel).toBe("自动暂停中");
    expect(operation.buttonLabel).toBe("自动暂停中");
  });

  it("handles an unconnected status without enabling pause", () => {
    const missing = pauseSummary(null);
    expect(missing.canToggle).toBe(false);
    expect(missing.statusLabel).toBe("未连接");
    expect(missing.floatingLabel).toBe("正在连接");
  });
});
