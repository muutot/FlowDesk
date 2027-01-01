import { useEffect, useRef, useState } from "react";
import {
  CalendarDays,
  ChevronLeft,
  ChevronRight,
  Info,
  RefreshCw,
} from "lucide-react";
import { Panel } from "./components";
import DailyReportCard from "./DailyReportCard";
import {
  TIMELINE_AXIS_TICKS,
  dayRangePct,
  formatTimelineDuration,
  formatTimelineMinutes,
  granularityLabel,
  hourDetail,
  hourlyForApp,
  hourlyIntensity,
  hourlyTooltip,
  minuteRangePct,
  safeTimelineColor,
  segmentClockRange,
  segmentsForApp,
  sessionLabel,
  todoMarkerLabel,
  type HourDetail,
} from "./dayTimeline";
import { formatBytes } from "./network";
import { isValidDateKey, shiftDate } from "./lib";
import * as service from "./service";
import type {
  DayOverview,
  DayTimeline,
  DailyReportData,
  TimelineApp,
} from "./types";

export type DayTimelinePageProps = {
  today: string;
  demo: boolean;
  onOpenApps: (app?: string) => void;
};

export type TimelineDateToolbarProps = {
  date: string;
  today: string;
  tag?: string;
  onDateChange?: (date: string) => void;
};

export function TimelineDateToolbar({
  date,
  today,
  tag,
  onDateChange,
}: TimelineDateToolbarProps) {
  const canPrevious = date > "0001-01-01";
  const canNext = date < today;
  return (
    <div className="tl-toolbar">
      <div className="tl-date-nav" role="group" aria-label="选择时间线日期">
        <button
          type="button"
          className="secondary-button"
          aria-label="前一天"
          disabled={!canPrevious}
          onClick={() => onDateChange?.(shiftDate(date, -1))}
        >
          <ChevronLeft size={16} aria-hidden="true" />
        </button>
        <label className="tl-date-input">
          <CalendarDays size={15} aria-hidden="true" />
          <span>日期</span>
          <input
            type="date"
            aria-label="选择日期"
            value={date}
            min="0001-01-01"
            max={today}
            onChange={(event) => {
              const value = event.target.value;
              if (isValidDateKey(value) && value <= today)
                onDateChange?.(value);
            }}
          />
        </label>
        <button
          type="button"
          className="secondary-button"
          aria-label="后一天"
          disabled={!canNext}
          onClick={() => onDateChange?.(shiftDate(date, 1))}
        >
          <ChevronRight size={16} aria-hidden="true" />
        </button>
        <button
          type="button"
          className="secondary-button"
          disabled={date === today}
          onClick={() => onDateChange?.(today)}
        >
          今天
        </button>
      </div>
      {tag && <span className="tl-granularity-tag">{tag}</span>}
    </div>
  );
}

function HourCell({
  hour,
  heightPct,
  tip,
  selected,
  onSelect,
}: {
  hour: number;
  heightPct: number;
  tip: string;
  selected: boolean;
  onSelect: (hour: number) => void;
}) {
  return (
    <button
      type="button"
      className={"tl-hour-cell" + (selected ? " selected" : "")}
      aria-label={`查看 ${String(hour).padStart(2, "0")} 点输入详情`}
      aria-pressed={selected}
      data-tip={tip}
      onClick={() => onSelect(hour)}
    >
      <i
        className="tl-intensity-bar"
        style={{ height: `${Math.max(0, Math.min(100, heightPct))}%` }}
      />
    </button>
  );
}

function HourDetailView({
  detail,
  onClose,
  onOpenApps,
}: {
  detail: HourDetail;
  onClose: () => void;
  onOpenApps: (app?: string) => void;
}) {
  return (
    <div
      className="tl-hour-detail"
      role="region"
      aria-label={`${detail.label} 小时详情`}
    >
      <div className="tl-hour-detail-head">
        <b>{detail.label}</b>
        <span>
          {detail.aggregateOnly ? "前台为小时聚合" : "前台为精确区段"}
        </span>
        <button type="button" className="secondary-button" onClick={onClose}>
          关闭
        </button>
      </div>
      <p className="tl-hour-detail-metrics">
        按键 {detail.keys} · 点击 {detail.clicks} · 滚轮 {detail.scrolls} ·
        输入活跃 {formatTimelineDuration(detail.activeSeconds)}
      </p>
      {detail.apps.length > 0 ? (
        <ul className="tl-hour-apps">
          {detail.apps.map((app) => (
            <li key={app.app}>
              <i
                style={{ background: safeTimelineColor(app.color) }}
                aria-hidden="true"
              />
              <span>{app.app}</span>
              <b>{formatTimelineDuration(app.seconds)}</b>
            </li>
          ))}
        </ul>
      ) : (
        <p className="tl-hour-detail-empty">该小时没有前台记录。</p>
      )}
      <button
        type="button"
        className="secondary-button"
        onClick={() => onOpenApps(detail.apps[0]?.app)}
      >
        前往应用洞察
      </button>
    </div>
  );
}

function AppLane({
  timeline,
  app,
  onOpenApps,
}: {
  timeline: DayTimeline;
  app: TimelineApp;
  onOpenApps: (app?: string) => void;
}) {
  const color = safeTimelineColor(app.color);
  const segments =
    timeline.granularity === "segments"
      ? segmentsForApp(timeline, app.app)
      : [];
  const hourly =
    timeline.granularity === "hourly" ? hourlyForApp(timeline, app.app) : [];
  const hasBlocks = segments.length > 0 || hourly.length > 0;
  return (
    <div className="tl-row tl-app-row" data-app={app.app}>
      <div className="tl-row-label tl-app-label">
        <i
          className="tl-app-dot"
          style={{ background: color }}
          aria-hidden="true"
        />
        <div>
          <button
            type="button"
            className="tl-app-open"
            aria-label={`在应用洞察中查看 ${app.app}`}
            onClick={() => onOpenApps(app.app)}
          >
            {app.app}
          </button>
          <small>
            {app.categoryName} · {formatTimelineDuration(app.foregroundSeconds)}{" "}
            前台（含无操作） · {formatTimelineDuration(app.activeSeconds)}{" "}
            输入活跃
          </small>
        </div>
      </div>
      <div
        className="tl-track tl-app-track"
        role="group"
        aria-label={`${app.app} 前台泳道`}
      >
        {segments.map((segment) => {
          const range = dayRangePct(
            segment.startSecs,
            segment.endSecs,
            timeline.dayStartSecs,
            timeline.dayEndSecs,
          );
          const clock = segmentClockRange(
            segment,
            timeline.dayStartSecs,
            timeline.dayEndSecs,
          );
          const tip = `${app.app} · ${clock} · ${formatTimelineDuration(
            segment.endSecs - segment.startSecs,
          )} 前台（含无操作）`;
          return (
            <span
              key={`${segment.startSecs}-${segment.endSecs}`}
              className="tl-segment"
              role="img"
              aria-label={tip}
              data-tip={tip}
              style={{
                left: `${range.leftPct}%`,
                width: `${range.widthPct}%`,
                background: color,
              }}
            />
          );
        })}
        {hourly.map((row) => {
          const fillPct = Math.max(
            4,
            Math.min(100, Math.round((row.seconds / 3600) * 100)),
          );
          const start = String(row.hour).padStart(2, "0");
          const end = String(row.hour + 1).padStart(2, "0");
          const tip = `${app.app} · ${start}:00–${end}:00 小时粒度聚合 · ${formatTimelineDuration(
            row.seconds,
          )} 前台（含无操作）`;
          return (
            <span
              key={row.hour}
              className="tl-hour-block"
              role="img"
              aria-label={tip}
              data-tip={tip}
              style={{
                left: `${(row.hour / 24) * 100}%`,
                width: `${100 / 24}%`,
              }}
            >
              <i style={{ height: `${fillPct}%`, background: color }} />
            </span>
          );
        })}
        {!hasBlocks && (
          <span className="tl-lane-empty">
            {app.foregroundSeconds > 0 ? "无区段/小时明细" : "无前台记录"}
          </span>
        )}
      </div>
    </div>
  );
}

function TimelinePanel({
  timeline,
  selectedHour,
  onSelectHour,
  onOpenApps,
}: {
  timeline: DayTimeline;
  selectedHour: number | null;
  onSelectHour: (hour: number) => void;
  onOpenApps: (app?: string) => void;
}) {
  const intensity = hourlyIntensity(timeline.minutes);
  const detail =
    selectedHour === null ? null : hourDetail(timeline, selectedHour);
  const allDayTodos = timeline.todos.filter(
    (marker) => marker.minuteOfDay === null,
  );
  const timedTodos = timeline.todos.filter(
    (marker) => marker.minuteOfDay !== null,
  );

  return (
    <Panel
      className="tl-panel"
      title="24 小时时间线"
      eyebrow="DAY TIMELINE"
      action={<span className="panel-tag">{granularityLabel(timeline)}</span>}
    >
      <p className="tl-explainer">
        每个应用一条泳道；输入强度来自分钟活动（按键、点击、滚轮）；
        前台（含无操作）、输入活跃与任务会话（用户声明）分别展示，互不合并。
      </p>
      <div className="tl-scroll">
        <div className="tl-row tl-axis-row">
          <div className="tl-row-label">
            <b>时间</b>
            <small>本机本地时间</small>
          </div>
          <div className="tl-axis" aria-hidden="true">
            {TIMELINE_AXIS_TICKS.map((tick) => (
              <span
                key={tick.hour}
                className="tl-tick"
                style={{ left: `${tick.leftPct}%` }}
              >
                {tick.label}
              </span>
            ))}
          </div>
        </div>

        <div className="tl-row">
          <div className="tl-row-label">
            <b>输入强度</b>
            <small>按键 + 点击 + 滚轮</small>
          </div>
          <div
            className="tl-track-grid tl-intensity-track"
            role="group"
            aria-label="按小时输入强度"
          >
            {intensity.map((hour) => (
              <HourCell
                key={hour.hour}
                hour={hour.hour}
                heightPct={hour.heightPct}
                tip={hourlyTooltip(hour)}
                selected={selectedHour === hour.hour}
                onSelect={onSelectHour}
              />
            ))}
          </div>
        </div>

        {detail && (
          <HourDetailView
            detail={detail}
            onClose={() => onSelectHour(detail.hour)}
            onOpenApps={onOpenApps}
          />
        )}

        <div className="tl-row">
          <div className="tl-row-label">
            <b>会议</b>
            <small>{timeline.meetings.length} 场</small>
          </div>
          <div
            className="tl-track tl-overlay-track"
            role="group"
            aria-label="会议时间带"
          >
            {timeline.meetings.length === 0 && (
              <span className="tl-lane-empty">当日无会议</span>
            )}
            {timeline.meetings.map((meeting) => {
              const range = minuteRangePct(
                meeting.startMinute,
                meeting.endMinute,
              );
              const tip = `会议 · ${formatTimelineMinutes(
                meeting.startMinute,
              )}–${formatTimelineMinutes(meeting.endMinute)} · ${
                meeting.title
              } · ${meeting.durationMinutes} 分钟`;
              return (
                <div
                  key={meeting.id}
                  className="tl-block tl-meeting-block"
                  role="img"
                  aria-label={tip}
                  data-tip={tip}
                  style={{
                    left: `${range.leftPct}%`,
                    width: `${range.widthPct}%`,
                  }}
                >
                  <span>{meeting.title}</span>
                </div>
              );
            })}
          </div>
        </div>

        <div className="tl-row">
          <div className="tl-row-label">
            <b>任务会话</b>
            <small>用户声明 · {timeline.sessions.length} 段</small>
          </div>
          <div
            className="tl-track tl-overlay-track"
            role="group"
            aria-label="任务会话时间带"
          >
            {timeline.sessions.length === 0 && (
              <span className="tl-lane-empty">当日无任务会话</span>
            )}
            {timeline.sessions.map((session) => {
              const range = minuteRangePct(
                session.startMinute,
                session.endMinute,
              );
              const tip = sessionLabel(session);
              return (
                <div
                  key={session.id}
                  className="tl-block tl-session-block"
                  role="img"
                  aria-label={tip}
                  data-tip={tip}
                  style={{
                    left: `${range.leftPct}%`,
                    width: `${range.widthPct}%`,
                  }}
                >
                  <span>{session.title ?? "未关联待办标题"}</span>
                </div>
              );
            })}
          </div>
        </div>

        <div className="tl-row">
          <div className="tl-row-label">
            <b>待办标记</b>
            <small>计划 / 到期 / 完成</small>
          </div>
          <div className="tl-todo-lane">
            <div
              className="tl-track tl-overlay-track"
              role="group"
              aria-label="待办标记时间带"
            >
              {timeline.todos.length === 0 && (
                <span className="tl-lane-empty">当日无待办标记</span>
              )}
              {timedTodos.map((marker) => {
                const tip = todoMarkerLabel(marker);
                const left = `${((marker.minuteOfDay ?? 0) / 1440) * 100}%`;
                return (
                  <span
                    key={`${marker.id}-${marker.kind}-${marker.minuteOfDay}`}
                    className={`tl-todo-marker tl-todo-${marker.kind}`}
                    role="img"
                    aria-label={tip}
                    data-tip={tip}
                    style={{ left }}
                  >
                    <i />
                  </span>
                );
              })}
            </div>
            {allDayTodos.length > 0 && (
              <div className="tl-todo-allday">
                {allDayTodos.map((marker) => {
                  const tip = todoMarkerLabel(marker);
                  return (
                    <span
                      key={`${marker.id}-${marker.kind}-allday`}
                      className={`tl-todo-chip tl-todo-${marker.kind}`}
                      data-tip={tip}
                    >
                      {marker.kind === "planned" ? "计划" : "待办"} ·{" "}
                      {marker.title}
                      {marker.done ? "（已完成）" : ""}
                    </span>
                  );
                })}
              </div>
            )}
          </div>
        </div>

        <div className="tl-section-title">
          <b>应用泳道</b>
          <span>{granularityLabel(timeline)}</span>
        </div>
        {timeline.apps.length === 0 ? (
          <p className="tl-lane-empty tl-no-apps">当日没有应用活动记录。</p>
        ) : (
          <div className="tl-lanes">
            {timeline.apps.map((app) => (
              <AppLane
                key={app.app}
                timeline={timeline}
                app={app}
                onOpenApps={onOpenApps}
              />
            ))}
          </div>
        )}
      </div>
    </Panel>
  );
}

function RecentDaysNav({
  report,
  date,
  onDateChange,
}: {
  report: DailyReportData;
  date: string;
  onDateChange?: (date: string) => void;
}) {
  return (
    <nav className="tl-recent" aria-label="近 7 日日期切换">
      <b>近 7 日</b>
      <div className="tl-recent-buttons">
        {report.previousSevenDays.map((day) => (
          <button
            key={day.date}
            type="button"
            className={"tl-recent-day" + (day.date === date ? " active" : "")}
            aria-label={`查看 ${day.date}`}
            onClick={() => onDateChange?.(day.date)}
          >
            <span>{day.date.slice(5)}</span>
            <small>
              {day.hasData
                ? formatTimelineDuration(day.inputActiveSeconds)
                : "无数据"}
            </small>
          </button>
        ))}
      </div>
    </nav>
  );
}

function MetricLegend({ overview }: { overview: DayOverview }) {
  const timeline = overview.timeline;
  const sessionSeconds = overview.report.summary.sessionSeconds;
  return (
    <section className="tl-metrics" aria-label="三种时间口径图例">
      <div className="tl-metric tl-metric-foreground">
        <span>前台（含无操作）</span>
        <strong>{formatTimelineDuration(timeline.foregroundSeconds)}</strong>
        <small>应用处于前台的时间，不要求有输入。</small>
      </div>
      <div className="tl-metric tl-metric-active">
        <span>输入活跃</span>
        <strong>{formatTimelineDuration(timeline.inputActiveSeconds)}</strong>
        <small>分钟活动里有键鼠输入的秒数。</small>
      </div>
      <div className="tl-metric tl-metric-session">
        <span>任务会话（用户声明）</span>
        <strong>{formatTimelineDuration(sessionSeconds)}</strong>
        <small>用户计时或手动补录的挂钟时间，不等同于输入活跃。</small>
      </div>
      <p className="tl-metrics-note">
        三种口径相互独立，不合成单一“生产力”数字。
      </p>
    </section>
  );
}

function NetworkSummaryCard({ report }: { report: DailyReportData }) {
  const network = report.network;
  return (
    <section className="tl-network-card" aria-label="网络日总量摘要">
      <div>
        <span className="eyebrow">DAILY NETWORK</span>
        <h3>网络日总量</h3>
      </div>
      {network.hasData ? (
        <div className="tl-network-values">
          <span>
            下载 <b>{formatBytes(network.downBytes)}</b>
          </span>
          <span>
            上传 <b>{formatBytes(network.upBytes)}</b>
          </span>
        </div>
      ) : (
        <p className="tl-network-empty">数据不足：当日没有网络流量记录。</p>
      )}
      <p className="tl-network-note">
        只有每日上下行总量摘要，不伪造时间位置；不包含连接明细或域名。
      </p>
    </section>
  );
}

export type DayTimelineViewProps = {
  date: string;
  today: string;
  overview: DayOverview;
  onDateChange?: (date: string) => void;
  onOpenApps?: (app?: string) => void;
};

/** Pure timeline view; the page wrapper adds fetch/loading/error handling. */
export function DayTimelineView({
  date,
  today,
  overview,
  onDateChange,
  onOpenApps = () => {},
}: DayTimelineViewProps) {
  const [selectedHour, setSelectedHour] = useState<number | null>(null);
  const { timeline, report } = overview;
  const aggregateOnly =
    timeline.aggregateOnly || timeline.granularity === "hourly";
  return (
    <div className="timeline-page">
      <TimelineDateToolbar
        date={date}
        today={today}
        tag={granularityLabel(timeline)}
        onDateChange={onDateChange}
      />
      <RecentDaysNav report={report} date={date} onDateChange={onDateChange} />
      {aggregateOnly && (
        <div className="tl-aggregate-banner" role="note">
          <Info size={16} aria-hidden="true" />
          <div>
            <b>仅聚合数据，无前台区段</b>
            <span>
              该日期只有小时级前台聚合（升级前、导入或恢复的旧数据）；
              页面按小时粒度展示，不反推历史分钟精度。
            </span>
          </div>
        </div>
      )}
      {timeline.granularity === "none" &&
        timeline.foregroundSeconds === 0 &&
        timeline.hasData && (
          <div className="tl-none-banner" role="note">
            <Info size={16} aria-hidden="true" />
            <span>
              当日没有前台记录（可能暂停采集、忽略了前台应用，或仅记录了日程/待办/输入活跃）。
            </span>
          </div>
        )}
      <MetricLegend overview={overview} />
      {!timeline.hasData ? (
        <div className="panel tl-empty-panel" role="note">
          <Info size={20} aria-hidden="true" />
          <div>
            <b>当日暂无时间线记录</b>
            <p>
              没有输入活动、前台、日程或任务会话数据；空数据日或暂停日不会生成空洞时间线。
            </p>
          </div>
        </div>
      ) : (
        <TimelinePanel
          timeline={timeline}
          selectedHour={selectedHour}
          onSelectHour={(hour) =>
            setSelectedHour((current) => (current === hour ? null : hour))
          }
          onOpenApps={onOpenApps}
        />
      )}
      <NetworkSummaryCard report={report} />
      <DailyReportCard key={report.date} report={report} />
    </div>
  );
}

/** Page wrapper: fetches one day, cancels stale work on date change/unmount. */
export default function DayTimelinePage({
  today,
  demo,
  onOpenApps,
}: DayTimelinePageProps) {
  const [date, setDate] = useState(today);
  const [revision, setRevision] = useState(0);
  const [overview, setOverview] = useState<DayOverview | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
  const previousToday = useRef(today);
  const dateRef = useRef(date);
  dateRef.current = date;

  const changeDate = (next: string) => {
    if (next === dateRef.current) return;
    dateRef.current = next;
    setDate(next);
    setOverview(null);
    setError("");
    setLoading(true);
  };

  useEffect(() => {
    const previous = previousToday.current;
    previousToday.current = today;
    if (previous !== today && dateRef.current === previous) {
      changeDate(today);
    }
    // changeDate only touches stable setters and the date ref.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [today]);

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    setError("");
    setOverview(null);
    service
      .getDayOverview(date, demo)
      .then((result) => {
        if (cancelled) return;
        setOverview(result);
        setLoading(false);
      })
      .catch((reason) => {
        if (cancelled) return;
        setError(String(reason));
        setOverview(null);
        setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [date, demo, revision]);

  if (overview) {
    return (
      <DayTimelineView
        key={overview.timeline.date}
        date={date}
        today={today}
        overview={overview}
        onDateChange={changeDate}
        onOpenApps={onOpenApps}
      />
    );
  }
  return (
    <div className="timeline-page">
      <TimelineDateToolbar
        date={date}
        today={today}
        onDateChange={changeDate}
      />
      {loading ? (
        <div className="panel tl-status-panel" role="status">
          <RefreshCw size={22} className="spinning" aria-hidden="true" />
          <p>正在整理这一天的记录…</p>
        </div>
      ) : (
        <div className="panel tl-error-panel" role="alert">
          <Info size={20} aria-hidden="true" />
          <div>
            <b>无法读取这一天的数据</b>
            <p>{error || "未知错误"}</p>
          </div>
          <button
            type="button"
            className="secondary-button"
            onClick={() => setRevision((value) => value + 1)}
          >
            重试
          </button>
        </div>
      )}
    </div>
  );
}
