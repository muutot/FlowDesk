import { createPortal } from "react-dom";
import { useState } from "react";
import { duration } from "../../lib";
import { fgColor, fgLabel, type FgCategoryMeta } from "../../fgTheme";
import type { ForegroundHour, ForegroundDay } from "../../types";

// ---- Foreground screen-time visualizations (pure DOM/CSS, no chart lib) ----

export type Cat = { category: string; seconds: number };

type BarColumn = {
  key: string;
  /** Tooltip heading: "09:00" for the day view, "2026-11-25 周二" otherwise. */
  title: string;
  categories: Cat[];
  sum: number;
};

/** Positive categories, largest first; shared by the tooltip and its label. */
const positiveRows = (categories: Cat[]): Cat[] =>
  categories.filter((c) => c.seconds > 0).sort((a, b) => b.seconds - a.seconds);

/** Screen-reader summary of one column: heading, total and breakdown. */
export const fgColumnLabel = (
  column: BarColumn,
  meta?: readonly FgCategoryMeta[],
): string => {
  const detail = positiveRows(column.categories)
    .map((c) => `${fgLabel(c.category, meta)} ${duration(c.seconds)}`)
    .join("，");
  return `${column.title}，合计 ${duration(column.sum)}${detail ? `，${detail}` : ""}`;
};

/** Compact axis tick: 45m / 1h / 1.25h style (whole-hour steps stay exact). */
export const fgAxisTick = (seconds: number): string => {
  const m = Math.round(seconds / 60);
  if (m === 0) return "0";
  // Keep labels short enough for the narrow axis: only whole hours use h,
  // everything below 2h stays in minutes (no decimals like 1.5h).
  if (m < 120 || m % 60 !== 0) return `${m}m`;
  return `${m / 60}h`;
};

/** Shared plot skeleton: Y axis ticks + gridlines + columns + X labels.
 *  One renderer for the 24h day view and the per-day week/month view.
 *  Hovering or focusing a column opens a portaled tooltip card (period heading
 *  + per-category breakdown + total) in the same surface language as the
 *  dropdown menus; the browser's native `title` bubble is never used. Each
 *  column is focusable with the same summary as an aria-label. */
function FgBarPlot({
  columns,
  yMax,
  xLabels,
  ticks,
  categoriesMeta,
}: {
  columns: BarColumn[];
  yMax: number;
  xLabels: { key: string; label: string; at: number }[];
  /** Absolute tick values (seconds, ascending, last = yMax). Defaults to quarters. */
  ticks?: number[];
  /** Per-report category names/colours; built-in palette is the fallback. */
  categoriesMeta?: readonly FgCategoryMeta[];
}) {
  const tickVals =
    ticks ?? [0.25, 0.5, 0.75, 1].map((t) => Math.round(yMax * t));
  const [hover, setHover] = useState<{
    key: string;
    x: number;
    y: number;
    source: "hover" | "focus";
  } | null>(null);
  const active = hover
    ? (columns.find((c) => c.key === hover.key) ?? null)
    : null;
  // Anchor above the column when there is room, else below; x clamped so the
  // translateX(-50%) card never pokes out of the viewport.
  const showTip = (key: string, el: HTMLElement, source: "hover" | "focus") => {
    const col = columns.find((c) => c.key === key);
    if (!col || col.sum <= 0) {
      setHover(null);
      return;
    }
    const box = el.getBoundingClientRect();
    const rowCount = col.categories.filter((c) => c.seconds > 0).length;
    // Matches the .fg-tip box: 8px/10px padding + 1px border, 12px text at
    // line-height 1.5, and the 5px head/total gaps around the rows.
    const tipH = 70 + rowCount * 21;
    // 6px gap plus an 8px viewport gutter so the card never clips at the top.
    const up = box.top - tipH - 14 >= 0;
    // Half of .fg-tip's 300px max-width plus a 12px viewport gutter, so the
    // translateX(-50%) card never pokes out of the viewport.
    const tipEdge = 162;
    setHover({
      key,
      x: Math.min(
        Math.max(box.left + box.width / 2, tipEdge),
        window.innerWidth - tipEdge,
      ),
      y: up ? box.top - tipH - 6 : box.bottom + 6,
      source,
    });
  };
  const tipRows = active ? positiveRows(active.categories) : [];
  const tip =
    active && hover ? (
      <div
        className="fg-tip"
        role="tooltip"
        style={{ left: hover.x, top: hover.y }}
      >
        <div className="fg-tip-head">{active.title}</div>
        {tipRows.map((c) => (
          <div className="fg-tip-row" key={c.category}>
            <i style={{ background: fgColor(c.category, categoriesMeta) }} />
            <span>{fgLabel(c.category, categoriesMeta)}</span>
            <b>{duration(c.seconds)}</b>
          </div>
        ))}
        <div className="fg-tip-total">
          <span>合计</span>
          <b>{duration(active.sum)}</b>
        </div>
      </div>
    ) : null;
  return (
    <div className="fg-plot">
      <div className="fg-plot-area">
        <div className="fg-y-axis">
          {tickVals.map((v) => (
            <span key={v} style={{ bottom: `${(v / yMax) * 100}%` }}>
              {fgAxisTick(v)}
            </span>
          ))}
        </div>
        <div className="fg-plot-canvas">
          {tickVals.map((v) => (
            <i
              key={v}
              className="fg-gridline"
              style={{ bottom: `${(v / yMax) * 100}%` }}
              aria-hidden="true"
            />
          ))}
          <div
            className="fg-bars"
            onMouseLeave={() =>
              setHover((cur) => (cur?.source === "hover" ? null : cur))
            }
          >
            {columns.map((col) => {
              const sum = Math.max(1, col.sum);
              return (
                <div
                  className="fg-bar-col"
                  key={col.key}
                  role="img"
                  tabIndex={0}
                  aria-label={fgColumnLabel(col, categoriesMeta)}
                  onMouseEnter={(e) =>
                    showTip(col.key, e.currentTarget, "hover")
                  }
                  onFocus={(e) => showTip(col.key, e.currentTarget, "focus")}
                  onBlur={() =>
                    setHover((cur) =>
                      cur?.source === "focus" && cur.key === col.key
                        ? null
                        : cur,
                    )
                  }
                  onKeyDown={(e) => {
                    if (e.key === "Enter" || e.key === " ") {
                      e.preventDefault();
                      showTip(col.key, e.currentTarget, "focus");
                    } else if (e.key === "Escape") {
                      setHover((cur) => (cur?.key === col.key ? null : cur));
                    }
                  }}
                >
                  <div
                    className={"fg-bar" + (col.sum === 0 ? " blank" : "")}
                    style={{ height: `${(col.sum / yMax) * 100}%` }}
                  >
                    {col.sum > 0 &&
                      col.categories.map((c) => (
                        <i
                          key={c.category}
                          style={{
                            height: `${(c.seconds / sum) * 100}%`,
                            background: fgColor(c.category, categoriesMeta),
                          }}
                        />
                      ))}
                  </div>
                </div>
              );
            })}
          </div>
        </div>
      </div>
      <div className="fg-x-axis">
        {xLabels.map((l) => (
          <span key={l.key} style={{ left: `${l.at * 100}%` }}>
            {l.label}
          </span>
        ))}
      </div>
      {tip && createPortal(tip, document.body)}
    </div>
  );
}

/** Day view: 24 hourly stacked columns, X labels every 4 hours (00 06 12 18 24). */
export function HourStackChart({
  hours,
  categoriesMeta,
}: {
  hours: ForegroundHour[];
  categoriesMeta?: readonly FgCategoryMeta[];
}) {
  const peak = Math.max(
    0,
    ...hours.map((h) => h.categories.reduce((s, c) => s + c.seconds, 0)),
  );
  // Nice Y scale: coarsest step (15m/30m/1h/2h/3h/4h) with at most 4 divisions,
  // top snapped up to a whole step so every gridline label stays round. A 31m
  // peak gets a 45m axis instead of a mostly-empty 1h one.
  const hour = 3600;
  const step =
    [900, 1800, hour, 2 * hour, 3 * hour, 4 * hour].find(
      (s) => peak <= 4 * s,
    ) ?? 4 * hour;
  const yMax = peak <= 0 ? hour : Math.max(2, Math.ceil(peak / step)) * step;
  const ticks = Array.from({ length: yMax / step }, (_, i) => (i + 1) * step);
  const columns = hours.map((h) => {
    const sum = h.categories.reduce((s, c) => s + c.seconds, 0);
    return {
      key: String(h.hour),
      label: "",
      title: `${String(h.hour).padStart(2, "0")}:00`,
      categories: h.categories,
      sum,
    };
  });
  const xLabels = [0, 6, 12, 18, 24].map((h) => ({
    key: String(h),
    label: String(h).padStart(2, "0"),
    at: h / 24,
  }));
  return (
    <FgBarPlot
      columns={columns}
      yMax={yMax}
      xLabels={xLabels}
      ticks={ticks}
      categoriesMeta={categoriesMeta}
    />
  );
}

/** Week/month view: one stacked column per calendar day of the selected range.
 *  Y max snaps to a nice whole-hour step; X labels sparse (Mondays for weeks,
 *  day 1 / every 7th / last for months) so dense months stay readable. */
export function DayStackChart({
  days,
  start,
  end,
  labelMode,
  categoriesMeta,
}: {
  days: ForegroundDay[];
  start: string;
  end: string;
  labelMode: "weekday" | "date";
  categoriesMeta?: readonly FgCategoryMeta[];
}) {
  const byDate = new Map(days.map((d) => [d.date, d.categories]));
  const WEEKDAYS = ["一", "二", "三", "四", "五", "六", "日"];
  const columns: (BarColumn & { label: string })[] = [];
  for (
    let d = new Date(start + "T12:00:00");
    d <= new Date(end + "T12:00:00");
    d.setDate(d.getDate() + 1)
  ) {
    const key = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
    const categories = byDate.get(key) ?? [];
    const sum = categories.reduce((s, c) => s + c.seconds, 0);
    columns.push({
      key,
      label:
        labelMode === "weekday"
          ? WEEKDAYS[(d.getDay() + 6) % 7]
          : String(d.getDate()),
      title:
        labelMode === "weekday"
          ? `${key} 周${WEEKDAYS[(d.getDay() + 6) % 7]}`
          : key,
      categories,
      sum,
    });
  }
  const peak = Math.max(0, ...columns.map((c) => c.sum));
  const hour = 3600;
  const steps = [
    hour,
    2 * hour,
    3 * hour,
    4 * hour,
    6 * hour,
    8 * hour,
    10 * hour,
    12 * hour,
  ];
  const yMax =
    peak <= 0
      ? 4 * hour
      : (steps.find((s) => peak <= s) ?? Math.ceil(peak / hour) * hour);
  const xLabels = columns
    .map((col, i) => ({ col, i }))
    .filter(({ col, i }) => {
      if (i === columns.length - 1) return true;
      if (labelMode === "weekday") return col.label === "一";
      const day = Number(col.label);
      return day === 1 || day % 7 === 0;
    })
    .map(({ col, i }) => ({
      key: col.key,
      label: col.label,
      at: (i + 0.5) / columns.length,
    }));
  return (
    <FgBarPlot
      columns={columns}
      yMax={yMax}
      xLabels={xLabels}
      categoriesMeta={categoriesMeta}
    />
  );
}
