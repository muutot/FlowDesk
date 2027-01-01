import { describe, expect, it } from "vitest";
import fs from "node:fs";
import { readRustModule } from "./rustModule.mjs";
import { readModuleSources } from "./sourceFiles.mjs";
import { appSource } from "./appSource.mjs";

const read = (relative) =>
  fs.readFileSync(new URL(relative, import.meta.url), "utf8");

const timelineRs = readRustModule(
  new URL("../src/timeline.rs", import.meta.url),
);
const timelineApi = read("../src/runtime/timeline_api.rs");
const archiveRs = readRustModule(
  new URL("../src/runtime/archive.rs", import.meta.url),
);
const foregroundStore = readRustModule(
  new URL("../capture/src/foreground_time/store.rs", import.meta.url),
);
const configRs = read("../src/config.rs");
const runtimeConfig = read("../src/runtime/config.rs");
const libRs = read("../src/lib.rs");
const runtimeRs = read("../src/runtime.rs");
const commandRs = read("../src-tauri/src/commands/timeline.rs");
const appRs = read("../src-tauri/src/app.rs");
const commandsMod = read("../src-tauri/src/commands/mod.rs");
const capability = read("../src-tauri/capabilities/default.json");
const service = readModuleSources(new URL("./service.ts", import.meta.url));
const timelineService = read("./service/timeline.ts");
const demoTimeline = read("./service/demo/timeline.ts");
const filesService = read("./service/files.ts");
const types = read("./types.ts");
const app = appSource;
const navigation = read("./navigation.ts");
const pageHeading = read("./PageHeading.tsx");
const mainTsx = read("./main.tsx");
const dayTimeline = read("./dayTimeline.ts");
const dayTimelinePage = read("./DayTimelinePage.tsx");
const dailyReport = read("./dailyReport.ts");
const dailyReportPng = read("./dailyReportPng.ts");
const dailyReportCard = read("./DailyReportCard.tsx");
const configTs = read("./config.ts");
const configTsx = read("./ConfigSettings.tsx");
const archiveTs = read("./archive.ts");
const smoke = read("./smokeTest.ts");
const css = read("./timeline.css");

describe("一日时间线与本地日报卡接线", () => {
  it("后端提供前台区段存储、保留配置与时间线纯聚合模块", () => {
    expect(libRs).toContain("pub mod timeline;");
    expect(runtimeRs).toContain("mod timeline_api;");
    expect(timelineRs).toContain("pub struct DayTimeline");
    expect(timelineRs).toContain("pub struct DailyReportData");
    expect(timelineRs).toContain("pub struct DayOverview");
    expect(timelineRs).toContain("GRANULARITY_SEGMENTS");
    expect(timelineRs).toContain("GRANULARITY_HOURLY");
    expect(timelineRs).toContain("aggregate_only");
    expect(timelineRs).toContain("pub fn build_day_overview");
    expect(timelineApi).toContain("pub fn day_overview(");
    expect(timelineApi).toContain("pending_in_range");
    expect(timelineApi).toContain("segments_for_day");
    expect(timelineApi).toContain("hourly_for_day");

    expect(foregroundStore).toContain(
      "CREATE TABLE IF NOT EXISTS foreground_segments",
    );
    expect(foregroundStore).toContain("configure_segments");
    expect(foregroundStore).toContain("snapshot_segments");
    expect(foregroundStore).toContain("replace_segments");
    expect(foregroundStore).toContain("validate_segments");
    // Restoring hourly-only days must clear stale precise segments.
    expect(foregroundStore).toContain(
      "DELETE FROM foreground_segments WHERE local_date=?1",
    );

    expect(configRs).toContain(
      "pub foreground_segments: ForegroundSegmentsConfig",
    );
    expect(configRs).toContain("keep_days: 180");
    expect(runtimeConfig).toContain(
      "foreground_segments.keep_days 必须在 1–36500 天之间",
    );
  });

  it("归档包含 foreground_segments v1，兼容旧归档与未来版本", () => {
    expect(archiveRs).toContain('("foreground_segments", 1)');
    expect(archiveRs).toContain("modules/foreground-segments.json");
    expect(archiveRs).toContain("parse_foreground_segments_module");
    expect(archiveRs).toContain("ForegroundSegments(rows)");
    expect(archiveRs).toContain("snapshot_segments");
    expect(archiveRs).toContain("replace_segments(rows)");
    expect(archiveRs).toContain("validate_segments(&file.rows)");
    expect(archiveRs).toContain("当前程序仅支持 v1");
    expect(archiveRs).toContain("前台区段记录版本较新");
    expect(archiveRs).not.toContain("foreground_segments.keep_days");
    expect(archiveTs).toContain('foreground_segments: "前台区段"');
  });

  it("get_day_overview IPC 已注册，服务层区分桌面端与演示模式", () => {
    expect(commandRs).toContain("pub(crate) async fn get_day_overview(");
    expect(commandRs).toContain("rt.day_overview(&date, &items, &meetings)");
    expect(appRs).toContain("commands::timeline::get_day_overview");
    expect(commandsMod).toContain("pub(crate) mod timeline;");
    expect(timelineService).toContain(
      'invoke<DayOverview>("get_day_overview", { date })',
    );
    expect(timelineService).toContain(
      "if (demo) return demoDayOverview(date);",
    );
    expect(timelineService).toContain(
      "一日时间线需要 FlowDesk 桌面端；浏览器预览请打开演示模式。",
    );
    expect(demoTimeline).toContain("export function demoDayOverview");
    expect(demoTimeline).toContain('legacy ? "hourly" : "segments"');
    expect(demoTimeline).toContain("aggregateOnly: legacy");
    expect(service).toContain(
      'export { getDayOverview } from "./service/timeline";',
    );
    expect(service).toContain("exportReportPng");
    expect(service).toContain("copyText");
    expect(types).toContain("export type DayOverview");
    expect(types).toContain("export type DayTimeline");
    expect(types).toContain("export type DailyReportData");
  });

  it("时间线与日报页面接入导航，且不新增轮询、网络请求或原生 title", () => {
    expect(navigation).toContain('id: "timeline"');
    expect(navigation).toContain('label: "一日时间线"');
    expect(pageHeading).toContain('page === "timeline"');
    expect(mainTsx).toContain('import "./timeline.css";');
    expect(app).toContain('import DayTimelinePage from "./DayTimelinePage";');
    expect(app).toContain('page === "timeline" ? (');
    expect(app).toContain("<DayTimelinePage");
    expect(app).toContain('onOpenApps={() => setPage("apps")}');
    // Timeline spans the full day band, so the range selector stays hidden.
    expect(app).toContain('page !== "timeline"');
    expect(app).toContain('page !== "foreground"');

    for (const source of [
      dayTimelinePage,
      dailyReportCard,
      dailyReport,
      dailyReportPng,
      dayTimeline,
      demoTimeline,
    ]) {
      expect(source).not.toContain("setInterval");
      expect(source).not.toContain("setTimeout");
      expect(source).not.toContain("requestAnimationFrame");
      expect(source).not.toContain("fetch(");
      expect(source).not.toContain("XMLHttpRequest");
      expect(source).not.toContain("WebSocket");
      expect(source).not.toContain("EventSource");
    }
    // Requests are cancelled on date change/unmount so stale days cannot win.
    expect(dayTimelinePage).toContain("let cancelled = false;");
    expect(dayTimelinePage).toContain("if (cancelled) return;");
    expect(dayTimelinePage).toContain("cancelled = true;");
    expect(dayTimelinePage).toContain("setOverview(null)");
    expect(dayTimelinePage).toContain("key={overview.timeline.date}");
  });

  it("页面文案与口径独立，旧日期显示仅聚合提示，网络卡不伪造时间位置", () => {
    expect(dayTimelinePage).toContain("仅聚合数据，无前台区段");
    expect(dayTimelinePage).toContain("页面按小时粒度展示，不反推历史分钟精度");
    expect(dayTimelinePage).toContain("前台（含无操作）");
    expect(dayTimelinePage).toContain("输入活跃");
    expect(dayTimelinePage).toContain("任务会话（用户声明）");
    expect(dayTimelinePage).toContain("不合成单一“生产力”数字");
    expect(dayTimelinePage).toContain("只有每日上下行总量摘要，不伪造时间位置");
    expect(dayTimelinePage).toContain('className="tl-network-card"');
    expect(dailyReport).toContain("无 AI · 无网络请求");
    expect(dailyReport).toContain("数据不足");
    expect(dailyReport).toContain("三个时间口径相互独立");
    expect(dailyReport).toContain("hideAppNames");
    expect(dailyReport).toContain("应用 ${index + 1}");
    expect(dailyReport).toContain("本地确定性模板");
    expect(dayTimeline).toContain("精确前台区段");
    expect(dayTimeline).toContain("小时粒度（仅聚合）");
  });

  it("日报卡隐藏与导出只使用可见布局，PNG 固定 1080px 并本地绘制", () => {
    expect(dailyReportCard).toContain("隐藏应用名称");
    expect(dailyReportCard).toContain("逐项隐藏");
    expect(dailyReportCard).toContain("恢复全部显示");
    expect(dailyReportCard).toContain("复制 Markdown");
    expect(dailyReportCard).toContain("复制文本");
    expect(dailyReportCard).toContain("导出 1080px PNG");
    expect(dailyReportCard).toContain("renderReportPngBytes(layout)");
    expect(dailyReportCard).toContain("exportReportPng(");
    expect(dailyReportCard).toContain("只包含当前可见项");
    expect(dailyReportPng).toContain("DAILY_REPORT_PNG_WIDTH = 1080");
    expect(dailyReportPng).toContain("export function buildReportPngModel(");
    expect(dailyReportPng).toContain("export function drawReportPng(");
    expect(dailyReportPng).toContain(
      "由 FlowDesk 本机生成 · 无 AI · 无网络请求",
    );
    expect(dailyReportPng).toContain("不含窗口标题或路径");
    expect(filesService).toContain("writeFile(file, bytes)");
    expect(filesService).toContain('"image/png"');
    expect(filesService).toContain("downloadBytes");
    expect(capability).toContain("fs:allow-write-file");
  });

  it("高级配置、归档标签与桌面冒烟覆盖前台区段配置与时间线", () => {
    expect(configTs).toContain("foregroundSegmentsKeepDays");
    expect(configTs).toContain("前台区段保留天数需为 1–36500 的整数");
    expect(configTsx).toContain('configKey="foreground_segments.keep_days"');
    expect(configTsx).toContain("前台区段保留天数");
    expect(archiveTs).toContain("foreground_segments");
    expect(smoke).toContain("foreground_segments");
    expect(smoke).toContain("getDayOverview");
    expect(smoke).toContain("previousSevenDays.length === 7");
    expect(smoke).toContain("timelineSmokeOk");
    expect(smoke).toContain("timeline: {");
    expect(css).toContain(".tl-track");
    expect(css).toContain(".report-preview");
  });
});
