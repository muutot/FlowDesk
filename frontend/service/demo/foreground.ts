import type { ForegroundReport } from "../../types";
import { dateKey } from "../../lib";
import { DEMO_CATEGORIES } from "../categories";

/** Deterministic pseudo-random from a string seed (demo data only). */
function fgSeedRandom(seed: string): () => number {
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

/// Synthetic foreground data for the demo preview (browser has no sampler):
/// a plausible workday shape — IDE after breakfast, meetings midday, browser
/// throughout, some game at night. Same seed for a date always yields the
/// same shape, so switching ranges stays stable.
export function demoForeground(start: string, end: string): ForegroundReport {
  const dayMs = (d: string) => new Date(d + "T12:00:00").getTime();
  const shiftDate = (d: string, days: number) =>
    dateKey(new Date(dayMs(d) + days * 86400000));
  const weekdayOf = (d: string) => new Date(d + "T12:00:00").getDay();
  const PROFILE = [
    { app: "Code.exe", category: "code", weight: 0.34 },
    { app: "chrome.exe", category: "browse", weight: 0.26 },
    { app: "WINWORD.EXE", category: "office", weight: 0.14 },
    { app: "Telegram.exe", category: "talk", weight: 0.1 },
    { app: "steam.exe", category: "game", weight: 0.1 },
    { app: "explorer.exe", category: "other", weight: 0.06 },
  ];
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
  const byDate: ForegroundReport["by_date"] = [];
  const perApp = new Map<string, number>();
  const hourCats = Array.from({ length: 24 }, () => new Map<string, number>());
  for (let d = start; d <= end; d = shiftDate(d, 1)) {
    const wd = weekdayOf(d);
    const isWeekend = wd === 0 || wd === 6;
    const dayRand = fgSeedRandom("fg-day-" + d);
    const cats = new Map<string, number>();
    for (const [hourStr, apps] of Object.entries(HOUR_MIX)) {
      const hour = Number(hourStr);
      const slot = Math.round(
        ((isWeekend ? 0.4 : 1) * (0.6 + dayRand() * 0.8) * 3600) / 2,
      );
      for (const app of apps) {
        const profile = PROFILE.find((pr) => pr.app === app)!;
        const secs = Math.round(
          slot * profile.weight * 2 * (0.7 + dayRand() * 0.6),
        );
        if (secs <= 0) continue;
        cats.set(profile.category, (cats.get(profile.category) ?? 0) + secs);
        perApp.set(app, (perApp.get(app) ?? 0) + secs);
        const hourMap = hourCats[hour];
        hourMap.set(
          profile.category,
          (hourMap.get(profile.category) ?? 0) + secs,
        );
      }
    }
    byDate.push({
      date: d,
      categories: [...cats].map(([category, seconds]) => ({
        category,
        seconds,
      })),
    });
  }
  const total = [...perApp.values()].reduce((s, v) => s + v, 0);
  const categories = new Map<string, number>();
  for (const day of byDate) {
    for (const c of day.categories) {
      categories.set(c.category, (categories.get(c.category) ?? 0) + c.seconds);
    }
  }
  const apps = [...perApp]
    .map(([app, seconds]) => ({
      app,
      seconds,
      category: PROFILE.find((pr) => pr.app === app)?.category ?? "other",
    }))
    .sort((a, b) => b.seconds - a.seconds);
  const byHour = hourCats.map((cats, hour) => ({
    hour,
    categories: [...cats].map(([category, seconds]) => ({
      category,
      seconds,
    })),
  }));
  return {
    start,
    end,
    total_seconds: total,
    apps,
    categories: [...categories]
      .map(([category, seconds]) => ({ category, seconds }))
      .sort((a, b) => b.seconds - a.seconds),
    by_date: byDate,
    by_hour: byHour,
    categories_meta: DEMO_CATEGORIES,
    assignments: [
      { app: "Code.exe", category: "code" },
      { app: "chrome.exe", category: "browse" },
      { app: "steam.exe", category: "game" },
    ],
  };
}
