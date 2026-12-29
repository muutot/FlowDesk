import { memo } from "react";
import type { CSSProperties } from "react";
import { heatRgb, keyboardEntries, number } from "../lib";
import { Empty } from "./layout";

function KeyRankingImpl({
  counts,
  limit = 10,
  search = "",
}: {
  counts: Record<string, number>;
  limit?: number;
  search?: string;
}) {
  const all = keyboardEntries(counts);
  const filtered = search
    ? all.filter(([key]) => key.toLowerCase().includes(search.toLowerCase()))
    : all;
  const shown = filtered.slice(0, limit);
  const total = all.reduce((sum, [, value]) => sum + value, 0);
  const max = shown[0]?.[1] ?? 1;
  if (!shown.length) return <Empty text="没有匹配的键位" />;
  return (
    <div
      className="key-rank-grid"
      style={{ "--rank-columns": Math.ceil(limit / 2) } as CSSProperties}
    >
      {shown.map(([key, value], i) => (
        <div
          className="key-rank-card"
          key={key}
          style={
            {
              "--heat": Math.sqrt(value / max),
              "--heat-rgb": heatRgb(value, max),
            } as CSSProperties
          }
          data-tip={key + " · " + number(value) + " 次"}
        >
          <span className="rank-index">{i + 1}</span>
          <kbd>
            {key === "space"
              ? "Space"
              : key === "enter"
                ? "Enter"
                : key.startsWith("numpad")
                  ? "Num " + key.slice(6)
                  : key.toUpperCase()}
          </kbd>
          <b>{number(value)}</b>
          <small>{total ? ((value / total) * 100).toFixed(1) : "0"}%</small>
          <i />
        </div>
      ))}
    </div>
  );
}
export const KeyRanking = memo(KeyRankingImpl);
