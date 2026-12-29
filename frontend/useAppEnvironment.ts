import { useEffect, useState } from "react";
import { dateKey } from "./lib";
import * as service from "./service";

export function useLocalToday(): string {
  const [today, setToday] = useState(() => dateKey(new Date()));
  // Roll the date over at local midnight even while the window is idle, so a
  // long-running session doesn't keep querying/saving under yesterday's date.
  useEffect(() => {
    let timer = 0;
    const schedule = () => {
      const now = new Date();
      const next = new Date(now);
      next.setHours(24, 0, 0, 0);
      timer = window.setTimeout(
        () => {
          setToday(dateKey(new Date()));
          schedule();
        },
        next.getTime() - now.getTime() + 1000,
      );
    };
    schedule();
    return () => window.clearTimeout(timer);
  }, []);
  return today;
}

export function useDemoMode(): {
  demo: boolean;
  applyDemo: (value: boolean) => void;
} {
  const [demo, setDemo] = useState(service.initialDemo);
  // Keep ?demo=1 in step with the demo state: feature-level demo gates (todo
  // and meeting fixtures) re-read the URL on every service call, so toggling
  // from the top-bar button must land in the URL too, not just in this state.
  const syncDemoUrl = (value: boolean) => {
    const url = new URL(window.location.href);
    if (value) url.searchParams.set("demo", "1");
    else url.searchParams.delete("demo");
    window.history.replaceState(null, "", url.toString());
    service.syncTodosDemoMode();
  };
  const applyDemo = (value: boolean) => {
    syncDemoUrl(value);
    setDemo(value);
  };
  useEffect(() => {
    const url = new URL(window.location.href);
    const has = url.searchParams.get("demo") === "1";
    if (demo === has) return;
    syncDemoUrl(demo);
  }, [demo]);
  return { demo, applyDemo };
}
