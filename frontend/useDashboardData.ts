import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import * as service from "./service";
import { createStatsRefresh } from "./statsRefresh";
import {
  createForegroundFetchScheduler,
  type ForegroundFetchScheduler,
} from "./foregroundFetch";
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
 * fetches go through a scheduler: ordinary stats revisions are throttled to
 * at most one fetch per 30s (with a trailing refresh), while `refresh()`
 * bumps a separate foreground revision so explicit actions (import / export /
 * pause) re-fetch every dataset immediately.
 */
export function useDashboardData(
  range: { start: string; end: string },
  demo: boolean,
  fgRange: { start: string; end: string },
  setAppIcons: (
    updater: (prev: Record<string, string>) => Record<string, string>,
  ) => void,
  skipForeground = false,
) {
  const [report, setReport] = useState<Report | null>(null);
  const [foreground, setForeground] = useState<ForegroundReport | null>(null);
  const [foregroundError, setForegroundError] = useState("");
  const [foregroundLoading, setForegroundLoading] = useState(!skipForeground);
  const [status, setStatus] = useState<Status | null>(null);
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(true);
  const [revision, setRevision] = useState(0);
  const [statusRevision, setStatusRevision] = useState(0);
  // Only explicit user actions (refresh button, import/pause, category edits)
  // bump this counter. Ordinary stats-changed/focus events must not defeat the
  // foreground data's time-based throttle.
  const [foregroundRevision, setForegroundRevision] = useState(0);
  const foregroundRangeKey = `${fgRange.start}|${fgRange.end}|${demo ? "demo" : "live"}`;
  const foregroundRangeRef = useRef(foregroundRangeKey);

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
      // Demo data is generated locally and instant; browser previews also load
      // without desktop events so a hidden mount never leaves loading stuck.
      if (service.desktop && !demo && document.hidden) return;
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
        if (!cancelled) {
          setError(String(e));
          if (!service.desktop) setReport(null);
        }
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
  const fgScheduler = useRef<ForegroundFetchScheduler<ForegroundReport> | null>(
    null,
  );
  useEffect(() => {
    if (skipForeground) {
      setForeground(null);
      return;
    }
    let disposed = false;
    const scheduler = createForegroundFetchScheduler<ForegroundReport>({
      hidden: document.hidden,
      load: (target) =>
        service.getForegroundTime(target.start, target.end, target.demo),
      onResult: (r) => {
        if (disposed) return;
        setForeground(r);
        setForegroundError("");
        setForegroundLoading(false);
        setDynamicCategories(r.categories_meta);
        // Real app icons resolve fresh while the process runs (self-healing
        // on icon changes); closed apps fall back to the persistent icons/
        // cache. Request them after the ranking arrives; results stay cached.
        service.ingestAppIcons(
          setAppIcons,
          r.apps.map((a) => a.app),
          () => disposed,
        );
      },
      onError: (error) => {
        if (disposed) return;
        // Keep the last good report visible; the page shows the error next
        // to it (or alone when there is no data yet).
        setForegroundError(String(error));
        setForegroundLoading(false);
      },
    });
    fgScheduler.current = scheduler;
    const onVisibility = () => scheduler.setHidden(document.hidden);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      disposed = true;
      document.removeEventListener("visibilitychange", onVisibility);
      scheduler.dispose();
      fgScheduler.current = null;
    };
  }, [skipForeground]);

  useEffect(() => {
    const scheduler = fgScheduler.current;
    if (skipForeground) {
      scheduler?.cancel();
      setForeground(null);
      setForegroundError("");
      setForegroundLoading(false);
      return;
    }
    if (!scheduler) return;
    if (!demo && !service.desktop) {
      scheduler.cancel();
      setForeground(null);
      setForegroundError("");
      setForegroundLoading(false);
      return;
    }
    if (foregroundRangeRef.current !== foregroundRangeKey) {
      // A different range's last-good report would be mislabeled by the new
      // period labels, so clear it and show loading until the new range lands.
      foregroundRangeRef.current = foregroundRangeKey;
      setForeground(null);
      setForegroundError("");
      setForegroundLoading(true);
    }
    scheduler.update({
      rangeKey: foregroundRangeKey,
      start: fgRange.start,
      end: fgRange.end,
      demo,
      revision: foregroundRevision,
    });
  }, [
    fgRange.start,
    fgRange.end,
    demo,
    revision,
    foregroundRevision,
    skipForeground,
  ]);

  useEffect(() => {
    let cancelled = false,
      running = false;
    async function load() {
      if (service.desktop && document.hidden) return;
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

  // Browser previews have no desktop event listeners: refresh when the tab
  // becomes visible again so stale data and hidden mounts converge.
  useEffect(() => {
    if (service.desktop) return;
    const onVisibility = () => {
      if (document.hidden) return;
      setRevision((value) => value + 1);
      setStatusRevision((value) => value + 1);
      setForegroundRevision((value) => value + 1);
    };
    document.addEventListener("visibilitychange", onVisibility);
    return () => document.removeEventListener("visibilitychange", onVisibility);
  }, []);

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
    if (!skipForeground) {
      setForegroundError("");
      setForegroundLoading(true);
    }
    setForegroundRevision((r) => r + 1);
  };

  return {
    report,
    foreground,
    foregroundError,
    foregroundLoading,
    status,
    error,
    loading,
    refresh,
  };
}
