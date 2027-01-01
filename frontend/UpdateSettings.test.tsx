import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import UpdateSettings, {
  formatUpdateBytes,
  formatUpdateTime,
  type UpdateSettingsProps,
} from "./UpdateSettings";
import * as service from "./service";

function status(
  overrides: Partial<service.UpdateStatus> = {},
): service.UpdateStatus {
  return {
    ...service.DEFAULT_UPDATE_STATUS,
    currentVersion: "4.1.0",
    ...overrides,
  };
}

function render(overrides: Partial<UpdateSettingsProps> = {}): string {
  return renderToStaticMarkup(
    <UpdateSettings
      status={status()}
      ready
      busy={null}
      error=""
      onCheck={() => {}}
      onDownload={() => {}}
      onInstall={() => {}}
      onAutoCheckChange={() => {}}
      {...overrides}
    />,
  );
}

function release(): service.UpdateRelease {
  return {
    version: "4.2.0",
    tag: "v4.2.0",
    publishedAt: "2027-01-02T03:00:00Z",
    notes: "## 更新内容\n- 修复若干问题",
    assetName: "FlowDesk_4.2.0_x64-setup.exe",
    assetUrl:
      "https://github.com/muutot/FlowDesk/releases/download/v4.2.0/FlowDesk_4.2.0_x64-setup.exe",
    assetSize: 2 * 1024 * 1024,
    sha256: "a".repeat(64),
  };
}

function staged(): service.StagedUpdateInfo {
  return {
    version: "4.2.0",
    tag: "v4.2.0",
    assetName: "FlowDesk_4.2.0_x64-setup.exe",
    size: 2 * 1024 * 1024,
    sha256: "a".repeat(64),
    stagedAt: "2027-01-02T03:05:00Z",
  };
}

describe("UpdateSettings", () => {
  it("defaults to off and explains the signed, explicit update boundaries", () => {
    const html = render();
    expect(html).toContain("应用更新");
    expect(html).toContain("当前版本 v4.1.0");
    expect(html).toContain("最近检查：尚未检查");
    expect(html).toContain('aria-label="自动检查更新"');
    expect(html).toContain('aria-checked="false"');
    expect(html).toContain("默认关闭");
    expect(html).toContain("每天最多检查一次");
    expect(html).toContain("不会自动下载或安装");
    expect(html).toContain("Ed25519");
    expect(html).toContain("全程不会请求管理员权限");
    expect(html).toContain("SmartScreen");
    expect(html).toContain("未知发布者");
    expect(html).toContain("尚未检查更新。");
    expect(html).toContain("检查更新");
    expect(html).not.toContain("下载并校验更新包");
    expect(html).not.toContain("安装并重启");
    expect(html).toContain("浏览器预览无法检查、下载或安装更新");
    expect(html).not.toContain("undefined");
  });

  it("shows release notes, size and a download action for an available update", () => {
    const html = render({
      status: status({
        phase: "available",
        autoCheck: true,
        lastCheckedDate: "2027-01-02",
        lastCheckedAt: "2027-01-02T03:00:00Z",
        release: release(),
        message: "发现新版本 v4.2.0",
      }),
    });
    expect(html).toContain("新版本 v4.2.0");
    expect(html).toContain("更新包：FlowDesk_4.2.0_x64-setup.exe");
    expect(html).toContain("2.0 MB");
    expect(html).toContain("## 更新内容");
    expect(html).toContain("- 修复若干问题");
    expect(html).toContain("发现新版本 v4.2.0");
    expect(html).toContain("下载并校验更新包");
    expect(html).toContain('aria-checked="true"');
    expect(html).toContain('aria-label="更新说明"');
  });

  it("shows download progress and disables actions while busy", () => {
    const html = render({
      busy: "downloading",
      status: status({
        phase: "downloading",
        release: release(),
        message: "正在下载并校验更新包…",
      }),
    });
    expect(html).toContain("正在下载…");
    expect(html).toContain("正在下载并校验更新包");
    expect(html).toContain('disabled=""');
  });

  it("shows a verified staged package with explicit install entry points", () => {
    const html = render({
      status: status({
        phase: "ready",
        release: release(),
        staged: staged(),
        message: "已下载并校验 v4.2.0，可安装",
      }),
    });
    expect(html).toContain("待安装 v4.2.0");
    expect(html).toContain("安装包已下载并通过签名与 SHA-256 校验");
    expect(html).toContain("暂停采集、保存数据");
    expect(html).toContain("安装并重启");
    expect(html).not.toContain("下载并校验更新包");
    expect(html).toContain("新版本 v4.2.0");
  });

  it("keeps offline checks quiet but surfaces signature failures as errors", () => {
    const offline = render({
      status: status({
        phase: "offline",
        errorCode: "offline",
        message: "无法连接更新服务（离线或网络不可用），请稍后重试",
      }),
    });
    expect(offline).toContain("无法连接更新服务");
    expect(offline).toContain('class="update-status-text" role="status"');
    expect(offline).not.toContain("error-text update-status-text");

    const invalid = render({
      status: status({
        phase: "error",
        errorCode: "signature_invalid",
        message: "更新清单签名无效",
      }),
    });
    expect(invalid).toContain("更新清单签名无效");
    expect(invalid).toContain("error-text update-status-text");
  });

  it("formats sizes and timestamps deterministically", () => {
    expect(formatUpdateBytes(0)).toBe("0 B");
    expect(formatUpdateBytes(512)).toBe("512 B");
    expect(formatUpdateBytes(2048)).toBe("2 KB");
    expect(formatUpdateBytes(2 * 1024 * 1024)).toBe("2.0 MB");
    expect(formatUpdateBytes(Number.NaN)).toBe("大小未知");
    expect(formatUpdateTime("")).toBe("尚未检查");
    expect(formatUpdateTime("not-a-date")).toBe("not-a-date");
    expect(formatUpdateTime("2027-01-02T03:04:00Z")).toMatch(
      /^\d{4}-\d{2}-\d{2} \d{2}:\d{2}$/,
    );
  });
});
