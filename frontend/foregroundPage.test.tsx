import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import ForegroundPage from "./ForegroundPage";
import type { ForegroundReport } from "./types";

const report: ForegroundReport = {
  start: "2026-12-30",
  end: "2026-12-30",
  total_seconds: 3600,
  apps: [{ app: "code", seconds: 3600, category: "code" }],
  categories: [{ category: "code", seconds: 3600 }],
  by_date: [
    { date: "2026-12-30", categories: [{ category: "code", seconds: 3600 }] },
  ],
  by_hour: [{ hour: 9, categories: [{ category: "code", seconds: 3600 }] }],
};

function render(
  overrides: Partial<Parameters<typeof ForegroundPage>[0]> = {},
): string {
  return renderToStaticMarkup(
    <ForegroundPage
      foreground={report}
      error=""
      loading={false}
      onRefresh={() => {}}
      appIcons={{}}
      today="2026-12-30"
      fgPreset="day"
      setFgPreset={() => {}}
      fgView="bars"
      setFgView={() => {}}
      fgAnchor="2026-12-30"
      setFgAnchor={() => {}}
      fgRange={{ start: "2026-12-30", end: "2026-12-30" }}
      fgIsCurrent={true}
      fgCatFilter={null}
      setFgCatFilter={() => {}}
      {...overrides}
    />,
  );
}

describe("前台时长页错误态", () => {
  it("读取失败且无数据时显示错误与重试，不伪装成暂无记录", () => {
    const html = render({ foreground: null, error: "IPC 拒绝" });
    expect(html).toContain('role="alert"');
    expect(html).toContain("读取前台占用记录失败：IPC 拒绝");
    expect(html).toContain(">重试</button>");
    expect(html).not.toContain("暂无前台占用记录");
    expect(html).not.toContain("暂无应用记录");
    expect(html).not.toContain("暂无分类记录");
  });

  it("刷新失败时保留上次数据并在顶部显示错误", () => {
    const html = render({ error: "IPC 拒绝" });
    expect(html).toContain("前台记录刷新失败，当前显示上次数据：IPC 拒绝");
    expect(html).toContain(">重试</button>");
    expect(html).toContain("1.0 小时");
    expect(html).toContain("Visual Studio Code");
    expect(html).not.toContain("暂无前台占用记录");
  });

  it("首次加载显示读取中而不是空状态", () => {
    const html = render({ foreground: null, loading: true });
    expect(html).toContain("正在读取前台占用记录…");
    expect(html).toContain("正在读取应用排行…");
    expect(html).not.toContain("暂无前台占用记录");
    expect(html).not.toContain("暂无应用记录");
  });

  it("无错误且无数据时仍显示空状态", () => {
    const html = render({ foreground: null });
    expect(html).toContain("暂无前台占用记录（采集器启动后每 5 秒采样一次）");
    expect(html).not.toContain('role="alert"');
  });
});
