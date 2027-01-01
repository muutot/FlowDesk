import { formatTaskDuration } from "./taskSessions";
import type {
  DaySessionSpan,
  DayTimeline,
  TimelineApp,
  TimelineHourly,
  TimelineMinute,
  TimelineSegment,
  TimelineTodoMarker,
} from "./types";

export const TIMELINE_DAY_MINUTES = 24 * 60;
const FALLBACK_COLOR = "#94a3b8";

export const TIMELINE_AXIS_TICKS = Array.from({ length: 9 }, (_, index) => {
  const hour = index * 3;
  return {
    hour,
    label: `${String(hour).padStart(2, "0")}:00`,
    leftPct: (hour / 24) * 100,
  };
});

export type TrackRange = { leftPct: number; widthPct: number };

export function safeTimelineColor(color: string): string {
  return /^#[0-9a-fA-F]{3,8}$/.test(color) ? color : FALLBACK_COLOR;
}

export function formatTimelineMinutes(minuteOfDay: number): string {
  const clamped = Math.max(0, Math.min(1440, Math.floor(minuteOfDay)));
  return `${String(Math.floor(clamped / 60)).padStart(2, "0")}:${String(
    clamped % 60,
  ).padStart(2, "0")}`;
}

export function formatTimelineDuration(seconds: number): string {
  return formatTaskDuration(Math.max(0, seconds));
}

export function dayRangePct(
  startSecs: number,
  endSecs: number,
  dayStartSecs: number,
  dayEndSecs: number,
): TrackRange {
  const span = Math.max(1, dayEndSecs - dayStartSecs);
  const start = Math.max(0, Math.min(1, (startSecs - dayStartSecs) / span));
  const end = Math.max(0, Math.min(1, (endSecs - dayStartSecs) / span));
  return {
    leftPct: start * 100,
    widthPct: Math.max(0, (end - start) * 100),
  };
}

export function minuteRangePct(
  startMinute: number,
  endMinute: number,
): TrackRange {
  const start = Math.max(0, Math.min(1440, startMinute)) / 1440;
  const end = Math.max(0, Math.min(1440, endMinute)) / 1440;
  return {
    leftPct: start * 100,
    widthPct: Math.max(0, (end - start) * 100),
  };
}

export function minuteOfDayFromSecs(
  secs: number,
  dayStartSecs: number,
  dayEndSecs: number,
): number {
  const span = Math.max(1, dayEndSecs - dayStartSecs);
  return Math.max(
    0,
    Math.min(1440, Math.round(((secs - dayStartSecs) / span) * 1440)),
  );
}

export function segmentClockRange(
  segment: Pick<TimelineSegment, "startSecs" | "endSecs">,
  dayStartSecs: number,
  dayEndSecs: number,
): string {
  return `${formatTimelineMinutes(
    minuteOfDayFromSecs(segment.startSecs, dayStartSecs, dayEndSecs),
  )}–${formatTimelineMinutes(
    minuteOfDayFromSecs(segment.endSecs, dayStartSecs, dayEndSecs),
  )}`;
}

export type HourIntensity = {
  hour: number;
  keys: number;
  clicks: number;
  scrolls: number;
  activeSeconds: number;
  intensity: number;
  heightPct: number;
};

/** Aggregate minute activity into 24 hourly columns (input intensity). */
export function hourlyIntensity(minutes: TimelineMinute[]): HourIntensity[] {
  const buckets = Array.from({ length: 24 }, (_, hour) => ({
    hour,
    keys: 0,
    clicks: 0,
    scrolls: 0,
    activeSeconds: 0,
    intensity: 0,
    heightPct: 0,
  }));
  for (const minute of minutes) {
    if (
      !Number.isFinite(minute.minuteOfDay) ||
      minute.minuteOfDay < 0 ||
      minute.minuteOfDay >= TIMELINE_DAY_MINUTES
    )
      continue;
    const hour = Math.floor(minute.minuteOfDay / 60);
    const bucket = buckets[hour];
    bucket.keys += Math.max(0, minute.keys);
    bucket.clicks += Math.max(0, minute.clicks);
    bucket.scrolls += Math.max(0, minute.scrolls);
    bucket.activeSeconds += Math.max(0, minute.activeSeconds);
  }
  let max = 0;
  for (const bucket of buckets) {
    bucket.intensity = bucket.keys + bucket.clicks + bucket.scrolls;
    max = Math.max(max, bucket.intensity);
  }
  if (max > 0) {
    for (const bucket of buckets) {
      bucket.heightPct =
        bucket.intensity > 0
          ? Math.max(5, Math.round((bucket.intensity / max) * 100))
          : 0;
    }
  }
  return buckets;
}

export function hourlyTooltip(hour: HourIntensity): string {
  const start = formatTimelineMinutes(hour.hour * 60);
  const end = formatTimelineMinutes((hour.hour + 1) * 60);
  if (hour.intensity === 0 && hour.activeSeconds === 0) {
    return `${start}–${end} · 无输入活跃记录`;
  }
  return `${start}–${end} · 按键 ${hour.keys} · 点击 ${hour.clicks} · 滚轮 ${hour.scrolls} · 输入活跃 ${formatTimelineDuration(hour.activeSeconds)}`;
}

export function segmentsForApp(
  timeline: DayTimeline,
  app: string,
): TimelineSegment[] {
  return timeline.segments.filter((segment) => segment.app === app);
}

export function hourlyForApp(
  timeline: DayTimeline,
  app: string,
): TimelineHourly[] {
  return timeline.hourly.filter((row) => row.app === app);
}

export type HourAppShare = {
  app: string;
  color: string;
  seconds: number;
};

export type HourDetail = {
  hour: number;
  label: string;
  keys: number;
  clicks: number;
  scrolls: number;
  activeSeconds: number;
  apps: HourAppShare[];
  /** True when foreground shares come from hourly aggregates, not segments. */
  aggregateOnly: boolean;
};

/** Per-hour counters and app foreground share for the selected hour. */
export function hourDetail(timeline: DayTimeline, hour: number): HourDetail {
  const clamped = Math.max(0, Math.min(23, Math.floor(hour)));
  const start = clamped * 60;
  const end = start + 60;
  let keys = 0;
  let clicks = 0;
  let scrolls = 0;
  let activeSeconds = 0;
  for (const minute of timeline.minutes) {
    if (minute.minuteOfDay >= start && minute.minuteOfDay < end) {
      keys += Math.max(0, minute.keys);
      clicks += Math.max(0, minute.clicks);
      scrolls += Math.max(0, minute.scrolls);
      activeSeconds += Math.max(0, minute.activeSeconds);
    }
  }
  const byApp = new Map<string, number>();
  if (timeline.granularity === "segments") {
    const span = Math.max(1, timeline.dayEndSecs - timeline.dayStartSecs);
    const hourStart =
      timeline.dayStartSecs + (span * clamped * 60) / TIMELINE_DAY_MINUTES;
    const hourEnd =
      timeline.dayStartSecs +
      (span * (clamped + 1) * 60) / TIMELINE_DAY_MINUTES;
    for (const segment of timeline.segments) {
      const overlap =
        Math.min(segment.endSecs, hourEnd) -
        Math.max(segment.startSecs, hourStart);
      if (overlap > 0) {
        byApp.set(segment.app, (byApp.get(segment.app) ?? 0) + overlap);
      }
    }
  } else {
    for (const row of timeline.hourly) {
      if (row.hour === clamped && row.seconds > 0) {
        byApp.set(row.app, (byApp.get(row.app) ?? 0) + row.seconds);
      }
    }
  }
  const appColors = new Map(timeline.apps.map((app) => [app.app, app.color]));
  const apps: HourAppShare[] = [...byApp]
    .map(([app, seconds]) => ({
      app,
      color: safeTimelineColor(appColors.get(app) ?? FALLBACK_COLOR),
      seconds,
    }))
    .sort((a, b) => b.seconds - a.seconds || a.app.localeCompare(b.app));
  return {
    hour: clamped,
    label: `${formatTimelineMinutes(start)}–${formatTimelineMinutes(end)}`,
    keys,
    clicks,
    scrolls,
    activeSeconds,
    apps,
    aggregateOnly: timeline.granularity !== "segments",
  };
}

export function todoKindLabel(kind: string): string {
  if (kind === "planned") return "计划";
  if (kind === "due") return "到期";
  if (kind === "done") return "完成";
  return kind || "待办";
}

export function todoMarkerLabel(marker: TimelineTodoMarker): string {
  const kind = todoKindLabel(marker.kind);
  const time =
    marker.minuteOfDay === null
      ? "全天"
      : formatTimelineMinutes(marker.minuteOfDay);
  return `${kind} · ${time} · ${marker.title}${marker.done ? "（已完成）" : ""}`;
}

export type OverlayLane = "meetings" | "sessions" | "todos";

export function sessionLabel(session: DaySessionSpan): string {
  const title = session.title ?? "未关联待办标题";
  const source = session.source === "manual" ? "手动补录" : "计时器";
  return `${formatTimelineMinutes(session.startMinute)}–${formatTimelineMinutes(
    session.endMinute,
  )} · ${title} · ${formatTimelineDuration(session.seconds)} · ${source}`;
}

export function granularityLabel(timeline: DayTimeline): string {
  if (timeline.granularity === "segments") return "精确前台区段";
  if (timeline.granularity === "hourly") return "小时粒度（仅聚合）";
  return "无前台记录";
}

export function timelineAppLine(app: TimelineApp): string {
  return `${formatTimelineDuration(app.foregroundSeconds)} 前台（含无操作） · ${formatTimelineDuration(
    app.activeSeconds,
  )} 输入活跃`;
}
