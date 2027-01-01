import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import BreakReminderSettings, {
  BREAK_REASON_LABELS,
  BREAK_REMINDER_PRESETS,
  BREAK_SNOOZE_MINUTES,
  formatBreakClock,
  validateBreakDraft,
} from "./BreakReminderSettings";
import * as service from "./service";

function enabledSettings(
  overrides: Partial<service.BreakReminderSettings> = {},
): service.BreakReminderSettings {
  return {
    enabled: true,
    workMinutes: 45,
    breakMinutes: 10,
    idleResetSeconds: 300,
    suppressDuringTaskSession: true,
    ...overrides,
  };
}

function statusFor(
  settings: service.BreakReminderSettings,
  overrides: Partial<service.BreakReminderStatus> = {},
): service.BreakReminderStatus {
  return {
    ...service.defaultBreakReminderStatus(settings),
    ...settings,
    ...overrides,
  };
}

function render(
  settings: service.BreakReminderSettings,
  status: service.BreakReminderStatus,
): string {
  return renderToStaticMarkup(
    <BreakReminderSettings
      settings={settings}
      status={status}
      ready
      onCommit={() => {}}
      onStartRest={() => {}}
      onEndRest={() => {}}
      onSnooze={() => {}}
      onSkip={() => {}}
    />,
  );
}

describe("BreakReminderSettings", () => {
  it("defaults to off and explains the local, optional reminder boundaries", () => {
    const html = render(
      service.DEFAULT_BREAK_REMINDER_SETTINGS,
      service.defaultBreakReminderStatus(),
    );
    expect(html).toContain("休息提醒");
    expect(html).toContain('role="switch"');
    expect(html).toContain('aria-label="启用休息提醒"');
    expect(html).toContain('aria-checked="false"');
    expect(html).toContain("默认关闭");
    expect(html).toContain("不锁键鼠、不强制全屏、不遮挡会议");
    expect(html).toContain("不使用麦克风或摄像头");
    expect(html).toContain("不统计连续天数、合规率或生产力评分");
    expect(html).toContain("今日休息 0 次");
    expect(html).toContain("连续暂缓最长");
    expect(html).toContain("不做后台轮询");
    expect(html).toContain("空闲重置阈值");
    expect(html).not.toContain("undefined");
    for (const preset of BREAK_REMINDER_PRESETS) {
      expect(html).toContain(preset.label);
    }
  });

  it("renders presets, custom duration inputs and the optional task session switch", () => {
    const settings = enabledSettings();
    const html = render(settings, statusFor(settings));
    expect(html).toContain("50 分钟工作 / 5 分钟微休息");
    expect(html).toContain("45 分钟工作 / 10 分钟休息");
    expect(html).toContain('aria-label="工作时长（分钟）"');
    expect(html).toContain('aria-label="休息时长（分钟）"');
    expect(html).toContain('aria-label="空闲重置阈值（分钟）"');
    expect(html).toContain("保存自定义时长");
    expect(html).toContain('aria-label="任务会话进行中时暂缓休息提醒"');
    expect(html).toContain('aria-checked="true"');
    expect(html).toContain("现在休息");
  });

  it("shows due actions, suppression labels and today's local count", () => {
    const settings = enabledSettings();
    const status = statusFor(settings, {
      workActiveSeconds: 2700,
      workTargetSeconds: 2700,
      workRemainingSeconds: 0,
      reminderShown: true,
      suppressedReasons: ["meeting", "fullscreen"],
      pendingSuppressionSince: 1_000,
      suppressionWarningAt: 4_300,
      suppressionCapAt: 4_600,
      todayBreaks: 2,
      todayDate: "2026-12-31",
      nextWakeAt: 4_600,
    });
    const html = render(settings, status);
    expect(html).toContain("已到休息时间");
    expect(html).toContain("当前暂缓原因：会议进行中、全屏 / 演示 / 屏保");
    expect(html).toContain("今日休息 2 次");
    expect(html).toContain("连续暂缓从");
    expect(html).toContain("现在休息");
    for (const minutes of BREAK_SNOOZE_MINUTES) {
      expect(html).toContain(`稍后 ${minutes} 分钟`);
    }
    expect(html).toContain("本次跳过");
    expect(BREAK_REASON_LABELS.task_session).toBe("任务会话进行中");
  });

  it("shows a rest countdown status and an end-rest action", () => {
    const settings = enabledSettings();
    const status = statusFor(settings, {
      resting: true,
      restStartedAt: 1_000,
      restEndsAt: 1_600,
      restRemainingSeconds: 600,
      todayBreaks: 3,
    });
    const html = render(settings, status);
    expect(html).toContain("正在休息，预计");
    expect(html).toContain("结束休息");
    expect(html).toContain("今日休息 3 次");
    expect(html).not.toContain("本次跳过");
  });

  it("validates custom durations with the same ranges as the backend", () => {
    expect(validateBreakDraft(50, 5, 5)).toBeNull();
    expect(validateBreakDraft(5, 30, 1)).toBeNull();
    expect(validateBreakDraft(4, 5, 5)).toBe("工作时长必须在 5–180 分钟之间");
    expect(validateBreakDraft(181, 5, 5)).toBe("工作时长必须在 5–180 分钟之间");
    expect(validateBreakDraft(50, 0, 5)).toBe("休息时长必须在 1–30 分钟之间");
    expect(validateBreakDraft(50, 31, 5)).toBe("休息时长必须在 1–30 分钟之间");
    expect(validateBreakDraft(50, 5, 0)).toBe(
      "空闲重置阈值必须在 1–30 分钟之间",
    );
    expect(validateBreakDraft(50, 5, 31)).toBe(
      "空闲重置阈值必须在 1–30 分钟之间",
    );
    expect(validateBreakDraft(50.5, 5, 5)).toBe(
      "工作时长必须在 5–180 分钟之间",
    );
    expect(formatBreakClock(null)).toBe("--:--");
    expect(formatBreakClock(0)).toMatch(/^\d{2}:\d{2}$/);
  });
});
