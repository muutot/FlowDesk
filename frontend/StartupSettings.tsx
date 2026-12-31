import * as service from "./service";
import { Note, Panel } from "./components";

export type StartupSettingsProps = {
  autostart: boolean;
  setAutostart: (v: boolean) => void;
  autostartReady: boolean;
  traySettings: service.TraySettings;
  traySettingsReady: boolean;
  commitTraySettings: (next: service.TraySettings, success?: string) => void;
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
  traySettings,
  traySettingsReady,
  commitTraySettings,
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
              后自动在系统托盘开始采集，不弹出窗口。写入当前用户注册表的 Run
              项，不需要管理员权限。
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
                  const enabled = await service.setAutostart(!autostart);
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
        <div className="setting-row">
          <div>
            <b>托盘左键单击打开悬浮总览</b>
            <p>
              左键单击托盘图标时打开悬浮总览窗口；关闭后左键单击不再触发操作，
              仍可使用右键菜单。
            </p>
          </div>
          <button
            className={
              "switch " + (traySettings.single_click_overview ? "on" : "")
            }
            role="switch"
            aria-label="托盘左键单击打开悬浮总览"
            aria-checked={traySettings.single_click_overview}
            disabled={!service.desktop || !traySettingsReady}
            onClick={() =>
              commitTraySettings(
                {
                  ...traySettings,
                  single_click_overview: !traySettings.single_click_overview,
                },
                traySettings.single_click_overview
                  ? "已关闭托盘左键单击打开悬浮总览"
                  : "已开启托盘左键单击打开悬浮总览",
              )
            }
          >
            <i />
          </button>
        </div>
        <div className="setting-row">
          <div>
            <b>托盘左键双击打开主界面</b>
            <p>
              开启后，在系统双击间隔内连续左键单击两次会打开主界面。
              由于需要区分单击与双击，开启此项时左键单击打开悬浮总览会等待系统双击间隔后再触发。
            </p>
          </div>
          <button
            className={"switch " + (traySettings.double_click_main ? "on" : "")}
            role="switch"
            aria-label="托盘左键双击打开主界面"
            aria-checked={traySettings.double_click_main}
            disabled={!service.desktop || !traySettingsReady}
            onClick={() =>
              commitTraySettings(
                {
                  ...traySettings,
                  double_click_main: !traySettings.double_click_main,
                },
                traySettings.double_click_main
                  ? "已关闭托盘左键双击打开主界面"
                  : "已开启托盘左键双击打开主界面",
              )
            }
          >
            <i />
          </button>
        </div>
        {!service.desktop && (
          <Note>桌面端可用；浏览器预览无法修改系统启动项与托盘点击行为。</Note>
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
                reminders.enabled ? "已关闭桌面提醒" : "已开启桌面提醒",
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
