import { useMemo } from "react";
import {
  appInsights,
  topShare,
  sessionBuckets,
  sessionHours,
  type AppInsight,
  type SessionBucket,
} from "./lib";
import type { Period } from "./types";

export function useReportAnalytics(
  current: Period | null | undefined,
): {
  peakHourIndex: number;
  peakHour: Period["activity"]["hourly"][number] | undefined;
  hasActivity: boolean;
  insightApps: AppInsight[];
  appConcentration: number;
  appActiveSeconds: number;
  overallAppIntensity: number;
  durationBuckets: SessionBucket[];
  sessionHourBins: { hour: number; label: string; count: number; inputs: number }[];
  loadedSessionSeconds: number;
} {
  // Memoize derived analytics: these scans run on every render otherwise, and
  // this component re-renders on every status tick even when the report is the
  // same object. All depend only on `current`, so they are cheap to cache.
  const {
    peakHourIndex,
    peakHour,
    hasActivity,
    insightApps,
    appConcentration,
    appActiveSeconds,
    overallAppIntensity,
    durationBuckets,
    sessionHourBins,
    loadedSessionSeconds,
  } = useMemo(() => {
    // Single pass over the hourly buckets: the previous code reduced twice and
    // used indexOf(), which reports the first match when hours tie for peak.
    const peakHourIndex = current
      ? current.activity.hourly.reduce(
          (bestIndex, h, i, all) =>
            h.keys + h.clicks > all[bestIndex].keys + all[bestIndex].clicks
              ? i
              : bestIndex,
          0,
        )
      : 0;
    const peakHour = current?.activity.hourly[peakHourIndex];
    const hasActivity = !!current?.activity.hourly.some(
      (h) => h.keys + h.clicks > 0,
    );
    const insightApps = current ? appInsights(current) : [];
    const appConcentration = topShare(
      insightApps.map((app) => app.total),
      3,
    );
    const appActiveSeconds = insightApps.reduce(
      (sum, app) => sum + app.active_seconds,
      0,
    );
    // Same journal-only accounting as the per-app intensity: the leaderboard
    // totals can outrun the journal's deduplicated seconds under low-integrity
    // capture, so headline intensity must not mix the two sources.
    const appInputEvents = insightApps.reduce(
      (sum, app) => sum + app.journal_inputs,
      0,
    );
    const overallAppIntensity = appActiveSeconds
      ? (appInputEvents / appActiveSeconds) * 60
      : 0;
    const durationBuckets = current
      ? sessionBuckets(current.activity.sessions)
      : [];
    const sessionHourBins = current
      ? sessionHours(current.activity.sessions)
      : [];
    const loadedSessionSeconds =
      current?.activity.sessions.reduce(
        (sum, session) => sum + session.active_seconds,
        0,
      ) ?? 0;
    return {
      peakHourIndex,
      peakHour,
      hasActivity,
      insightApps,
      appConcentration,
      appActiveSeconds,
      overallAppIntensity,
      durationBuckets,
      sessionHourBins,
      loadedSessionSeconds,
    };
  }, [current]);
  return {
    peakHourIndex,
    peakHour,
    hasActivity,
    insightApps,
    appConcentration,
    appActiveSeconds,
    overallAppIntensity,
    durationBuckets,
    sessionHourBins,
    loadedSessionSeconds,
  };
}
