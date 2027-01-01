import { describe, expect, it } from "vitest";
import {
  archiveModuleLabel,
  archiveModuleStatusLabel,
  archiveReasonLabel,
  archiveRestoreSummary,
  formatArchiveDateRange,
  formatRestorePointTime,
} from "./archive";
import * as service from "./service";

describe("完整归档辅助函数", () => {
  it("映射模块名、状态与恢复点来源，未知值原样回退", () => {
    expect(archiveModuleLabel("todos")).toBe("待办清单");
    expect(archiveModuleLabel("foreground_hourly")).toBe("前台小时时长");
    expect(archiveModuleLabel("foreground_segments")).toBe("前台区段");
    expect(archiveModuleLabel("future_module")).toBe("future_module");
    expect(archiveModuleLabel("")).toBe("未知模块");

    expect(archiveModuleStatusLabel("ok")).toBe("可恢复");
    expect(archiveModuleStatusLabel("newer")).toBe("版本过新");
    expect(archiveModuleStatusLabel("odd")).toBe("odd");

    expect(archiveReasonLabel("before-restore")).toBe("恢复完整归档前");
    expect(archiveReasonLabel("todo-import-snapshot")).toBe("待办旧快照");
    expect(archiveReasonLabel("custom-reason")).toBe("custom-reason");
    expect(archiveReasonLabel("")).toBe("自动恢复点");
  });

  it("格式化日期范围与恢复点时间并可安全回退", () => {
    expect(formatArchiveDateRange(null)).toBe("无日期范围");
    expect(
      formatArchiveDateRange({ start: "2026-12-01", end: "2026-12-01" }),
    ).toBe("2026-12-01");
    expect(
      formatArchiveDateRange({ start: "2026-12-01", end: "2026-12-31" }),
    ).toBe("2026-12-01 — 2026-12-31");
    expect(
      formatRestorePointTime({
        createdAt: "2026-12-31T08:00:00+08:00",
        createdAtMs: 0,
      }),
    ).toBe("2026-12-31T08:00:00+08:00");
    expect(formatRestorePointTime({ createdAt: "", createdAtMs: 0 })).toBe(
      "未知时间",
    );
    expect(
      formatRestorePointTime({
        createdAt: "ignored",
        createdAtMs: Date.UTC(2026, 11, 31, 0, 0, 0),
      }),
    ).not.toBe("Invalid Date");
  });

  it("汇总恢复结果并区分失败模块", () => {
    expect(
      archiveRestoreSummary({
        modules: [
          { name: "todos", status: "restored", detail: null, error: null },
        ],
        failedCount: 0,
      }),
    ).toBe("已恢复 1 个模块");
    expect(
      archiveRestoreSummary({
        modules: [
          { name: "todos", status: "restored", detail: null, error: null },
          { name: "stats", status: "failed", detail: null, error: "坏了" },
        ],
        failedCount: 1,
      }),
    ).toBe("已恢复 1 个模块，1 个失败");
    expect(archiveRestoreSummary({ modules: [], failedCount: 0 })).toBe(
      "未恢复任何模块",
    );
  });

  it("生成带日期的归档默认文件名", () => {
    expect(service.archiveFileName(new Date("2026-12-31T12:00:00.000Z"))).toBe(
      "flowdesk-archive-2026-12-31.flowdesk-archive.zip",
    );
  });
});

describe("完整归档服务在浏览器预览中安全降级", () => {
  it("列表返回空数组，写入与恢复操作明确提示仅桌面端可用", async () => {
    expect(await service.listRestorePoints()).toEqual([]);
    for (const call of [
      () => service.exportArchive(),
      () => service.exportArchiveTo("archive.zip"),
      () => service.previewArchiveFile("archive.zip"),
      () => service.chooseArchivePreview(),
      () => service.restoreArchiveFile("archive.zip"),
      () => service.restoreRestorePoint("rp-1"),
    ]) {
      await expect(call()).rejects.toThrow("完整归档仅在 FlowDesk 桌面端可用");
    }
  });
});
