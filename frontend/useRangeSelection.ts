import { useEffect, useState } from "react";
import {
  presetRange,
  readDefaultRangePreset,
  writeDefaultRangePreset,
  resolveDefaultRangePreset,
  type RangePreset,
} from "./lib";

export type RangeSelection = {
  start: string;
  end: string;
  preset: RangePreset;
};

export function useRangeSelection(today: string, panelMode: boolean): {
  defaultRange: RangePreset;
  range: RangeSelection;
  setRange: (range: RangeSelection) => void;
  selectRange: (preset: RangePreset) => void;
  applyDefaultRange: (preset: RangePreset) => void;
} {
  const [defaultRange, setDefaultRange] = useState<RangePreset>(() =>
    resolveDefaultRangePreset(readDefaultRangePreset(localStorage), panelMode),
  );
  const [range, setRange] = useState<{
    start: string;
    end: string;
    preset: RangePreset;
  }>(() => {
    const preset: RangePreset = defaultRange;
    return { ...presetRange(preset, today)!, preset };
  });
  useEffect(() => {
    const next = presetRange(range.preset, today);
    if (next) setRange({ ...next, preset: range.preset });
  }, [today]);
  const selectRange = (preset: RangePreset) => {
    const next = presetRange(preset, today);
    if (next) setRange({ ...next, preset });
  };
  // Changing the default also applies to the current workbench range so the
  // choice is visible immediately; custom ranges are never saved as default.
  const applyDefaultRange = (preset: RangePreset) => {
    setDefaultRange(preset);
    selectRange(preset);
    try {
      writeDefaultRangePreset(localStorage, preset);
    } catch {
      // Storage can be unavailable or read-only; the range still applies.
    }
  };
  return {
    defaultRange,
    range,
    setRange,
    selectRange,
    applyDefaultRange,
  };
}
