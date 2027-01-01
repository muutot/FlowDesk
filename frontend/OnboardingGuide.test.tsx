import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import OnboardingGuide, {
  clampOnboardingStep,
  ONBOARDING_STEP_COUNT,
  type OnboardingGuideProps,
} from "./OnboardingGuide";

function render(overrides: Partial<OnboardingGuideProps> = {}): string {
  return renderToStaticMarkup(
    <OnboardingGuide
      autostart={false}
      autostartReady={false}
      setAutostart={() => {}}
      traySettings={{ single_click_overview: true, double_click_main: false }}
      traySettingsReady={false}
      commitTraySettings={() => {}}
      act={async () => {}}
      onNavigate={() => {}}
      onClose={() => {}}
      {...overrides}
    />,
  );
}

describe("OnboardingGuide", () => {
  it("第一步说明隐私边界、暂停/忽略入口与 release 统计口径", () => {
    expect(ONBOARDING_STEP_COUNT).toBe(3);
    const html = render();
    expect(html).toContain('role="dialog"');
    expect(html).toContain('aria-modal="true"');
    expect(html).toContain('aria-labelledby="onboarding-title"');
    expect(html).toContain("你的输入，只留在本机");
    expect(html).toContain("第 1 / 3 步 · 隐私与统计口径");
    expect(html).toContain("本地隐私边界");
    expect(html).toContain("不保存按键文本、窗口标题、剪贴板或鼠标轨迹");
    expect(html).toContain("也不会上传");
    expect(html).toContain("暂停按钮");
    expect(html).toContain("偏好设置 → 隐私 → 采集排除");
    expect(html).toContain("release（松开）计数");
    expect(html).toContain("不合成生产力评分");
    expect(html).toContain("跳过引导");
    expect(html).toContain("下一步");
    expect(html).not.toContain("上一步");
    expect(html).not.toContain("undefined");
    expect(html).not.toMatch(/社群|公众号|邀请好友|分享给好友/);
  });

  it("第二步提供托盘左键行为与开机自启开关，并在浏览器预览禁用", () => {
    const html = render({ initialStep: 1 });
    expect(html).toContain("选择托盘与开机自启方式");
    expect(html).toContain("第 2 / 3 步 · 托盘与开机自启");
    expect(html).toContain('aria-label="开机自动启动"');
    expect(html).toContain('aria-checked="false"');
    expect(html).toContain('aria-label="托盘左键单击打开悬浮总览"');
    expect(html).toContain('aria-label="托盘左键双击打开主界面"');
    expect(html).toContain("浏览器预览不会写入系统启动项");
    expect(html).toContain('disabled=""');
    expect(html).toContain("上一步");
    expect(html).toContain("下一步");
  });

  it("第三步指向总览、待办与时间线入口，并可完成或跳过", () => {
    const html = render({ initialStep: 2 });
    expect(html).toContain("从这三个入口开始");
    expect(html).toContain("第 3 / 3 步 · 常用入口");
    expect(html).toContain("打开总览");
    expect(html).toContain("打开待办清单");
    expect(html).toContain("打开一日时间线");
    expect(html).toContain("偏好设置 → 启动 → 新手引导");
    expect(html).toContain("完成");
    expect(html).toContain("上一步");
    expect(html).not.toContain("下一步");
  });

  it("初始步骤被限制在有效范围内", () => {
    expect(clampOnboardingStep(-3)).toBe(0);
    expect(clampOnboardingStep(1.9)).toBe(1);
    expect(clampOnboardingStep(99)).toBe(2);
    expect(clampOnboardingStep(Number.NaN)).toBe(0);
    expect(render({ initialStep: 99 })).toContain("第 3 / 3 步");
  });
});
