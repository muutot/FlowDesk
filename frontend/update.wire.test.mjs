import { describe, expect, it } from "vitest";
import fs from "node:fs";
import { appSource } from "./appSource.mjs";
import { readModuleSources } from "./sourceFiles.mjs";

const read = (path) => fs.readFileSync(new URL(path, import.meta.url), "utf8");
const readB64 = (path) => Buffer.from(read(path).trim(), "base64");

const updateRs = read("../src/update.rs");
const updateTestsRs = read("../src/update/tests.rs");
const updateHttpRs = read("../src-tauri/src/update_http.rs");
const updateManagerRs = read("../src-tauri/src/update_manager.rs");
const commandsUpdateRs = read("../src-tauri/src/commands/update.rs");
const trayRs = read("../src-tauri/src/tray.rs");
const desktopActionsRs = read("../src-tauri/src/desktop_actions.rs");
const stateRs = read("../src-tauri/src/state.rs");
const initRs = read("../src-tauri/src/init.rs");
const appRs = read("../src-tauri/src/app.rs");
const service = readModuleSources(new URL("./service.ts", import.meta.url));
const serviceUpdate = read("./service/update.ts");
const hook = read("./useUpdateSettings.ts");
const updateUi = read("./UpdateSettings.tsx");
const settingsUi = read("./StartupSettings.tsx");
const windowCommands = read("./windowCommands.ts");
const smoke = read("./smokeTest.ts");
const workflow = read("../.github/workflows/release.yml");
const manifestScript = read("../scripts/update-manifest.mjs");
const tauriConf = JSON.parse(read("../src-tauri/tauri.conf.json"));
const app = appSource;

describe("签名更新清单与检查更新接线", () => {
  it("信任内嵌公钥，先验签再解析，并拒绝降级、过大包与校验失败", () => {
    expect(readB64("../update-public-key.txt")).toHaveLength(32);
    expect(updateRs).toContain('include_str!("../update-public-key.txt")');
    expect(updateRs).toContain(
      "verify_manifest_signature(manifest_bytes, signature_text, public_key_b64)?",
    );
    expect(updateRs).toContain("parse_manifest(manifest_bytes)");
    expect(updateRs).toContain(
      "MAX_UPDATE_PACKAGE_BYTES: u64 = 200 * 1024 * 1024",
    );
    expect(updateRs).toContain("DowngradeRejected");
    expect(updateRs).toContain("PackageTooLarge");
    expect(updateRs).toContain("ChecksumMismatch");
    expect(updateRs).toContain("verify_staged_update");
    expect(updateRs).toContain("auto_check: false");
    expect(updateRs).toContain("pub fn should_auto_check");
    for (const name of [
      "signature_is_checked_before_parsing_json",
      "oversized_package_and_downgrade_are_rejected",
      "download_rejects_checksum_mismatch_sha_mismatch_size_and_tampered_stage",
      "staged_metadata_tampering_is_rejected_even_with_valid_manifest_signature",
      "offline_check_is_silent_error_and_never_touches_disk",
    ]) {
      expect(updateTestsRs, name).toContain(name);
    }
  });

  it("仅通过 WinHTTP HTTPS 获取清单与安装包，不自动提权", () => {
    expect(updateHttpRs).toContain("WinHttpOpen");
    expect(updateHttpRs).toContain("WINHTTP_FLAG_SECURE");
    expect(updateHttpRs).toContain("仅允许 HTTPS 更新地址");
    expect(updateHttpRs).not.toContain("ShellExecute");
    expect(updateHttpRs).not.toContain("runas");
    expect(updateManagerRs).toContain('.arg("/S")');
    expect(updateManagerRs).not.toContain("runas");
    expect(tauriConf.bundle.windows.nsis.installMode).toBe("currentUser");
  });

  it("安装前复验、暂停采集并 flush，失败恢复暂停并保留旧版本", () => {
    expect(updateManagerRs).toContain(
      "verify_staged_update(data_dir, &staged, current_version, public_key)",
    );
    expect(updateManagerRs).toContain("runtime.set_manual_paused(true)");
    expect(updateManagerRs).toContain("runtime.flush_data()");
    expect(updateManagerRs).toContain("runtime.set_manual_paused(was_paused)");
    expect(updateManagerRs).toContain("启动安装程序失败");
    expect(updateManagerRs).toContain("INSTALL_EXIT_DELAY");
    expect(commandsUpdateRs).toContain("install_staged_update_with");
    expect(commandsUpdateRs).toContain("mark_install_failed");
    expect(commandsUpdateRs).toContain("handle.exit(0)");
    for (const name of [
      "download_stages_then_install_pauses_flushes_and_restores_on_failure",
      "flush_failure_and_tampered_installer_leave_runtime_and_old_version_intact",
    ]) {
      expect(updateManagerRs, name).toContain(name);
    }
  });

  it("设置/托盘提供检查更新，自动检查默认关闭且每天最多一次", () => {
    expect(trayRs).toContain('"check-updates"');
    expect(trayRs).toContain("检查更新（发现 v{version}）");
    expect(desktopActionsRs).toContain("DesktopAction::CheckUpdates");
    expect(desktopActionsRs).toContain("pending.store()");
    expect(desktopActionsRs).toContain(
      'window.emit("update-check-requested", ())',
    );
    expect(stateRs).toContain("pub(crate) struct PendingUpdateCheck");
    expect(initRs).toContain("PendingUpdateCheck::default()");
    expect(initRs).toContain("UpdateManager::new(");
    expect(initRs).toContain("auto_check_due(&today)");
    expect(initRs).toContain("if !smoke && !resource_test && !interactive");
    expect(commandsUpdateRs).toContain("pub(crate) fn get_update_status");
    expect(commandsUpdateRs).toContain("pub(crate) fn set_update_auto_check");
    expect(commandsUpdateRs).toContain("pub(crate) async fn check_for_update");
    expect(commandsUpdateRs).toContain("pub(crate) async fn download_update");
    expect(commandsUpdateRs).toContain("pub(crate) async fn install_update");
    expect(commandsUpdateRs).toContain(
      "pub(crate) fn take_pending_update_check",
    );
    for (const handler of [
      "commands::update::get_update_status,",
      "commands::update::set_update_auto_check,",
      "commands::update::check_for_update,",
      "commands::update::download_update,",
      "commands::update::install_update,",
      "commands::update::take_pending_update_check,",
    ]) {
      expect(appRs, handler).toContain(handler);
    }
    expect(initRs).not.toContain("set_interval");
  });

  it("前端服务、设置面板与托盘事件接线完整，显式确认安装并如实说明 SmartScreen", () => {
    for (const command of [
      "get_update_status",
      "set_update_auto_check",
      "check_for_update",
      "download_update",
      "install_update",
    ]) {
      expect(serviceUpdate).toContain(`invoke<UpdateStatus>("${command}"`);
    }
    expect(serviceUpdate).toContain("if (!desktop)");
    expect(service).toContain('from "./service/update"');
    expect(windowCommands).toContain(
      'invoke<boolean>("take_pending_update_check")',
    );
    expect(hook).toContain("shouldAutoCheckAfterEnable");
    expect(hook).toContain("localUpdateDateKey");
    expect(hook).not.toContain("setInterval");
    expect(updateUi).toContain("确认安装并退出");
    expect(updateUi).toContain("安装并重启");
    expect(updateUi).toContain("取消");
    expect(updateUi).toContain("SmartScreen");
    expect(updateUi).toContain("未知发布者");
    expect(updateUi).toContain("全程不会请求管理员权限");
    expect(settingsUi).toContain("<UpdateSettings");
    expect(settingsUi).toContain("status={updateStatus}");
    expect(app).toContain("useUpdateSettings()");
    expect(app).toContain('listen("update-check-requested"');
    expect(app).toContain("takePendingUpdateCheck()");
    expect(app).toContain('setPage("settings")');
    expect(app).toContain('setSettingsTab("startup")');
    expect(app).toContain("updateStatus: updateSettings.status");
    expect(app).toContain("setUpdateAutoCheck: updateSettings.setAutoCheck");
    expect(smoke).toContain("updateSmokeOk");
    expect(smoke).toContain("updateInstallRejected");
    expect(smoke).toContain("install_failed");
  });

  it("发布流程生成并签名 latest.json / latest.json.sig，缺少签名密钥会失败", () => {
    expect(manifestScript).toContain("FLOWDESK_UPDATE_SIGNING_KEY");
    expect(manifestScript).toContain("latest.json.sig");
    expect(manifestScript).toContain('command === "keygen"');
    expect(manifestScript).toContain('command === "sign"');
    expect(workflow).toContain(
      "FLOWDESK_UPDATE_SIGNING_KEY: ${{ secrets.FLOWDESK_UPDATE_SIGNING_KEY }}",
    );
    expect(workflow).toContain("node scripts/update-manifest.mjs sign");
    expect(workflow).toContain("target/release/update/latest.json");
    expect(workflow).toContain("target/release/update/latest.json.sig");
    expect(workflow).toContain(
      'for expected in flowdesk-desktop.exe "FlowDesk_${RELEASE_VERSION}_x64-setup.exe" sha256sums.txt latest.json latest.json.sig; do',
    );
  });
});
