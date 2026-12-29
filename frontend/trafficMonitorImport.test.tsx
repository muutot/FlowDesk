import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import BackupSettings, { type BackupSettingsProps } from "./BackupSettings";
import {
  TrafficMonitorImportConfirm,
  TrafficMonitorImportDialog,
} from "./TrafficMonitorImportDialog";
import { formatBytes } from "./network";
import * as service from "./service";
import type { TrafficMonitorImportSummary } from "./types";

const preview: TrafficMonitorImportSummary = {
  days: 392,
  first_date: "2025-09-23",
  last_date: "2026-12-29",
  up_bytes: 1_219_926_728_704,
  down_bytes: 2_753_566_929_920,
  existing_days: 2,
};

function renderConfirm(
  overrides: Partial<Parameters<typeof TrafficMonitorImportConfirm>[0]> = {},
) {
  return renderToStaticMarkup(
    <TrafficMonitorImportConfirm
      preview={preview}
      busy={false}
      error=""
      onCancel={() => {}}
      onConfirm={() => {}}
      {...overrides}
    />,
  );
}

function renderBackup(overrides: Partial<BackupSettingsProps> = {}) {
  return renderToStaticMarkup(
    <BackupSettings
      report={null}
      busy={false}
      demo={false}
      onOpenExportBackup={() => {}}
      onChooseImport={() => {}}
      onOpenTodoExport={() => {}}
      onExportTodoJson={() => {}}
      onOpenTodoImport={() => {}}
      onOpenTodoRestore={() => {}}
      onOpenTrafficImport={() => {}}
      onExportNetworkTraffic={() => {}}
      {...overrides}
    />,
  );
}

describe("偏好设置的数据备份：网络流量", () => {
  it("在网络流量卡片中提供 TrafficMonitor 导入与两种导出", () => {
    const html = renderBackup();
    const titles =
      html.match(/<h3 class="backup-card-title">[\s\S]*?<\/h3>/g) ?? [];
    expect(titles.some((title) => title.includes("网络流量"))).toBe(true);
    expect(html).toContain("history_traffic.dat");
    expect(html).toContain("导出为 TrafficMonitor 兼容的 history_traffic.dat");
    expect(html).toContain("包含精确字节数的 CSV 表格");
    const buttons = html.match(/<button[\s\S]*?<\/button>/g) ?? [];
    for (const label of [
      "导入 TrafficMonitor",
      "导出 TrafficMonitor",
      "导出 CSV",
    ]) {
      const button = buttons.find((b) => b.includes(label));
      expect(button, label).toBeDefined();
      // 浏览器演示/预览不能访问桌面数据，三个按钮保持禁用。
      expect(button).toContain("disabled");
    }
  });

  it("导入对话框展示天数、日期范围、上下行合计与覆盖提示", () => {
    const html = renderToStaticMarkup(
      <TrafficMonitorImportDialog
        draft={{ text: "lines: 1\r\n2026/01/01 1/2\r\n", preview }}
        onCancel={() => {}}
        onImported={() => {}}
      />,
    );
    expect(html).toContain("导入 TrafficMonitor 历史流量");
    expect(html).toContain("<b>392</b>");
    expect(html).toContain("2025-09-23");
    expect(html).toContain("2026-12-29");
    expect(html).toContain(formatBytes(preview.down_bytes));
    expect(html).toContain(formatBytes(preview.up_bytes));
    expect(html).toContain("FlowDesk 已记录其中 2 天");
    expect(html).toContain("晚于今天的记录会被忽略");
    expect(html).toContain("确认导入");
    expect(html).toContain("取消");
    expect(html).not.toContain("NaN");
    expect(html).not.toContain("undefined");
  });

  it("没有重叠日期时改为直接写入提示", () => {
    const html = renderConfirm({ preview: { ...preview, existing_days: 0 } });
    expect(html).toContain("FlowDesk 尚未记录这些日期");
    expect(html).not.toContain("已记录其中");
  });

  it("导入中禁用按钮并展示错误信息", () => {
    const html = renderConfirm({ busy: true, error: "导入失败示例" });
    expect(html).toContain("正在导入…");
    expect(html).toContain('role="alert"');
    expect(html).toContain("导入失败示例");
    const buttons = html.match(
      /<button[^>]*class="(?:secondary|primary)-button"[^>]*>/g,
    );
    expect(buttons?.length).toBe(2);
    for (const button of buttons ?? []) expect(button).toContain("disabled");
  });

  it("浏览器预览不调用桌面导入与导出命令", async () => {
    await expect(service.readTrafficMonitorImport()).rejects.toThrow(
      "请在 Tauri 桌面端",
    );
    await expect(
      service.exportNetworkTraffic("trafficmonitor"),
    ).rejects.toThrow("请在 Tauri 桌面端");
    await expect(service.exportNetworkTraffic("csv")).rejects.toThrow(
      "请在 Tauri 桌面端",
    );
  });
});
