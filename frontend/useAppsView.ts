import { useEffect, useMemo, useState } from "react";
import { appName, type AppInsight } from "./lib";
import type { Page } from "./types";

export type SortKey = "total" | "keys" | "clicks" | "active" | "intensity";
export const sortOptions: { value: SortKey; label: string }[] = [
  { value: "total", label: "总输入" },
  { value: "keys", label: "键盘输入" },
  { value: "clicks", label: "鼠标点击" },
  { value: "active", label: "活跃时长" },
  { value: "intensity", label: "输入强度" },
];
export const limitOptions = [5, 10, 20, 50, 0] as const;
export type LimitValue = (typeof limitOptions)[number];
export const limitLabel = (value: LimitValue) =>
  value ? `前 ${value} 个` : "全部";

export function useAppsView(
  insightApps: AppInsight[],
  page: Page,
): {
  search: string;
  setSearch: (v: string) => void;
  sort: SortKey;
  setSort: (v: SortKey) => void;
  limit: LimitValue;
  setLimit: (v: LimitValue) => void;
  visibleApps: AppInsight[];
  rankedApps: AppInsight[];
} {
  const [search, setSearch] = useState("");
  const [sort, setSort] = useState<SortKey>("total");
  const [limit, setLimit] = useState<LimitValue>(5);
  useEffect(() => {
    window.scrollTo(0, 0);
    setSearch("");
  }, [page]);
  // One shared search filter for the apps page: the ranking, its empty state,
  // the composition chart, and the intensity chart all show the same subset,
  // so the predicate lives here instead of being repeated four times.
  const visibleApps = useMemo(() => {
    const needle = search.trim().toLowerCase();
    if (!needle) return insightApps;
    return insightApps.filter(
      (app) =>
        appName(app.app).toLowerCase().includes(needle) ||
        app.app.toLowerCase().includes(needle),
    );
  }, [insightApps, search]);
  // Ranked view for the ranking list only: sort a copy (never mutate the
  // memoized array in render) then apply the "top N" limit. Charts keep the
  // full search subset.
  const rankedApps = useMemo(() => {
    const apps = [...visibleApps];
    apps.sort((a, b) => {
      if (sort === "active") return b.active_seconds - a.active_seconds;
      if (sort === "intensity")
        return b.inputs_per_minute - a.inputs_per_minute;
      return b[sort] - a[sort];
    });
    return limit ? apps.slice(0, limit) : apps;
  }, [visibleApps, sort, limit]);
  return {
    search,
    setSearch,
    sort,
    setSort,
    limit,
    setLimit,
    visibleApps,
    rankedApps,
  };
}
