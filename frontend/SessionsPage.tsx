import { Clock3, Keyboard, Mouse } from "lucide-react";
import { Empty, Panel, SessionDuration, SessionHours } from "./components";
import { duration, number, type SessionBucket } from "./lib";
import type { Period } from "./types";

export default function SessionsPage({
  current,
  durationBuckets,
  sessionHourBins,
  averageSessionSeconds,
}: {
  current: Period;
  durationBuckets: SessionBucket[];
  sessionHourBins: {
    hour: number;
    label: string;
    count: number;
    inputs: number;
  }[];
  averageSessionSeconds: number;
}) {
  return (
    <>
      <div className="session-overview">
        <div>
          <span>输入会话</span>
          <strong>
            {number(current.activity.session_count)}
            <small>段</small>
          </strong>
        </div>
        <div>
          <span>累计输入活跃</span>
          <strong>{duration(current.activity.active_seconds)}</strong>
        </div>
        <div>
          <span>平均每段活跃</span>
          <strong>{duration(averageSessionSeconds)}</strong>
        </div>
        <div>
          <span>单会话最长活跃</span>
          <strong>{duration(current.activity.longest_session_seconds)}</strong>
        </div>
      </div>
      <div className="analytics-grid session-analysis-grid">
        <Panel
          title="会话时长分布"
          eyebrow="SESSION SHAPE"
          hint={`按最近 ${current.activity.sessions.length} 段会话的输入活跃时长分组（完整时段共 ${number(current.activity.session_count)} 段）；会话跨度包含停顿，不作为专注时间。`}
        >
          <SessionDuration buckets={durationBuckets} />
        </Panel>
        <Panel
          title="会话开始时段"
          eyebrow="WHEN YOU BEGIN"
          hint={`按本机时间统计最近 ${current.activity.sessions.length} 段会话的开始时段，用于观察开始工作的高频时段。`}
        >
          <SessionHours bins={sessionHourBins} />
        </Panel>
      </div>
      <Panel
        className="wide-panel"
        title="活动时间线"
        eyebrow="MOMENTS OF INPUT"
        hint="连续 5 分钟无输入则划分为新会话。时间边界精确到分钟，活跃时长只累加有输入的秒；不将会话跨度当成专注时间。"
        action={
          <span className="panel-tag">
            最近 {current.activity.sessions.length} 段
          </span>
        }
      >
        {current.activity.sessions.length ? (
          <div className="session-timeline-list">
            {current.activity.sessions.map((s, i) => (
              <article className="session-row" key={s.start + i}>
                <div className="timeline-dot" />
                <div className="session-time">
                  <b>
                    {new Date(s.start).toLocaleTimeString("zh-CN", {
                      hour: "2-digit",
                      minute: "2-digit",
                    })}{" "}
                    —{" "}
                    {new Date(s.end).toLocaleTimeString("zh-CN", {
                      hour: "2-digit",
                      minute: "2-digit",
                    })}
                  </b>
                  <small>{new Date(s.start).toLocaleDateString("zh-CN")}</small>
                </div>
                <div className="session-stat">
                  <Keyboard size={15} />
                  {number(s.keys)}
                  <small>次按键</small>
                </div>
                <div className="session-stat">
                  <Mouse size={15} />
                  {number(s.clicks)}
                  <small>次点击</small>
                </div>
                <span className="session-duration">
                  <Clock3 size={14} />
                  {duration(s.active_seconds)} 活跃
                </span>
              </article>
            ))}
          </div>
        ) : (
          <Empty
            text="还没有活动会话"
            detail="采集器收到输入后，会自动生成分钟级活动记录。"
          />
        )}
      </Panel>
    </>
  );
}
