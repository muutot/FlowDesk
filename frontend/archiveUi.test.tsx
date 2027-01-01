import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import ArchiveSettings, { type ArchiveSettingsProps } from "./ArchiveSettings";
import ArchiveDialogs, {
  ArchivePreviewDialog,
  ArchiveRestoreReportDialog,
  RestorePointConfirmDialog,
} from "./ArchiveDialogs";
import type {
  ArchivePreview,
  ArchiveRestoreResult,
  RestorePointInfo,
} from "./types";

const point: RestorePointInfo = {
  id: "rp-20261231-080000000",
  kind: "archive",
  createdAt: "2026-12-31T08:00:00+08:00",
  createdAtMs: 1_798_675_200_000,
  reason: "before-restore",
  sizeBytes: 2048,
  dateRange: { start: "2026-12-01", end: "2026-12-31" },
};

const legacyPoint: RestorePointInfo = {
  id: "legacy-todo-snapshot",
  kind: "legacy-todo-snapshot",
  createdAt: "2026-12-30T21:00:00+08:00",
  createdAtMs: 1_798_635_600_000,
  reason: "todo-import-snapshot",
  sizeBytes: 512,
  dateRange: null,
};

function preview(overrides: Partial<ArchivePreview> = {}): ArchivePreview {
  return {
    format: "flowdesk-archive",
    formatVersion: 1,
    appVersion: "4.2.0",
    generatedAt: "2026-12-31T08:00:00+08:00",
    archiveBytes: 4096,
    secretsIncluded: false,
    dataDateRange: { start: "2026-12-01", end: "2026-12-31" },
    modules: [
      {
        name: "stats",
        file: "modules/stats.json",
        status: "ok",
        schemaVersion: 1,
        supportedSchemaVersion: 1,
        bytes: 1500,
        count: 12,
        dateRange: { start: "2026-12-01", end: "2026-12-31" },
        detail: "日统计 12 天",
      },
      {
        name: "todos",
        file: "modules/todos.json",
        status: "ok",
        schemaVersion: 10,
        supportedSchemaVersion: 10,
        bytes: 300,
        count: 4,
        dateRange: null,
        detail: null,
      },
    ],
    unknownModules: [],
    missingModules: ["panel_placement"],
    warnings: [
      "归档包含待办标题、会议内容与键鼠/前台统计明细，请妥善保管导出文件。",
      "WebView 本地偏好（筛选条件、我的今天、外观等）不在归档中，不会迁移。",
    ],
    compatible: true,
    blockedReason: null,
    ...overrides,
  };
}

function renderArchiveSettings(overrides: Partial<ArchiveSettingsProps> = {}) {
  return renderToStaticMarkup(
    <ArchiveSettings
      desktop
      busy={false}
      restorePoints={[point, legacyPoint]}
      restorePointsLoading={false}
      restorePointsError=""
      onExportArchive={() => {}}
      onChooseArchive={() => {}}
      onRestorePoint={() => {}}
      onRefreshRestorePoints={() => {}}
      {...overrides}
    />,
  );
}

describe("数据备份页的完整归档与恢复点", () => {
  it("说明敏感内容警告、不迁移范围与自动保留策略", () => {
    const html = renderArchiveSettings();
    expect(html).toContain("完整归档与恢复点");
    expect(html).toContain(".flowdesk-archive.zip");
    expect(html).toContain("API Token");
    expect(html).toContain("MongoDB 地址与密码");
    expect(html).toContain("同步端到端密码");
    expect(html).toContain("设备 ID");
    expect(html).toContain("归档包含待办标题与会议内容等敏感信息");
    expect(html).toContain("WebView");
    expect(html).toContain("已保存筛选、我的今天、外观");
    expect(html).toContain("最多保留最近 3 份");
    expect(html).not.toContain("undefined");
  });

  it("列出普通恢复点与旧版待办快照及时间、范围、大小和恢复动作", () => {
    const html = renderArchiveSettings();
    expect(html).toContain("恢复完整归档前");
    expect(html).toContain("2026-12-01 — 2026-12-31");
    expect(html).toContain("2.00 KB");
    expect(html).toContain("待办旧快照");
    expect(html).toContain("旧版待办快照");
    expect(html).toContain("恢复恢复点：恢复完整归档前");
    expect(html).toContain("恢复恢复点：待办旧快照");
    const buttons = html.match(
      /<button[^>]*aria-label="恢复恢复点：[^"]+"[^>]*>/g,
    );
    expect(buttons?.length).toBe(2);
    for (const button of buttons ?? []) {
      expect(button).not.toContain("disabled");
    }
  });

  it("桌面端按钮可用，浏览器预览全部禁用并解释原因", () => {
    const desktopHtml = renderArchiveSettings();
    const desktopButtons = desktopHtml.match(
      /<button[^>]*class="secondary-button"[^>]*>[\s\S]*?<\/button>/g,
    );
    expect(desktopButtons?.length).toBeGreaterThanOrEqual(5);
    for (const button of desktopButtons ?? []) {
      expect(button).not.toContain("disabled");
    }
    const browserHtml = renderArchiveSettings({
      desktop: false,
      restorePoints: [],
    });
    expect(browserHtml).toContain("恢复点仅在桌面端可用");
    expect(browserHtml).toContain("浏览器预览不会读取或写入本地数据");
    const browserButtons = browserHtml.match(
      /<button[^>]*class="secondary-button"[^>]*>/g,
    );
    expect(browserButtons?.length).toBe(3);
    for (const button of browserButtons ?? []) {
      expect(button).toContain("disabled");
    }
  });

  it("展示读取失败与空列表状态", () => {
    expect(
      renderArchiveSettings({ restorePoints: [], restorePointsError: "" }),
    ).toContain("暂无恢复点");
    expect(
      renderArchiveSettings({
        restorePoints: [],
        restorePointsError: "读取恢复点失败：磁盘错误",
      }),
    ).toContain("读取恢复点失败：磁盘错误");
    expect(renderArchiveSettings({ restorePointsLoading: true })).toContain(
      "正在读取恢复点",
    );
  });
});

describe("完整归档预览、恢复报告与恢复点确认", () => {
  it("预览展示版本、数据范围、模块计数与敏感内容警告，并允许确认", () => {
    const html = renderToStaticMarkup(
      <ArchivePreviewDialog
        draft={{ path: "D:\\backup\\flowdesk-archive.zip", preview: preview() }}
        busy={false}
        error=""
        onCancel={() => {}}
        onConfirm={() => {}}
      />,
    );
    expect(html).toContain("确认恢复完整归档");
    expect(html).toContain("flowdesk-archive v1");
    expect(html).toContain("4.2.0");
    expect(html).toContain("2026-12-01 — 2026-12-31");
    expect(html).toContain("4.00 KB");
    expect(html).toContain("不包含 Token、密码、设备 ID 与同步日志");
    expect(html).toContain("待办标题");
    expect(html).toContain("WebView");
    expect(html).toContain("键鼠统计");
    expect(html).toContain("结构 v1（本程序支持 v1）");
    expect(html).toContain("数量 12");
    expect(html).toContain("待办清单");
    expect(html).toContain("悬浮窗位置");
    expect(html).toContain("归档未包含的模块（保持现状）");
    expect(html).toContain("跨数据库并非单一事务");
    expect(html).not.toContain("undefined");
    const confirm = html.match(
      /<button[^>]*class="primary-button"[^>]*>[\s\S]*?<\/button>/,
    )?.[0];
    expect(confirm).toContain("确认恢复");
    expect(confirm).not.toContain("disabled");
  });

  it("版本过新或不兼容时阻止确认并展示原因", () => {
    const html = renderToStaticMarkup(
      <ArchivePreviewDialog
        draft={{
          path: "D:\\backup\\newer.zip",
          preview: preview({
            compatible: false,
            blockedReason: "键鼠统计模块结构版本 v2 高于本程序支持的 v1",
            modules: [
              {
                name: "stats",
                file: "modules/stats.json",
                status: "newer",
                schemaVersion: 2,
                supportedSchemaVersion: 1,
                bytes: 500,
                count: null,
                dateRange: null,
                detail: null,
              },
            ],
          }),
        }}
        busy={false}
        error="读取失败示例"
        onCancel={() => {}}
        onConfirm={() => {}}
      />,
    );
    expect(html).toContain("版本过新");
    expect(html).toContain("键鼠统计模块结构版本 v2 高于本程序支持的 v1");
    expect(html).toContain("读取失败示例");
    const confirm = html.match(
      /<button[^>]*class="primary-button"[^>]*>[\s\S]*?<\/button>/,
    )?.[0];
    expect(confirm).toContain("disabled");
  });

  it("恢复报告展示逐模块结果、恢复点与重启提示", () => {
    const result: ArchiveRestoreResult = {
      restoredAt: "2026-12-31T08:10:00+08:00",
      restorePoint: point,
      modules: [
        {
          name: "stats",
          status: "restored",
          detail: "统计已导入",
          error: null,
        },
        {
          name: "preferences",
          status: "failed",
          detail: null,
          error: "config.json 写入失败：只读",
        },
      ],
      skippedUnknown: ["future_module"],
      skippedMissing: ["panel_placement"],
      restartRequired: true,
      warnings: ["会议文件为空"],
      failedCount: 1,
    };
    const html = renderToStaticMarkup(
      <ArchiveRestoreReportDialog result={result} onClose={() => {}} />,
    );
    expect(html).toContain("归档恢复结果");
    expect(html).toContain("已恢复 1 个模块，1 个失败");
    expect(html).toContain("恢复前状态已保存为恢复点");
    expect(html).toContain("2.00 KB");
    expect(html).toContain("请重启 FlowDesk");
    expect(html).toContain("config.json 写入失败：只读");
    expect(html).toContain("有 1 个模块恢复失败");
    expect(html).toContain("future_module");
    expect(html).toContain("会议文件为空");
    expect(html).not.toContain("undefined");
  });

  it("旧版待办快照确认说明只替换待办清单", () => {
    const html = renderToStaticMarkup(
      <RestorePointConfirmDialog
        point={legacyPoint}
        busy={false}
        error=""
        onCancel={() => {}}
        onConfirm={() => {}}
      />,
    );
    expect(html).toContain("恢复这个恢复点？");
    expect(html).toContain("旧版待办快照");
    expect(html).toContain("只包含待办清单");
    expect(html).toContain("恢复前会自动再保存当前状态为新的恢复点");
    expect(html).toContain("待办旧快照");
  });

  it("ArchiveDialogs 按模态分发对应对话框", () => {
    const base = {
      draft: null,
      result: null,
      pendingRestorePoint: null,
      busy: false,
      previewError: "",
      restorePointError: "",
      onClose: () => {},
      onConfirmRestore: () => {},
      onConfirmRestorePoint: () => {},
    };
    expect(
      renderToStaticMarkup(<ArchiveDialogs modal={null} {...base} />),
    ).toBe("");
    const previewHtml = renderToStaticMarkup(
      <ArchiveDialogs
        modal="archive-preview"
        {...base}
        draft={{ path: "C:\\archive.zip", preview: preview() }}
      />,
    );
    expect(previewHtml).toContain("确认恢复完整归档");
    const pointHtml = renderToStaticMarkup(
      <ArchiveDialogs
        modal="restore-point"
        {...base}
        pendingRestorePoint={point}
      />,
    );
    expect(pointHtml).toContain("恢复这个恢复点？");
  });
});
