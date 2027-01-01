import { useCallback, useEffect, useState } from "react";
import { ArrowRight, Info, Keyboard, RefreshCw, X } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { installTip } from "./tip";
import type {
  ArchivePreview,
  ArchiveRestoreResult,
  NetworkTrafficExportFormat,
  Page,
  ReminderOpenTarget,
  RestorePointInfo,
  TrafficMonitorImportSummary,
} from "./types";
import * as service from "./service";
import ArchiveDialogs from "./ArchiveDialogs";
import FloatingOverview from "./FloatingOverview";
import OnboardingGuide from "./OnboardingGuide";
import TodoPage from "./TodoPage";
import DayTimelinePage from "./DayTimelinePage";
import PeriodReportPage from "./PeriodReportPage";
import NetworkPage from "./NetworkPage";
import { useNetworkReport } from "./useNetworkReport";
import WindowDragRegion from "./WindowDragRegion";
import { useDashboardData } from "./useDashboardData";
import AppDialogs, { type AppModal } from "./AppDialogs";
import SettingsPage, { type SettingsTab } from "./SettingsPage";
import { Sidebar } from "./Sidebar";
import { MainCornerTools } from "./MainCornerTools";
import { PageHeading } from "./PageHeading";
import { RangeBar } from "./RangeBar";
import OverviewPage from "./OverviewPage";
import AnalyticsPage from "./AnalyticsPage";
import KeyboardPage from "./KeyboardPage";
import AppsPage from "./AppsPage";
import ForegroundPage from "./ForegroundPage";
import SessionsPage from "./SessionsPage";
import { useDemoMode, useLocalToday } from "./useAppEnvironment";
import { useAppPreferences } from "./useAppPreferences";
import { useRangeSelection } from "./useRangeSelection";
import {
  useForegroundCategoryFilter,
  useForegroundView,
} from "./useForegroundView";
import { useReportAnalytics } from "./useReportAnalytics";
import { averageSessionSeconds as computeAverageSessionSeconds } from "./lib";
import { useAppsView } from "./useAppsView";
import { useDesktopSettings } from "./useDesktopSettings";
import { useUpdateSettings } from "./useUpdateSettings";
import { useConfigSettings } from "./useConfigSettings";
import { useDesktopErrorEvents } from "./useDesktopErrorEvents";
import { runDesktopSmokeTest } from "./smokeTest";
import { pauseSummary } from "./pauseStatus";
import {
  closeFloatingOverview,
  hideMainWindow,
  minimizeMainWindow,
  openFloatingOverview as openFloatingOverviewWindow,
  showMainWindow,
  takePendingReminderOpen,
  takePendingUpdateCheck,
  toggleMainWindow,
} from "./windowCommands";

export default function App() {
  const panelMode =
    window.location.hash === "#panel" ||
    new URLSearchParams(window.location.search).get("panel") === "1";
  const today = useLocalToday();
  useEffect(() => {
    installTip();
  }, []);
  const { demo, applyDemo } = useDemoMode();
  const [page, setPage] = useState<Page>("overview");
  const { defaultRange, range, setRange, selectRange, applyDefaultRange } =
    useRangeSelection(today, panelMode);
  const [toast, setToast] = useState("");
  const [busy, setBusy] = useState(false);
  const [modal, setModal] = useState<AppModal | null>(null);
  const [onboardingOpen, setOnboardingOpen] = useState(false);
  const [custom, setCustom] = useState({ start: range.start, end: range.end });
  const [todoExportRange, setTodoExportRange] = useState({
    start: range.start,
    end: range.end,
  });
  const [todoImportDraft, setTodoImportDraft] = useState<{
    text: string;
    preview: service.TodoImportPreview;
  } | null>(null);
  const [trafficImportDraft, setTrafficImportDraft] = useState<{
    text: string;
    preview: TrafficMonitorImportSummary;
  } | null>(null);
  const [archiveDraft, setArchiveDraft] = useState<{
    path: string;
    preview: ArchivePreview;
  } | null>(null);
  const [archiveResult, setArchiveResult] =
    useState<ArchiveRestoreResult | null>(null);
  const [pendingRestorePoint, setPendingRestorePoint] =
    useState<RestorePointInfo | null>(null);
  const [archiveError, setArchiveError] = useState("");
  const [restorePointError, setRestorePointError] = useState("");
  const [restorePoints, setRestorePoints] = useState<RestorePointInfo[]>([]);
  const [restorePointsLoading, setRestorePointsLoading] = useState(false);
  const [restorePointsError, setRestorePointsError] = useState("");
  const [importText, setImportText] = useState("");
  const [settingsTab, setSettingsTab] = useState<SettingsTab>("appearance");
  const {
    theme,
    setTheme,
    glass,
    setGlass,
    still,
    setStill,
    keyAnimation,
    setKeyAnimation,
    blur,
    setBlur,
    frosted,
    setFrosted,
  } = useAppPreferences();
  useEffect(() => {
    const root = document.documentElement;
    root.classList.toggle("panel-window", panelMode);
    if (panelMode) {
      root.dataset.panelRuntime = service.desktop ? "tauri" : "browser";
      document.title = "FlowDesk · 悬浮总览";
    } else {
      delete root.dataset.panelRuntime;
      document.title = "FlowDesk · 输入洞察";
    }
    return () => {
      root.classList.remove("panel-window");
      delete root.dataset.panelRuntime;
    };
  }, [panelMode]);
  const {
    fgPreset,
    setFgPreset,
    fgView,
    setFgView,
    fgAnchor,
    setFgAnchor,
    fgRange,
    fgIsCurrent,
  } = useForegroundView(today);
  // Single app-icon cache shared by every surface (apps page, overview,
  // floating panel, settings). Fed by both the report and foreground
  // effects below; `""` marks a still-unresolved app that the next report
  // refresh retries. Rust side caches successful resolutions per exe name in
  // memory plus a persistent icons/ dir (apps keep their icon while closed).
  const [appIcons, setAppIcons] = useState<Record<string, string>>({});
  // All dashboard data fetching (report / status / foreground) lives in one
  // hook: one set of fetch guards instead of three hand-rolled ones.
  const {
    report,
    foreground,
    foregroundError,
    foregroundLoading,
    status,
    error,
    loading,
    refresh: refreshData,
  } = useDashboardData(range, demo, fgRange, setAppIcons, panelMode);
  const { fgCatFilter, setFgCatFilter } = useForegroundCategoryFilter(
    fgPreset,
    fgAnchor,
    foreground,
  );
  const {
    report: networkReport,
    error: networkError,
    loading: networkLoading,
    refresh: refreshNetwork,
  } = useNetworkReport(range, demo);
  const refreshAll = () => {
    refreshData();
    refreshNetwork();
  };
  const loadRestorePoints = async () => {
    if (!service.desktop) {
      setRestorePoints([]);
      setRestorePointsError("");
      return;
    }
    setRestorePointsLoading(true);
    try {
      setRestorePoints(await service.listRestorePoints());
      setRestorePointsError("");
    } catch (e) {
      setRestorePointsError(`读取恢复点失败：${String(e)}`);
    } finally {
      setRestorePointsLoading(false);
    }
  };
  // Load restore points only when the backup settings tab becomes visible;
  // there is no background polling while the page or window is hidden.
  useEffect(() => {
    if (page !== "settings" || settingsTab !== "backup" || !service.desktop)
      return;
    void loadRestorePoints();
  }, [page, settingsTab]);
  const act = async (fn: () => Promise<unknown>, success?: string) => {
    setBusy(true);
    try {
      const result = await fn();
      if (success && result !== false) setToast(success);
      refreshAll();
    } catch (e) {
      setToast(String(e));
    } finally {
      setBusy(false);
    }
  };
  const {
    autostart,
    setAutostart,
    autostartReady,
    traySettings,
    traySettingsReady,
    commitTraySettings,
    reminders,
    setReminders,
    remindersReady,
    commitReminders,
    panelRemember,
    setPanelRemember,
    panelHasSaved,
    setPanelHasSaved,
    panelReady,
    quickCapture,
    quickCaptureReady,
    commitQuickCapture,
    breakReminder,
    breakReminderStatus,
    breakReminderReady,
    commitBreakReminder,
    startBreakRest,
    endBreakRest,
    snoozeBreakReminder,
    skipBreakReminder,
  } = useDesktopSettings(act);
  const updateSettings = useUpdateSettings();
  const configSettings = useConfigSettings(!panelMode);
  useDesktopErrorEvents(setToast);
  const [reminderOpenTarget, setReminderOpenTarget] =
    useState<ReminderOpenTarget | null>(null);
  const clearReminderOpenTarget = useCallback(
    () => setReminderOpenTarget(null),
    [],
  );
  // Notification 打开/tap asks the backend to show the main window first,
  // then leaves its target here. Drain it on mount (fresh window) and on the
  // `reminder-open` event (already-open window) so neither ordering drops it.
  useEffect(() => {
    if (!service.desktop || panelMode) return;
    let disposed = false;
    let off: (() => void) | undefined;
    const drain = () => {
      void takePendingReminderOpen()
        .then((target) => {
          if (disposed || !target) return;
          setReminderOpenTarget(target);
          setPage("todos");
        })
        .catch(() => {});
    };
    drain();
    void listen("reminder-open", () => {
      if (!disposed) drain();
    })
      .then((unlisten) => {
        if (disposed) unlisten();
        else off = unlisten;
      })
      .catch(() => {});
    return () => {
      disposed = true;
      off?.();
    };
  }, [panelMode]);
  // First-run guide: the backend only marks it pending for an ordinary manual
  // launch on a fresh local record (`--tray`/autostart and verification modes
  // never create it). Taking is one-shot; no disposed guard so StrictMode's
  // mount/unmount replay cannot drop the pending flag, and the local record is
  // written immediately so closing the window still counts as shown once.
  useEffect(() => {
    if (!service.desktop || panelMode) return;
    void service
      .takePendingOnboarding()
      .then((pending) => {
        if (!pending) return;
        setOnboardingOpen(true);
        void service.completeOnboarding().catch(() => {});
      })
      .catch(() => {});
  }, [panelMode]);
  const closeOnboarding = useCallback(() => setOnboardingOpen(false), []);
  const openOnboarding = useCallback(() => setOnboardingOpen(true), []);
  // Tray "检查更新" opens the startup settings tab and starts one manual
  // check. Drain the stored flag on mount (fresh window) and on the live
  // event (already-open window) so neither ordering can drop the request.
  useEffect(() => {
    if (!service.desktop || panelMode) return;
    let disposed = false;
    let off: (() => void) | undefined;
    const drain = () => {
      void takePendingUpdateCheck()
        .then((pending) => {
          if (disposed || !pending) return;
          setPage("settings");
          setSettingsTab("startup");
          updateSettings.check();
        })
        .catch(() => {});
    };
    drain();
    void listen("update-check-requested", () => {
      if (!disposed) drain();
    })
      .then((unlisten) => {
        if (disposed) unlisten();
        else off = unlisten;
      })
      .catch(() => {});
    return () => {
      disposed = true;
      off?.();
    };
  }, [panelMode]);
  useEffect(() => {
    if (!toast) return;
    const t = setTimeout(() => setToast(""), 6000);
    return () => clearTimeout(t);
  }, [toast]);
  useEffect(() => {
    if (!service.desktop || panelMode) return;
    void runDesktopSmokeTest(today);
  }, []);
  const current = report?.current;
  const {
    peakHour,
    peakHourIndex,
    hasActivity,
    insightApps,
    appConcentration,
    overallAppIntensity,
    durationBuckets,
    sessionHourBins,
  } = useReportAnalytics(current);
  const {
    search,
    setSearch,
    sort,
    setSort,
    limit,
    setLimit,
    visibleApps,
    rankedApps,
  } = useAppsView(insightApps, page);
  const openFloatingOverview = () =>
    openFloatingOverviewWindow((message) => setToast(message));
  const togglePause = () => {
    const pause = pauseSummary(status);
    if (!pause.canToggle) {
      setToast(pause.reasonText);
      return;
    }
    void act(
      async () => service.pause(!pause.manual, demo),
      pause.toggleSuccess,
    );
  };
  const chooseImport = () =>
    void act(async () => {
      const text = await service.selectImport();
      if (text) {
        JSON.parse(text);
        setImportText(text);
        setModal("import");
      }
    });
  const exportTodoJson = () => {
    void (async () => {
      try {
        const ok = await service.exportTodosFile();
        if (ok) setToast("待办 JSON 已导出");
      } catch (e) {
        setToast("导出失败：" + String(e));
      }
    })();
  };
  const openTodoImport = () =>
    void act(async () => {
      const draft = await service.readTodosImport();
      if (!draft) return;
      setTodoImportDraft(draft);
      setModal("todos-import");
    });
  const openTrafficImport = () =>
    void act(async () => {
      const draft = await service.readTrafficMonitorImport();
      if (!draft) return;
      setTrafficImportDraft(draft);
      setModal("traffic-import");
    });
  const exportNetworkTraffic = (format: NetworkTrafficExportFormat) =>
    void act(
      async () => service.exportNetworkTraffic(format),
      format === "csv"
        ? "网络流量 CSV 已导出"
        : "TrafficMonitor 历史流量已导出",
    );
  const trafficImported = (summary: TrafficMonitorImportSummary) => {
    setTrafficImportDraft(null);
    setModal(null);
    setToast(
      `已导入 ${summary.days} 天 TrafficMonitor 历史流量（${summary.first_date} — ${summary.last_date}）`,
    );
    refreshAll();
  };
  const exportArchive = () =>
    void act(() => service.exportArchive(), "完整归档已导出");
  const openArchiveImport = () =>
    void (async () => {
      setBusy(true);
      setArchiveError("");
      try {
        const draft = await service.chooseArchivePreview();
        if (!draft) return;
        setArchiveDraft(draft);
        setArchiveResult(null);
        setModal("archive-preview");
      } catch (e) {
        setToast("读取完整归档失败：" + String(e));
      } finally {
        setBusy(false);
      }
    })();
  const confirmRestoreArchive = () => {
    if (!archiveDraft) return;
    const path = archiveDraft.path;
    void (async () => {
      setBusy(true);
      setArchiveError("");
      try {
        const result = await service.restoreArchiveFile(path);
        setArchiveDraft(null);
        setArchiveResult(result);
        setModal("archive-result");
        setToast(
          result.failedCount === 0
            ? "完整归档已恢复"
            : "归档已恢复，部分模块失败",
        );
        refreshAll();
        void loadRestorePoints();
      } catch (e) {
        setArchiveError(String(e));
      } finally {
        setBusy(false);
      }
    })();
  };
  const openRestorePoint = (point: RestorePointInfo) => {
    setPendingRestorePoint(point);
    setRestorePointError("");
    setArchiveResult(null);
    setModal("restore-point");
  };
  const confirmRestorePoint = () => {
    if (!pendingRestorePoint) return;
    const id = pendingRestorePoint.id;
    void (async () => {
      setBusy(true);
      setRestorePointError("");
      try {
        const result = await service.restoreRestorePoint(id);
        setPendingRestorePoint(null);
        setArchiveResult(result);
        setModal("archive-result");
        setToast("恢复点已恢复");
        refreshAll();
        void loadRestorePoints();
      } catch (e) {
        setRestorePointError(String(e));
      } finally {
        setBusy(false);
      }
    })();
  };
  const closeArchiveDialog = () => {
    setArchiveDraft(null);
    setArchiveResult(null);
    setPendingRestorePoint(null);
    setArchiveError("");
    setRestorePointError("");
    setModal(null);
  };
  if (panelMode)
    return (
      <FloatingOverview
        report={report}
        status={status}
        loading={loading}
        error={error}
        demo={demo}
        icons={appIcons}
        animateInput={keyAnimation && !still}
        rangePreset={range.preset}
        onRangeChange={selectRange}
        onClose={closeFloatingOverview}
        onOpenMain={showMainWindow}
        networkReport={networkReport}
        networkLoading={networkLoading}
        networkError={networkError}
      />
    );
  const averageSessionSeconds = current
    ? computeAverageSessionSeconds(current.activity)
    : 0;
  return (
    <WindowDragRegion className="app-shell">
      <Sidebar page={page} onNavigate={setPage} />
      <div className="main-shell" data-window-drag-blank>
        <main data-window-drag-blank>
          <MainCornerTools
            status={status}
            busy={busy}
            loading={loading}
            demo={demo}
            onOpenFloatingOverview={openFloatingOverview}
            onRefresh={refreshAll}
            onTogglePause={togglePause}
            onMinimize={minimizeMainWindow}
            onToggleMaximize={toggleMainWindow}
            onHide={hideMainWindow}
          />
          {status?.capture_enabled === false && (
            <div className="capture-mode-notice" role="status">
              当前为隔离验证模式，未启动键鼠监听器。示例数字不会随真实输入增加；请正常启动应用以采集。
            </div>
          )}
          <PageHeading page={page} />
          {demo && (
            <div className="demo-banner">
              <Info size={15} />
              <span>
                <b>演示预览</b> ·
                以下为示例数据，浏览器不会采集全局键鼠，也不会访问你的数据库。
              </span>
              <button onClick={() => applyDemo(false)}>
                退出演示 <X size={14} />
              </button>
            </div>
          )}
          {status?.save_error && (
            <div className="error-banner">
              <Info size={16} />
              <span>
                数据保存失败：{status.save_error}
                。未保存的活动仍保留在内存，请勿强制退出。
              </span>
              <button
                onClick={() =>
                  void act(() => invoke("flush_data"), "已重新保存")
                }
              >
                重试保存
              </button>
            </div>
          )}
          {page !== "settings" &&
            page !== "foreground" &&
            page !== "todos" &&
            page !== "timeline" &&
            page !== "reports" && (
              <RangeBar
                range={range}
                onSelect={selectRange}
                onCustom={() => {
                  setCustom({ start: range.start, end: range.end });
                  setModal("date");
                }}
              />
            )}
          {page === "timeline" ? (
            <DayTimelinePage
              today={today}
              demo={demo}
              onOpenApps={() => setPage("apps")}
            />
          ) : page === "reports" ? (
            <PeriodReportPage
              key={demo ? "reports-demo" : "reports-live"}
              today={today}
              demo={demo}
            />
          ) : page === "settings" ? (
            <SettingsPage
              tab={settingsTab}
              onTabChange={setSettingsTab}
              onReplayOnboarding={openOnboarding}
              appearance={{
                theme,
                setTheme,
                defaultRange,
                applyDefaultRange,
                glass,
                setGlass,
                blur,
                setBlur,
                frosted,
                setFrosted,
                keyAnimation,
                setKeyAnimation,
                still,
                setStill,
                panelRemember,
                panelHasSaved,
                panelReady,
                act,
                setPanelHasSaved,
                setPanelRemember,
              }}
              startup={{
                autostart,
                setAutostart,
                autostartReady,
                traySettings,
                traySettingsReady,
                commitTraySettings,
                reminders,
                setReminders,
                remindersReady,
                commitReminders,
                quickCapture,
                quickCaptureReady,
                commitQuickCapture,
                breakReminder,
                breakReminderStatus,
                breakReminderReady,
                commitBreakReminder,
                startBreakRest,
                endBreakRest,
                snoozeBreakReminder,
                skipBreakReminder,
                updateStatus: updateSettings.status,
                updateReady: updateSettings.ready,
                updateBusy: updateSettings.busy,
                updateError: updateSettings.error,
                checkUpdates: updateSettings.check,
                downloadUpdate: updateSettings.download,
                installUpdate: updateSettings.install,
                setUpdateAutoCheck: updateSettings.setAutoCheck,
                act,
              }}
              storage={{ status, demo, busy, act }}
              backup={{
                report,
                busy,
                demo,
                onOpenExportBackup: () => setModal("export"),
                onChooseImport: chooseImport,
                onOpenTodoExport: () => setModal("todos-export"),
                onExportTodoJson: exportTodoJson,
                onOpenTodoImport: openTodoImport,
                onOpenTodoRestore: () => setModal("todos-restore"),
                onOpenTrafficImport: openTrafficImport,
                onExportNetworkTraffic: exportNetworkTraffic,
                archive: {
                  desktop: service.desktop,
                  busy,
                  restorePoints,
                  restorePointsLoading,
                  restorePointsError,
                  onExportArchive: exportArchive,
                  onChooseArchive: openArchiveImport,
                  onRestorePoint: openRestorePoint,
                  onRefreshRestorePoints: () => void loadRestorePoints(),
                },
              }}
              privacy={{
                status,
                onQuitRequest: () => setModal("quit"),
              }}
              config={configSettings}
              foreground={foreground}
              appIcons={appIcons}
              refreshData={refreshData}
            />
          ) : page === "todos" ? (
            <TodoPage
              key={demo ? "todos-demo" : "todos-live"}
              onToast={setToast}
              openTarget={reminderOpenTarget}
              onOpenTargetConsumed={clearReminderOpenTarget}
            />
          ) : page === "network" ? (
            <NetworkPage
              report={networkReport}
              rangePreset={range.preset}
              error={networkError}
              loading={networkLoading}
              demo={demo}
              captureEnabled={status?.capture_enabled}
              onRefresh={refreshAll}
              onToast={setToast}
            />
          ) : loading && !report ? (
            <div className="loading-state">
              <RefreshCw size={24} className="spinning" />
              <p>正在整理你的输入记录…</p>
            </div>
          ) : error ? (
            <div className="connection-state">
              <span className="connection-icon">
                <Keyboard size={34} />
              </span>
              <span className="eyebrow">DESKTOP COLLECTOR</span>
              <h2>
                {service.desktop
                  ? "无法读取统计数据"
                  : "为桌面而生的输入工作台"}
              </h2>
              <p>{error}</p>
              <div className="button-row">
                <button
                  className="primary-button"
                  onClick={() =>
                    service.desktop ? refreshAll() : applyDemo(true)
                  }
                >
                  {service.desktop ? "重试连接" : "打开演示预览"}
                  <ArrowRight size={16} />
                </button>
                {!service.desktop && <code>npm start</code>}
              </div>
              <small>
                真实统计仅由 Tauri 原生采集器提供，预览不会监听你的输入。
              </small>
            </div>
          ) : report && current ? (
            <>
              {page === "overview" && (
                <OverviewPage
                  report={report}
                  current={current}
                  rangePreset={range.preset}
                  peakHourIndex={peakHourIndex}
                  peakHour={peakHour}
                  hasActivity={hasActivity}
                  networkReport={networkReport}
                  networkLoading={networkLoading}
                  networkError={networkError}
                  demo={demo}
                  appIcons={appIcons}
                  animateInput={keyAnimation && !still}
                  onOpenNetwork={() => setPage("network")}
                  onNavigate={setPage}
                />
              )}
              {page === "analytics" && (
                <AnalyticsPage report={report} current={current} />
              )}
              {page === "keyboard" && (
                <KeyboardPage
                  report={report}
                  current={current}
                  animateInput={keyAnimation && !still}
                />
              )}
              {page === "apps" && (
                <AppsPage
                  insightApps={insightApps}
                  appConcentration={appConcentration}
                  overallAppIntensity={overallAppIntensity}
                  appIcons={appIcons}
                  visibleApps={visibleApps}
                  rankedApps={rankedApps}
                  sort={sort}
                  setSort={setSort}
                  limit={limit}
                  setLimit={setLimit}
                  search={search}
                  setSearch={setSearch}
                />
              )}
              {page === "foreground" && (
                <ForegroundPage
                  foreground={foreground}
                  error={foregroundError}
                  loading={foregroundLoading}
                  onRefresh={refreshData}
                  appIcons={appIcons}
                  today={today}
                  fgPreset={fgPreset}
                  setFgPreset={setFgPreset}
                  fgView={fgView}
                  setFgView={setFgView}
                  fgAnchor={fgAnchor}
                  setFgAnchor={setFgAnchor}
                  fgRange={fgRange}
                  fgIsCurrent={fgIsCurrent}
                  fgCatFilter={fgCatFilter}
                  setFgCatFilter={setFgCatFilter}
                />
              )}
              {page === "sessions" && (
                <SessionsPage
                  current={current}
                  durationBuckets={durationBuckets}
                  sessionHourBins={sessionHourBins}
                  averageSessionSeconds={averageSessionSeconds}
                />
              )}
            </>
          ) : null}
        </main>
      </div>
      {toast && (
        <div role="status" className="toast">
          <Info size={16} />
          <span>{toast}</span>
          <button aria-label="关闭提示" onClick={() => setToast("")}>
            <X size={14} />
          </button>
        </div>
      )}
      <AppDialogs
        modal={modal}
        onClose={() => setModal(null)}
        today={today}
        custom={custom}
        range={range}
        onApplyCustomRange={(start, end) =>
          setRange({ start, end, preset: "custom" })
        }
        onToast={setToast}
        busy={busy}
        setBusy={setBusy}
        act={act}
        demo={demo}
        report={report}
        todoExportRange={todoExportRange}
        setTodoExportRange={setTodoExportRange}
        todoImportDraft={todoImportDraft}
        setTodoImportDraft={setTodoImportDraft}
        trafficImportDraft={trafficImportDraft}
        setTrafficImportDraft={setTrafficImportDraft}
        onTrafficImported={trafficImported}
        importText={importText}
      />
      <ArchiveDialogs
        modal={modal}
        draft={archiveDraft}
        result={archiveResult}
        pendingRestorePoint={pendingRestorePoint}
        busy={busy}
        previewError={archiveError}
        restorePointError={restorePointError}
        onClose={closeArchiveDialog}
        onConfirmRestore={confirmRestoreArchive}
        onConfirmRestorePoint={confirmRestorePoint}
      />
      {onboardingOpen && (
        <OnboardingGuide
          autostart={autostart}
          autostartReady={autostartReady}
          setAutostart={setAutostart}
          traySettings={traySettings}
          traySettingsReady={traySettingsReady}
          commitTraySettings={commitTraySettings}
          act={act}
          onNavigate={setPage}
          onClose={closeOnboarding}
        />
      )}
    </WindowDragRegion>
  );
}
