import { describe, expect, it } from "vitest";
import fs from "node:fs";
import { readRustModule, readRustTree } from "./rustModule.mjs";
import { appSource as app } from "./appSource.mjs";

const read = (relative) =>
  fs.readFileSync(new URL(relative, import.meta.url), "utf8");

const main = readRustTree(new URL("../src-tauri/src/", import.meta.url));
const uiEvents = read("../src-tauri/src/ui_events.rs");
const runtime = readRustModule(
  new URL("../src/" + "run" + "time.rs", import.meta.url),
);
const api = readRustModule(new URL("../src/api.rs", import.meta.url));
const monitor = readRustModule(
  new URL("../capture/src/network_monitor.rs", import.meta.url),
);
const config = read("../src/config.rs");
const lib = read("../src/lib.rs");
const service = read("./service/network.ts");
const files = read("./service/files.ts");
const useLive = read("./useNetworkLive.ts");
const useReport = read("./useNetworkReport.ts");
const mainTsx = read("./main.tsx");
const floating = read("./FloatingOverview.tsx");
const page = read("./NetworkPage.tsx");
const backup = read("./BackupSettings.tsx");
const trafficDialog = read("./TrafficMonitorImportDialog.tsx");
const css = read("./network.css");
const cargo = read("../Cargo.toml");

describe("网络流量 IPC 与事件接线", () => {
  it("Rust 命令存在并在 generate_handler! 注册", () => {
    expect(main).toContain("async fn get_network_report(");
    expect(main).toContain("async fn set_network_selection(");
    expect(main).toContain("async fn set_network_live(");
    expect(main).toContain("async fn set_network_budget(");
    expect(main).toContain("async fn reset_network_budget_alerts(");
    expect(main).toContain("rt.network_report(&start, &end)");
    expect(main).toContain("rt.set_network_selection(&mode, adapter)");
    expect(main).toContain("rt.set_network_budget(");
    expect(main).toContain("rt.reset_network_budget_alerts()");
    const handlers = main.slice(
      main.indexOf("generate_handler!["),
      main.indexOf("])", main.indexOf("generate_handler![")),
    );
    for (const command of [
      "get_network_report",
      "set_network_selection",
      "set_network_budget",
      "reset_network_budget_alerts",
      "set_network_live",
    ]) {
      expect(handlers).toContain(command);
    }
  });

  it("TrafficMonitor 导入与导出命令存在、注册，并在设置中经桌面端 invoke", () => {
    expect(main).toContain("async fn preview_traffic_monitor_import(");
    expect(main).toContain("async fn import_traffic_monitor_history(");
    expect(main).toContain("async fn export_network_traffic(");
    expect(main).toContain("rt.preview_traffic_monitor_import(&text)");
    expect(main).toContain("rt.import_traffic_monitor_history(&text)");
    expect(main).toContain("rt.export_network_traffic(&format)");
    const handlers = main.slice(
      main.indexOf("generate_handler!["),
      main.indexOf("])", main.indexOf("generate_handler![")),
    );
    for (const command of [
      "preview_traffic_monitor_import",
      "import_traffic_monitor_history",
      "export_network_traffic",
    ]) {
      expect(handlers).toContain(command);
    }
    expect(monitor).toContain("pub fn parse_traffic_monitor_history(");
    expect(monitor).toContain("pub fn format_traffic_monitor_history(");
    expect(monitor).toContain("pub struct TrafficMonitorImportSummary");
    expect(runtime).toContain("pub fn preview_traffic_monitor_import(");
    expect(runtime).toContain("pub fn import_traffic_monitor_history(");
    expect(runtime).toContain(
      "pub fn export_network_traffic(&self, format: &str)",
    );
    expect(runtime).toContain("parse_traffic_monitor_history(text, &today)");
    expect(runtime).toContain(
      "self.network.import_backup(&rows, ImportMode::Overwrite)",
    );
    expect(runtime).toContain("self.network.snapshot()?");
    expect(service).toContain(
      'invoke("preview_traffic_monitor_import", { text })',
    );
    expect(service).toContain(
      'invoke("import_traffic_monitor_history", { text })',
    );
    expect(service).toContain(
      'invoke<string>("export_network_traffic", { format })',
    );
    expect(service).toContain(
      "export async function readTrafficMonitorImport(",
    );
    expect(service).toContain("export async function exportNetworkTraffic(");
    expect(files).toContain(
      "export async function selectTrafficMonitorHistory(",
    );
    expect(files).toContain('extensions: ["dat"]');
    // 导入/导出入口位于偏好设置「数据备份」，不再出现在网络流量页面。
    expect(page).not.toContain("TrafficMonitorImportDialog");
    expect(page).not.toContain("service.selectTrafficMonitorHistory()");
    expect(page).not.toContain("导入 TrafficMonitor");
    expect(page).toContain("偏好设置 → 数据备份");
    expect(backup).toContain("onOpenTrafficImport");
    expect(backup).toContain("onExportNetworkTraffic");
    expect(backup).toContain("导入 TrafficMonitor");
    expect(backup).toContain("导出 TrafficMonitor");
    expect(backup).toContain("导出 CSV");
    expect(trafficDialog).toContain(
      "service.importTrafficMonitorHistory(draft.text)",
    );
    expect(trafficDialog).toContain("确认导入");
    expect(app).toContain("service.readTrafficMonitorImport()");
    expect(app).toContain('setModal("traffic-import")');
    expect(app).toContain("TrafficMonitorImportDialog");
    expect(app).toContain("service.exportNetworkTraffic(format)");
    expect(app).toContain("onOpenTrafficImport: openTrafficImport");
    expect(app).toContain("onExportNetworkTraffic: exportNetworkTraffic");
    expect(app).toContain("已导入 ${summary.days} 天 TrafficMonitor 历史流量");
  });

  it("ui_events 按窗口可见性订阅 network-live 并释放", () => {
    expect(uiEvents).toContain("set_network_live");
    expect(uiEvents).toContain("wants_network");
    expect(uiEvents).toContain("rt.network.subscribe_live()");
    expect(uiEvents).toContain('window.emit("network-live"');
    expect(uiEvents).toContain("rt.network.wake();");
    expect(uiEvents).toContain("sub.network.take()");
    expect(uiEvents).toContain("task.abort()");
  });

  it("前端 service 只在桌面端 invoke，演示模式走合成数据", () => {
    const reportFn = service.slice(
      service.indexOf("export async function getNetworkReport"),
      service.indexOf("export async function setNetworkSelection"),
    );
    expect(reportFn).toContain('invoke("get_network_report", { start, end })');
    expect(reportFn).toMatch(/if \(demo\)\s*return demoNetworkReport\(/);
    expect(reportFn).toContain("demoNetworkBudget");
    expect(reportFn).toContain("demoBudgetResetCycle");
    expect(reportFn).toContain("if (!desktop)");
    const selectionFn = service.slice(
      service.indexOf("export async function setNetworkSelection"),
      service.indexOf("export async function setNetworkLive"),
    );
    expect(selectionFn).toContain(
      'invoke("set_network_selection", { mode, adapter })',
    );
    expect(selectionFn).toContain("demoNetworkSelection");
    const liveFn = service.slice(
      service.indexOf("export async function setNetworkLive"),
      service.indexOf("export async function setNetworkLive") + 200,
    );
    expect(liveFn).toContain('invoke("set_network_live", { enabled })');
    expect(liveFn).toContain("if (desktop)");
  });

  it("月度预算设置与提醒重置走同一 IPC 并在演示模式更新本地状态", () => {
    const budgetFn = service.slice(
      service.indexOf("export async function setNetworkBudget"),
      service.indexOf("export async function resetNetworkBudgetAlerts"),
    );
    expect(budgetFn).toContain('invoke("set_network_budget", {');
    expect(budgetFn).toContain("enabled: settings.enabled");
    expect(budgetFn).toContain("limitBytes: settings.limit_bytes");
    expect(budgetFn).toContain("cycleStartDay: settings.cycle_start_day");
    expect(budgetFn).toContain("basis: settings.basis");
    expect(budgetFn).toContain("forecastMode: settings.forecast_mode");
    expect(budgetFn).toContain("demoNetworkBudget");
    const resetFn = service.slice(
      service.indexOf("export async function resetNetworkBudgetAlerts"),
      service.indexOf("export async function setNetworkLive"),
    );
    expect(resetFn).toContain('invoke("reset_network_budget_alerts")');
    expect(resetFn).toContain("demoBudgetResetCycle");
    // 预算状态由采样器随流量更新评估，不新增线程或定时器。
    expect(monitor).toContain("pub fn set_budget(");
    expect(monitor).toContain("pub fn reset_budget_alerts(");
    expect(monitor).toContain("pub fn budget_status(&self)");
    expect(monitor).toContain("pub type NetworkBudgetObserver");
    expect(monitor).toContain("fn evaluate_budget_locked(");
    expect(monitor).toContain("budget_tick_triggered(");
    expect(monitor).toContain("evaluate_budget(");
    expect(monitor).not.toContain("budget_timer");
    expect(runtime).toContain("pub fn set_network_budget(");
    expect(runtime).toContain("pub fn reset_network_budget_alerts(&self)");
    // 保存设置先原子落盘再更新内存，失败不改变配置。
    expect(monitor).toContain(
      "save_settings(&self.settings_path, &persisted)?;",
    );
    expect(monitor).toContain("budget_alerts");
  });

  it("桌面端预算通知复用提醒开关、托盘显示进度并随事件刷新", () => {
    expect(main).toContain("mod network_budget;");
    expect(main).toContain("pub(crate) fn deliver_event_notifications(");
    expect(main).toContain("reminders::deliver_toast");
    expect(main).toContain("ReminderState");
    expect(main).toContain("set_budget_observer(");
    expect(main).toContain("tray_for_budget.update_budget(");
    expect(main).toContain("network_budget::deliver_event_notifications(");
    expect(main).toContain("月度流量预算");
    expect(main).toContain(" · 流量 {}%");
    expect(main).toContain("FlowDesk · 网络流量已用 {threshold}%");
    expect(main).toContain("FlowDesk · 网络流量已达月度预算");
    expect(main).toContain("FlowDesk · 预计超出月度预算");
  });

  it("实时事件订阅对可见性做门控并在卸载时退订", () => {
    expect(useLive).toContain("const desktop = isTauri();");
    expect(useLive).toContain('invoke<void>("set_network_live"');
    expect(useLive).toContain('listen<NetworkLive>("network-live"');
    expect(useLive).toContain("setEnabled(!document.hidden)");
    expect(useLive).toContain("visibilitychange");
    expect(useLive).toContain("off?.();");
    expect(useLive).toContain("if (ready) setEnabled(false);");
  });

  it("历史报告钩子跳过隐藏窗口并限流普通刷新", () => {
    expect(useReport).toContain("ORDINARY_REFRESH_MS = 15_000");
    expect(useReport).toContain("if (!demo && document.hidden) return;");
    expect(useReport).toContain('listen("stats-changed"');
    expect(useReport).toContain("ordinary.schedule()");
    expect(useReport).toContain("ordinary.cancel()");
    expect(useReport).not.toContain("setInterval");
    expect(useReport).toContain("networkReportLoadStarted");
    expect(useReport).toContain("networkReportResolved");
    expect(useReport).toContain("networkReportRejected");
    expect(useReport).toContain("networkReportSnapshotFor");
  });
});

describe("网络流量桌面接线", () => {
  it("runtime 启动采样、恢复/暂停唤醒、退出收尾并纳入备份导入", () => {
    expect(lib).toMatch(
      /pub use flowdesk_capture::\{[\s\S]*\bnetwork_monitor\b/,
    );
    expect(runtime).toContain("NetworkMonitor::new(");
    expect(runtime).toContain('db_dir.join("network.sqlite")');
    expect(runtime).toContain('data_dir.join("network-settings.json")');
    expect(runtime).toContain("self.network.flush()?");
    expect(runtime).toContain("self.network.finish()");
    expect(runtime).toContain("self.network.wake();");
    expect(runtime).toContain(
      "let network_pending = self.network.has_pending();",
    );
    expect(runtime).toContain("let network = self.network.snapshot()?;");
    expect(runtime).toMatch(/self\.network\s*\.import_backup\(net, mode\)/);
    expect(runtime).toMatch(/journal\.is_done\("network"\)|"network",\s*mode/);
    expect(runtime).toContain("self.network.wake();");
  });

  it("HTTP API 暴露 /api/network 并校验日期", () => {
    expect(api).toContain('.route("/api/network", get(get_network))');
    expect(api).toContain("async fn get_network(");
    expect(api).toContain("runtime.network_report(&start, &end)");
  });

  it("采样器遵守低频托盘与可见时 1 秒的节奏", () => {
    expect(monitor).toContain("pub const SLOW_SAMPLE_MS: u64 = 5_000;");
    expect(monitor).toContain("pub const FAST_SAMPLE_MS: u64 = 1_000;");
    expect(monitor).toContain("pub const FLUSH_INTERVAL_MS: u64 = 30_000;");
    expect(monitor).toContain("pub const MAX_RATE_GAP_MS: u64 = 60_000;");
    expect(monitor).toContain("pub const AUTO_RESELECT_MS: u64 = 30_000;");
    expect(monitor).toContain("live_tx.receiver_count() > 0");
    expect(monitor).toContain("fn same_live_state(");
    expect(monitor).toContain("send_if_modified(");
    expect(monitor).toContain("FreeMibTable(");
    expect(monitor).toContain("GetIfTable2(&mut table)");
    expect(monitor).toContain("NIIF_FILTER_INTERFACE");
    expect(monitor).toContain("IF_TYPE_SOFTWARE_LOOPBACK");
    expect(monitor).toContain("WITHOUT ROWID");
    expect(monitor).toContain("verify_writable");
    // 隐私约束：模块不读取连接内容，也不依赖任何抓包/网络请求库。
    expect(monitor).not.toContain("reqwest");
    expect(monitor).not.toContain("pcap");
  });

  it("配置默认开启网络流量采集且旧配置可反序列化", () => {
    expect(config).toContain("pub struct NetworkConfig");
    expect(config).toContain("#[serde(default)]");
    expect(config).toContain("Self { enabled: true }");
    expect(config).toContain(
      "network_is_enabled_by_default_and_can_be_disabled",
    );
  });

  it("Cargo 启用 IP Helper 与 NDIS 绑定", () => {
    expect(cargo).toContain('"Win32_NetworkManagement_IpHelper"');
    expect(cargo).toContain('"Win32_NetworkManagement_Ndis"');
  });
});

describe("网络流量界面接线", () => {
  it("App 注册网络流量导航、独立页面分支与总览卡片", () => {
    expect(app).toContain(
      '{ id: "network", label: "网络流量", en: "Network traffic", icon: Network }',
    );
    expect(app).toContain('import NetworkPage from "./NetworkPage";');
    expect(app).toContain(
      'import { NetworkOverviewCard } from "./NetworkPage";',
    );
    expect(app).toContain(
      'import { useNetworkReport } from "./useNetworkReport";',
    );
    expect(app).toContain("} = useNetworkReport(range, demo);");
    expect(app).toContain("<NetworkPage");
    const networkPageProps = app.slice(
      app.indexOf("<NetworkPage"),
      app.indexOf("/>", app.indexOf("<NetworkPage")),
    );
    expect(networkPageProps).toContain("rangePreset={range.preset}");
    expect(app).toContain("<NetworkOverviewCard");
    expect(app).toContain('onOpenNetwork={() => setPage("network")}');
    expect(app).toContain("onOpen={onOpenNetwork}");
    expect(app).toContain("onRefresh={refreshAll}");
    expect(app).toContain("onClick={onRefresh}");
    // 悬浮总览模式也携带网络报表并共享同一刷新入口。
    const networkHookAt = app.indexOf("useNetworkReport(range, demo)");
    const panelEarlyReturnAt = app.lastIndexOf("if (panelMode)");
    expect(networkHookAt).toBeGreaterThan(-1);
    expect(panelEarlyReturnAt).toBeGreaterThan(networkHookAt);
    const pageBranchAt = app.indexOf('page === "network" ?');
    const loadingGateAt = app.indexOf("loading && !report ?");
    expect(pageBranchAt).toBeGreaterThan(-1);
    expect(loadingGateAt).toBeGreaterThan(pageBranchAt);
    // 网络流量页继续使用全局时段选择条。
    expect(app).toMatch(
      /page !== "settings" &&\s*page !== "foreground" &&\s*page !== "todos" &&\s*page !== "timeline"/,
    );
  });

  it("样式入口、悬浮总览与页面共享格式化与实时叠加", () => {
    expect(mainTsx).toContain('import "./network.css";');
    expect(floating).toContain("useNetworkLive(!demo)");
    expect(floating).toContain("withLiveToday(networkReport, networkLive)");
    expect(floating).toContain("floating-net-section");
    expect(floating).toContain("network.range_down_bytes");
    expect(floating).toContain("network.range_up_bytes");
    expect(floating).toContain("formatRate(");
    expect(floating).toContain("formatBytes(");
    expect(page).toContain("useNetworkLive(!demo)");
    expect(page).toContain(
      "withLiveToday(report, liveFromHook ?? report.live)",
    );
    expect(page).toContain("const report = error ? null : fetchedReport;");
    expect(page).toContain("networkChartDays(report, null)");
    expect(page).toContain("networkTableDays(report, null)");
    expect(page).toContain("overlayNetworkChartToday(");
    expect(page).toContain("overlayNetworkTableToday(");
    expect(page).toContain("networkLiveTotals(");
    expect(page).toContain("const TrafficTrendPanel = memo(");
    // 历史日序列与明细只随报告/范围变化，不依赖每秒变化的 live。
    expect(page).toMatch(
      /networkChartDays\(report, null\)[\s\S]{0,120}\[report, overYear\]/,
    );
    expect(page).toMatch(
      /networkTableDays\(report, null\)[\s\S]{0,120}\[report, overYear\]/,
    );
    expect(page).toContain("networkStatusLabel(");
    expect(page).toContain("service.setNetworkSelection(");
    expect(page).toContain("presetLabel(rangePreset)");
    expect(page).toContain("net-summary-card");
    expect(page).not.toContain("net-stat-grid");
    expect(page).toContain("network-settings.json");
  });

  it("悬浮总览网络区块沿用其他区块的无卡片分隔布局", () => {
    const styles = read("./styles.css");
    const rules = [...styles.matchAll(/([^{}]+)\{([^{}]*)\}/g)];
    const hasRule = (selector, declaration) =>
      rules.some(
        ([, selectors, body]) =>
          selectors.includes(selector) && body.includes(declaration),
      );
    expect(hasRule(".floating-net-section", "border: 0 !important")).toBe(true);
    expect(hasRule(".floating-net-section", "padding: 9px 1px 0")).toBe(true);
    expect(hasRule(".floating-net-section", "border-top:")).toBe(true);
  });

  it("悬浮总览网络流量合计在整行左右分散对齐", () => {
    const totals =
      css.match(/\.floating-panel \.floating-net-totals\s*\{([^}]*)\}/)?.[1] ??
      "";
    expect(totals).toContain("display: flex");
    expect(totals).toContain("flex-wrap: wrap");
    expect(totals).toContain("justify-content: space-between");
  });

  it("第一排实时网速与汇总卡片排成四列，第二排汇总样式已移除", () => {
    const grid = css.match(/\.net-live-grid\s*\{([^}]*)\}/)?.[1] ?? "";
    expect(grid).toContain("repeat(2, minmax(0, 1fr))");
    expect(grid).toContain("repeat(2, minmax(0, 1.15fr))");
    expect(css).not.toContain(".net-stat-grid");
    expect(css).not.toContain(".net-today-card");
  });

  it("网卡选择控件与面板标题共行：放进面板头部 action 并去掉单独行的下边距", () => {
    const headingRule =
      css.match(/\.net-adapter-panel \.panel-heading\s*\{([^}]*)\}/)?.[1] ?? "";
    expect(headingRule).toContain("align-items: center");
    const control = css.match(/\.net-adapter-control\s*\{([^}]*)\}/)?.[1] ?? "";
    expect(control).toContain("display: flex");
    expect(control).toContain("flex-wrap: wrap");
    expect(control).toContain("justify-content: flex-end");
    // 标题行放不下时整组换到下一行：margin-left:auto 让控件仍贴住面板右侧。
    expect(control).toContain("margin-left: auto");
    expect(control).not.toMatch(/margin-bottom:\s*[1-9]/);
    const panel = page.indexOf('title="网卡选择"');
    expect(panel).toBeGreaterThan(-1);
    const action = page.indexOf("action={", panel);
    const controlAt = page.indexOf("net-adapter-control", panel);
    expect(action).toBeGreaterThan(panel);
    expect(controlAt).toBeGreaterThan(action);
  });

  it("月度预算面板、汇总卡片与悬浮总览共享进度、剩余与预测文案", () => {
    expect(page).toContain('title="月度预算"');
    expect(page).toContain("function BudgetPanel(");
    expect(page).toContain("function BudgetPanelForm(");
    expect(page).toContain("service.setNetworkBudget(");
    expect(page).toContain("service.resetNetworkBudgetAlerts(");
    expect(page).toContain('role="progressbar"');
    expect(page).toContain("budgetForecastSummary(");
    expect(page).toContain("budgetRemainingLabel(");
    expect(page).toContain("budgetLimitDraft(");
    expect(page).toContain("budgetLimitToBytes(");
    expect(page).toContain("计费周期起始日（1–28）");
    expect(page).toContain("保存预算");
    expect(page).toContain("重置周期提醒");
    expect(page).toContain("月度预算未启用");
    expect(floating).toContain("floating-net-budget");
    expect(floating).toContain("budgetForecastSummary(");
    expect(floating).toContain("budgetRemainingLabel(");
    expect(css).toContain(".net-budget-bar");
    expect(css).toContain(".floating-net-budget");
    expect(css).toContain(".net-budget-grid");
    expect(css).toContain(".net-overview-budget");
  });

  it("网络样式所有字号不小于 12px 且动画走 reduced-motion 兼容写法", () => {
    const clean = css.replace(/\/\*[\s\S]*?\*\//g, "");
    expect(clean).not.toContain("@keyframes");
    for (const match of clean.matchAll(/font-size:\s*([^;]+);/g)) {
      const value = match[1].trim();
      const px = value.match(/^(\d+(?:\.\d+)?)px$/);
      const rem = value.match(/^(\d+(?:\.\d+)?)rem$/);
      if (px) expect(Number(px[1])).toBeGreaterThanOrEqual(12);
      else if (rem) expect(Number(rem[1])).toBeGreaterThanOrEqual(0.75);
      else if (value.includes("var(--font-")) continue;
      else throw new Error("unexpected font-size: " + value);
    }
  });
});
