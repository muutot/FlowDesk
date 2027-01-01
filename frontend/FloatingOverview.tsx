import {
  Activity,
  ArrowDown,
  ArrowUp,
  ArrowUpRight,
  Clock3,
  Keyboard,
  Mouse,
  X,
} from "lucide-react";
import { Empty, KeyboardMap, TrendChart } from "./components";
import {
  appName,
  compactPresetLabel,
  duration,
  isOverOneYear,
  keyboardEntries,
  number,
  presetLabel,
  RANGE_PRESETS,
  type RangePreset,
} from "./lib";
import type { NetworkReport, Report, Status } from "./types";
import {
  budgetForecastSummary,
  budgetProgressPercent,
  budgetRemainingLabel,
  formatBytes,
  formatRate,
  withLiveToday,
} from "./network";
import { useNetworkLive } from "./useNetworkLive";
import WindowDragRegion from "./WindowDragRegion";
import { compactCount, floatingKeyCapCount } from "./compactCount";
import { AppIcon } from "./AppIcon";
import { pauseSummary } from "./pauseStatus";

type Props = {
  animateInput?: boolean;
  report: Report | null;
  status: Status | null;
  loading: boolean;
  error: string;
  demo: boolean;
  /** App icons resolved from running processes (exe -> data URL). */
  icons?: Record<string, string>;
  rangePreset: RangePreset;
  onRangeChange: (preset: RangePreset) => void;
  onClose: () => void;
  onOpenMain: () => void;
  networkReport?: NetworkReport | null;
  networkLoading?: boolean;
  networkError?: string;
};

export default function FloatingOverview({
  animateInput = true,
  report,
  status,
  loading,
  error,
  demo,
  icons = {},
  rangePreset,
  onRangeChange,
  onClose,
  onOpenMain,
  networkReport = null,
  networkLoading = false,
  networkError = "",
}: Props) {
  const liveFromHook = useNetworkLive(!demo);
  const networkLive = demo
    ? (networkReport?.live ?? null)
    : (liveFromHook ?? networkReport?.live ?? null);
  const network = networkReport
    ? withLiveToday(networkReport, networkLive)
    : null;
  const current = report?.current;
  const overYear = report ? isOverOneYear(report.start, report.end) : false;
  const keyEntries = current ? keyboardEntries(current.counts) : [];
  const topKeys = keyEntries.slice(0, 5);
  const topApps = current?.apps.slice(0, 4) ?? [];
  const appMax = topApps[0]?.total ?? 1;
  const period = report
    ? `${report.start.slice(5).replace("-", ".")} — ${report.end
        .slice(5)
        .replace("-", ".")}`
    : compactPresetLabel(rangePreset);
  const rangeWord =
    rangePreset === "day"
      ? "今日"
      : rangePreset === "custom"
        ? "所选时段"
        : presetLabel(rangePreset);
  const networkRangeTotal = network
    ? network.range_down_bytes + network.range_up_bytes
    : 0;
  const pause = pauseSummary(status);
  const stateLabel = demo
    ? "演示数据"
    : !status
      ? "正在连接"
      : status.capture_enabled === false
        ? "验证模式 · 不采集"
        : pause.floatingLabel;
  const metrics = current
    ? [
        {
          label: "键盘输入",
          value: number(current.totals.keys),
          unit: "次",
          icon: Keyboard,
          tone: "blue",
        },
        {
          label: "鼠标点击",
          value: number(current.totals.clicks),
          unit: "次",
          icon: Mouse,
          tone: "peach",
        },
        {
          label: "输入活跃",
          value: duration(current.activity.active_seconds).split(" ")[0],
          unit: duration(current.activity.active_seconds).split(" ")[1],
          icon: Clock3,
          tone: "mint",
        },
        {
          label: "峰值速率",
          value: number(current.peak_kps),
          unit: "键/秒",
          icon: Activity,
          tone: "lavender",
        },
      ]
    : [];

  return (
    <WindowDragRegion className="floating-panel-stage">
      <section
        className="floating-panel"
        data-window-drag-blank
        aria-label="FlowDesk 悬浮总览"
      >
        <div className="floating-top-row" data-window-drag-blank>
          <div className="floating-top-title" data-window-drag-blank>
            <img
              className="floating-brand-mark-icon"
              src="/static/svg/logo_monitor.svg"
              alt=""
            />
            <h1>FlowDesk</h1>
          </div>
          <div
            className="floating-range-switch"
            role="group"
            aria-label="统计时段"
          >
            {RANGE_PRESETS.map((preset) => (
              <button
                key={preset}
                className={rangePreset === preset ? "selected" : ""}
                aria-pressed={rangePreset === preset}
                onClick={() => onRangeChange(preset)}
              >
                {compactPresetLabel(preset)}
              </button>
            ))}
          </div>
          <span className="floating-period">{period}</span>
          <div className="floating-panel-tools" data-window-drag-blank>
            <span
              className={
                "floating-live-state " +
                (!status || status.paused || status.capture_enabled === false
                  ? "idle"
                  : "")
              }
              data-tip={stateLabel}
            >
              <i />
              <span>{stateLabel}</span>
            </span>
            <button
              className="floating-workbench-button"
              aria-label="打开完整工作台"
              data-tip="打开完整工作台"
              onClick={onOpenMain}
            >
              <span>完整工作台</span>
              <ArrowUpRight size={12} />
            </button>
            <button
              className="floating-icon-button"
              aria-label="关闭悬浮总览"
              data-tip="关闭悬浮总览"
              onClick={onClose}
            >
              <X size={15} />
            </button>
          </div>
        </div>

        <div className="floating-panel-scroll" data-window-drag-blank>
          {status?.capture_enabled === false && (
            <div className="capture-mode-notice" role="status">
              验证模式 · 未启动键鼠采集，显示的是示例统计。
            </div>
          )}
          {error && <div className="floating-error">{error}</div>}
          {loading && !report ? (
            <div className="floating-loading">
              <i />
              <span>正在整理输入记录…</span>
            </div>
          ) : current ? (
            <>
              <div className="floating-metrics" data-window-drag-blank>
                {metrics.map((metric) => (
                  <article
                    className={"floating-metric " + metric.tone}
                    key={metric.label}
                    data-tip={`${metric.label}：${metric.value} ${metric.unit}`}
                  >
                    <span className="floating-metric-icon">
                      <metric.icon size={14} />
                    </span>
                    <span>{metric.label}</span>
                    <strong>
                      {metric.value}
                      <small>{metric.unit}</small>
                    </strong>
                  </article>
                ))}
              </div>

              {(network || networkLoading || networkError) && (
                <section
                  className="floating-section floating-net-section"
                  data-window-drag-blank
                >
                  <div
                    className="floating-section-title"
                    data-window-drag-blank
                  >
                    <div>
                      <span>NETWORK TRAFFIC</span>
                      <h2>网络流量</h2>
                    </div>
                    <div className="floating-net-speeds">
                      <span
                        data-tip={`下载速度 ${formatRate(networkLive?.down_bytes_per_sec ?? 0)}`}
                      >
                        <ArrowDown size={11} aria-hidden="true" />
                        {formatRate(networkLive?.down_bytes_per_sec ?? 0)}
                      </span>
                      <span
                        data-tip={`上传速度 ${formatRate(networkLive?.up_bytes_per_sec ?? 0)}`}
                      >
                        <ArrowUp size={11} aria-hidden="true" />
                        {formatRate(networkLive?.up_bytes_per_sec ?? 0)}
                      </span>
                    </div>
                  </div>
                  {network ? (
                    <>
                      <div className="floating-net-totals">
                        <span>
                          {rangeWord}下载
                          <b>{formatBytes(network.range_down_bytes)}</b>
                        </span>
                        <span>
                          {rangeWord}上传
                          <b>{formatBytes(network.range_up_bytes)}</b>
                        </span>
                        <span>
                          {rangeWord}合计
                          <b>{formatBytes(networkRangeTotal)}</b>
                        </span>
                      </div>
                      {network.budget.enabled &&
                        network.budget.limit_bytes > 0 && (
                          <div
                            className="floating-net-budget"
                            data-tip={`月度预算已用 ${network.budget.used_percent}% · ${budgetRemainingLabel(network.budget)}`}
                          >
                            <div className="floating-net-budget-row">
                              <span>月度预算</span>
                              <b>{network.budget.used_percent}%</b>
                              <span>
                                {budgetRemainingLabel(network.budget)}
                              </span>
                            </div>
                            <div
                              className="floating-net-budget-bar"
                              role="progressbar"
                              aria-label="月度预算使用进度（悬浮总览）"
                              aria-valuemin={0}
                              aria-valuemax={100}
                              aria-valuenow={budgetProgressPercent(
                                network.budget,
                              )}
                              aria-valuetext={`${network.budget.used_percent}%`}
                            >
                              <i
                                style={{
                                  width: `${budgetProgressPercent(
                                    network.budget,
                                  )}%`,
                                }}
                              />
                            </div>
                            <small>
                              {budgetForecastSummary(network.budget)}
                            </small>
                          </div>
                        )}
                    </>
                  ) : (
                    <div className="floating-loading">
                      <i />
                      <span>{networkError || "正在读取网络流量…"}</span>
                    </div>
                  )}
                </section>
              )}

              <section
                className="floating-section floating-trend"
                data-window-drag-blank
              >
                <div className="floating-section-title" data-window-drag-blank>
                  <div>
                    <span>ACTIVITY TREND</span>
                    <h2>
                      {rangePreset === "day" ? "今天输入节奏" : "近期输入趋势"}
                    </h2>
                  </div>
                  <b>{number(current.totals.total)}</b>
                </div>
                {overYear ? (
                  <Empty text="超过一年的自定义时段不显示趋势图" />
                ) : (
                  <TrendChart report={report} daily={rangePreset !== "day"} />
                )}
              </section>

              <section
                className="floating-section floating-keymap-section"
                data-window-drag-blank
              >
                <div className="floating-section-title floating-keymap-heading">
                  <div>
                    <span>KEY HEATMAP</span>
                    <h2>键位热力</h2>
                  </div>
                  <div className="floating-keymap-top">
                    {topKeys.slice(0, 3).map(([key, value]) => (
                      <span key={key} data-tip={`${key} · ${number(value)} 次`}>
                        {key === "space"
                          ? "Space"
                          : key === "enter"
                            ? "Enter"
                            : key.toUpperCase()}{" "}
                        <b>{compactCount(value)}</b>
                      </span>
                    ))}
                  </div>
                </div>
                <KeyboardMap
                  counts={current.counts}
                  liveCounts={current.live_counts}
                  liveStart={report?.start}
                  liveEnd={report?.end}
                  animateInput={animateInput}
                  mainOnly
                  hideFunctionRow
                  showMouseButtons
                  formatCount={floatingKeyCapCount}
                />
              </section>

              <section className="floating-section floating-apps-section">
                <div className="floating-section-title" data-window-drag-blank>
                  <div>
                    <span>TOP APPS</span>
                    <h2>主要应用</h2>
                  </div>
                </div>
                <div className="floating-app-strip">
                  {topApps.map((app, index) => (
                    <div className="floating-app-chip" key={app.app}>
                      <AppIcon
                        app={app.app}
                        icon={icons[app.app]}
                        letterClass={"floating-app-avatar app-" + (index % 5)}
                        iconClass="floating-app-icon"
                      />
                      <div>
                        <b>{appName(app.app)}</b>
                        <small>{number(app.total)} 次</small>
                        <i>
                          <span
                            style={{
                              width: (app.total / appMax) * 100 + "%",
                            }}
                          />
                        </i>
                      </div>
                    </div>
                  ))}
                </div>
              </section>
            </>
          ) : (
            <div className="floating-loading">
              <i />
              <span>尚未读取到统计数据</span>
            </div>
          )}
        </div>
      </section>
    </WindowDragRegion>
  );
}
