import { useEffect, useState } from "react";

/**
 * Current timestamp that ticks only while `enabled`, mounted and the document
 * is visible. Hidden/minimized windows clear the interval; unmounting also
 * stops it. No timer exists when no task is actively running.
 */
export function useVisibleNow(enabled: boolean, intervalMs = 1000): number {
  const [now, setNow] = useState(() => Date.now());

  useEffect(() => {
    if (!enabled) return;
    let timer: number | null = null;
    const isVisible = () =>
      typeof document === "undefined" || document.visibilityState !== "hidden";
    const stop = () => {
      if (timer !== null) {
        window.clearInterval(timer);
        timer = null;
      }
    };
    const start = () => {
      if (timer !== null || !isVisible()) return;
      setNow(Date.now());
      timer = window.setInterval(() => setNow(Date.now()), intervalMs);
    };
    const onVisibility = () => {
      if (isVisible()) start();
      else stop();
    };
    start();
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      stop();
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, [enabled, intervalMs]);

  return now;
}
