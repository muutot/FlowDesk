import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import * as service from "./service";
import { createStatsRefresh } from "./statsRefresh";
import { setDynamicCategories } from "./fgTheme";
import type { ForegroundReport, Report, Status } from "./types";

/**
 * All dashboard data fetching in one place. The report, status and
 * foreground usage report each used to carry their own hand-written
 * cancelled/running/throttle guards in App.tsx; consolidating them here
 * removes the duplicated guard logic (one of which once raced loading into
 * a permanent spin) and keeps App.tsx focused on rendering.
 *
 * Foreground data changes only on flush / import / category CRUD, so its
 * fetch is throttled to the data's own grain; the report stays live on
 * every revision. `refresh()` bumps both revisions so explicit actions
 * (import / export / pause) re-fetch every dataset.
 */
export function useDashboardData(
  range: { start: string; end: string },
  demo: boolean,
  fgRange: { start: string; end: string },
  setAppIcons: (
    updater: (prev: Record<string, string>) => Record<string, string>,
  ) => void,
) {
  const [report, setReport] = useState<Report | null>(null);
  const [foreground, setForeground] = useState<ForegroundReport | null>(null);
  const [status, setStatus] = useState<Status | null>(null);
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(true);
  const [revision, setRevision] = useState(0);
  const [statusRevision, setStatusRevision] = useState(0);

  useEffect(() => {
    let cancelled = false,
      running = false;
    // Loading belongs to the first load only: refreshing an already
    // loaded report must not flip the flag, or the refresh icon spins on
    // every revision-driven refresh. Read from this render's `report`
    // without subscribing to it (a report change must not re-run this).
    if (!report) setLoading(true);
    setError("");
    async function load() {
      // Demo data is generated locally and instant; skipping it while the
      // document is hidden would leave `loading` stuck (no desktop events
      // ever re-trigger the load in browser mode).
      if (!demo && document.hidden) return;
      if (running) return;
      running = true;
      try {
        const r = await service.getReport(range.start, range.end, demo);
        if (!cancelled) {
          setReport(r);
          setError("");
          // Real app icons resolve only while the process is running; request
          // them after the report arrives and keep previous results cached.
          service.ingestAppIcons(
            setAppIcons,
            r.current.activity.apps.map((a) => a.app),
            () => cancelled,
          );
        }
      } catch (e) {
        if (!cancelled) setError(String(e));
      } finally {
        running = false;
        if (!cancelled) setLoading(false);
      }
    }
    void load();
    return () => {
      cancelled = true;
      // A cancelled run must not leave `running` latched: the next effect
      // run would then bail on the guard and no request would be in flight,
      // leaving `loading` stuck until some later revision event.
      running = false;
    };
  }, [range.start, range.end, demo, revision]);

  // Foreground usage time is a separate dataset with its own SQLite store;
  // fetch it with the report so the apps page can show both metrics side by side.
  // The foreground page has its own day/week/month/year picker, independent of
  // the global range bar (different state, different fetch parameters).
  const fgFetchInflight = useRef(false);
  const lastFgFetchAt = useRef(0);
  const lastFgRangeKey = useRef("");
  const lastFgRevision = useRef(-1);
  useEffect(() => {
    if (!demo && !service.desktop) {
      setForeground(null);
      return;
    }
    const rangeKey = fgRange.start + "|" + fgRange.end;
    // revision increments also on explicit refresh (category changes, import,
    // pause), so it must bypass the time-based throttle.
    const explicit = lastFgRevision.current !== revision;
    if (
      fgFetchInflight.current ||
      (!explicit &&
        lastFgRangeKey.current === rangeKey &&
        Date.now() - lastFgFetchAt.current < 30000)
    ) {
      return;
    }
    lastFgRangeKey.current = rangeKey;
    lastFgRevision.current = revision;
    if (fgFetchInflight.current) lastFgFetchAt.current = 0;
    fgFetchInflight.current = true;
    let cancelled = false;
    service
      .getForegroundTime(fgRange.start, fgRange.end, demo)
      .then((r) => {
        if (cancelled) return;
        setForeground(r);
        setDynamicCategories(r.categories_meta);
        // Real app icons resolve fresh while the process runs (self-healing
        // on icon changes); closed apps fall back to the persistent icons/
        // cache. Request them after the ranking arrives; results stay cached.
        service.ingestAppIcons(
          setAppIcons,
          r.apps.map((a) => a.app),
          () => cancelled,
        );
      })
      .catch(() => {
        if (!cancelled) setForeground(null);
      })
      .finally(() => {
        fgFetchInflight.current = false;
        lastFgFetchAt.current = Date.now();
      });
    return () => {
      cancelled = true;
      // A cancelled fetch must not block the next effect run (StrictMode
      // remount / dependency change): it will start a fresh fetch.
      fgFetchInflight.current = false;
    };
  }, [fgRange.start, fgRange.end, demo, revision]);

  useEffect(() => {
    let cancelled = false,
      running = false;
    async function load() {
      if (document.hidden) return;
      if (running) return;
      running = true;
      try {
        const s = await service.getStatus(demo);
        if (!cancelled) setStatus(s);
      } catch {
        if (!cancelled) setStatus(null);
      } finally {
        running = false;
      }
    }
    void load();
    return () => {
      cancelled = true;
      // See the report effect: release the guard so a re-run can proceed.
      running = false;
    };
    // `revision` only changes report data; status has its own revision so a
    // report refresh never triggers a redundant status fetch.
  }, [demo, statusRevision]);

  // stats-changed / focus / visibility drive the two revision counters;
  // hidden windows stop scheduling so tray mode does no fetch work.
  useEffect(() => {
    if (!service.desktop) return;
    let disposed = false;
    const offs: (() => void)[] = [];
    const reportRefresh = createStatsRefresh(() => {
      if (!disposed) setRevision((value) => value + 1);
    }, 0);
    const bumpStatus = () => {
      if (!disposed && !document.hidden)
        setStatusRevision((value) => value + 1);
    };
    const scheduleReportRefresh = () => {
      if (!document.hidden) reportRefresh.schedule();
    };
    const onFocus = () => {
      void invoke("sync_ui_events").catch(() => {});
      bumpStatus();
      scheduleReportRefresh();
    };
    const onVisibility = () => {
      if (!document.hidden) onFocus();
      else {
        reportRefresh.cancel();
        void invoke("sync_ui_events").catch(() => {});
      }
    };
    const register = (promise: Promise<() => void>) => {
      void promise.then((off) => {
        // A listen() promise can resolve after this effect has been cleaned
        // up (unmount or StrictMode's double invoke). Unsubscribe immediately
        // instead of leaking a listener that will never be removed.
        if (disposed) off();
        else offs.push(off);
      });
    };
    register(
      listen("stats-changed", () => {
        bumpStatus();
        scheduleReportRefresh();
      }),
    );
    void invoke("sync_ui_events").catch(() => {});
    window.addEventListener("focus", onFocus);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      disposed = true;
      offs.forEach((off) => off());
      reportRefresh.cancel();
      window.removeEventListener("focus", onFocus);
      document.removeEventListener("visibilitychange", onVisibility);
    };
    // NOTE: there is no `collector-changed` event on the Rust side; status
    // updates arrive via `stats-changed`, focus/visibility changes, and the
    // explicit refresh action. Do not re-add a listener for a phantom event.
  }, []);

  const refresh = () => {
    setRevision((r) => r + 1);
    setStatusRevision((r) => r + 1);
  };

  return { report, foreground, status, error, loading, refresh };
}
