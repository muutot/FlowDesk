import * as service from "./service";
import { Note, Panel } from "./components";

export type StartupSettingsProps = {
  autostart: boolean;
  setAutostart: (v: boolean) => void;
  autostartReady: boolean;
  reminders: service.ReminderSettings;
  setReminders: (v: service.ReminderSettings) => void;
  remindersReady: boolean;
  commitReminders: (next: service.ReminderSettings, success?: string) => void;
  act: (fn: () => Promise<unknown>, success?: string) => Promise<void>;
};

export default function StartupSettings({
  autostart,
  setAutostart,
  autostartReady,
  reminders,
  setReminders,
  remindersReady,
  commitReminders,
  act,
}: StartupSettingsProps) {
  return (
    <>
      <Panel title="启动与系统" eyebrow="AT LOGIN">
        <div className="setting-row">
          <div>
            <b>开机自动启动</b>
            <p>
              登录 Windows
              后自动在系统托盘开始采集，不弹出窗口。写入当前用户注册表的
              Run 项，不需要管理员权限。
            </p>
          </div>
          <button
            className={"switch " + (autostart ? "on" : "")}
            role="switch"
            aria-label="开机自动启动"
            aria-checked={autostart}
            disabled={!service.desktop || !autostartReady}
            onClick={() =>
              void act(
                async () => {
                  const enabled =
                    await service.setAutostart(!autostart);
                  setAutostart(enabled);
                  return enabled === !autostart;
                },
                autostart ? "已关闭开机自启动" : "已开启开机自启动",
              )
            }
          >
            <i />
          </button>
        </div>
        {!service.desktop && (
          <Note>桌面端可用；浏览器预览无法修改系统启动项。</Note>
        )}
      </Panel>
      <Panel
        title="待办与会议提醒"
        eyebrow="REMINDERS"
        hint="提醒按待办截止时间与会议开始时间计算；待办只填日期时算到当天 23:59，周期会议按每次发生时间提醒。已完成的待办与已结束的会议不提醒，重启后不再补发已错过的提醒。"
      >
        <div className="setting-row">
          <div>
            <b>桌面提醒</b>
            <p>
              待办截止或会议开始时弹出 Windows
              通知，周期会议会在每次开始时提醒。窗口收进托盘时同样会提醒；
              没有窗口可见也不会有任何界面轮询，只在到点的那一刻被唤醒。
            </p>
          </div>
          <button
            className={"switch " + (reminders.enabled ? "on" : "")}
            role="switch"
            aria-label="桌面提醒"
            aria-checked={reminders.enabled}
            disabled={!service.desktop || !remindersReady}
            onClick={() =>
              commitReminders(
                {
                  ...reminders,
                  enabled: !reminders.enabled,
                },
                reminders.enabled
                  ? "已关闭桌面提醒"
                  : "已开启桌面提醒",
              )
            }
          >
            <i />
          </button>
        </div>
        <div className="setting-row glass-setting">
          <div>
            <b>提前提醒</b>
            <p>
              在待办截止或会议开始前多少分钟先提醒一次；到点本身还会再提醒一次。
              5–120 分钟。
            </p>
          </div>
          <div className="glass-control">
            <output>{reminders.lead_minutes} 分钟</output>
            <input
              className="glass-range"
              aria-label="提前提醒分钟数"
              type="range"
              min="5"
              max="120"
              step="5"
              value={reminders.lead_minutes}
              disabled={!service.desktop || !remindersReady}
              onChange={(e) => {
                const lead = Number(e.target.value);
                setReminders({ ...reminders, lead_minutes: lead });
              }}
              onPointerUp={() => commitReminders(reminders)}
              onKeyUp={() => commitReminders(reminders)}
              onBlur={() => commitReminders(reminders)}
            />
          </div>
        </div>
      </Panel>
    </>
  );
}
