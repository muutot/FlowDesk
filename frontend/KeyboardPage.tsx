import { useState } from "react";
import { Activity, Keyboard, Mouse, Search } from "lucide-react";
import { KeyboardMap, KeyRanking, Panel } from "./components";
import { keyCapCount } from "./compactCount";
import { number } from "./lib";
import type { Period, Report } from "./types";

export default function KeyboardPage({
  report,
  current,
  animateInput,
}: {
  report: Report;
  current: Period;
  animateInput: boolean;
}) {
  const [search, setSearch] = useState("");
  return (
    <>
      <div className="input-summary">
        <div>
          <Keyboard size={20} />
          <b>{number(current.totals.keys)}</b>
          <span>键盘输入</span>
        </div>
        <div>
          <Mouse size={20} />
          <b>{number(current.totals.clicks)}</b>
          <span>鼠标点击</span>
        </div>
        <div>
          <Activity size={20} />
          <b>{number(current.totals.scrolls)}</b>
          <span>滚动事件</span>
        </div>
      </div>
      <Panel
        title="完整键鼠热力分布"
        eyebrow="FULL INPUT MAP"
        hint="完整热力页包含 F 区、导航/方向键、数字小键盘和鼠标全部热区；总览只保留主键盘与鼠标输入摘要。"
        action={
          <span className="panel-tag">
            全键盘 · 小键盘 · 鼠标全量
          </span>
        }
      >
        <KeyboardMap
          counts={current.counts}
          liveCounts={current.live_counts}
          liveStart={report.start}
          liveEnd={report.end}
          animateInput={animateInput}
          formatCount={keyCapCount}
        />
      </Panel>
      <div className="analytics-grid">
        <Panel
          title="键位排行"
          eyebrow="KEY FREQUENCY"
          className="wide-panel"
          action={
            <div className="ranking-tools">
              <span className="panel-tag">前 12 个 · 两行排列</span>
              <label className="search-box">
                <Search size={13} aria-hidden="true" />
                <input
                  aria-label="搜索键名"
                  placeholder="搜索键名"
                  value={search}
                  onChange={(e) => setSearch(e.target.value)}
                />
              </label>
            </div>
          }
        >
          <KeyRanking
            counts={current.counts}
            limit={12}
            search={search}
          />
        </Panel>
      </div>
    </>
  );
}
