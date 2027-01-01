import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import PrivacySettings, { filterObservedApps } from "./PrivacySettings";
import type { Status } from "./types";

function status(overrides: Partial<Status> = {}): Status {
  return {
    paused: false,
    backend: "sqlite",
    listener: "rawinput",
    data_dir: "C:\\FlowDesk",
    last_saved: null,
    save_error: null,
    save_interval_secs: 60,
    ...overrides,
  };
}

describe("filterObservedApps", () => {
  const observed = ["Chrome.exe", "Code.exe", "notepad.exe"];

  it("hides apps already ignored case-insensitively", () => {
    expect(filterObservedApps(observed, ["chrome.exe"], "")).toEqual([
      "Code.exe",
      "notepad.exe",
    ]);
  });

  it("matches the search query case-insensitively and trims it", () => {
    expect(filterObservedApps(observed, [], "  CODE ")).toEqual(["Code.exe"]);
    expect(filterObservedApps(observed, [], "missing")).toEqual([]);
  });

  it("preserves observed order when nothing is filtered", () => {
    expect(filterObservedApps(observed, [], "")).toEqual(observed);
  });
});

describe("PrivacySettings", () => {
  it("explains excluded apps, network scope and lock auto-pause", () => {
    const html = renderToStaticMarkup(
      <PrivacySettings status={status()} onQuitRequest={() => {}} />,
    );
    expect(html).toContain("隐私边界");
    expect(html).toContain("采集排除");
    expect(html).toContain("锁屏自动暂停");
    expect(html).toContain("当前状态：正在采集");
    expect(html).toContain("按进程文件名匹配，不区分大小写");
    expect(html).toContain("浏览器按整个进程忽略");
    expect(html).toContain("不读取窗口标题");
    expect(html).toContain("网络流量不受影响");
    expect(html).toContain("不按应用区分");
    expect(html).toContain("privacy-settings.json");
    expect(html).toContain("浏览器预览仅可查看隐私说明");
    expect(html).toContain("本地只读 MCP");
    expect(html).toContain(
      "FlowDesk 自身不联网，但 MCP 客户端可能把工具结果发给模型提供方。",
    );
    for (const name of [
      "get_day_summary",
      "get_range_summary",
      "get_timeline_summary",
      "get_todo_review_context",
      "get_data_inventory",
    ]) {
      expect(html).toContain(name);
    }
    expect(html).toContain("不返回待办标题、备注、标签或进展内容");
    expect(html).toContain("mcp/SKILL.md");
    expect(html).not.toContain("undefined");
  });

  it("renders manual and lock auto-pause reasons together", () => {
    const html = renderToStaticMarkup(
      <PrivacySettings
        status={status({
          paused: true,
          manual_paused: true,
          session_paused: true,
          session_locked: true,
          pause_reason: "both",
        })}
        onQuitRequest={() => {}}
      />,
    );
    expect(html).toContain("当前状态：手动暂停 · 锁屏自动暂停");
  });

  it("keeps desktop-only controls disabled in browser preview", () => {
    const html = renderToStaticMarkup(
      <PrivacySettings onQuitRequest={() => {}} />,
    );
    const buttons = (html.match(/<button[\s\S]*?<\/button>/g) ?? []).filter(
      (button) => !button.includes('class="panel-hint"'),
    );
    expect(buttons.length).toBeGreaterThan(0);
    for (const button of buttons) {
      expect(button).toContain("disabled");
    }
    expect(html).toContain("手动添加应用名");
    expect(html).toContain("从已观察应用中选择");
    expect(html).toContain("搜索已观察应用");
  });
});
