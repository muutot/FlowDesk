import { describe, expect, it } from "vitest";
import fs from "node:fs";
import { readModuleSources } from "./sourceFiles.mjs";

const read = (path) => fs.readFileSync(new URL(path, import.meta.url), "utf8");

const appTsx = read("./App.tsx");
const privacyTsx = read("./PrivacySettings.tsx");
const privacyService = read("./service/privacy.ts");
const service = readModuleSources(new URL("./service.ts", import.meta.url));
const commandsRs = read("../src-tauri/src/commands/runtime.rs");
const appRs = read("../src-tauri/src/app.rs");
const pauseStatus = read("./pauseStatus.ts");
const mainTools = read("./MainCornerTools.tsx");
const floating = read("./FloatingOverview.tsx");
const storage = read("./StorageSettings.tsx");
const smoke = read("./smokeTest.ts");

describe("采集排除与自动暂停接线", () => {
  it("服务层封装隐私设置 IPC 并在浏览器预览中安全降级", () => {
    expect(privacyService).toContain(
      "if (!desktop) return { ignored_apps: [] };",
    );
    expect(privacyService).toContain(
      'return invoke<PrivacySettings>("get_privacy_settings");',
    );
    expect(privacyService).toContain(
      'return invoke<PrivacySettings>("set_ignored_apps", { apps });',
    );
    expect(privacyService).toContain(
      'return invoke<string[]>("list_observed_apps");',
    );
    expect(service).toContain("getPrivacySettings,");
    expect(service).toContain("setIgnoredApps,");
    expect(service).toContain("listObservedApps,");
  });

  it("桌面端命令存在且注册到 Tauri handler", () => {
    for (const fn of [
      "get_privacy_settings",
      "set_ignored_apps",
      "list_observed_apps",
    ]) {
      expect(commandsRs).toContain(`pub(crate) async fn ${fn}`);
      expect(appRs).toContain(`commands::runtime::${fn}`);
    }
  });

  it("隐私页只在桌面端加载一次，不轮询，也不在状态变化时重复请求", () => {
    expect(privacyTsx).toContain("if (!desktop) return;");
    expect(privacyTsx).toContain("service.getPrivacySettings()");
    expect(privacyTsx).toContain("service.listObservedApps()");
    expect(privacyTsx).toContain("service.setIgnoredApps(next)");
    expect(privacyTsx).toContain("}, [desktop]);");
    expect(privacyTsx).not.toContain("setInterval");
    expect(privacyTsx).not.toContain("setTimeout");
  });

  it("主界面的暂停按钮切换手动暂停来源并解释自动暂停", () => {
    expect(appTsx).toContain("const pause = pauseSummary(status);");
    expect(appTsx).toContain("if (!pause.canToggle)");
    expect(appTsx).toContain("service.pause(!pause.manual, demo)");
    expect(appTsx).toContain("pause.toggleSuccess");
    expect(appTsx).toContain("privacy={{");
    expect(appTsx).toContain("status,");
    expect(mainTools).toContain("pauseSummary(status)");
    expect(mainTools).toContain("!pause.canToggle");
    expect(mainTools).toContain("pause.statusLabel");
    expect(floating).toContain("pause.floatingLabel");
    expect(storage).toContain("pause.statusLabel");
    expect(pauseStatus).toContain("锁屏自动暂停");
    expect(pauseStatus).toContain("会话断开自动暂停");
    expect(pauseStatus).toContain("已取消手动暂停，锁屏自动暂停仍生效");
  });

  it("桌面冒烟测试覆盖排除列表规范化、非法输入拒绝与恢复原值", () => {
    expect(smoke).toContain("service.getPrivacySettings()");
    expect(smoke).toContain("service.setIgnoredApps([");
    expect(smoke).toContain("service.listObservedApps()");
    expect(smoke).toContain("privacyInvalidRejected");
    expect(smoke).toContain("privacyAfterInvalid");
    expect(smoke).toContain("privacyRestored");
    expect(smoke).toContain("privacyOk");
  });
});
