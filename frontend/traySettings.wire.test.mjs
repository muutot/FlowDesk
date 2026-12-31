import { describe, expect, it } from "vitest";
import fs from "node:fs";
import { readModuleSources } from "./sourceFiles.mjs";

const read = (path) => fs.readFileSync(new URL(path, import.meta.url), "utf8");

const trayRs = read("../src-tauri/src/tray.rs");
const initRs = read("../src-tauri/src/init.rs");
const commandsRs = read("../src-tauri/src/commands/settings.rs");
const appRs = read("../src-tauri/src/app.rs");
const service = readModuleSources(new URL("./service.ts", import.meta.url));
const desktop = read("./useDesktopSettings.ts");
const startup = read("./StartupSettings.tsx");
const app = read("./App.tsx");
const smoke = read("./smokeTest.ts");

describe("托盘左键点击设置", () => {
  it("Rust 侧定义可持久化的托盘设置，默认保持历史行为", () => {
    expect(trayRs).toContain("pub(crate) struct TraySettings");
    expect(trayRs).toContain("pub(crate) single_click_overview: bool");
    expect(trayRs).toContain("pub(crate) double_click_main: bool");
    expect(trayRs).toMatch(
      /impl Default for TraySettings \{[\s\S]*?single_click_overview: true,[\s\S]*?double_click_main: false,/,
    );
    expect(trayRs).toContain("TraySettingsState");
    expect(trayRs).toContain('"tray-settings.json"');
    expect(trayRs).toContain("std::fs::rename(&tmp, file)");
    expect(initRs).toContain("tray::setup(handle, &data_dir_for_tray)?;");
  });

  it("托盘点击状态机区分单击、双击与取消，并按系统双击间隔延迟单击", () => {
    expect(trayRs).toContain("enum TrayClickInput");
    expect(trayRs).toContain("LeftDown");
    expect(trayRs).toContain("LeftUp");
    expect(trayRs).toContain("DoubleClick");
    expect(trayRs).toContain("Cancel");
    expect(trayRs).toContain("Timeout");
    expect(trayRs).toContain("suppress_next_up");
    expect(trayRs).toContain("pending_single");
    expect(trayRs).toContain("GetDoubleClickTime");
    expect(trayRs).toContain("recv_timeout");
    expect(trayRs).toContain(
      "fn double_click_cancels_pending_single_and_consumes_trailing_up",
    );
    expect(trayRs).toContain(
      "fn single_click_can_be_disabled_while_double_click_still_opens_main",
    );
  });

  it("IPC 命令注册并通过 service 暴露 camelCase 参数", () => {
    expect(commandsRs).toContain("pub(crate) fn get_tray_settings(");
    expect(commandsRs).toContain("pub(crate) fn set_tray_settings(");
    expect(appRs).toContain("commands::settings::get_tray_settings,");
    expect(appRs).toContain("commands::settings::set_tray_settings,");
    expect(service).toContain('invoke<TraySettings>("get_tray_settings")');
    expect(service).toContain('invoke<TraySettings>("set_tray_settings", {');
    expect(service).toContain("singleClickOverview");
    expect(service).toContain("doubleClickMain");
    expect(service).toContain("DEFAULT_TRAY_SETTINGS");
  });

  it("偏好设置启动页提供两个开关并经 hook 与 App 接线", () => {
    expect(startup).toContain('aria-label="托盘左键单击打开悬浮总览"');
    expect(startup).toContain('aria-label="托盘左键双击打开主界面"');
    expect(startup).toContain("commitTraySettings(");
    expect(startup).toContain("traySettings.single_click_overview");
    expect(startup).toContain("traySettings.double_click_main");
    expect(startup).toContain(
      "disabled={!service.desktop || !traySettingsReady}",
    );
    expect(desktop).toContain("service\n      .getTraySettings()");
    expect(desktop).toContain("service.setTraySettings(");
    expect(desktop).toContain("savedTraySettingsRef.current = updated;");
    expect(app).toMatch(
      /startup=\{\{[\s\S]*?traySettings,[\s\S]*?traySettingsReady,[\s\S]*?commitTraySettings,/,
    );
  });

  it("桌面冒烟测试覆盖托盘设置往返并恢复原值", () => {
    expect(smoke).toContain("service.getTraySettings()");
    expect(smoke).toContain("service.setTraySettings(");
    expect(smoke).toContain("trayRestored");
    expect(smoke).toContain("trayOk");
  });
});
