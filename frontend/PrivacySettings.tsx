import { useEffect, useId, useMemo, useState } from "react";
import {
  Check,
  EyeOff,
  Lock,
  Plus,
  Power,
  Search,
  ShieldCheck,
  Trash2,
} from "lucide-react";
import * as service from "./service";
import { Note, Panel } from "./components";
import { pauseSummary } from "./pauseStatus";
import type { Status } from "./types";

export type PrivacySettingsProps = {
  status?: Status | null;
  onQuitRequest: () => void;
};

/** Observed apps not already ignored, matching a case-insensitive query. */
export function filterObservedApps(
  observed: string[],
  ignored: string[],
  query: string,
): string[] {
  const ignoredLower = new Set(ignored.map((app) => app.toLowerCase()));
  const needle = query.trim().toLowerCase();
  return observed.filter((app) => {
    const lower = app.toLowerCase();
    return !ignoredLower.has(lower) && (!needle || lower.includes(needle));
  });
}

export default function PrivacySettings({
  status = null,
  onQuitRequest,
}: PrivacySettingsProps) {
  const desktop = service.desktop;
  const manualInputId = useId();
  const [ignored, setIgnored] = useState<string[]>([]);
  const [observed, setObserved] = useState<string[]>([]);
  const [loading, setLoading] = useState(desktop);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const [manualApp, setManualApp] = useState("");
  const [appQuery, setAppQuery] = useState("");
  const pause = pauseSummary(status);

  useEffect(() => {
    if (!desktop) return;
    let cancelled = false;
    setLoading(true);
    Promise.all([service.getPrivacySettings(), service.listObservedApps()])
      .then(([settings, apps]) => {
        if (cancelled) return;
        setIgnored(settings.ignored_apps);
        setObserved(apps);
        setError("");
      })
      .catch((e) => {
        if (!cancelled) setError(`读取隐私设置失败：${String(e)}`);
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [desktop]);

  const candidates = useMemo(
    () => filterObservedApps(observed, ignored, appQuery),
    [observed, ignored, appQuery],
  );

  const persist = async (
    next: string[],
    success: string,
    onSuccess?: () => void,
  ) => {
    if (!desktop) return;
    setSaving(true);
    setError("");
    setNotice("");
    try {
      const saved = await service.setIgnoredApps(next);
      setIgnored(saved.ignored_apps);
      setNotice(success);
      onSuccess?.();
    } catch (e) {
      setError(`保存采集排除列表失败：${String(e)}`);
    } finally {
      setSaving(false);
    }
  };

  const addManual = () => {
    const value = manualApp.trim();
    if (!value || saving || !desktop) return;
    void persist([...ignored, value], `已添加忽略：${value}`, () =>
      setManualApp(""),
    );
  };

  const removeApp = (app: string) => {
    if (saving || !desktop) return;
    void persist(
      ignored.filter((item) => item !== app),
      `已移除忽略：${app}`,
    );
  };

  const addObserved = (app: string) => {
    if (saving || !desktop) return;
    void persist([...ignored, app], `已添加忽略：${app}`);
  };

  const disabled = !desktop || loading || saving;

  return (
    <>
      <Panel
        title="隐私边界"
        eyebrow="BUILT TO BE PRIVATE"
        hint="活动明细仅保存在本机。若手动启用 MongoDB，日统计会按你的配置同步。"
        className="privacy-panel"
      >
        <div className="privacy-summary">
          <span className="privacy-summary-icon" aria-hidden="true">
            <ShieldCheck size={24} />
          </span>
          <div>
            <h3>统计行为，不记录内容</h3>
            <p>只保留输入活动的统计，不读取你的私人内容。</p>
          </div>
        </div>
        <dl className="privacy-boundaries">
          <div className="privacy-allowed">
            <dt>
              <Check size={16} aria-hidden="true" />
              仅记录统计
            </dt>
            <dd>键名计数、点击次数</dd>
            <dd>滚动方向、应用名称</dd>
          </div>
          <div>
            <dt>
              <ShieldCheck size={16} aria-hidden="true" />
              不记录内容
            </dt>
            <dd>输入文本、密码</dd>
            <dd>窗口标题、剪贴板</dd>
          </div>
        </dl>
        <div className="privacy-autopause">
          <Lock size={16} aria-hidden="true" />
          <div>
            <h3>锁屏自动暂停</h3>
            <p>
              锁屏或 Windows 会话断开时自动暂停键鼠、前台时长与网络采集；
              解锁或重连后自动恢复。手动暂停不会被解锁 /
              重连清除，需要手动继续。
            </p>
            <p className="privacy-current-state" role="status">
              当前状态：{status ? pause.reasonText : "正在连接"}
            </p>
          </div>
        </div>
        <div className="privacy-footer">
          <p>
            关闭窗口仅收起至托盘，继续采集。
            <br />
            保存并退出才会停止程序。
          </p>
          <button
            className="danger-button"
            disabled={!desktop}
            onClick={onQuitRequest}
          >
            <Power size={15} />
            保存并退出
          </button>
        </div>
      </Panel>

      <Panel
        title="采集排除"
        eyebrow="EXCLUDE APPS"
        hint="被忽略应用在前台时，不统计键鼠输入与前台时长；网络流量按整机总量采集，不按应用区分。"
        action={
          <span className="panel-tag">
            {loading ? "读取中…" : `${ignored.length} 个已忽略`}
          </span>
        }
        className="privacy-panel privacy-exclude-panel"
      >
        <div className="privacy-exclude-intro">
          <span className="privacy-summary-icon" aria-hidden="true">
            <EyeOff size={22} />
          </span>
          <div>
            <h3>在前台时暂停统计这些应用</h3>
            <p>
              按进程文件名匹配，不区分大小写（例如 <code>chrome.exe</code>
              ）。被忽略应用位于前台时，按键、点击、滚轮和前台时长全部不计数，
              也不会触发按键反馈；切回其它应用后立即恢复，历史记录保持不变。
            </p>
          </div>
        </div>

        <div className="privacy-exclude-rules">
          <p>
            <b>浏览器按整个进程忽略：</b>
            将浏览器加入列表会忽略它的全部窗口，不区分普通窗口或隐私窗口；
            FlowDesk 不读取窗口标题，也不会只忽略某一个网站。
          </p>
          <p>
            <b>网络流量不受影响：</b>
            网络采集没有按应用归属的统计，排除列表不会排除网络流量；
            只有手动暂停或锁屏 / 会话自动暂停会暂停网络采集。
          </p>
          <p>
            <b>保存在本机：</b>
            列表保存在数据目录的 <code>privacy-settings.json</code>
            ，不会写入统计数据库或 MongoDB 同步。
          </p>
        </div>

        {!desktop && (
          <Note>
            浏览器预览仅可查看隐私说明，修改采集排除列表需要在桌面端进行。
          </Note>
        )}
        {error && (
          <p className="privacy-error" role="alert">
            {error}
          </p>
        )}
        {notice && (
          <p className="privacy-notice" role="status">
            {notice}
          </p>
        )}

        <div className="privacy-exclude-grid">
          <section className="privacy-exclude-card" aria-label="当前忽略的应用">
            <h3>当前忽略列表</h3>
            {ignored.length === 0 ? (
              <p className="privacy-empty">
                {loading
                  ? "正在读取…"
                  : "尚未忽略任何应用。可以手动输入，或从右侧已观察应用中选择。"}
              </p>
            ) : (
              <ul className="privacy-ignored-list">
                {ignored.map((app) => (
                  <li key={app}>
                    <code>{app}</code>
                    <button
                      type="button"
                      className="icon-button"
                      aria-label={`移除忽略 ${app}`}
                      data-tip="移除忽略"
                      disabled={disabled}
                      onClick={() => removeApp(app)}
                    >
                      <Trash2 size={13} />
                    </button>
                  </li>
                ))}
              </ul>
            )}
            <form
              className="privacy-add-form"
              onSubmit={(event) => {
                event.preventDefault();
                addManual();
              }}
            >
              <label htmlFor={manualInputId}>手动添加应用名</label>
              <div className="privacy-add-row">
                <input
                  id={manualInputId}
                  value={manualApp}
                  placeholder="例如 secret.exe"
                  spellCheck={false}
                  autoComplete="off"
                  disabled={disabled}
                  onChange={(event) => setManualApp(event.target.value)}
                />
                <button
                  type="submit"
                  className="primary-button"
                  disabled={disabled || manualApp.trim().length === 0}
                >
                  <Plus size={14} />
                  添加忽略
                </button>
              </div>
            </form>
          </section>

          <section className="privacy-exclude-card" aria-label="已观察应用">
            <h3>从已观察应用中选择</h3>
            <div className="privacy-app-search">
              <Search size={14} aria-hidden="true" />
              <input
                aria-label="搜索已观察应用"
                placeholder="搜索已观察应用…"
                value={appQuery}
                spellCheck={false}
                autoComplete="off"
                disabled={!desktop}
                onChange={(event) => setAppQuery(event.target.value)}
              />
            </div>
            {candidates.length === 0 ? (
              <p className="privacy-empty">
                {loading
                  ? "正在读取…"
                  : observed.length === 0
                    ? "还没有前台应用记录。"
                    : appQuery.trim()
                      ? "没有匹配的已观察应用。"
                      : "所有已观察应用都已被忽略。"}
              </p>
            ) : (
              <ul className="privacy-observed-list">
                {candidates.map((app) => (
                  <li key={app}>
                    <code>{app}</code>
                    <button
                      type="button"
                      className="secondary-button"
                      aria-label={`忽略 ${app}`}
                      disabled={disabled}
                      onClick={() => addObserved(app)}
                    >
                      忽略
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </section>
        </div>
      </Panel>

      <Panel
        title="本地只读 MCP"
        eyebrow="READ-ONLY MCP"
        className="privacy-panel privacy-mcp-panel"
      >
        <div className="privacy-exclude-intro">
          <span className="privacy-summary-icon" aria-hidden="true">
            <ShieldCheck size={22} />
          </span>
          <div>
            <h3>
              FlowDesk 自身不联网，但 MCP 客户端可能把工具结果发给模型提供方。
            </h3>
            <p>
              可通过 <code>flowdesk-desktop.exe --mcp-stdio</code>{" "}
              启动独立的本地只读 MCP 入口（可选{" "}
              <code>--data-dir &lt;数据目录&gt;</code>
              ）：只通过标准输入输出按需读取数据并在 EOF
              时退出，不监听端口、不创建
              WebView、不常驻轮询、不访问网络，也不提供写入、改期、删除或自动排程工具。
            </p>
          </div>
        </div>
        <div className="privacy-exclude-rules">
          <p>
            <b>只读快照：</b>
            工具读取临时快照与校验后的文档，不修改源数据库、WAL/SHM 或数据文件；
            被忽略应用的记录不会出现在输出中。
          </p>
          <p>
            <b>失败关闭：</b>
            数据缺失、陈旧、损坏或版本过新时返回 <code>no_data</code>/
            <code>partial</code>、<code>unknown_seconds</code> 或{" "}
            <code>null</code>，不会把 0
            当作结论；不返回原始数据库、逐键明细、窗口标题、路径、token、配置或网卡硬件信息。
          </p>
        </div>
        <div className="privacy-mcp-tools">
          <h3>工具与返回字段</h3>
          <ul>
            <li>
              <code>get_day_summary(date, top_n?)</code>
              ：输入总量/活跃秒、应用 Top N
              与分类、前台时长、网络上下行、计划/完成待办计数与会议计数。
            </li>
            <li>
              <code>get_range_summary(start, end, top_n?)</code>
              ：区间合计、各口径覆盖与缺失日期、未知秒、与上一等长周期的对比及增量。
            </li>
            <li>
              <code>get_timeline_summary(date, top_n?)</code>
              ：24 小时输入与前台聚合、应用与分类；不返回窗口标题（
              <code>window_titles_included: false</code>）。
            </li>
            <li>
              <code>get_todo_review_context(date?)</code>
              ：周回顾完成/逾期/计划/收件箱/未动/重点计数与负荷分钟；不返回待办标题、备注、标签或进展内容。
            </li>
            <li>
              <code>get_data_inventory()</code>
              ：可用日期、schema
              版本、陈旧状态、暂停/忽略/归档导致的缺口及隐私标记。
            </li>
          </ul>
          <p>
            只读限制：单次区间最多 92 天，<code>top_n</code> 为
            1–20，单个结果上限 64 KiB。随包提供 <code>mcp/SKILL.md</code> 与{" "}
            <code>mcp/config.example.json</code>，含「今日简报 / 本周回顾 /
            对比上周」提示词模板。
          </p>
        </div>
      </Panel>
    </>
  );
}
