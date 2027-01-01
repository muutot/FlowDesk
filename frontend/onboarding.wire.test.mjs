import { describe, expect, it } from "vitest";
import fs from "node:fs";
import { appSource } from "./appSource.mjs";

const read = (path) => fs.readFileSync(new URL(path, import.meta.url), "utf8");

const onboardingRs = read("../src-tauri/src/onboarding.rs");
const commandsOnboarding = read("../src-tauri/src/commands/onboarding.rs");
const appRs = read("../src-tauri/src/app.rs");
const initRs = read("../src-tauri/src/init.rs");
const mainRs = read("../src-tauri/src/main.rs");
const commandsModRs = read("../src-tauri/src/commands/mod.rs");
const startupRs = read("../src-tauri/src/startup.rs");
const settingsService = read("./service/settings.ts");
const settingsServiceBarrel = read("./service.ts");
const guide = read("./OnboardingGuide.tsx");
const guideCss = read("./onboarding.css");
const startupTsx = read("./StartupSettings.tsx");
const settingsPage = read("./SettingsPage.tsx");
const mainTsx = read("./main.tsx");
const smoke = read("./smokeTest.ts");
const app = appSource;

describe("轻量首启引导接线", () => {
  it("仅普通手动启动可触发，--tray/自启与验证模式不弹出", () => {
    expect(onboardingRs).toContain('ONBOARDING_FILE: &str = "onboarding.json"');
    expect(onboardingRs).toContain("SCHEMA_VERSION: u32 = 1");
    expect(onboardingRs).toContain("pub(crate) fn manual_launch_eligible(");
    expect(onboardingRs).toContain(
      "!tray_only && !smoke && !resource_test && !interactive",
    );
    expect(onboardingRs).toContain("take_pending");
    expect(onboardingRs).toContain("swap(false, Ordering::SeqCst)");
    expect(onboardingRs).toContain("std::fs::rename(&tmp, file)");
    expect(onboardingRs).toContain(
      "only_manual_launches_are_eligible_for_first_run",
    );
    expect(onboardingRs).toContain(
      "first_manual_launch_takes_once_and_tray_startup_never_opens_it",
    );
    expect(onboardingRs).toContain(
      "completing_writes_an_atomic_local_record_and_prevents_replay_on_restart",
    );
    expect(onboardingRs).toContain(
      "missing_or_corrupt_record_reopens_first_run_and_completion_repairs_it",
    );
    expect(initRs).toContain("crate::onboarding::manual_launch_eligible(");
    expect(initRs).toContain("crate::onboarding::OnboardingStore::load(");
    expect(initRs).toContain("&rt_for_tray.data_dir");
    expect(startupRs).toContain('format!("\\"{}\\" --tray"');
    expect(mainRs).toContain("mod onboarding;");
    expect(commandsModRs).toContain("pub(crate) mod onboarding;");
    expect(appRs).toContain("commands::onboarding::get_onboarding_status");
    expect(appRs).toContain("commands::onboarding::take_pending_onboarding");
    expect(appRs).toContain("commands::onboarding::complete_onboarding");
    expect(commandsOnboarding).toContain(
      "pub(crate) fn take_pending_onboarding",
    );
    expect(commandsOnboarding).toContain("pub(crate) fn complete_onboarding");
  });

  it("前端只在桌面主窗消费一次待处理标记并写入本地记录", () => {
    expect(settingsService).toContain(
      'invoke<OnboardingStatus>("get_onboarding_status")',
    );
    expect(settingsService).toContain(
      'invoke<boolean>("take_pending_onboarding")',
    );
    expect(settingsService).toContain(
      'invoke<OnboardingStatus>("complete_onboarding")',
    );
    expect(settingsService).toContain("if (!desktop) return false");
    expect(settingsServiceBarrel).toContain("takePendingOnboarding");
    expect(settingsServiceBarrel).toContain("completeOnboarding");
    expect(app).toContain("service\n      .takePendingOnboarding()");
    expect(app).toContain("service.completeOnboarding()");
    expect(app).toContain("setOnboardingOpen(true)");
    expect(app).toContain("onReplayOnboarding={openOnboarding}");
    expect(app).toContain("<OnboardingGuide");
    expect(app).toContain('import OnboardingGuide from "./OnboardingGuide";');
    expect(app).toContain("if (!service.desktop || panelMode) return;");
  });

  it("引导提供 3 步内容、跳过/重放与可访问焦点契约", () => {
    expect(guide).toContain("ONBOARDING_STEP_COUNT = 3");
    expect(guide).toContain("useModalFocus(panelRef, headingRef)");
    expect(guide).toContain('role="dialog"');
    expect(guide).toContain('aria-modal="true"');
    expect(guide).toContain('aria-labelledby="onboarding-title"');
    expect(guide).toContain("tabIndex={-1}");
    expect(guide).toContain('event.key !== "Escape"');
    expect(guide).toContain("跳过引导");
    expect(guide).toContain("上一步");
    expect(guide).toContain("下一步");
    expect(guide).toContain("完成");
    expect(guide).toContain("service.setAutostart");
    expect(guide).toContain("commitTraySettings");
    expect(guide).toContain("onNavigate");
    expect(startupTsx).toContain("onReplayOnboarding");
    expect(startupTsx).toContain("重新查看引导");
    expect(settingsPage).toContain("onReplayOnboarding");
    expect(settingsPage).toContain("onReplayOnboarding={onReplayOnboarding}");
    expect(guide).not.toMatch(/setInterval|setTimeout|requestAnimationFrame/);
    expect(guideCss).not.toMatch(/@keyframes|\banimation\s*:|\btransition\s*:/);
    expect(guideCss).toContain(".onboarding-backdrop");
    expect(mainTsx).toContain('import "./onboarding.css"');
  });

  it("引导不改动采集逻辑，桌面冒烟覆盖本地记录 IPC", () => {
    expect(onboardingRs).not.toContain("Runtime");
    expect(onboardingRs).not.toContain("set_paused");
    expect(onboardingRs).not.toContain("record_event");
    expect(guide).not.toContain("service.pause");
    expect(smoke).toContain("service.getOnboardingStatus()");
    expect(smoke).toContain("service.takePendingOnboarding()");
    expect(smoke).toContain("service.completeOnboarding()");
    expect(smoke).toContain("onboardingSmokeOk");
    expect(smoke).toContain("onboarding: {");
  });
});
