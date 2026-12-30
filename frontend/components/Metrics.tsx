import {
  Activity,
  ArrowDownRight,
  ArrowUpRight,
  Clock3,
  Info,
  Keyboard,
  Minus,
  Mouse,
} from "lucide-react";
import { delta, duration, minuteCoverage, number } from "../lib";
import type { Report } from "../types";
import { showTipFor } from "../tip";

export function Change({
  value,
  previous,
  compare = true,
}: {
  value: number;
  previous: number | null;
  compare?: boolean;
}) {
  const d = compare && previous !== null ? delta(value, previous) : null;
  return (
    <span
      className={
        "change " + (d === null ? "neutral" : d >= 0 ? "positive" : "negative")
      }
    >
      {d === null ? (
        <Minus size={12} />
      ) : d >= 0 ? (
        <ArrowUpRight size={12} />
      ) : (
        <ArrowDownRight size={12} />
      )}{" "}
      {!compare
        ? "未对比"
        : d === null
          ? "无可比数据"
          : Math.abs(d).toFixed(1) + "%"}
      <span className="change-caption">
        {!compare
          ? "超过一年"
          : previous === null
            ? "无可比时段"
            : "较上一时段"}
      </span>
    </span>
  );
}
export function Metrics({ report }: { report: Report }) {
  const a = report.current,
    b = report.previous;
  const coverage = minuteCoverage(report);
  // Active time only exists since the minute journal started; name the limit
  // when the chosen range reaches further back than the journal does.
  const activeFoot =
    "仅累加有输入的秒 · 非使用时长" +
    (coverage.kind === "partial"
      ? ` · 分钟明细自 ${coverage.from} 起`
      : coverage.kind === "none"
        ? coverage.from
          ? ` · 所选时段早于分钟明细记录（${coverage.from}）`
          : " · 尚未产生分钟明细"
        : "");
  const items = [
    {
      label: "键盘输入",
      value: number(a.totals.keys),
      unit: "次",
      previous: b?.totals.keys ?? null,
      raw: a.totals.keys,
      icon: Keyboard,
      color: "gold",
      foot: "按键释放计数 · 不记录文字内容",
    },
    {
      label: "鼠标点击",
      value: number(a.totals.clicks),
      unit: "次",
      previous: b?.totals.clicks ?? null,
      raw: a.totals.clicks,
      icon: Mouse,
      color: "blue",
      foot: "独立计算 · 不包含滚轮事件",
    },
    {
      label: "输入活跃时长",
      value: duration(a.activity.active_seconds).split(" ")[0],
      unit: duration(a.activity.active_seconds).split(" ")[1],
      previous: b?.activity.active_seconds ?? null,
      raw: a.activity.active_seconds,
      icon: Clock3,
      color: "mint",
      foot: activeFoot,
    },
    {
      label: "峰值输入速率",
      value: number(a.peak_kps),
      unit: "键/秒",
      previous: b?.peak_kps ?? null,
      raw: a.peak_kps,
      icon: Activity,
      color: "silver",
      foot: "1 秒窗口峰值 · 不是打字 WPM",
    },
  ];
  return (
    <div className="metrics">
      {items.map((m) => (
        <article className={"metric " + m.color} key={m.label}>
          <div className="metric-top">
            <span className="metric-label">
              {m.label}
              <button
                type="button"
                className="metric-help"
                aria-label={`${m.label}说明`}
                data-tip={m.foot}
                onClick={(event) => showTipFor(event.currentTarget)}
              >
                <Info size={12} aria-hidden="true" />
              </button>
            </span>
            <span className="metric-icon">
              <m.icon size={17} />
            </span>
          </div>
          <div className="metric-number">
            {m.value}
            <small>{m.unit}</small>
          </div>
          <Change
            value={m.raw}
            previous={m.previous}
            compare={report.compare}
          />
        </article>
      ))}
    </div>
  );
}
