import { BarChart3, ChevronLeft, ChevronRight, PieChart } from "lucide-react";
import {
  CategoryDonut,
  DayStackChart,
  Empty,
  FgHeatLegend,
  ForegroundCategories,
  ForegroundRanking,
  HourStackChart,
  Panel,
  YearHeatmap,
} from "./components";
import { fgColor, fgLabel } from "./fgTheme";
import {
  FG_PRESETS,
  duration,
  fgPresetLabel,
  fgRangeLabel,
  number,
  shiftFgAnchor,
  type FgPreset,
} from "./lib";
import type { ForegroundReport } from "./types";

export default function ForegroundPage({
  foreground,
  error,
  loading,
  onRefresh,
  appIcons,
  today,
  fgPreset,
  setFgPreset,
  fgView,
  setFgView,
  fgAnchor,
  setFgAnchor,
  fgRange,
  fgIsCurrent,
  fgCatFilter,
  setFgCatFilter,
}: {
  foreground: ForegroundReport | null;
  error: string;
  loading: boolean;
  onRefresh: () => void;
  appIcons: Record<string, string>;
  today: string;
  fgPreset: FgPreset;
  setFgPreset: (p: FgPreset) => void;
  fgView: "bars" | "pie";
  setFgView: (v: "bars" | "pie") => void;
  fgAnchor: string;
  setFgAnchor: (a: string | ((prev: string) => string)) => void;
  fgRange: { start: string; end: string };
  fgIsCurrent: boolean;
  fgCatFilter: string | null;
  setFgCatFilter: (v: string | null) => void;
}) {
  const categoriesMeta = foreground?.categories_meta;
  return (
    <>
      {/* 主图卡片：Hindsight 式卡片头（标题 + 时段/占比切换 + 周期导航）+ 图表 + 图例 */}
      <Panel
        className="wide-panel fg-main-card"
        title={fgPreset === "year" ? "年度前台时长" : "前台时长"}
        eyebrow="FOREGROUND SCREEN TIME"
        hint="前台占用 = 应用处于焦点的时间，不要求有键鼠输入；空闲超过 3 分钟或系统睡眠不计入。与「应用洞察」页的输入活跃是两种口径，互不混用。仅记录进程名，不读取窗口标题。"
        action={
          <div className="fg-card-actions">
            {fgPreset === "year" && <FgHeatLegend />}
            {fgPreset !== "year" && (
              <div
                className="fg-view-toggle"
                role="group"
                aria-label="图表视图"
              >
                <button
                  className={fgView === "bars" ? "selected" : ""}
                  aria-pressed={fgView === "bars"}
                  onClick={() => setFgView("bars")}
                >
                  <BarChart3 size={14} /> 时段
                </button>
                <button
                  className={fgView === "pie" ? "selected" : ""}
                  aria-pressed={fgView === "pie"}
                  onClick={() => setFgView("pie")}
                >
                  <PieChart size={14} /> 占比
                </button>
              </div>
            )}
            <div
              className="fg-range-control"
              role="group"
              aria-label="前台时长统计维度"
            >
              {FG_PRESETS.map((preset) => (
                <button
                  key={preset}
                  className={fgPreset === preset ? "selected" : ""}
                  aria-pressed={fgPreset === preset}
                  onClick={() => {
                    setFgPreset(preset);
                    setFgAnchor(today);
                  }}
                >
                  {fgPresetLabel(preset)}
                </button>
              ))}
            </div>
            <div className="fg-range-nav" role="group" aria-label="周期导航">
              <button
                aria-label="上一时段"
                onClick={() =>
                  setFgAnchor((a) => shiftFgAnchor(fgPreset, a, -1))
                }
              >
                <ChevronLeft size={14} />
              </button>
              <button
                className="fg-period-pill"
                disabled={fgIsCurrent}
                data-tip={fgIsCurrent ? undefined : "回到当前时段"}
                onClick={() => setFgAnchor(today)}
              >
                {fgRangeLabel(fgPreset, fgRange.start, fgRange.end)}
              </button>
              <button
                aria-label="下一时段"
                disabled={fgIsCurrent}
                onClick={() =>
                  setFgAnchor((a) => shiftFgAnchor(fgPreset, a, 1))
                }
              >
                <ChevronRight size={14} />
              </button>
            </div>
          </div>
        }
      >
        {error && (
          <div className="error-banner" role="alert">
            <span>
              {foreground
                ? `前台记录刷新失败，当前显示上次数据：${error}`
                : `读取前台占用记录失败：${error}`}
            </span>
            <button type="button" onClick={onRefresh}>
              重试
            </button>
          </div>
        )}
        {foreground && foreground.total_seconds > 0 ? (
          <>
            {fgPreset === "year" ? (
              <YearHeatmap days={foreground.by_date} />
            ) : fgView === "pie" ? (
              <div className="fg-donut-row">
                <CategoryDonut
                  categories={foreground.categories}
                  total={foreground.total_seconds}
                  categoriesMeta={categoriesMeta}
                />
                <div className="fg-donut-legend">
                  <ForegroundCategories
                    categories={foreground.categories}
                    total={foreground.total_seconds}
                    categoriesMeta={categoriesMeta}
                  />
                </div>
              </div>
            ) : fgPreset === "day" ? (
              <HourStackChart
                hours={foreground.by_hour}
                categoriesMeta={categoriesMeta}
              />
            ) : (
              <DayStackChart
                days={foreground.by_date}
                start={fgRange.start}
                end={fgRange.end}
                labelMode={fgPreset === "week" ? "weekday" : "date"}
                categoriesMeta={categoriesMeta}
              />
            )}
            {fgPreset !== "year" && fgView === "bars" && (
              <div className="fg-legend" aria-label="分类图例">
                {foreground.categories.map((cat) => (
                  <span key={cat.category}>
                    <i
                      style={{
                        background: fgColor(cat.category, categoriesMeta),
                      }}
                    />
                    {fgLabel(cat.category, categoriesMeta)}
                  </span>
                ))}
              </div>
            )}
          </>
        ) : error ? null : loading ? (
          <Empty text="正在读取前台占用记录…" />
        ) : (
          <Empty text="暂无前台占用记录（采集器启动后每 5 秒采样一次）" />
        )}
      </Panel>

      {/* 总览小卡：总时长 / 应用数 / 天数 */}
      <div className="fg-overview-cards">
        <div className="fg-overview-card">
          <span>前台总时长</span>
          <strong>{duration(foreground?.total_seconds ?? 0)}</strong>
        </div>
        <div className="fg-overview-card">
          <span>占用应用</span>
          <strong>
            {number(foreground?.apps.length ?? 0)}
            <small>个</small>
          </strong>
        </div>
        <div className="fg-overview-card">
          <span>覆盖天数</span>
          <strong>
            {number(foreground?.by_date.length ?? 0)}
            <small>天</small>
          </strong>
        </div>
      </div>

      {/* 双列排行卡片：最常用应用 | 最常用分类 */}
      <div className="fg-ranking-grid">
        <Panel
          title="最常占用应用"
          eyebrow="TOP APPLICATIONS"
          hint="不显示归入内置「其它」（No Kind）分类的应用，可在「偏好设置 → 应用分类」中调整归类。"
          action={
            fgCatFilter ? (
              <button
                className="fg-filter-clear"
                onClick={() => setFgCatFilter(null)}
              >
                清除分类筛选
              </button>
            ) : undefined
          }
        >
          {foreground && foreground.apps.length > 0 ? (
            <ForegroundRanking
              apps={foreground.apps}
              total={foreground.total_seconds}
              icons={appIcons}
              filterCategory={fgCatFilter}
              categoriesMeta={categoriesMeta}
            />
          ) : (
            <Empty
              text={
                foreground
                  ? "暂无应用记录"
                  : error
                    ? "暂时无法读取应用排行"
                    : loading
                      ? "正在读取应用排行…"
                      : "暂无应用记录"
              }
            />
          )}
        </Panel>
        <Panel title="最常占用分类" eyebrow="TOP CATEGORIES">
          {foreground && foreground.categories.length > 0 ? (
            <ForegroundCategories
              categories={foreground.categories}
              total={foreground.total_seconds}
              selected={fgCatFilter}
              onSelect={setFgCatFilter}
              categoriesMeta={categoriesMeta}
            />
          ) : (
            <Empty
              text={
                foreground
                  ? "暂无分类记录"
                  : error
                    ? "暂时无法读取分类排行"
                    : loading
                      ? "正在读取分类排行…"
                      : "暂无分类记录"
              }
            />
          )}
        </Panel>
      </div>
    </>
  );
}
