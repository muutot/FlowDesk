import { dateKey } from "../../lib";
import {
  buildPeriodSnapshot,
  resolvePeriodWindow,
  shiftDateKey,
  weekStartKey,
  type PeriodKind,
  type PeriodDayFacts,
  type PeriodReportBundle,
  type PeriodReportSnapshot,
} from "../../periodReport";
import type {
  WeeklyReviewDecision,
  WeeklyReviewRecord,
} from "../../weeklyReview";
import { demoDayCore } from "./timeline";

let demoScreens: PeriodReportSnapshot[] = [];
const demoReviews = new Map<string, WeeklyReviewRecord>();

/** Test/demo reset; browser preview keeps this in memory only. */
export function resetDemoPeriodReports() {
  demoScreens = [];
  demoReviews.clear();
}

function historyFor(kind: PeriodKind, periodKey: string) {
  return demoScreens
    .filter(
      (snapshot) => snapshot.kind === kind && snapshot.periodKey === periodKey,
    )
    .sort(
      (a, b) =>
        b.revision - a.revision || b.capturedAt.localeCompare(a.capturedAt),
    );
}

export function demoOpenPeriodReport(
  kind: PeriodKind,
  anchorDate: string,
  regenerate: boolean,
  today = dateKey(new Date()),
): PeriodReportBundle {
  const window = resolvePeriodWindow(kind, anchorDate, today);
  const existing = historyFor(kind, window.periodKey);
  if (!regenerate && existing.length > 0) {
    return { current: existing[0], history: existing };
  }
  const earliest =
    window.rangeStart < window.comparisonStart
      ? window.rangeStart
      : window.comparisonStart;
  const latest =
    window.rangeEnd > window.comparisonEnd
      ? window.rangeEnd
      : window.comparisonEnd;
  const factsByDate: Record<string, PeriodDayFacts> = {};
  let cursor = earliest;
  while (true) {
    const core = demoDayCore(cursor);
    factsByDate[cursor] = {
      summary: core.summary,
      apps: core.apps,
    };
    if (cursor === latest) break;
    cursor = shiftDateKey(cursor, 1);
  }
  const revision =
    existing.reduce((max, snapshot) => Math.max(max, snapshot.revision), 0) + 1;
  const snapshot = buildPeriodSnapshot(
    window,
    new Date().toISOString(),
    revision,
    factsByDate,
  );
  demoScreens.push(snapshot);
  const history = historyFor(kind, window.periodKey);
  return { current: snapshot, history };
}

export function demoGetWeeklyReview(weekStart: string): WeeklyReviewRecord {
  const normalized = weekStartKey(weekStart);
  return (
    demoReviews.get(normalized) ?? {
      weekStart: normalized,
      updatedAt: "",
      decisions: [],
    }
  );
}

export function demoSaveWeeklyReview(
  weekStart: string,
  decisions: WeeklyReviewDecision[],
): WeeklyReviewRecord {
  const normalized = weekStartKey(weekStart);
  const record: WeeklyReviewRecord = {
    weekStart: normalized,
    updatedAt: new Date().toISOString(),
    decisions: decisions.map((decision) => ({
      ...decision,
      targetTitle: decision.targetTitle ?? null,
    })),
  };
  demoReviews.set(normalized, record);
  return record;
}
