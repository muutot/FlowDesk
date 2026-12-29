import { Search } from "lucide-react";
import { AppIcon } from "./AppIcon";
import {
  AppComposition,
  AppIntensity,
  DropdownSelect,
  Empty,
  Panel,
} from "./components";
import { appName, duration, number, type AppInsight } from "./lib";
import {
  limitLabel,
  limitOptions,
  sortOptions,
  type LimitValue,
  type SortKey,
} from "./useAppsView";

export default function AppsPage({
  insightApps,
  appConcentration,
  overallAppIntensity,
  appIcons,
  visibleApps,
  rankedApps,
  sort,
  setSort,
  limit,
  setLimit,
  search,
  setSearch,
}: {
  insightApps: AppInsight[];
  appConcentration: number;
  overallAppIntensity: number;
  appIcons: Record<string, string>;
  visibleApps: AppInsight[];
  rankedApps: AppInsight[];
  sort: SortKey;
  setSort: (v: SortKey) => void;
  limit: LimitValue;
  setLimit: (v: LimitValue) => void;
  search: string;
  setSearch: (v: string) => void;
}) {
  return (
    <>
      <div className="app-overview">
        <div>
          <span>使用应用</span>
          <strong>
            {number(insightApps.length)}
            <small>个</small>
          </strong>
        </div>
        <div>
          <span>前三应用集中度</span>
          <strong>
            {appConcentration.toFixed(1)}
            <small>%</small>
          </strong>
        </div>
        <div>
          <span>平均输入强度</span>
          <strong>
            {overallAppIntensity.toFixed(1)}
            <small>次/活跃分钟</small>
          </strong>
        </div>
        <div>
          <span>主力应用</span>
          <strong className="text-value">
            {insightApps[0] ? appName(insightApps[0].app) : "暂无"}
          </strong>
        </div>
      </div>
      <Panel
        className="wide-panel"
        title="应用输入排行"
        eyebrow="WHERE YOUR INPUT GOES"
        hint="应用名称取自前台进程，不记录窗口标题。输入强度按应用内输入的活跃秒计算；活跃时长不等于应用运行时长。"
        action={
          <div className="app-panel-tools">
            <span className="panel-tag">
              {insightApps.length} 个应用
            </span>
            <label className="search-box app-search">
              <Search size={13} aria-hidden="true" />
              <input
                aria-label="搜索应用"
                placeholder="搜索应用"
                value={search}
                onChange={(e) => setSearch(e.target.value)}
              />
            </label>
            <DropdownSelect
              ariaLabel="显示数量"
              value={limit}
              options={limitOptions.map((value) => ({
                value,
                label: limitLabel(value),
              }))}
              onChange={setLimit}
              triggerLabel={limitLabel(limit)}
            />
            <DropdownSelect
              ariaLabel="应用排序"
              value={sort}
              options={sortOptions}
              onChange={setSort}
            />
          </div>
        }
      >
        <div className="app-ranking">
          {rankedApps.map((app, i) => (
            <article className="app-ranking-row" key={app.app}>
              <span className="app-rank-index">{i + 1}</span>
              <div className="app-rank-app">
                <AppIcon
                  app={app.app}
                  icon={appIcons[app.app]}
                  letterClass={"app-avatar app-" + (i % 5)}
                  iconClass="app-rank-icon"
                />
                <div>
                  <b>{appName(app.app)}</b>
                  <small>{app.app}</small>
                </div>
              </div>
              <div className="app-rank-stat">
                <span>键盘输入</span>
                <b>{number(app.keys)}</b>
              </div>
              <div className="app-rank-stat">
                <span>鼠标点击</span>
                <b>{number(app.clicks)}</b>
              </div>
              <div className="app-rank-share">
                <div>
                  <span>输入占比</span>
                  <b>{app.share.toFixed(1)}%</b>
                </div>
                <div className="app-bar">
                  <i style={{ width: app.share + "%" }} />
                </div>
              </div>
              <div className="app-rank-stat app-rank-time">
                <span>
                  输入活跃 <b>{duration(app.active_seconds)}</b>
                </span>
                <small>
                  {app.inputs_per_minute.toFixed(1)} 次/分
                </small>
              </div>
            </article>
          ))}
        </div>
        {!visibleApps.length && <Empty text="没有匹配的应用记录" />}
      </Panel>
      <div className="analytics-grid app-analysis-grid">
        <Panel title="应用输入构成" eyebrow="INPUT FINGERPRINTS">
          <AppComposition apps={visibleApps} icons={appIcons} />
        </Panel>
        <Panel title="活跃投入与输入强度" eyebrow="TIME VS. VOLUME">
          <AppIntensity apps={visibleApps} icons={appIcons} />
        </Panel>
      </div>
    </>
  );
}
