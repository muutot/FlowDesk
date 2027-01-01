import type {
  DailyReportData,
  DayMeeting,
  DayOverview,
  DayReportSummary,
  DaySessionSpan,
  DayTimeline,
  ReportCategory,
  ReportNetwork,
  ReportTodo,
  TimelineApp,
  TimelineHourly,
  TimelineMinute,
  TimelineSegment,
  TimelineTodoMarker,
} from "../../types";
import { dateKey, shiftDate } from "../../lib";

const PROFILE = [
  {
    app: "Code.exe",
    category: "code",
    categoryName: "开发",
    color: "#a78bfa",
    weight: 0.34,
  },
  {
    app: "chrome.exe",
    category: "browse",
    categoryName: "浏览",
    color: "#60a5fa",
    weight: 0.26,
  },
  {
    app: "WINWORD.EXE",
    category: "office",
    categoryName: "办公",
    color: "#fbbf24",
    weight: 0.14,
  },
  {
    app: "Telegram.exe",
    category: "talk",
    categoryName: "沟通",
    color: "#34d399",
    weight: 0.1,
  },
  {
    app: "steam.exe",
    category: "game",
    categoryName: "游戏",
    color: "#f472b6",
    weight: 0.1,
  },
  {
    app: "explorer.exe",
    category: "other",
    categoryName: "其它",
    color: "#94a3b8",
    weight: 0.06,
  },
] as const;

const HOUR_MIX: Record<number, string[]> = {
  9: ["Code.exe", "chrome.exe"],
  10: ["Code.exe", "chrome.exe"],
  11: ["Code.exe", "Telegram.exe"],
  14: ["WINWORD.EXE", "chrome.exe"],
  15: ["Code.exe", "chrome.exe"],
  16: ["Code.exe", "Telegram.exe"],
  20: ["steam.exe", "chrome.exe"],
  21: ["steam.exe", "chrome.exe"],
};

function seedRandom(seed: string): () => number {
  let h = 2166136261;
  for (let i = 0; i < seed.length; i++) {
    h ^= seed.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return () => {
    h = Math.imul(h ^ (h >>> 15), 2246822507);
    h = Math.imul(h ^ (h >>> 13), 3266489909);
    return ((h ^= h >>> 16) >>> 0) / 4294967296;
  };
}

const pad = (value: number) => String(value).padStart(2, "0");

export function demoClock(minuteOfDay: number): string {
  const minute = Math.max(0, Math.min(1439, Math.floor(minuteOfDay)));
  return `${pad(Math.floor(minute / 60))}:${pad(minute % 60)}`;
}

function profile(app: string) {
  return PROFILE.find((entry) => entry.app === app)!;
}

type DayCore = {
  timeline: DayTimeline;
  apps: TimelineApp[];
  categories: ReportCategory[];
  plannedTodos: ReportTodo[];
  completedTodos: ReportTodo[];
  meetings: DayMeeting[];
  sessions: DaySessionSpan[];
  network: ReportNetwork;
  summary: DayReportSummary;
};

function generateDay(date: string): DayCore {
  const day = new Date(date + "T00:00:00");
  const next = new Date(date + "T00:00:00");
  next.setDate(next.getDate() + 1);
  const dayStartSecs = Math.round(day.getTime() / 1000);
  const dayEndSecs = Math.round(next.getTime() / 1000);
  const span = Math.max(1, dayEndSecs - dayStartSecs);
  const weekday = day.getDay();
  const isWeekend = weekday === 0 || weekday === 6;
  const legacy = date < "2026-01-01";
  const rand = seedRandom("timeline-" + date);
  const factor = isWeekend ? 0.55 : 1;

  const hourly: TimelineHourly[] = [];
  const segments: TimelineSegment[] = [];
  const minutes: TimelineMinute[] = [];
  const hourActivity = new Map<
    number,
    { keys: number; clicks: number; scrolls: number; activeSeconds: number }
  >();
  const appActivity = new Map<
    string,
    { keys: number; clicks: number; scrolls: number; activeSeconds: number }
  >();
  const appForeground = new Map<string, number>();

  for (const [hourText, names] of Object.entries(HOUR_MIX)) {
    const hour = Number(hourText);
    const slotBase = hour * 3600;
    for (let i = 0; i < names.length; i++) {
      const app = names[i];
      const info = profile(app);
      const minutesSpan = Math.max(8, Math.round((18 + rand() * 18) * factor));
      const startOffset = slotBase + i * 1500 + Math.round(rand() * 600);
      const endOffset = startOffset + minutesSpan * 60;
      const clampedStart = Math.max(0, Math.min(span - 1, startOffset));
      const clampedEnd = Math.max(clampedStart + 60, Math.min(span, endOffset));
      const seconds = clampedEnd - clampedStart;
      hourly.push({ hour, app, seconds });
      appForeground.set(app, (appForeground.get(app) ?? 0) + seconds);
      if (!legacy) {
        const startSecs = dayStartSecs + clampedStart;
        const endSecs = dayStartSecs + clampedEnd;
        segments.push({ startSecs, endSecs, app });
      }
    }
    for (let i = 0; i < 5; i++) {
      const minuteOfDay = hour * 60 + 5 + i * 11;
      const keys = Math.max(1, Math.round((8 + rand() * 34) * factor));
      const clicks = Math.max(0, Math.round((1 + rand() * 7) * factor));
      const scrolls = Math.max(0, Math.round(rand() * 3 * factor));
      const activeSeconds = Math.max(
        5,
        Math.min(60, Math.round((18 + rand() * 38) * factor)),
      );
      minutes.push({
        minuteOfDay,
        keys,
        clicks,
        scrolls,
        activeSeconds,
      });
      const activity = hourActivity.get(hour) ?? {
        keys: 0,
        clicks: 0,
        scrolls: 0,
        activeSeconds: 0,
      };
      activity.keys += keys;
      activity.clicks += clicks;
      activity.scrolls += scrolls;
      activity.activeSeconds += activeSeconds;
      hourActivity.set(hour, activity);
      const weightSum = names.reduce(
        (total, name) => total + profile(name).weight,
        0,
      );
      for (let n = 0; n < names.length; n++) {
        const name = names[n];
        const share = profile(name).weight / weightSum;
        const current = appActivity.get(name) ?? {
          keys: 0,
          clicks: 0,
          scrolls: 0,
          activeSeconds: 0,
        };
        current.keys +=
          n === 0 ? keys - Math.round(keys * share) : Math.round(keys * share);
        current.clicks +=
          n === 0
            ? clicks - Math.round(clicks * share)
            : Math.round(clicks * share);
        current.scrolls +=
          n === 0
            ? scrolls - Math.round(scrolls * share)
            : Math.round(scrolls * share);
        current.activeSeconds +=
          n === 0
            ? activeSeconds - Math.round(activeSeconds * share)
            : Math.round(activeSeconds * share);
        appActivity.set(name, current);
      }
    }
  }

  segments.sort(
    (a, b) => a.startSecs - b.startSecs || a.app.localeCompare(b.app),
  );
  hourly.sort((a, b) => a.hour - b.hour || a.app.localeCompare(b.app));
  minutes.sort((a, b) => a.minuteOfDay - b.minuteOfDay);

  const apps: TimelineApp[] = PROFILE.map((entry) => {
    const activity = appActivity.get(entry.app) ?? {
      keys: 0,
      clicks: 0,
      scrolls: 0,
      activeSeconds: 0,
    };
    return {
      app: entry.app,
      category: entry.category,
      categoryName: entry.categoryName,
      color: entry.color,
      foregroundSeconds: appForeground.get(entry.app) ?? 0,
      activeSeconds: activity.activeSeconds,
      keys: activity.keys,
      clicks: activity.clicks,
      scrolls: activity.scrolls,
    };
  })
    .filter(
      (app) =>
        app.foregroundSeconds > 0 ||
        app.activeSeconds > 0 ||
        app.keys > 0 ||
        app.clicks > 0 ||
        app.scrolls > 0,
    )
    .sort(
      (a, b) =>
        b.foregroundSeconds - a.foregroundSeconds ||
        b.activeSeconds - a.activeSeconds ||
        b.keys - a.keys ||
        a.app.localeCompare(b.app),
    );

  const categoryTotals = new Map<string, number>();
  for (const app of apps) {
    if (app.foregroundSeconds <= 0) continue;
    categoryTotals.set(
      app.category,
      (categoryTotals.get(app.category) ?? 0) + app.foregroundSeconds,
    );
  }
  const categories: ReportCategory[] = [...categoryTotals]
    .map(([id, seconds]) => {
      const entry = PROFILE.find((item) => item.category === id)!;
      return {
        id,
        name: entry.categoryName,
        color: entry.color,
        seconds,
      };
    })
    .sort((a, b) => b.seconds - a.seconds || a.id.localeCompare(b.id));

  const foregroundSeconds = apps.reduce(
    (total, app) => total + app.foregroundSeconds,
    0,
  );
  const keys = minutes.reduce((total, item) => total + item.keys, 0);
  const clicks = minutes.reduce((total, item) => total + item.clicks, 0);
  const scrolls = minutes.reduce((total, item) => total + item.scrolls, 0);
  const inputActiveSeconds = minutes.reduce(
    (total, item) => total + item.activeSeconds,
    0,
  );

  const meetings: DayMeeting[] = isWeekend
    ? [
        {
          id: "demo-meeting-" + date,
          title: "周回顾",
          startTime: "16:00",
          durationMinutes: 45,
          startMinute: 16 * 60,
          endMinute: 16 * 60 + 45,
        },
      ]
    : [
        {
          id: "demo-meeting-" + date,
          title: "项目周会",
          startTime: "10:00",
          durationMinutes: 60,
          startMinute: 10 * 60,
          endMinute: 11 * 60,
        },
        {
          id: "demo-meeting-sync-" + date,
          title: "需求同步",
          startTime: "14:30",
          durationMinutes: 30,
          startMinute: 14 * 60 + 30,
          endMinute: 15 * 60,
        },
      ];

  const plannedTodos: ReportTodo[] = [
    {
      id: "demo-plan-" + date,
      title: "整理本周记录",
      done: false,
      dueTime: null,
      doneTime: null,
    },
  ];
  const completedTodos: ReportTodo[] = [
    {
      id: "demo-done-" + date,
      title: "回复评审意见",
      done: true,
      dueTime: "17:30",
      doneTime: "15:20",
    },
  ];
  const todoMarkers: TimelineTodoMarker[] = [
    {
      id: "demo-plan-" + date,
      title: "整理本周记录",
      kind: "planned",
      minuteOfDay: null,
      done: false,
    },
    {
      id: "demo-plan-" + date,
      title: "整理本周记录",
      kind: "due",
      minuteOfDay: 17 * 60 + 30,
      done: false,
    },
    {
      id: "demo-done-" + date,
      title: "回复评审意见",
      kind: "done",
      minuteOfDay: 15 * 60 + 20,
      done: true,
    },
  ];

  const sessions: DaySessionSpan[] = [
    {
      id: "demo-session-" + date,
      todoId: "demo-plan-" + date,
      title: "整理本周记录",
      status: "completed",
      source: "timer",
      startSecs: dayStartSecs + Math.round(9.5 * 3600),
      endSecs: dayStartSecs + Math.round(11 * 3600),
      startMinute: 9 * 60 + 30,
      endMinute: 11 * 60,
      seconds: 90 * 60,
    },
  ];
  if (!isWeekend) {
    sessions.push({
      id: "demo-session-doc-" + date,
      todoId: "demo-doc-" + date,
      title: "整理需求文档",
      status: "completed",
      source: "manual",
      startSecs: dayStartSecs + 14 * 3600,
      endSecs: dayStartSecs + 15 * 3600,
      startMinute: 14 * 60,
      endMinute: 15 * 60,
      seconds: 60 * 60,
    });
  }
  const sessionSeconds = sessions.reduce(
    (total, session) => total + session.seconds,
    0,
  );

  const network: ReportNetwork = {
    date,
    downBytes: Math.round((112 + rand() * 48) * 1024 * 1024),
    upBytes: Math.round((9 + rand() * 6) * 1024 * 1024),
    hasData: true,
  };

  const summary: DayReportSummary = {
    date,
    keys,
    clicks,
    scrolls,
    inputActiveSeconds,
    foregroundSeconds,
    sessionSeconds,
    plannedTodoCount: plannedTodos.length,
    completedTodoCount: completedTodos.length,
    meetingCount: meetings.length,
    networkUpBytes: network.upBytes,
    networkDownBytes: network.downBytes,
    hasData: true,
  };

  const timeline: DayTimeline = {
    date,
    granularity: legacy ? "hourly" : "segments",
    aggregateOnly: legacy,
    dayStartSecs,
    dayEndSecs,
    foregroundSeconds,
    inputActiveSeconds,
    hourly,
    segments: legacy ? [] : segments,
    apps,
    minutes,
    meetings,
    todos: todoMarkers,
    sessions,
    hasData: true,
  };

  return {
    timeline,
    apps,
    categories,
    plannedTodos,
    completedTodos,
    meetings,
    sessions,
    network,
    summary,
  };
}

/** Raw deterministic day fixture (summary/apps/categories) for report demos. */
export function demoDayCore(date: string) {
  return generateDay(date);
}

export function demoDaySummary(date: string): DayReportSummary {
  return generateDay(date).summary;
}

/** Deterministic day fixture for browser preview; never touches local data. */
export function demoDayOverview(date: string): DayOverview {
  const core = generateDay(date);
  const previousSevenDays: DayReportSummary[] = [];
  for (let offset = -7; offset <= -1; offset++) {
    previousSevenDays.push(demoDaySummary(shiftDate(date, offset)));
  }
  const lastWeekSameDay = previousSevenDays[0]?.hasData
    ? previousSevenDays[0]
    : null;
  const report: DailyReportData = {
    date,
    summary: core.summary,
    previousSevenDays,
    lastWeekSameDay,
    apps: core.apps,
    categories: core.categories,
    plannedTodos: core.plannedTodos,
    completedTodos: core.completedTodos,
    meetings: core.meetings,
    sessions: core.sessions,
    network: core.network,
    hasAnyData: core.summary.hasData,
  };
  return { timeline: core.timeline, report };
}

/** Local date key helper shared by demo fixtures and tests. */
export function demoToday(now = new Date()): string {
  return dateKey(now);
}
