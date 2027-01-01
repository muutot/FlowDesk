import { memo, useMemo, useState } from "react";
import type { CSSProperties } from "react";
import {
  Area,
  AreaChart,
  CartesianGrid,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from "recharts";
import { ArrowDown, ArrowUp, Info, RefreshCw, ShieldCheck } from "lucide-react";
import { DropdownSelect, Empty, Note, Panel, ViewLink } from "./components";
import * as service from "./service";
import { useNetworkLive } from "./useNetworkLive";
import {
  budgetBasisLabel,
  budgetBasisOptions,
  budgetForecastOptions,
  budgetForecastSummary,
  budgetLimitDraft,
  budgetLimitToBytes,
  budgetProgressPercent,
  budgetRemainingLabel,
  budgetTriggeredLabel,
  formatBytes,
  formatLinkSpeed,
  formatRate,
  networkAdapterOptions,
  networkChartDays,
  networkLiveTotals,
  networkStatusLabel,
  networkTableDays,
  optionSelection,
  overlayNetworkChartToday,
  overlayNetworkTableToday,
  selectionLabel,
  selectionOption,
  withLiveToday,
} from "./network";
import type { BudgetLimitUnit, NetworkChartPoint } from "./network";
import type {
  NetworkBudgetBasis,
  NetworkBudgetForecastMode,
  NetworkBudgetSettings,
  NetworkBudgetStatus,
  NetworkDaily,
  NetworkReport,
} from "./types";
import { isOverOneYear, presetLabel, type RangePreset } from "./lib";

const tooltipContentStyle: CSSProperties = {
  background: "var(--tooltip)",
  border: "1px solid rgb(var(--glass-edge-rgb) / var(--glass-edge-alpha))",
  padding: "8px 10px",
  margin: 0,
  whiteSpace: "normal",
  maxWidth: 300,
};
const tooltipLabelStyle: CSSProperties = {
  margin: 0,
  marginBottom: 5,
  color: "var(--text)",
  fontWeight: 500,
};
const tooltipItemStyle: CSSProperties = {
  paddingTop: 2,
  paddingBottom: 2,
};

const BUDGET_LIMIT_UNIT_OPTIONS: { value: BudgetLimitUnit; label: string }[] = [
  { value: "gb", label: "GB" },
  { value: "tb", label: "TB" },
];

function BudgetProgressBar({
  status,
  label,
}: {
  status: NetworkBudgetStatus;
  label: string;
}) {
  const percent = budgetProgressPercent(status);
  return (
    <div
      className="net-budget-bar"
      role="progressbar"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={percent}
      aria-valuetext={`${status.used_percent}%`}
    >
      <i style={{ width: `${percent}%` }} />
    </div>
  );
}

function BudgetPanel({
  status,
  loading,
  error,
  onRefresh,
  onToast,
}: {
  status: NetworkBudgetStatus | null;
  loading: boolean;
  error: string;
  onRefresh: () => void;
  onToast: (message: string) => void;
}) {
  if (!status) {
    return (
      <Panel
        className="wide-panel net-budget-panel"
        title="月度预算"
        eyebrow="MONTHLY BUDGET"
        hint="按计费周期累计上下行流量；达到 80% / 100% 阈值或预测超限时通过桌面通知提醒一次。只在采样写入新流量时评估，不额外启动定时器。"
      >
        <Empty
          text={
            loading
              ? "正在读取月度预算…"
              : error
                ? "暂时无法读取月度预算"
                : "暂无月度预算数据"
          }
        />
      </Panel>
    );
  }
  const signature = [
    status.enabled,
    status.limit_bytes,
    status.cycle_start_day,
    status.basis,
    status.forecast_mode,
  ].join("|");
  return (
    <BudgetPanelForm
      key={signature}
      status={status}
      onRefresh={onRefresh}
      onToast={onToast}
    />
  );
}

function BudgetPanelForm({
  status,
  onRefresh,
  onToast,
}: {
  status: NetworkBudgetStatus;
  onRefresh: () => void;
  onToast: (message: string) => void;
}) {
  const initialLimit = budgetLimitDraft(status.limit_bytes);
  const [enabled, setEnabled] = useState(status.enabled);
  const [limitValue, setLimitValue] = useState(initialLimit.value);
  const [limitUnit, setLimitUnit] = useState<BudgetLimitUnit>(
    initialLimit.unit,
  );
  const [cycleStartDay, setCycleStartDay] = useState(
    String(status.cycle_start_day),
  );
  const [basis, setBasis] = useState<NetworkBudgetBasis>(status.basis);
  const [forecastMode, setForecastMode] = useState<NetworkBudgetForecastMode>(
    status.forecast_mode,
  );
  const [busy, setBusy] = useState<"" | "save" | "reset">("");
  const [budgetError, setBudgetError] = useState("");
  const overLimit = status.used_bytes > status.limit_bytes;
  const active = status.enabled && status.limit_bytes > 0;

  async function saveBudget() {
    if (busy) return;
    const day = Number(cycleStartDay);
    if (!Number.isInteger(day) || day < 1 || day > 28) {
      setBudgetError("计费周期起始日必须是 1–28 的整数");
      return;
    }
    const bytes = budgetLimitToBytes(limitValue, limitUnit);
    if (bytes === null) {
      setBudgetError("请输入有效的预算额度（0–1024 TB）");
      return;
    }
    if (enabled && bytes <= 0) {
      setBudgetError("启用月度预算时必须设置大于 0 的额度");
      return;
    }
    const next: NetworkBudgetSettings = {
      enabled,
      limit_bytes: bytes,
      cycle_start_day: day,
      basis,
      forecast_mode: forecastMode,
    };
    setBusy("save");
    setBudgetError("");
    try {
      await service.setNetworkBudget(next);
      onToast(enabled ? "月度预算已保存" : "月度预算已关闭");
      onRefresh();
    } catch (e) {
      setBudgetError(String(e));
      onToast("无法保存月度预算：" + String(e));
    } finally {
      setBusy("");
    }
  }

  async function resetAlerts() {
    if (busy) return;
    setBusy("reset");
    setBudgetError("");
    try {
      await service.resetNetworkBudgetAlerts();
      onToast("已重置本周期预算提醒");
      onRefresh();
    } catch (e) {
      setBudgetError(String(e));
      onToast("无法重置预算提醒：" + String(e));
    } finally {
      setBusy("");
    }
  }

  return (
    <Panel
      className="wide-panel net-budget-panel"
      title="月度预算"
      eyebrow="MONTHLY BUDGET"
      hint="按计费周期累计上下行流量；达到 80% / 100% 阈值或预测超限时通过桌面通知提醒一次。只在采样写入新流量时评估，不额外启动定时器。"
      action={
        active ? (
          <span className="panel-tag">
            {status.cycle_start.replaceAll("-", ".")} —{" "}
            {status.cycle_end.replaceAll("-", ".")}
          </span>
        ) : undefined
      }
    >
      {active ? (
        <div className={"net-budget-status" + (overLimit ? " over" : "")}>
          <div className="net-budget-headline">
            <span>本周期已用</span>
            <strong>{status.used_percent}%</strong>
            <span className="net-budget-cycle">
              {status.cycle_start} — {status.cycle_end} · 第{" "}
              {status.elapsed_days} / {status.days_in_cycle} 天
            </span>
          </div>
          <BudgetProgressBar status={status} label="月度预算使用进度" />
          <div className="net-budget-metrics">
            <span>
              已用 <b>{formatBytes(status.used_bytes)}</b> /{" "}
              {formatBytes(status.limit_bytes)}
            </span>
            <span>{budgetRemainingLabel(status)}</span>
            <span>统计口径：{budgetBasisLabel(status.basis)}</span>
          </div>
          <div className="net-budget-forecast">
            <span>超限预测：{budgetForecastSummary(status)}</span>
            {status.forecast.available && status.forecast.over_limit && (
              <em>预计超限</em>
            )}
          </div>
          {status.triggered.length > 0 && (
            <div className="net-budget-triggered" aria-label="本周期已触发提醒">
              <span>本周期已提醒：</span>
              {status.triggered.map((key) => (
                <em key={key}>{budgetTriggeredLabel(key)}</em>
              ))}
            </div>
          )}
        </div>
      ) : (
        <div className="net-budget-off" role="status">
          <Info size={14} aria-hidden="true" />
          <span>月度预算未启用：不会累计阈值提醒，也不影响网络流量采样。</span>
        </div>
      )}

      <div className="setting-row net-budget-switch">
        <div>
          <b>启用月度预算</b>
          <p>
            按计费周期累计所选口径的流量；达到 80% / 100%
            或预测超限时通过桌面通知提醒一次（需开启桌面提醒）。只在采样写入新流量时评估，暂停或离线期间不会误报。
          </p>
        </div>
        <button
          type="button"
          className={"switch " + (enabled ? "on" : "")}
          role="switch"
          aria-label="启用月度预算"
          aria-checked={enabled}
          disabled={busy !== ""}
          onClick={() => setEnabled((value) => !value)}
        >
          <i />
        </button>
      </div>

      <div className="net-budget-grid">
        <div className="net-budget-field">
          <span>预算额度</span>
          <div className="net-budget-limit">
            <input
              type="number"
              min="0"
              step="0.1"
              inputMode="decimal"
              aria-label="预算额度"
              placeholder="例如 500"
              value={limitValue}
              onChange={(event) => setLimitValue(event.target.value)}
            />
            <DropdownSelect
              value={limitUnit}
              options={BUDGET_LIMIT_UNIT_OPTIONS}
              onChange={setLimitUnit}
              ariaLabel="预算额度单位"
            />
          </div>
        </div>
        <div className="net-budget-field">
          <span>计费周期起始日（1–28）</span>
          <input
            type="number"
            min="1"
            max="28"
            step="1"
            inputMode="numeric"
            aria-label="计费周期起始日"
            value={cycleStartDay}
            onChange={(event) => setCycleStartDay(event.target.value)}
          />
        </div>
        <div className="net-budget-field">
          <span>统计口径</span>
          <DropdownSelect
            value={basis}
            options={budgetBasisOptions()}
            onChange={setBasis}
            ariaLabel="预算统计口径"
            menuMinWidth={220}
          />
        </div>
        <div className="net-budget-field">
          <span>超限预测</span>
          <DropdownSelect
            value={forecastMode}
            options={budgetForecastOptions()}
            onChange={setForecastMode}
            ariaLabel="超限预测方式"
            menuMinWidth={220}
          />
        </div>
      </div>
      <p className="net-budget-note">
        1 GB = 1024 MB，1 TB = 1024 GB；预算上限 1024 TB。计费周期起始日限制在
        1–28，避免遇到不存在的月末日期。预测至少需要 2
        个有流量的日子，数据稀疏时不会提示超限。
      </p>
      {budgetError && (
        <div className="net-warning" role="alert">
          <Info size={15} />
          <span>{budgetError}</span>
        </div>
      )}
      <div className="net-budget-actions">
        <button
          type="button"
          className="primary-button"
          disabled={busy !== ""}
          onClick={() => void saveBudget()}
        >
          {busy === "save" ? "正在保存…" : "保存预算"}
        </button>
        <button
          type="button"
          className="secondary-button"
          disabled={busy !== "" || status.triggered.length === 0}
          onClick={() => void resetAlerts()}
        >
          {busy === "reset" ? "正在重置…" : "重置周期提醒"}
        </button>
      </div>
    </Panel>
  );
}

export type NetworkPageProps = {
  report: NetworkReport | null;
  rangePreset: RangePreset;
  error: string;
  loading: boolean;
  demo: boolean;
  captureEnabled?: boolean;
  onRefresh: () => void;
  onToast: (message: string) => void;
};

function TrafficTotalCard({
  label,
  down,
  up,
}: {
  label: string;
  down: number;
  up: number;
}) {
  return (
    <div className="net-summary-card">
      <span className="net-speed-label">{label}</span>
      <div className="net-summary-totals">
        <span>
          <ArrowDown size={12} aria-hidden="true" /> 下载{" "}
          <b>{formatBytes(down)}</b>
        </span>
        <span>
          <ArrowUp size={12} aria-hidden="true" /> 上传 <b>{formatBytes(up)}</b>
        </span>
      </div>
    </div>
  );
}

const TrafficTrendPanel = memo(function TrafficTrendPanel({
  report,
  loading,
  error,
  overYear,
  chartData,
  tableRows,
}: {
  report: NetworkReport | null;
  loading: boolean;
  error: string;
  overYear: boolean;
  chartData: NetworkChartPoint[];
  tableRows: NetworkDaily[];
}) {
  const hasTraffic = tableRows.length > 0;
  return (
    <Panel
      className="wide-panel"
      title="每日流量趋势"
      eyebrow="DAILY TRAFFIC"
      hint="按本机日期汇总每日上传与下载字节数（1 KB = 1024 B）。历史只保存每天一行总量，不保存连接明细。"
      action={
        report ? (
          <span className="panel-tag">
            {report.start.replaceAll("-", ".")} —{" "}
            {report.end.replaceAll("-", ".")}
          </span>
        ) : undefined
      }
    >
      {!report && loading ? (
        <div className="net-loading">
          <RefreshCw size={18} className="spinning" />
          <span>正在读取网络流量记录…</span>
        </div>
      ) : report && overYear ? (
        <Empty
          text="超过一年的自定义时段不显示每日流量趋势图"
          detail="缩小日期范围到一年以内即可查看每日流量趋势。"
        />
      ) : report && hasTraffic ? (
        <>
          <div
            className="chart net-chart"
            role="img"
            aria-label="每日下载与上传流量趋势"
          >
            <ResponsiveContainer width="100%" height="100%">
              <AreaChart
                data={chartData}
                margin={{ top: 12, right: 10, bottom: 2, left: -4 }}
              >
                <defs>
                  <linearGradient id="netDownFill" x1="0" y1="0" x2="0" y2="1">
                    <stop
                      offset="0%"
                      stopColor="var(--blue)"
                      stopOpacity={0.28}
                    />
                    <stop
                      offset="100%"
                      stopColor="var(--blue)"
                      stopOpacity={0}
                    />
                  </linearGradient>
                  <linearGradient id="netUpFill" x1="0" y1="0" x2="0" y2="1">
                    <stop
                      offset="0%"
                      stopColor="var(--gold)"
                      stopOpacity={0.22}
                    />
                    <stop
                      offset="100%"
                      stopColor="var(--gold)"
                      stopOpacity={0}
                    />
                  </linearGradient>
                </defs>
                <CartesianGrid stroke="var(--grid)" vertical={false} />
                <XAxis
                  dataKey="label"
                  tick={{ fill: "var(--muted)", fontSize: 12 }}
                  axisLine={false}
                  tickLine={false}
                  minTickGap={30}
                />
                <YAxis
                  width={62}
                  tick={{ fill: "var(--muted)", fontSize: 12 }}
                  axisLine={false}
                  tickLine={false}
                  tickFormatter={(value) => formatBytes(Number(value))}
                />
                <Tooltip
                  wrapperClassName="fg-tip-card"
                  contentStyle={tooltipContentStyle}
                  labelStyle={tooltipLabelStyle}
                  itemStyle={tooltipItemStyle}
                  labelFormatter={(_label, payload) =>
                    payload?.[0]?.payload?.date ?? String(_label)
                  }
                  formatter={(value, name) => [
                    formatBytes(Number(value)),
                    name === "down" ? "下载" : "上传",
                  ]}
                />
                <Area
                  name="down"
                  type="monotone"
                  dataKey="down"
                  stroke="var(--blue)"
                  strokeWidth={2.2}
                  fill="url(#netDownFill)"
                  isAnimationActive={false}
                />
                <Area
                  name="up"
                  type="monotone"
                  dataKey="up"
                  stroke="var(--gold)"
                  strokeWidth={2}
                  fill="url(#netUpFill)"
                  isAnimationActive={false}
                />
              </AreaChart>
            </ResponsiveContainer>
          </div>
          <div className="chart-legend">
            <span>
              <i
                className="chart-swatch"
                style={{ background: "var(--blue)" }}
                aria-hidden="true"
              />
              下载（接收）
            </span>
            <span>
              <i
                className="chart-swatch"
                style={{ background: "var(--gold)" }}
                aria-hidden="true"
              />
              上传（发送）
            </span>
            <small className="chart-legend-note">
              按本机日期汇总 · 1 KB = 1024 B
            </small>
          </div>
        </>
      ) : report ? (
        <Empty
          text="这个时段还没有网络流量记录"
          detail="桌面端每 5 秒读取一次网卡累计计数器，并累计到当天的上传/下载总量。"
        />
      ) : (
        <Empty text={error ? "暂时无法读取网络流量" : "还没有网络流量记录"} />
      )}
    </Panel>
  );
});

export default function NetworkPage({
  report: fetchedReport,
  rangePreset,
  error,
  loading,
  demo,
  captureEnabled,
  onRefresh,
  onToast,
}: NetworkPageProps) {
  // A failed fetch invalidates the previous report even if the caller still
  // passes it: never show stale controls, status or history as live data.
  const report = error ? null : fetchedReport;
  const liveFromHook = useNetworkLive(!demo);
  const [saving, setSaving] = useState(false);
  const [selectionError, setSelectionError] = useState("");
  const live = demo ? report?.live : (liveFromHook ?? report?.live);
  const liveError = live?.error ?? null;
  const overYear = report ? isOverOneYear(report.start, report.end) : false;
  // Historical series depend only on the fetched report, which stays stable
  // between live ticks; today's live totals are patched in by the overlay memos.
  const baseChartDays = useMemo(
    () => (report && !overYear ? networkChartDays(report, null) : []),
    [report, overYear],
  );
  const baseChartData = useMemo<NetworkChartPoint[]>(() => {
    const firstDate = baseChartDays[0]?.date ?? "";
    const lastDate = baseChartDays[baseChartDays.length - 1]?.date ?? "";
    const multiYear = firstDate.slice(0, 4) !== lastDate.slice(0, 4);
    return baseChartDays.map((row) => ({
      date: row.date,
      label: multiYear
        ? row.date.slice(0, 7)
        : row.date.slice(5).replace("-", "/"),
      down: row.down_bytes,
      up: row.up_bytes,
    }));
  }, [baseChartDays]);
  const chartData = useMemo(
    () => overlayNetworkChartToday(baseChartData, report?.today, live),
    [baseChartData, report?.today, live],
  );
  const baseTableRows = useMemo(
    () => (report && !overYear ? networkTableDays(report, null) : []),
    [report, overYear],
  );
  const tableRows = useMemo(
    () => overlayNetworkTableToday(baseTableRows, report, live),
    [baseTableRows, report, live],
  );
  const liveTotals = useMemo(
    () => (report ? networkLiveTotals(report, live) : null),
    [report, live],
  );
  const options = useMemo(() => {
    const base = networkAdapterOptions(report?.interfaces ?? []);
    if (report) {
      const value = selectionOption(report.selection);
      if (!base.some((option) => option.value === value)) {
        base.push({
          value,
          label: selectionLabel(report.selection, report.interfaces),
        });
      }
    }
    return base;
  }, [report]);
  const stateText = error
    ? "读取失败"
    : demo
      ? "演示数据"
      : report
        ? networkStatusLabel({
            enabled: report.enabled,
            sampling: report.sampling,
            paused: report.paused,
            captureEnabled,
          })
        : loading
          ? "正在读取…"
          : "等待采样";
  const idle =
    !demo && (!report || report.paused || !report.sampling || !report.enabled);

  async function changeSelection(value: string) {
    if (!report || saving) return;
    const next = optionSelection(value);
    setSaving(true);
    setSelectionError("");
    try {
      await service.setNetworkSelection(next.mode, next.adapter);
      onRefresh();
    } catch (e) {
      setSelectionError(String(e));
      onToast("无法切换网卡：" + String(e));
    } finally {
      setSaving(false);
    }
  }

  return (
    <div className="net-page">
      <Panel
        className="wide-panel net-live-panel"
        title="实时网速"
        eyebrow="LIVE THROUGHPUT"
        hint="无窗口可见时每 5 秒读取一次网卡累计字节数，窗口可见时每秒刷新。仅统计字节总量，不读取、不保存任何连接内容。"
        action={
          <span
            className={"net-state" + (idle ? " idle" : "")}
            data-tip={stateText}
          >
            <i />
            <span>{stateText}</span>
          </span>
        }
      >
        {error && (
          <div className="net-warning" role="alert">
            <Info size={15} />
            <span>{error}</span>
            <button type="button" onClick={onRefresh}>
              <RefreshCw size={13} /> 重试
            </button>
          </div>
        )}
        {liveError && (
          <div className="net-warning" role="alert">
            <Info size={15} />
            <span>
              {liveError.startsWith("保存月度预算") ||
              liveError.startsWith("读取月度预算")
                ? liveError
                : `网卡计数器读取失败：${liveError}`}
            </span>
          </div>
        )}
        {report && !report.enabled && (
          <div className="net-warning" role="status">
            <Info size={15} />
            <span>
              网络流量采集已在配置中关闭（config.json 的 network.enabled =
              false）。
            </span>
          </div>
        )}
        {report &&
          report.enabled &&
          !report.sampling &&
          captureEnabled !== false &&
          !demo && (
            <div className="net-warning" role="status">
              <Info size={15} />
              <span>网络采样器未运行：当前进程未启用采集。</span>
            </div>
          )}
        {report?.paused && (
          <div className="net-warning" role="status">
            <Info size={15} />
            <span>
              采集已暂停：暂停期间不读取网卡计数器，恢复后从新的基线开始累计。
            </span>
          </div>
        )}
        <div className="net-live-grid">
          <div className="net-speed-card down">
            <span className="net-speed-label">
              <ArrowDown size={15} aria-hidden="true" /> 下载速度
            </span>
            <strong
              aria-label={`下载速度 ${formatRate(live?.down_bytes_per_sec ?? 0)}`}
            >
              {formatRate(live?.down_bytes_per_sec ?? 0)}
            </strong>
          </div>
          <div className="net-speed-card up">
            <span className="net-speed-label">
              <ArrowUp size={15} aria-hidden="true" /> 上传速度
            </span>
            <strong
              aria-label={`上传速度 ${formatRate(live?.up_bytes_per_sec ?? 0)}`}
            >
              {formatRate(live?.up_bytes_per_sec ?? 0)}
            </strong>
          </div>
          <TrafficTotalCard
            label={presetLabel(rangePreset)}
            down={liveTotals?.range_down_bytes ?? 0}
            up={liveTotals?.range_up_bytes ?? 0}
          />
          <TrafficTotalCard
            label="累计"
            down={liveTotals?.total_down_bytes ?? 0}
            up={liveTotals?.total_up_bytes ?? 0}
          />
        </div>
      </Panel>

      <BudgetPanel
        status={report?.budget ?? null}
        loading={loading}
        error={error}
        onRefresh={onRefresh}
        onToast={onToast}
      />

      <TrafficTrendPanel
        report={report}
        loading={loading}
        error={error}
        overYear={overYear}
        chartData={chartData}
        tableRows={tableRows}
      />

      <div className="net-detail-grid">
        <Panel
          className="net-adapter-panel"
          title="网卡选择"
          eyebrow="ADAPTERS"
          hint="自动：优先选择累计流量最大的物理网卡，连续 30 秒无流量且另一张网卡累计更多时切换。全部：汇总所有已连接网卡（VPN/隧道与物理网卡可能重复计数）。指定：只统计所选网卡。"
          action={
            report ? (
              <div className="net-adapter-control">
                <span className="net-adapter-current">
                  当前策略：
                  <b>{selectionLabel(report.selection, report.interfaces)}</b>
                </span>
                <DropdownSelect
                  value={selectionOption(report.selection)}
                  options={options}
                  onChange={(next) => void changeSelection(next)}
                  ariaLabel="网络网卡选择"
                  triggerLabel={saving ? "正在保存…" : "切换网卡"}
                  searchable
                  searchPlaceholder="搜索网卡名称或描述"
                  menuMinWidth={320}
                />
              </div>
            ) : undefined
          }
        >
          {report ? (
            <>
              {selectionError && (
                <div className="net-warning" role="alert">
                  <Info size={15} />
                  <span>{selectionError}</span>
                </div>
              )}
              {report.interfaces.length === 0 ? (
                <Empty
                  text="尚未读取到网卡列表"
                  detail={
                    report.sampling
                      ? "第一次采样后这里会列出可用网卡。"
                      : "启动采集后第一次采样会读取网卡列表。"
                  }
                />
              ) : (
                <ul className="net-adapter-list" aria-label="网卡列表">
                  {report.interfaces.map((item) => {
                    const selected =
                      report.selection.mode === "specific" &&
                      report.selection.adapter === item.id;
                    return (
                      <li
                        key={item.id}
                        className={
                          "net-adapter-item" +
                          (item.is_up ? "" : " offline") +
                          (selected ? " selected" : "")
                        }
                      >
                        <div className="net-adapter-head">
                          <b>{item.name || item.description}</b>
                          <span className="net-badges">
                            {selected && <em className="chosen">已选</em>}
                            <em>{item.is_hardware ? "物理" : "虚拟"}</em>
                            <em className={item.is_up ? "online" : "offline"}>
                              {item.is_up ? "已连接" : "未连接"}
                            </em>
                          </span>
                        </div>
                        {item.description &&
                          item.name &&
                          item.description !== item.name && (
                            <small className="net-adapter-desc">
                              {item.description}
                            </small>
                          )}
                        <div className="net-adapter-meta">
                          <span>
                            链路 {formatLinkSpeed(item.link_speed_bps)}
                          </span>
                          <span>
                            累计 ↓ {formatBytes(item.in_octets)} · ↑{" "}
                            {formatBytes(item.out_octets)}
                          </span>
                          <span>
                            速率 ↓ {formatRate(item.down_bytes_per_sec)} · ↑{" "}
                            {formatRate(item.up_bytes_per_sec)}
                          </span>
                        </div>
                      </li>
                    );
                  })}
                </ul>
              )}
            </>
          ) : (
            <Empty
              text={loading ? "正在读取网卡列表…" : "暂时无法读取网卡列表"}
            />
          )}
        </Panel>

        <Panel
          title="每日明细"
          eyebrow="DAILY HISTORY"
          hint="表格只列出有流量的日期，按日期倒序显示所选时段内的记录。导入与导出 TrafficMonitor 历史流量请在「偏好设置 → 数据备份」中操作。"
        >
          {overYear ? (
            <Empty
              text="超过一年的自定义时段仅显示汇总数据"
              detail="缩小日期范围到一年以内即可查看每日明细。"
            />
          ) : tableRows.length > 0 ? (
            <div className="net-table-wrap">
              <table className="net-table">
                <thead>
                  <tr>
                    <th scope="col">日期</th>
                    <th scope="col">下载</th>
                    <th scope="col">上传</th>
                    <th scope="col">合计</th>
                  </tr>
                </thead>
                <tbody>
                  {tableRows.map((row: NetworkDaily) => (
                    <tr
                      key={row.date}
                      className={row.date === report?.today.date ? "today" : ""}
                    >
                      <th scope="row">{row.date}</th>
                      <td>{formatBytes(row.down_bytes)}</td>
                      <td>{formatBytes(row.up_bytes)}</td>
                      <td>{formatBytes(row.down_bytes + row.up_bytes)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          ) : (
            <Empty text="所选时段暂无每日明细" />
          )}
        </Panel>
      </div>

      <Note>
        <ShieldCheck size={15} aria-hidden="true" />
        <span>
          隐私：网络流量只保存每天的上下行字节总量；不保存
          URL、域名、数据包内容、IP 或 MAC 地址。你选择的网卡以接口 GUID
          保存在数据目录的 network-settings.json
          中，网卡名称只存在于内存与当前界面。
        </span>
      </Note>
    </div>
  );
}

/** Compact network summary card shown on the overview page. */
export function NetworkOverviewCard({
  report: fetchedReport,
  loading,
  error,
  demo = false,
  onOpen,
}: {
  report: NetworkReport | null;
  loading: boolean;
  error: string;
  demo?: boolean;
  onOpen: () => void;
}) {
  const report = error ? null : fetchedReport;
  const liveFromHook = useNetworkLive(!demo);
  const shown = report
    ? withLiveToday(report, liveFromHook ?? report.live)
    : null;
  return (
    <Panel
      className="wide-panel net-overview-card"
      title="网络流量"
      eyebrow="NETWORK TRAFFIC"
      hint="每日上下行字节总量，由后台低频采样网卡累计计数器得出；点击查看趋势与网卡选择。"
      action={<ViewLink onClick={onOpen}>查看网络流量</ViewLink>}
    >
      {shown ? (
        <>
          <div className="net-overview-grid">
            <div className="net-overview-metric">
              <span>今日下载</span>
              <strong>{formatBytes(shown.today.down_bytes)}</strong>
            </div>
            <div className="net-overview-metric">
              <span>今日上传</span>
              <strong>{formatBytes(shown.today.up_bytes)}</strong>
            </div>
            <div className="net-overview-metric">
              <span>实时下载</span>
              <strong>{formatRate(shown.live.down_bytes_per_sec)}</strong>
            </div>
            <div className="net-overview-metric">
              <span>实时上传</span>
              <strong>{formatRate(shown.live.up_bytes_per_sec)}</strong>
            </div>
          </div>
          {shown.budget.enabled && shown.budget.limit_bytes > 0 && (
            <div className="net-overview-budget">
              <div className="net-budget-headline compact">
                <span>月度预算</span>
                <strong>{shown.budget.used_percent}%</strong>
                <span>{budgetRemainingLabel(shown.budget)}</span>
              </div>
              <BudgetProgressBar
                status={shown.budget}
                label="月度预算使用进度（总览）"
              />
              <small>{budgetForecastSummary(shown.budget)}</small>
            </div>
          )}
        </>
      ) : (
        <Empty
          text={error || (loading ? "正在读取网络流量…" : "暂无网络流量数据")}
        />
      )}
    </Panel>
  );
}
