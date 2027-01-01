import { useEffect, useState } from "react";
import * as service from "./service";
import { Note, Panel } from "./components";

export type BreakReminderSettingsProps = {
  settings: service.BreakReminderSettings;
  status: service.BreakReminderStatus;
  ready: boolean;
  onCommit: (next: service.BreakReminderSettings, success?: string) => void;
  onStartRest: () => void;
  onEndRest: () => void;
  onSnooze: (minutes: number) => void;
  onSkip: () => void;
};

export const BREAK_REMINDER_PRESETS = [
  {
    id: "50-5",
    label: "50 分钟工作 / 5 分钟微休息",
    workMinutes: 50,
    breakMinutes: 5,
    idleMinutes: 5,
  },
  {
    id: "45-10",
    label: "45 分钟工作 / 10 分钟休息",
    workMinutes: 45,
    breakMinutes: 10,
    idleMinutes: 5,
  },
] as const;

export const BREAK_REASON_LABELS: Record<string, string> = {
  meeting: "会议进行中",
  task_session: "任务会话进行中",
  fullscreen: "全屏 / 演示 / 屏保",
  do_not_disturb: "勿扰模式",
  locked: "锁屏 / 休眠 / 会话断开",
  manual_pause: "手动暂停采集",
};

export const BREAK_SNOOZE_MINUTES = [5, 10, 15] as const;

export function validateBreakDraft(
  workMinutes: number,
  breakMinutes: number,
  idleMinutes: number,
): string | null {
  if (!Number.isInteger(workMinutes) || workMinutes < 5 || workMinutes > 180) {
    return "工作时长必须在 5–180 分钟之间";
  }
  if (
    !Number.isInteger(breakMinutes) ||
    breakMinutes < 1 ||
    breakMinutes > 30
  ) {
    return "休息时长必须在 1–30 分钟之间";
  }
  if (!Number.isInteger(idleMinutes) || idleMinutes < 1 || idleMinutes > 30) {
    return "空闲重置阈值必须在 1–30 分钟之间";
  }
  return null;
}

export function formatBreakClock(epochSeconds: number | null): string {
  if (epochSeconds === null) return "--:--";
  const date = new Date(epochSeconds * 1000);
  const hours = String(date.getHours()).padStart(2, "0");
  const minutes = String(date.getMinutes()).padStart(2, "0");
  return `${hours}:${minutes}`;
}

export default function BreakReminderSettings({
  settings,
  status,
  ready,
  onCommit,
  onStartRest,
  onEndRest,
  onSnooze,
  onSkip,
}: BreakReminderSettingsProps) {
  const [workDraft, setWorkDraft] = useState(String(settings.workMinutes));
  const [breakDraft, setBreakDraft] = useState(String(settings.breakMinutes));
  const [idleDraft, setIdleDraft] = useState(
    String(Math.max(1, Math.round(settings.idleResetSeconds / 60))),
  );
  const [draftError, setDraftError] = useState<string | null>(null);
  useEffect(() => {
    setWorkDraft(String(settings.workMinutes));
    setBreakDraft(String(settings.breakMinutes));
    setIdleDraft(
      String(Math.max(1, Math.round(settings.idleResetSeconds / 60))),
    );
    setDraftError(null);
  }, [settings.workMinutes, settings.breakMinutes, settings.idleResetSeconds]);

  const disabled = !service.desktop || !ready;
  const presetActive = (preset: (typeof BREAK_REMINDER_PRESETS)[number]) =>
    settings.workMinutes === preset.workMinutes &&
    settings.breakMinutes === preset.breakMinutes &&
    settings.idleResetSeconds === preset.idleMinutes * 60;

  const choosePreset = (preset: (typeof BREAK_REMINDER_PRESETS)[number]) => {
    setDraftError(null);
    onCommit(
      {
        ...settings,
        workMinutes: preset.workMinutes,
        breakMinutes: preset.breakMinutes,
        idleResetSeconds: preset.idleMinutes * 60,
      },
      `已切换为 ${preset.workMinutes} 分钟工作 / ${preset.breakMinutes} 分钟休息`,
    );
  };

  const saveCustom = () => {
    const workMinutes = Number(workDraft);
    const breakMinutes = Number(breakDraft);
    const idleMinutes = Number(idleDraft);
    const error = validateBreakDraft(workMinutes, breakMinutes, idleMinutes);
    if (error) {
      setDraftError(error);
      return;
    }
    setDraftError(null);
    onCommit(
      {
        ...settings,
        workMinutes,
        breakMinutes,
        idleResetSeconds: idleMinutes * 60,
      },
      "已保存自定义休息提醒时长",
    );
  };

  const suppressedLabels = status.suppressedReasons.map(
    (reason) => BREAK_REASON_LABELS[reason] ?? reason,
  );
  const statusText = !settings.enabled
    ? "休息提醒未开启；开启后才会开始事件驱动的活跃计时，关闭时不安排定时唤醒。"
    : status.resting
      ? `正在休息，预计 ${formatBreakClock(status.restEndsAt)} 结束；到点会自动结束并重置工作计时。`
      : status.reminderShown
        ? "已到休息时间，等待你选择：现在休息、稍后 5 / 10 / 15 分钟或本次跳过。"
        : status.pendingSuppressionSince !== null
          ? "提醒已到点，但当前处于暂缓状态；原因解除后会恢复提醒。"
          : status.snoozeUntil !== null
            ? `已稍后提醒，将在 ${formatBreakClock(status.snoozeUntil)} 再次提醒。`
            : `已活跃约 ${Math.floor(status.workActiveSeconds / 60)} / ${settings.workMinutes} 分钟；空闲达到 ${Math.round(settings.idleResetSeconds / 60)} 分钟会视为自然休息并重置。`;

  return (
    <Panel
      title="休息提醒"
      eyebrow="BREAK REMINDER"
      hint="可选的本地健康提醒：按真实键鼠活跃时间累计，默认关闭。不锁键鼠、不强制全屏、不遮挡会议，不使用麦克风或摄像头；只保留本机今日休息次数，不统计连续天数、合规率或生产力评分。"
    >
      <div className="setting-row">
        <div>
          <b>启用休息提醒</b>
          <p>
            显式开启后，连续活跃达到目标时长会弹出不抢焦点的 Windows
            通知；只有你选择“现在休息”才会开始本地倒计时。空闲达到阈值会被视为自然休息并重置本轮计时。
          </p>
        </div>
        <button
          className={"switch " + (settings.enabled ? "on" : "")}
          role="switch"
          aria-label="启用休息提醒"
          aria-checked={settings.enabled}
          disabled={disabled}
          onClick={() =>
            onCommit(
              { ...settings, enabled: !settings.enabled },
              settings.enabled ? "已关闭休息提醒" : "已开启休息提醒",
            )
          }
        >
          <i />
        </button>
      </div>
      <div className="setting-row">
        <div>
          <b>时长预设</b>
          <p>
            选择常用节奏，或用下方自定义时长。修改工作时长或空闲重置阈值会重新开始本轮计时。
          </p>
        </div>
        <div className="setting-row-side break-reminder-presets">
          {BREAK_REMINDER_PRESETS.map((preset) => (
            <button
              key={preset.id}
              type="button"
              className={
                "secondary-button" + (presetActive(preset) ? " active" : "")
              }
              aria-pressed={presetActive(preset)}
              disabled={disabled}
              onClick={() => choosePreset(preset)}
            >
              {preset.label}
            </button>
          ))}
        </div>
      </div>
      <div className="setting-row">
        <div>
          <b>自定义时长</b>
          <p>
            工作时长 5–180 分钟，休息时长 1–30 分钟，空闲重置阈值 1–30
            分钟；默认 50 / 5 分钟，空闲 5 分钟重置。
          </p>
        </div>
        <div className="break-reminder-custom">
          <label>
            <span>工作（分钟）</span>
            <input
              type="number"
              min="5"
              max="180"
              step="1"
              aria-label="工作时长（分钟）"
              value={workDraft}
              disabled={disabled}
              onChange={(event) => setWorkDraft(event.target.value)}
            />
          </label>
          <label>
            <span>休息（分钟）</span>
            <input
              type="number"
              min="1"
              max="30"
              step="1"
              aria-label="休息时长（分钟）"
              value={breakDraft}
              disabled={disabled}
              onChange={(event) => setBreakDraft(event.target.value)}
            />
          </label>
          <label>
            <span>空闲重置（分钟）</span>
            <input
              type="number"
              min="1"
              max="30"
              step="1"
              aria-label="空闲重置阈值（分钟）"
              value={idleDraft}
              disabled={disabled}
              onChange={(event) => setIdleDraft(event.target.value)}
            />
          </label>
          <button
            type="button"
            className="secondary-button"
            disabled={disabled}
            onClick={saveCustom}
          >
            保存自定义时长
          </button>
        </div>
      </div>
      {draftError && (
        <p className="error-text break-reminder-error" role="alert">
          {draftError}
        </p>
      )}
      <div className="setting-row">
        <div>
          <b>任务会话进行中时暂缓</b>
          <p>
            开启后，FlowDesk
            任务会话正在计时也会暂缓提醒；默认关闭。会议、全屏/勿扰、锁屏/休眠和手动暂停采集始终会被尊重。
          </p>
        </div>
        <button
          className={
            "switch " + (settings.suppressDuringTaskSession ? "on" : "")
          }
          role="switch"
          aria-label="任务会话进行中时暂缓休息提醒"
          aria-checked={settings.suppressDuringTaskSession}
          disabled={disabled}
          onClick={() =>
            onCommit(
              {
                ...settings,
                suppressDuringTaskSession: !settings.suppressDuringTaskSession,
              },
              settings.suppressDuringTaskSession
                ? "已关闭任务会话期间暂缓休息提醒"
                : "已开启任务会话期间暂缓休息提醒",
            )
          }
        >
          <i />
        </button>
      </div>
      <p className="todo-field-hint break-reminder-suppression-note">
        到点时会暂缓提醒的原因：会议进行中（直接读取 FlowDesk 会议安排）、全屏 /
        演示 / 屏保、勿扰模式、锁屏 / 休眠 /
        会话断开、手动暂停采集，以及上面可选的任务会话进行中。任一原因解除后会恢复提醒；连续暂缓最长
        60 分钟，结束前 5
        分钟会提前提示，到期自动结束本轮提醒，不会静默冻结。全屏与勿扰只在到点时懒检查，不做后台轮询。
      </p>
      <div className="break-reminder-status" aria-live="polite">
        <div className="setting-row">
          <div>
            <b>当前状态</b>
            <p>{statusText}</p>
            <p className="todo-field-hint">
              今日休息 {status.todayBreaks}{" "}
              次（仅保存在本机，不统计连续天数或评分）。
            </p>
            {suppressedLabels.length > 0 && (
              <p className="todo-field-hint">
                当前暂缓原因：{suppressedLabels.join("、")}
              </p>
            )}
            {status.pendingSuppressionSince !== null && (
              <p className="todo-field-hint">
                连续暂缓从 {formatBreakClock(status.pendingSuppressionSince)}{" "}
                开始，最长 60 分钟；结束前 5
                分钟会提前提示，到期自动结束本轮提醒。
              </p>
            )}
          </div>
        </div>
        {settings.enabled && (
          <div className="break-reminder-actions">
            {status.resting ? (
              <button
                type="button"
                className="primary-button"
                disabled={disabled}
                onClick={onEndRest}
              >
                结束休息
              </button>
            ) : (
              <button
                type="button"
                className="secondary-button"
                disabled={disabled}
                onClick={onStartRest}
              >
                现在休息
              </button>
            )}
            {status.reminderShown &&
              !status.resting &&
              BREAK_SNOOZE_MINUTES.map((minutes) => (
                <button
                  key={minutes}
                  type="button"
                  className="secondary-button"
                  disabled={disabled}
                  onClick={() => onSnooze(minutes)}
                >
                  稍后 {minutes} 分钟
                </button>
              ))}
            {status.reminderShown && !status.resting && (
              <button
                type="button"
                className="secondary-button"
                disabled={disabled}
                onClick={onSkip}
              >
                本次跳过
              </button>
            )}
          </div>
        )}
      </div>
      {!service.desktop && (
        <Note>
          桌面端可用；浏览器预览不会计时、发送通知或修改休息提醒设置。
        </Note>
      )}
    </Panel>
  );
}
