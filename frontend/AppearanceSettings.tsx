import type { CSSProperties } from "react";
import { Moon, Sun } from "lucide-react";
import * as service from "./service";
import { RANGE_PRESETS, presetLabel, type RangePreset } from "./lib";
import { Panel } from "./components";

export type AppearanceSettingsProps = {
  theme: string;
  setTheme: (v: string) => void;
  defaultRange: RangePreset;
  applyDefaultRange: (preset: RangePreset) => void;
  glass: number;
  setGlass: (v: number) => void;
  blur: number;
  setBlur: (v: number) => void;
  frosted: number;
  setFrosted: (v: number) => void;
  keyAnimation: boolean;
  setKeyAnimation: (v: boolean) => void;
  still: boolean;
  setStill: (v: boolean) => void;
  panelRemember: boolean;
  panelHasSaved: boolean;
  panelReady: boolean;
  act: (fn: () => Promise<unknown>, success?: string) => Promise<void>;
  setPanelHasSaved: (v: boolean) => void;
  setPanelRemember: (v: boolean) => void;
};

export default function AppearanceSettings({
  theme,
  setTheme,
  defaultRange,
  applyDefaultRange,
  glass,
  setGlass,
  blur,
  setBlur,
  frosted,
  setFrosted,
  keyAnimation,
  setKeyAnimation,
  still,
  setStill,
  panelRemember,
  panelHasSaved,
  panelReady,
  act,
  setPanelHasSaved,
  setPanelRemember,
}: AppearanceSettingsProps) {
  return (
    <Panel title="外观与体验" eyebrow="MAKE IT YOURS">
      <div className="setting-row">
        <div>
          <b>界面主题</b>
          <p>黑灰或白灰浅色玻璃，保持一致的信息层级。</p>
        </div>
        <div className="theme-toggle">
          <button
            className={theme === "dark" ? "selected" : ""}
            onClick={() => setTheme("dark")}
          >
            <Moon size={14} />
            黑灰
          </button>
          <button
            className={theme === "light" ? "selected" : ""}
            onClick={() => setTheme("light")}
          >
            <Sun size={14} />
            白灰
          </button>
        </div>
      </div>
      <div className="setting-row">
        <div>
          <b>默认统计时段</b>
          <p id="default-range-hint">
            打开工作台时默认选中的统计时段，切换后立即生效并记住选择；悬浮总览仍默认显示今天，自定义区间不会保存为默认。
          </p>
        </div>
        <div
          className="theme-toggle"
          role="group"
          aria-label="默认统计时段"
          aria-describedby="default-range-hint"
        >
          {RANGE_PRESETS.map((preset) => (
            <button
              key={preset}
              type="button"
              className={
                defaultRange === preset ? "selected" : ""
              }
              aria-pressed={defaultRange === preset}
              onClick={() => applyDefaultRange(preset)}
            >
              {presetLabel(preset)}
            </button>
          ))}
        </div>
      </div>
      <div className="setting-row glass-setting">
        <div>
          <b>玻璃透明度</b>
          <p>
            只调节玻璃表面的通透程度，不影响背景模糊与磨砂颗粒。
          </p>
        </div>
        <div className="glass-control">
          <output>{glass}%</output>
          <input
            className="glass-range"
            aria-label="玻璃透明度"
            type="range"
            min="0"
            max="90"
            step="5"
            value={glass}
            onChange={(e) => setGlass(Number(e.target.value))}
          />
        </div>
      </div>
      <div className="setting-row glass-setting">
        <div>
          <b>背景模糊</b>
          <p id="blur-hint">
            只调节玻璃背后内容的模糊程度；0%
            完全关闭，不影响颗粒。
          </p>
        </div>
        <div className="glass-control">
          <output htmlFor="blur-strength">{blur}%</output>
          <input
            id="blur-strength"
            className="glass-range effect-range"
            aria-label="背景模糊"
            aria-describedby="blur-hint"
            aria-valuetext={
              blur === 0 ? "已关闭（0%）" : `${blur}%`
            }
            type="range"
            min="0"
            max="100"
            step="1"
            value={blur}
            style={
              { "--range-progress": `${blur}%` } as CSSProperties
            }
            onChange={(e) => setBlur(Number(e.target.value))}
          />
        </div>
      </div>
      <div className="setting-row glass-setting">
        <div>
          <b>磨砂颗粒</b>
          <p id="frosted-hint">
            只调节表面颗粒纹理；0% 完全移除颗粒，不影响背景模糊。
          </p>
        </div>
        <div className="glass-control">
          <output htmlFor="frosted-strength">{frosted}%</output>
          <input
            id="frosted-strength"
            className="glass-range effect-range"
            aria-label="磨砂颗粒"
            aria-describedby="frosted-hint"
            aria-valuetext={
              frosted === 0 ? "已关闭（0%）" : `${frosted}%`
            }
            type="range"
            min="0"
            max="100"
            step="1"
            value={frosted}
            style={
              {
                "--range-progress": `${frosted}%`,
              } as CSSProperties
            }
            onChange={(e) => setFrosted(Number(e.target.value))}
          />
        </div>
      </div>
      <div className="setting-row">
        <div>
          <b>按键反馈动画</b>
          <p>
            按下键盘或鼠标时点亮对应键位；仅热力图可见时启用，托盘模式零动画开销。
          </p>
        </div>
        <button
          className={"switch " + (keyAnimation ? "on" : "")}
          role="switch"
          aria-label="按键反馈动画"
          aria-checked={keyAnimation}
          onClick={() => setKeyAnimation(!keyAnimation)}
        >
          <i />
        </button>
      </div>
      <div className="setting-row">
        <div>
          <b>减少动态效果</b>
          <p>关闭过渡动效，同时尊重系统辅助偏好。</p>
        </div>
        <button
          className={"switch " + (still ? "on" : "")}
          role="switch"
          aria-label="减少动态效果"
          aria-checked={still}
          onClick={() => setStill(!still)}
        >
          <i />
        </button>
      </div>
      <div className="setting-row">
        <div>
          <b>悬浮面板记住位置与大小</b>
          <p>
            开启后保留上次拖动的位置和窗口尺寸；关闭则每次打开都固定在主窗口右侧。
          </p>
        </div>
        <div className="setting-row-side">
          {panelRemember && panelHasSaved && (
            <button
              className="secondary-button"
              disabled={!panelReady}
              onClick={() =>
                void act(async () => {
                  await service.resetPanelPlacement();
                  setPanelHasSaved(false);
                }, "已重置悬浮面板位置，下次打开回到主窗口右侧")
              }
            >
              重置保存的位置
            </button>
          )}
          <button
            className={"switch " + (panelRemember ? "on" : "")}
            role="switch"
            aria-label="悬浮面板记住位置与大小"
            aria-checked={panelRemember}
            disabled={!service.desktop || !panelReady}
            onClick={() =>
              void act(
                async () => {
                  const next = !panelRemember;
                  await service.setPanelRemember(next);
                  setPanelRemember(next);
                  if (!next) setPanelHasSaved(false);
                  return true;
                },
                panelRemember
                  ? "已改为每次固定位置"
                  : "已开启记住上次位置",
              )
            }
          >
            <i />
          </button>
        </div>
      </div>
    </Panel>
  );
}
