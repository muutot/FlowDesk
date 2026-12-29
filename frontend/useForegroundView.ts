import { useEffect, useMemo, useRef, useState } from "react";
import { fgPresetRange, followTodayAnchor, type FgPreset } from "./lib";
import type { ForegroundReport } from "./types";

export function useForegroundView(today: string): {
  fgPreset: FgPreset;
  setFgPreset: (p: FgPreset) => void;
  fgView: "bars" | "pie";
  setFgView: (v: "bars" | "pie") => void;
  fgAnchor: string;
  setFgAnchor: (a: string | ((prev: string) => string)) => void;
  fgRange: { start: string; end: string };
  fgIsCurrent: boolean;
} {
  // Foreground usage time is a separate dataset with its own SQLite store;
  // fetch it with the report so the apps page can show both metrics side by side.
  // The foreground page has its own day/week/month/year picker, independent of
  // the global range bar (different state, different fetch parameters).
  const [fgPreset, setFgPreset] = useState<FgPreset>("day");
  // Hindsight-style view switch: bars (time distribution) vs pie (share).
  const [fgView, setFgView] = useState<"bars" | "pie">("bars");
  const [fgAnchor, setFgAnchor] = useState(today);
  const previousTodayRef = useRef(today);
  useEffect(() => {
    const previous = previousTodayRef.current;
    previousTodayRef.current = today;
    if (previous === today) return;
    setFgAnchor((anchor) => followTodayAnchor(anchor, previous, today));
  }, [today]);
  const fgRange = useMemo(
    () => fgPresetRange(fgPreset, fgAnchor, today),
    [fgPreset, fgAnchor, today],
  );
  const fgIsCurrent = fgRange.end === today;
  return {
    fgPreset,
    setFgPreset,
    fgView,
    setFgView,
    fgAnchor,
    setFgAnchor,
    fgRange,
    fgIsCurrent,
  };
}

export function useForegroundCategoryFilter(
  fgPreset: FgPreset,
  fgAnchor: string,
  foreground: ForegroundReport | null,
): {
  fgCatFilter: string | null;
  setFgCatFilter: (v: string | null) => void;
} {
  const [fgCatFilter, setFgCatFilter] = useState<string | null>(null);
  useEffect(() => {
    setFgCatFilter(null);
  }, [fgPreset, fgAnchor]);
  useEffect(() => {
    if (
      fgCatFilter &&
      foreground &&
      !foreground.categories.some((entry) => entry.category === fgCatFilter)
    ) {
      setFgCatFilter(null);
    }
  }, [foreground, fgCatFilter]);
  return { fgCatFilter, setFgCatFilter };
}
