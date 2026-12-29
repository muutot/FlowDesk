import { AppIcon } from "../AppIcon";
import type { CSSProperties } from "react";
import { appName, number } from "../lib";
import type { AppInsight } from "../lib";
import type { Period } from "../types";
import { Empty } from "./layout";

export function AppList({
  period,
  limit = 5,
  icons = {},
}: {
  period: Period;
  limit?: number;
  /** App icons resolved from running processes (exe -> data URL). */
  icons?: Record<string, string>;
}) {
  const max = period.apps[0]?.total ?? 0;
  return (
    <div className="app-list">
      {period.apps.length === 0 ? (
        <Empty text="还没有应用活动记录" />
      ) : (
        period.apps.slice(0, limit).map((a, i) => (
          <div className="app-row" key={a.app}>
            <AppIcon
              app={a.app}
              icon={icons[a.app]}
              letterClass={"app-avatar app-" + (i % 5)}
              iconClass="app-rank-icon"
            />
            <div className="app-detail">
              <div>
                <span>{appName(a.app)}</span>
                <b>{number(a.total)}</b>
              </div>
              <div className="app-bar">
                <i style={{ width: (max ? (a.total / max) * 100 : 0) + "%" }} />
              </div>
            </div>
          </div>
        ))
      )}
    </div>
  );
}

export function AppComposition({
  apps,
  icons = {},
}: {
  apps: AppInsight[];
  /** App icons resolved from running processes (exe -> data URL). */
  icons?: Record<string, string>;
}) {
  const shown = apps.slice(0, 6);
  if (!shown.length) return <Empty text="还没有应用输入构成" />;
  return (
    <div className="app-composition-list">
      {shown.map((app, index) => {
        const total = app.keys + app.clicks + app.scrolls;
        const keyShare = total ? (app.keys / total) * 100 : 0;
        const clickShare = total ? (app.clicks / total) * 100 : 0;
        return (
          <div className="app-composition-row" key={app.app}>
            <div className="app-rank-app">
              <AppIcon
                app={app.app}
                icon={icons[app.app]}
                letterClass={"app-avatar app-" + (index % 5)}
                iconClass="app-rank-icon"
              />
              <div>
                <b>{appName(app.app)}</b>
                <small>{number(total)} 次输入</small>
              </div>
            </div>
            <div
              className="app-stack-track"
              aria-label={`${appName(app.app)} 输入构成`}
              data-tip={`键盘 ${number(app.keys)} · 点击 ${number(app.clicks)} · 滚动 ${number(app.scrolls)}`}
            >
              <i className="stack-keys" style={{ width: keyShare + "%" }} />
              <i className="stack-clicks" style={{ width: clickShare + "%" }} />
              <i
                className="stack-scrolls"
                style={{ width: 100 - keyShare - clickShare + "%" }}
              />
            </div>
            <span className="app-stack-caption">
              键 {keyShare.toFixed(0)}% · 点 {clickShare.toFixed(0)}%
            </span>
          </div>
        );
      })}
      <div className="app-stack-legend">
        <span>
          <i className="stack-keys" />
          键盘
        </span>
        <span>
          <i className="stack-clicks" />
          点击
        </span>
        <span>
          <i className="stack-scrolls" />
          滚动
        </span>
      </div>
    </div>
  );
}

export function AppIntensity({
  apps,
  icons = {},
}: {
  apps: AppInsight[];
  /** Shared app-icon cache; letter avatar fallback when unresolved. */
  icons?: Record<string, string>;
}) {
  const shown = apps
    .filter((app) => app.active_seconds > 0)
    .slice()
    .sort((a, b) => b.inputs_per_minute - a.inputs_per_minute)
    .slice(0, 6);
  const maxRate = Math.max(...shown.map((app) => app.inputs_per_minute), 1);
  if (!shown.length)
    return (
      <Empty text="暂无活跃强度" detail="需要分钟级活动明细后才能计算。" />
    );
  return (
    <div className="intensity-list">
      {shown.map((app, index) => (
        <div className="intensity-row" key={app.app}>
          <div className="intensity-app">
            <AppIcon
              app={app.app}
              icon={icons[app.app]}
              letterClass={"app-avatar app-" + (index % 5)}
              iconClass="intensity-icon"
            />
            <b>{appName(app.app)}</b>
            <strong>{app.inputs_per_minute.toFixed(1)}</strong>
            <small>次/活跃分钟</small>
          </div>
          <div className="intensity-bars">
            <div data-tip={`输入占比 ${app.share.toFixed(1)}%`}>
              <i
                className="intensity-input"
                style={{ width: app.share + "%" }}
              />
            </div>
            <div data-tip={`活跃占比 ${app.active_share.toFixed(1)}%`}>
              <i
                className="intensity-active"
                style={{ width: app.active_share + "%" }}
              />
            </div>
          </div>
          <div
            className="intensity-rate"
            style={
              { "--rate": app.inputs_per_minute / maxRate } as CSSProperties
            }
          >
            <i />
            <span>{app.active_share.toFixed(1)}% 活跃</span>
          </div>
        </div>
      ))}
      <div className="intensity-legend">
        <span>
          <i className="intensity-input" />
          输入占比
        </span>
        <span>
          <i className="intensity-active" />
          活跃占比
        </span>
      </div>
    </div>
  );
}
