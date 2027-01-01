import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  ArrowLeft,
  ArrowRight,
  CalendarDays,
  EyeOff,
  LayoutDashboard,
  ListTodo,
  MousePointerClick,
  PauseCircle,
  Power,
  ShieldCheck,
} from "lucide-react";
import * as service from "./service";
import { useModalFocus } from "./modalFocus";
import type { Page } from "./types";

export const ONBOARDING_STEP_COUNT = 3;

export function clampOnboardingStep(value: number): number {
  if (!Number.isFinite(value)) return 0;
  return Math.min(Math.max(Math.trunc(value), 0), ONBOARDING_STEP_COUNT - 1);
}

export type OnboardingGuideProps = {
  initialStep?: number;
  autostart: boolean;
  autostartReady: boolean;
  setAutostart: (value: boolean) => void;
  traySettings: service.TraySettings;
  traySettingsReady: boolean;
  commitTraySettings: (next: service.TraySettings, success?: string) => void;
  act: (fn: () => Promise<unknown>, success?: string) => Promise<void>;
  onNavigate: (page: Page) => void;
  onClose: () => void;
};

const STEP_LABELS = ["隐私与统计口径", "托盘与开机自启", "常用入口"];

const DESTINATIONS: {
  page: Page;
  title: string;
  body: string;
  action: string;
  icon: typeof LayoutDashboard;
}[] = [
  {
    page: "overview",
    title: "总览（今天）",
    body: "今天的按键、点击、活跃时段和网络用量，以及各页面的快捷入口。",
    action: "打开总览",
    icon: LayoutDashboard,
  },
  {
    page: "todos",
    title: "待办清单",
    body: "在「我的今天」安排当天任务，用任务会话计时并完成周末回顾。",
    action: "打开待办清单",
    icon: ListTodo,
  },
  {
    page: "timeline",
    title: "一日时间线",
    body: "按小时回看某天的应用、输入强度、待办和会议标记。",
    action: "打开一日时间线",
    icon: CalendarDays,
  },
];

export default function OnboardingGuide({
  initialStep = 0,
  autostart,
  autostartReady,
  setAutostart,
  traySettings,
  traySettingsReady,
  commitTraySettings,
  act,
  onNavigate,
  onClose,
}: OnboardingGuideProps) {
  const [step, setStep] = useState(() => clampOnboardingStep(initialStep));
  const panelRef = useRef<HTMLDivElement>(null);
  const headingRef = useRef<HTMLHeadingElement>(null);
  const lastStepRef = useRef(step);
  useModalFocus(panelRef, headingRef);

  useEffect(() => {
    if (lastStepRef.current === step) return;
    lastStepRef.current = step;
    headingRef.current?.focus();
  }, [step]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      event.preventDefault();
      onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  const toggleAutostart = () =>
    void act(
      async () => {
        const enabled = await service.setAutostart(!autostart);
        setAutostart(enabled);
        return enabled === !autostart;
      },
      autostart ? "已关闭开机自启动" : "已开启开机自启动",
    );

  const goTo = (page: Page) => {
    onNavigate(page);
    onClose();
  };

  const dialog = (
    <div className="onboarding-backdrop" data-modal-layer="">
      <div
        ref={panelRef}
        className="onboarding-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="onboarding-title"
        tabIndex={-1}
      >
        <div className="onboarding-progress">
          <div className="onboarding-progress-dots" aria-hidden="true">
            {STEP_LABELS.map((label, index) => (
              <span
                key={label}
                className={
                  index === step ? "active" : index < step ? "done" : ""
                }
              />
            ))}
          </div>
          <span className="onboarding-step-count" aria-live="polite">
            第 {step + 1} / {ONBOARDING_STEP_COUNT} 步 · {STEP_LABELS[step]}
          </span>
        </div>

        {step === 0 && (
          <section className="onboarding-step">
            <span className="eyebrow">LOCAL FIRST</span>
            <h2 id="onboarding-title" ref={headingRef} tabIndex={-1}>
              你的输入，只留在本机
            </h2>
            <p className="onboarding-lead">
              花一分钟了解 FlowDesk
              的隐私边界、暂停入口和统计口径，之后可以在设置里随时重看。
            </p>
            <ul className="onboarding-points">
              <li>
                <ShieldCheck size={18} />
                <div>
                  <b>本地隐私边界</b>
                  <p>
                    只记录键鼠计数、前台时长与网络总量，保存在本机数据目录；
                    不保存按键文本、窗口标题、剪贴板或鼠标轨迹，也不会上传或内置云
                    AI。
                  </p>
                </div>
              </li>
              <li>
                <PauseCircle size={18} />
                <div>
                  <b>随时暂停或忽略</b>
                  <p>
                    点主界面右上角的暂停按钮可停止采集；要排除某个应用，打开
                    「偏好设置 → 隐私 → 采集排除」。忽略浏览器按整个进程生效，
                    不读取窗口标题。
                  </p>
                </div>
              </li>
              <li>
                <EyeOff size={18} />
                <div>
                  <b>统计口径</b>
                  <p>
                    键盘按
                    release（松开）计数，按下只用于可选视觉反馈；前台、输入活跃与任务会话是三种独立口径，不合成生产力评分。
                  </p>
                </div>
              </li>
            </ul>
          </section>
        )}

        {step === 1 && (
          <section className="onboarding-step">
            <span className="eyebrow">TRAY &amp; STARTUP</span>
            <h2 id="onboarding-title" ref={headingRef} tabIndex={-1}>
              选择托盘与开机自启方式
            </h2>
            <p className="onboarding-lead">
              这些选项随时可以在「偏好设置 → 启动 →
              启动与系统」修改；开机自启只在登录后静默进入托盘，不会弹出窗口或引导。
            </p>
            <div className="onboarding-options">
              <div className="onboarding-option">
                <div>
                  <b>开机自动启动</b>
                  <p>
                    登录 Windows
                    后自动在系统托盘开始采集，不弹出窗口；写入当前用户注册表，不需要管理员权限。
                  </p>
                </div>
                <button
                  type="button"
                  className={"switch " + (autostart ? "on" : "")}
                  role="switch"
                  aria-label="开机自动启动"
                  aria-checked={autostart}
                  disabled={!service.desktop || !autostartReady}
                  onClick={toggleAutostart}
                >
                  <i />
                </button>
              </div>
              <div className="onboarding-option">
                <div>
                  <b>托盘左键单击打开悬浮总览</b>
                  <p>
                    左键单击托盘图标打开小型悬浮总览；关闭后左键单击不再触发操作，仍可使用右键菜单。
                  </p>
                </div>
                <button
                  type="button"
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
                        single_click_overview:
                          !traySettings.single_click_overview,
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
              <div className="onboarding-option">
                <div>
                  <b>托盘左键双击打开主界面</b>
                  <p>
                    在系统双击间隔内连续左键单击两次打开主界面；开启后单击悬浮总览会等待双击间隔再触发。
                  </p>
                </div>
                <button
                  type="button"
                  className={
                    "switch " + (traySettings.double_click_main ? "on" : "")
                  }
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
            </div>
            {!service.desktop && (
              <p className="onboarding-note">
                桌面端可用；浏览器预览不会写入系统启动项或修改托盘点击行为。
              </p>
            )}
          </section>
        )}

        {step === 2 && (
          <section className="onboarding-step">
            <span className="eyebrow">START HERE</span>
            <h2 id="onboarding-title" ref={headingRef} tabIndex={-1}>
              从这三个入口开始
            </h2>
            <p className="onboarding-lead">
              先看今天发生了什么，再把今天要做的事排进待办，需要回顾时打开时间线。
            </p>
            <div className="onboarding-destinations">
              {DESTINATIONS.map((entry) => (
                <div className="onboarding-destination" key={entry.page}>
                  <entry.icon size={18} />
                  <div>
                    <b>{entry.title}</b>
                    <p>{entry.body}</p>
                  </div>
                  <button
                    type="button"
                    className="secondary-button"
                    onClick={() => goTo(entry.page)}
                  >
                    {entry.action}
                  </button>
                </div>
              ))}
            </div>
            <p className="onboarding-note">
              之后可以在「偏好设置 → 启动 → 新手引导」重新查看本引导。
            </p>
          </section>
        )}

        <footer className="onboarding-footer">
          <button
            type="button"
            className="secondary-button onboarding-skip"
            onClick={onClose}
          >
            跳过引导
          </button>
          <div className="onboarding-nav">
            {step > 0 && (
              <button
                type="button"
                className="secondary-button"
                onClick={() => setStep(step - 1)}
              >
                <ArrowLeft size={14} />
                上一步
              </button>
            )}
            {step < ONBOARDING_STEP_COUNT - 1 ? (
              <button
                type="button"
                className="primary-button"
                onClick={() => setStep(step + 1)}
              >
                下一步
                <ArrowRight size={14} />
              </button>
            ) : (
              <button
                type="button"
                className="primary-button"
                onClick={onClose}
              >
                完成
              </button>
            )}
          </div>
        </footer>
      </div>
    </div>
  );

  if (typeof document === "undefined") return dialog;
  return createPortal(dialog, document.body);
}
