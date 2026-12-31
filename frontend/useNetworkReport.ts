import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import * as service from "./service";
import { createStatsRefresh } from "./statsRefresh";
import {
  initialNetworkReportState,
  networkReportKey,
  networkReportLoadStarted,
  networkReportRejected,
  networkReportResolved,
  networkReportSnapshotFor,
} from "./networkReportState";

/** Ordinary stats ticks refresh network history at most this often. */
const ORDINARY_REFRESH_MS = 15_000;

/**
 * Aggregate network traffic report for the selected range. Live speeds/today
 * totals arrive through `network-live`; this hook only fetches the persisted
 * daily rows and adapter list. Ordinary `stats-changed` ticks are throttled
 * (network rows change every ~30 s flush), while `refresh()` and focus /
 * visibility changes bypass the throttle so imports and manual refreshes show
 * up immediately.
 */
export function useNetworkReport(
  range: { start: string; end: string },
  demo: boolean,
) {
  const key = networkReportKey(range, demo);
  const [state, setState] = useState(initialNetworkReportState);
  const [ordinaryRevision, setOrdinaryRevision] = useState(0);
  const [explicitRevision, setExplicitRevision] = useState(0);

  useEffect(() => {
    let cancelled = false;
    let running = false;
    setState((previous) => networkReportLoadStarted(previous, key));
    async function load() {
      if (!demo && document.hidden) return;
      if (running) return;
      running = true;
      try {
        const result = await service.getNetworkReport(
          range.start,
          range.end,
          demo,
        );
        if (!cancelled) {
          setState((previous) => networkReportResolved(previous, key, result));
        }
      } catch (e) {
        if (!cancelled) {
          setState((previous) => networkReportRejected(previous, key, e));
        }
      } finally {
        running = false;
      }
    }
    void load();
    return () => {
      cancelled = true;
      running = false;
    };
  }, [key, demo, range.start, range.end, ordinaryRevision, explicitRevision]);

  useEffect(() => {
    if (!service.desktop) return;
    let disposed = false;
    const offs: (() => void)[] = [];
    const ordinary = createStatsRefresh(() => {
      if (!disposed && !document.hidden) {
        setOrdinaryRevision((value) => value + 1);
      }
    }, ORDINARY_REFRESH_MS);
    const onFocus = () => {
      if (!disposed && !document.hidden) {
        setExplicitRevision((value) => value + 1);
      }
    };
    const onVisibility = () => {
      if (document.hidden) ordinary.cancel();
      else onFocus();
    };
    const register = (promise: Promise<() => void>) => {
      void promise.then((off) => {
        if (disposed) off();
        else offs.push(off);
      });
    };
    register(
      listen("stats-changed", () => {
        if (!document.hidden) ordinary.schedule();
      }),
    );
    window.addEventListener("focus", onFocus);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      disposed = true;
      ordinary.cancel();
      offs.forEach((off) => off());
      window.removeEventListener("focus", onFocus);
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, []);

  const refresh = () => setExplicitRevision((value) => value + 1);
  const snapshot = networkReportSnapshotFor(state, key);
  return { ...snapshot, refresh };
}
