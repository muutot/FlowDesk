import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import SessionsPage from "./SessionsPage";
import { averageSessionSeconds, sessionBuckets, sessionHours } from "./lib";
import type { Period } from "./types";

function period(): Period {
  const sessions = Array.from({ length: 30 }, (_, index) => ({
    start: `2026-12-01T09:${String(index).padStart(2, "0")}:00`,
    end: `2026-12-01T09:${String(index + 5).padStart(2, "0")}:00`,
    keys: 10,
    clicks: 2,
    active_seconds: 300,
  }));
  return {
    totals: { keys: 0, clicks: 0, scrolls: 0, total: 0 },
    counts: {},
    daily: [],
    apps: [],
    peak_kps: 0,
    peak_cps: 0,
    active_days: 1,
    activity: {
      active_seconds: 18000,
      active_minutes: 300,
      keys_per_active_minute: 0,
      hourly: [],
      daily: [],
      apps: [],
      sessions,
      session_count: 90,
      longest_session_seconds: 300,
      coverage_start: null,
    },
  };
}

describe("SessionsPage 统计口径", () => {
  it("平均每段活跃使用完整时段总量，分桶与时段明示仅最近 30 段", () => {
    const current = period();
    const html = renderToStaticMarkup(
      <SessionsPage
        current={current}
        durationBuckets={sessionBuckets(current.activity.sessions)}
        sessionHourBins={sessionHours(current.activity.sessions)}
        averageSessionSeconds={averageSessionSeconds(current.activity)}
      />,
    );
    const average = html.match(
      /平均每段活跃<\/span>\s*<strong>([^<]*)<\/strong>/,
    );
    expect(average?.[1]).toBe("3 分钟");
    expect(html).not.toMatch(/平均每段活跃<\/span>\s*<strong>5 分钟<\/strong>/);
    expect(html).toContain("按最近 30 段会话的输入活跃时长分组");
    expect(html).toContain("按本机时间统计最近 30 段会话的开始时段");
  });
});
