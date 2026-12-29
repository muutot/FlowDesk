import { useMemo, useState } from "react";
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
import {
  ArrowDown,
  ArrowUp,
  Info,
  RefreshCw,
  ShieldCheck,
  Upload,
} from "lucide-react";
import { DropdownSelect, Empty, Note, Panel, ViewLink } from "./components";
import Dialog from "./Dialog";
import * as service from "./service";
import { useNetworkLive } from "./useNetworkLive";
import {
  formatBytes,
  formatLinkSpeed,
  formatRate,
  networkAdapterOptions,
  networkChartDays,
  networkStatusLabel,
  optionSelection,
  selectionLabel,
  selectionOption,
  sumTraffic,
  withLiveToday,
} from "./network";
import type {
  NetworkDaily,
  NetworkReport,
  TrafficMonitorImportSummary,
} from "./types";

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

export type NetworkPageProps = {
  report: NetworkReport | null;
  error: string;
  loading: boolean;
  demo: boolean;
  captureEnabled?: boolean;
  onRefresh: () => void;
  onToast: (message: string) => void;
};

function StatCard({
  label,
  down,
  up,
}: {
  label: string;
  down: number;
  up: number;
}) {
  return (
    <article className="net-stat-card">
      <span className="net-stat-label">{label}</span>
      <div className="net-stat-row down">
        <ArrowDown size={13} aria-hidden="true" />
        <b>{formatBytes(down)}</b>
        <small>下载</small>
      </div>
      <div className="net-stat-row up">
        <ArrowUp size={13} aria-hidden="true" />
        <b>{formatBytes(up)}</b>
        <small>上传</small>
      </div>
    </article>
  );
}

/** Preview shown after picking a TrafficMonitor `history_traffic.dat` file. */
export function TrafficMonitorImportDialog({
  preview,
  busy,
  error,
  onCancel,
  onConfirm,
}: {
  preview: TrafficMonitorImportSummary;
  busy: boolean;
  error: string;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  return (
    <Dialog
      title="导入 TrafficMonitor 历史流量"
      onClose={() => {
        if (!busy) onCancel();
      }}
    >
      <p>
        文件包含 <b>{preview.days}</b> 天记录（{preview.first_date} —{" "}
        {preview.last_date}）
      </p>
      <ul className="net-import-summary">
        <li>
          <span>下载合计</span>
          <b>{formatBytes(preview.down_bytes)}</b>
        </li>
        <li>
          <span>上传合计</span>
          <b>{formatBytes(preview.up_bytes)}</b>
        </li>
      </ul>
      <Note>
        {preview.existing_days > 0
          ? `FlowDesk 已记录其中 ${preview.existing_days} 天，导入后这些日期会改用文件中的数值。`
          : "FlowDesk 尚未记录这些日期，导入后直接写入。"}
        文件中没有的日期保持不变；晚于今天的记录会被忽略。数值按 TrafficMonitor 的
        KB（1024 字节）换算为字节。
      </Note>
      {error && (
        <div className="net-warning" role="alert">
          <Info size={15} />
          <span>{error}</span>
        </div>
      )}
      <div className="button-row">
        <button
          type="button"
          className="secondary-button"
          disabled={busy}
          onClick={onCancel}
        >
          取消
        </button>
        <button
          type="button"
          className="primary-button"
          disabled={busy}
          onClick={onConfirm}
        >
          {busy ? "正在导入…" : "确认导入"}
        </button>
      </div>
    </Dialog>
  );
}

export default function NetworkPage({
  report,
  error,
  loading,
  demo,
  captureEnabled,
  onRefresh,
  onToast,
}: NetworkPageProps) {
  const liveFromHook = useNetworkLive(!demo);
  const [saving, setSaving] = useState(false);
  const [selectionError, setSelectionError] = useState("");
  const [tmDraft, setTmDraft] = useState<{
    text: string;
    preview: TrafficMonitorImportSummary;
  } | null>(null);
  const [tmBusy, setTmBusy] = useState(false);
  const [tmError, setTmError] = useState("");
  const live = demo ? report?.live : (liveFromHook ?? report?.live);
  const shown = useMemo(
    () => (report ? withLiveToday(report, live) : null),
    [report, live],
  );
  const chartDays = useMemo(
    () => (shown ? networkChartDays(shown, live) : []),
    [shown, live],
  );
  const chartData = useMemo(
    () =>
      chartDays.map((row) => ({
        date: row.date,
        label: row.date.slice(5).replace("-", "/"),
        down: row.down_bytes,
        up: row.up_bytes,
      })),
    [chartDays],
  );
  const rangeTotals = useMemo(() => sumTraffic(chartDays), [chartDays]);
  const tableRows = useMemo(
    () =>
      [...chartDays]
        .reverse()
        .filter((row) => row.up_bytes > 0 || row.down_bytes > 0),
    [chartDays],
  );
  const options = useMemo(() => {
    const base = networkAdapterOptions(shown?.interfaces ?? []);
    if (shown) {
      const value = selectionOption(shown.selection);
      if (!base.some((option) => option.value === value)) {
        base.push({
          value,
          label: selectionLabel(shown.selection, shown.interfaces),
        });
      }
    }
    return base;
  }, [shown]);
  const hasTraffic = chartDays.some(
    (row) => row.down_bytes > 0 || row.up_bytes > 0,
  );
  const stateText = demo
    ? "演示数据"
    : shown
      ? networkStatusLabel({
          enabled: shown.enabled,
          sampling: shown.sampling,
          paused: shown.paused,
          captureEnabled,
        })
      : loading
        ? "正在读取…"
        : "等待采样";
  const idle = !demo && (!shown || shown.paused || !shown.sampling || !shown.enabled);

  async function changeSelection(value: string) {
    if (!shown || saving) return;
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

  async function chooseTrafficMonitorImport() {
    if (tmBusy) return;
    setTmBusy(true);
    setTmError("");
    try {
      const text = await service.selectTrafficMonitorHistory();
      if (text === null) return;
      const preview = await service.previewTrafficMonitorImport(text);
      setTmDraft({ text, preview });
    } catch (e) {
      onToast("无法读取 TrafficMonitor 历史流量：" + String(e));
    } finally {
      setTmBusy(false);
    }
  }

  async function confirmTrafficMonitorImport() {
    if (!tmDraft || tmBusy) return;
    setTmBusy(true);
    setTmError("");
    try {
      const summary = await service.importTrafficMonitorHistory(tmDraft.text);
      setTmDraft(null);
      onToast(
        `已导入 ${summary.days} 天 TrafficMonitor 历史流量（${summary.first_date} — ${summary.last_date}）`,
      );
      onRefresh();
    } catch (e) {
      setTmError(String(e));
      onToast("导入 TrafficMonitor 历史流量失败：" + String(e));
    } finally {
      setTmBusy(false);
    }
  }

  function closeTrafficMonitorImport() {
    if (tmBusy) return;
    setTmDraft(null);
    setTmError("");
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
        {shown?.live.error && (
          <div className="net-warning" role="alert">
            <Info size={15} />
            <span>网卡计数器读取失败：{shown.live.error}</span>
          </div>
        )}
        {shown && !shown.enabled && (
          <div className="net-warning" role="status">
            <Info size={15} />
            <span>
              网络流量采集已在配置中关闭（config.json 的 network.enabled = false）。
            </span>
          </div>
        )}
        {shown &&
          shown.enabled &&
          !shown.sampling &&
          captureEnabled !== false &&
          !demo && (
            <div className="net-warning" role="status">
              <Info size={15} />
              <span>网络采样器未运行：当前进程未启用采集。</span>
            </div>
          )}
        {shown?.paused && (
          <div className="net-warning" role="status">
            <Info size={15} />
            <span>采集已暂停：暂停期间不读取网卡计数器，恢复后从新的基线开始累计。</span>
          </div>
        )}
        <div className="net-live-grid">
          <div className="net-speed-card down">
            <span className="net-speed-label">
              <ArrowDown size={15} aria-hidden="true" /> 下载速度
            </span>
            <strong aria-label={`下载速度 ${formatRate(live?.down_bytes_per_sec ?? 0)}`}>
              {formatRate(live?.down_bytes_per_sec ?? 0)}
            </strong>
          </div>
          <div className="net-speed-card up">
            <span className="net-speed-label">
              <ArrowUp size={15} aria-hidden="true" /> 上传速度
            </span>
            <strong aria-label={`上传速度 ${formatRate(live?.up_bytes_per_sec ?? 0)}`}>
              {formatRate(live?.up_bytes_per_sec ?? 0)}
            </strong>
          </div>
          <div className="net-today-card">
            <span className="net-speed-label">今日（{shown?.today.date ?? "—"}）</span>
            <div className="net-today-totals">
              <span>
                <ArrowDown size={12} aria-hidden="true" /> 下载{" "}
                <b>{formatBytes(shown?.today.down_bytes ?? 0)}</b>
              </span>
              <span>
                <ArrowUp size={12} aria-hidden="true" /> 上传{" "}
                <b>{formatBytes(shown?.today.up_bytes ?? 0)}</b>
              </span>
            </div>
          </div>
        </div>
      </Panel>

      {shown && (
        <div className="net-stat-grid" aria-label="流量汇总">
          <StatCard
            label="今日"
            down={shown.today.down_bytes}
            up={shown.today.up_bytes}
          />
          <StatCard
            label="所选时段"
            down={rangeTotals.down_bytes}
            up={rangeTotals.up_bytes}
          />
          <StatCard
            label={`本月（${shown.month.month}）`}
            down={shown.month.down_bytes}
            up={shown.month.up_bytes}
          />
          <StatCard
            label="累计"
            down={shown.total.down_bytes}
            up={shown.total.up_bytes}
          />
        </div>
      )}

      <Panel
        className="wide-panel"
        title="每日流量趋势"
        eyebrow="DAILY TRAFFIC"
        hint="按本机日期汇总每日上传与下载字节数（1 KB = 1024 B）。历史只保存每天一行总量，不保存连接明细。"
        action={
          shown ? (
            <span className="panel-tag">
              {shown.start.replaceAll("-", ".")} — {shown.end.replaceAll("-", ".")}
            </span>
          ) : undefined
        }
      >
        {!shown && loading ? (
          <div className="net-loading">
            <RefreshCw size={18} className="spinning" />
            <span>正在读取网络流量记录…</span>
          </div>
        ) : shown && hasTraffic ? (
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
                      <stop offset="0%" stopColor="var(--blue)" stopOpacity={0.28} />
                      <stop offset="100%" stopColor="var(--blue)" stopOpacity={0} />
                    </linearGradient>
                    <linearGradient id="netUpFill" x1="0" y1="0" x2="0" y2="1">
                      <stop offset="0%" stopColor="var(--gold)" stopOpacity={0.22} />
                      <stop offset="100%" stopColor="var(--gold)" stopOpacity={0} />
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
        ) : shown ? (
          <Empty
            text="这个时段还没有网络流量记录"
            detail="桌面端每 5 秒读取一次网卡累计计数器，并累计到当天的上传/下载总量。"
          />
        ) : (
          <Empty
            text={error ? "暂时无法读取网络流量" : "还没有网络流量记录"}
          />
        )}
      </Panel>

      <div className="net-detail-grid">
        <Panel
          title="网卡选择"
          eyebrow="ADAPTERS"
          hint="自动：优先选择累计流量最大的物理网卡，连续 30 秒无流量且另一张网卡累计更多时切换。全部：汇总所有已连接网卡（VPN/隧道与物理网卡可能重复计数）。指定：只统计所选网卡。"
        >
          {shown ? (
            <>
              <div className="net-adapter-control">
                <span className="net-adapter-current">
                  当前策略：<b>{selectionLabel(shown.selection, shown.interfaces)}</b>
                </span>
                <DropdownSelect
                  value={selectionOption(shown.selection)}
                  options={options}
                  onChange={(next) => void changeSelection(next)}
                  ariaLabel="网络网卡选择"
                  triggerLabel={saving ? "正在保存…" : "切换网卡"}
                  searchable
                  searchPlaceholder="搜索网卡名称或描述"
                  menuMinWidth={320}
                />
              </div>
              {selectionError && (
                <div className="net-warning" role="alert">
                  <Info size={15} />
                  <span>{selectionError}</span>
                </div>
              )}
              {shown.interfaces.length === 0 ? (
                <Empty
                  text="尚未读取到网卡列表"
                  detail={
                    shown.sampling
                      ? "第一次采样后这里会列出可用网卡。"
                      : "启动采集后第一次采样会读取网卡列表。"
                  }
                />
              ) : (
                <ul className="net-adapter-list" aria-label="网卡列表">
                  {shown.interfaces.map((item) => {
                    const selected =
                      shown.selection.mode === "specific" &&
                      shown.selection.adapter === item.id;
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
                          <span>链路 {formatLinkSpeed(item.link_speed_bps)}</span>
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
            <Empty text={loading ? "正在读取网卡列表…" : "暂时无法读取网卡列表"} />
          )}
        </Panel>

        <Panel
          title="每日明细"
          eyebrow="DAILY HISTORY"
          hint="表格只列出有流量的日期，按日期倒序显示所选时段内的记录。"
          action={
            <button
              type="button"
              className="secondary-button net-import-button"
              disabled={!service.desktop || tmBusy}
              onClick={() => void chooseTrafficMonitorImport()}
            >
              <Upload size={13} aria-hidden="true" />
              导入 TrafficMonitor
            </button>
          }
        >
          {tableRows.length > 0 ? (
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
                    <tr key={row.date} className={row.date === shown?.today.date ? "today" : ""}>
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
          隐私：网络流量只保存每天的上下行字节总量；不保存 URL、域名、数据包内容、IP
          或 MAC 地址。你选择的网卡以接口 GUID 保存在数据目录的
          network-settings.json 中，网卡名称只存在于内存与当前界面。
        </span>
      </Note>

      {tmDraft && (
        <TrafficMonitorImportDialog
          preview={tmDraft.preview}
          busy={tmBusy}
          error={tmError}
          onCancel={closeTrafficMonitorImport}
          onConfirm={() => void confirmTrafficMonitorImport()}
        />
      )}
    </div>
  );
}

/** Compact network summary card shown on the overview page. */
export function NetworkOverviewCard({
  report,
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
      action={
        <ViewLink onClick={onOpen}>查看网络流量</ViewLink>
      }
    >
      {shown ? (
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
      ) : (
        <Empty
          text={loading ? "正在读取网络流量…" : error || "暂无网络流量数据"}
        />
      )}
    </Panel>
  );
}
