import { useEffect, useState } from "react";
import * as service from "./service";
import { Note, Panel } from "./components";
import BreakReminderSettings from "./BreakReminderSettings";
import UpdateSettings from "./UpdateSettings";
import type { UpdateBusy } from "./useUpdateSettings";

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
  quickCapture: service.QuickCaptureStatus;
  quickCaptureReady: boolean;
  commitQuickCapture: (
    next: { enabled: boolean; shortcut: string },
    success?: string,
  ) => void;
  breakReminder: service.BreakReminderSettings;
  breakReminderStatus: service.BreakReminderStatus;
  breakReminderReady: boolean;
  commitBreakReminder: (
    next: service.BreakReminderSettings,
    success?: string,
  ) => void;
  startBreakRest: () => void;
  endBreakRest: () => void;
  snoozeBreakReminder: (minutes: number) => void;
  skipBreakReminder: () => void;
  updateStatus: service.UpdateStatus;
  updateReady: boolean;
  updateBusy: UpdateBusy;
  updateError: string;
  checkUpdates: () => void;
  downloadUpdate: () => void;
  installUpdate: () => void;
  setUpdateAutoCheck: (enabled: boolean) => void;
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
  quickCapture,
  quickCaptureReady,
  commitQuickCapture,
  breakReminder,
  breakReminderStatus,
  breakReminderReady,
  commitBreakReminder,
  startBreakRest,
  endBreakRest,
  snoozeBreakReminder,
  skipBreakReminder,
  updateStatus,
  updateReady,
  updateBusy,
  updateError,
  checkUpdates,
  downloadUpdate,
  installUpdate,
  setUpdateAutoCheck,
  onReplayOnboarding,
  act,
}: StartupSettingsProps & { onReplayOnboarding: () => void }) {
  const [shortcutDraft, setShortcutDraft] = useState(quickCapture.shortcut);
  useEffect(() => {
    setShortcutDraft(quickCapture.shortcut);
  }, [quickCapture.shortcut]);
  const shortcutTrimmed = shortcutDraft.trim();
  const shortcutUnchanged = shortcutTrimmed === quickCapture.shortcut;
  const saveShortcut = () =>
    commitQuickCapture(
      { enabled: quickCapture.enabled, shortcut: shortcutDraft },
      "已保存全局快速捕获快捷键",
    );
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
        <div className="setting-row">
          <div>
            <b>新手引导</b>
            <p>
              重新查看隐私边界、暂停/忽略入口、统计口径、托盘与开机自启选择，以及常用入口说明。引导只在手动首次启动或主动重放时出现，自启动不会弹出。
            </p>
          </div>
          <div className="setting-row-side">
            <button
              type="button"
              className="secondary-button"
              onClick={onReplayOnboarding}
            >
              重新查看引导
            </button>
          </div>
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
      <BreakReminderSettings
        settings={breakReminder}
        status={breakReminderStatus}
        ready={breakReminderReady}
        onCommit={commitBreakReminder}
        onStartRest={startBreakRest}
        onEndRest={endBreakRest}
        onSnooze={snoozeBreakReminder}
        onSkip={skipBreakReminder}
      />
      <UpdateSettings
        status={updateStatus}
        ready={updateReady}
        busy={updateBusy}
        error={updateError}
        onCheck={checkUpdates}
        onDownload={downloadUpdate}
        onInstall={installUpdate}
        onAutoCheckChange={setUpdateAutoCheck}
      />
      <Panel title="全局快速捕获" eyebrow="QUICK CAPTURE">
        <div className="setting-row">
          <div>
            <b>全局快捷键</b>
            <p>
              按下可配置的全局热键时，在光标附近呼出一个小型捕获窗；关闭后立即销毁窗口，托盘模式继续保持零
              WebView。默认快捷键为
              Ctrl+Shift+A，必须包含至少一个修饰键（Ctrl、Alt、Shift 或
              Win）；若被其他程序占用，会在下方显示注册失败原因。
            </p>
          </div>
          <button
            className={"switch " + (quickCapture.enabled ? "on" : "")}
            role="switch"
            aria-label="全局快速捕获"
            aria-checked={quickCapture.enabled}
            disabled={!service.desktop || !quickCaptureReady}
            onClick={() =>
              commitQuickCapture(
                {
                  enabled: !quickCapture.enabled,
                  shortcut: quickCapture.shortcut,
                },
                quickCapture.enabled
                  ? "已关闭全局快速捕获快捷键"
                  : "已开启全局快速捕获快捷键",
              )
            }
          >
            <i />
          </button>
        </div>
        <div className="setting-row">
          <div>
            <b>呼出快捷键</b>
            <p>
              标题默认按字面量保存为无日期的顶层待办，不解析自然语言；展开捕获窗后可填写计划日期、截止时间、优先级和备注，校验沿用现有字符上限与计数。按
              Esc 或窗口失焦也会关闭。也可从托盘菜单选择“快速添加待办”。
            </p>
          </div>
          <div className="quick-capture-shortcut-control">
            <input
              aria-label="快速捕获快捷键"
              placeholder="Ctrl+Shift+A"
              value={shortcutDraft}
              disabled={!service.desktop || !quickCaptureReady}
              onChange={(event) => setShortcutDraft(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Enter") {
                  event.preventDefault();
                  if (shortcutDraft.trim() && !shortcutUnchanged)
                    saveShortcut();
                }
              }}
            />
            <button
              type="button"
              className="secondary-button"
              disabled={
                !service.desktop ||
                !quickCaptureReady ||
                !shortcutDraft.trim() ||
                (shortcutUnchanged && !quickCapture.error)
              }
              onClick={saveShortcut}
            >
              保存快捷键
            </button>
          </div>
        </div>
        <div className="quick-capture-status">
          {!service.desktop ? (
            <p>
              桌面端可用；浏览器预览不会注册全局快捷键，也不会打开捕获窗口。
            </p>
          ) : !quickCapture.enabled ? (
            <p>快捷键已关闭；仍可从托盘菜单选择“快速添加待办”。</p>
          ) : quickCapture.error ? (
            <p className="error-text" role="alert">
              {quickCapture.error}
            </p>
          ) : quickCapture.registered ? (
            <p>已注册全局快捷键：{quickCapture.shortcut}</p>
          ) : (
            <p>正在注册全局快捷键…</p>
          )}
        </div>
      </Panel>
    </>
  );
}
