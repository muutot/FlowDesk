import { CalendarDays, ChevronDown } from "lucide-react";
import { RANGE_PRESETS, presetLabel, type RangePreset } from "./lib";

export function RangeBar({
  range,
  onSelect,
  onCustom,
}: {
  range: { start: string; end: string; preset: RangePreset };
  onSelect: (preset: RangePreset) => void;
  onCustom: () => void;
}) {
  return (
    <div className="range-bar">
      <div className="range-control">
        {RANGE_PRESETS.map((preset) => (
          <button
            key={preset}
            className={range.preset === preset ? "selected" : ""}
            aria-pressed={range.preset === preset}
            onClick={() => onSelect(preset)}
          >
            {presetLabel(preset)}
          </button>
        ))}
        <button
          className={range.preset === "custom" ? "selected" : ""}
          aria-pressed={range.preset === "custom"}
          onClick={onCustom}
        >
          自定义
          <ChevronDown size={12} />
        </button>
      </div>
      <div className="range-label">
        <CalendarDays size={14} />
        {range.start.replaceAll("-", ".")} <span>—</span>{" "}
        {range.end.replaceAll("-", ".")}
        <small>本机时间</small>
      </div>
    </div>
  );
}
