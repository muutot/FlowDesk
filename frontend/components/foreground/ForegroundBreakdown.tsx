import { AppIcon } from "../../AppIcon";
import { fgColor, fgLabel, type FgCategoryMeta } from "../../fgTheme";
import {
  Clapperboard,
  Code2,
  FileText,
  Gamepad2,
  Globe,
  LayoutGrid,
  MessageCircle,
  Palette,
} from "lucide-react";
import type { ReactNode } from "react";
import { Empty } from "../layout";
import { appName, duration } from "../../lib";
import type { ForegroundApp } from "../../types";
import type { Cat } from "./ForegroundCharts";

/** Category share donut. One filled path per category with pill-shaped ends
 *  (corner radius clamped to half the ring width, so neighbouring segments
 *  never overlap) and a small angular gap between segments. */
export function CategoryDonut({
  categories,
  total,
  categoriesMeta,
}: {
  categories: Cat[];
  total: number;
  categoriesMeta?: readonly FgCategoryMeta[];
}) {
  const size = 150;
  const thickness = 24;
  const cx = size / 2;
  const cy = size / 2;
  const outerR = size / 2 - 2;
  const innerR = outerR - thickness;
  const midR = (outerR + innerR) / 2;
  const sum = Math.max(
    1,
    total || categories.reduce((s, c) => s + c.seconds, 0),
  );
  const PAD = 0.035; // radians between segments

  const polar = (r: number, a: number) => ({
    x: cx + r * Math.cos(a),
    y: cy + r * Math.sin(a),
  });

  /** Rounded annular sector path (12 o'clock start, clockwise). */
  const arcPath = (startRad: number, endRad: number): string => {
    const da = endRad - startRad;
    if (da <= 0) return "";
    const rc = Math.min(5, thickness / 2); // small corner, not a full pill
    const sinHalf = Math.sin(Math.min(da / 2, Math.PI / 2 - 0.001));
    const rcMax = (innerR * sinHalf) / Math.max(1 - sinHalf, 0.0001);
    const r = Math.max(0, Math.min(rc, (outerR - innerR) / 2, rcMax));
    const f = (v: number) => v.toFixed(3);
    if (r < 0.5) {
      const o0 = polar(outerR, startRad);
      const o1 = polar(outerR, endRad);
      const i0 = polar(innerR, startRad);
      const i1 = polar(innerR, endRad);
      const large = da > Math.PI ? 1 : 0;
      return (
        `M${f(o0.x)} ${f(o0.y)}` +
        `A${outerR} ${outerR} 0 ${large} 1 ${f(o1.x)} ${f(o1.y)}` +
        `L${f(i1.x)} ${f(i1.y)}` +
        `A${innerR} ${innerR} 0 ${large} 0 ${f(i0.x)} ${f(i0.y)}` +
        `Z`
      );
    }
    const thO = Math.asin(r / (outerR - r));
    const thI = Math.asin(r / (innerR + r));
    const oS = polar(outerR, startRad + thO);
    const oE = polar(outerR, endRad - thO);
    const iS = polar(innerR, startRad + thI);
    const iE = polar(innerR, endRad - thI);
    const dO = (outerR - r) * Math.cos(thO);
    const dI = (innerR + r) * Math.cos(thI);
    const rEO = polar(dO, endRad);
    const rEI = polar(dI, endRad);
    const rSI = polar(dI, startRad);
    const rSO = polar(dO, startRad);
    const lgO = da - 2 * thO > Math.PI ? 1 : 0;
    const lgI = da - 2 * thI > Math.PI ? 1 : 0;
    return (
      `M${f(oS.x)} ${f(oS.y)}` +
      `A${outerR} ${outerR} 0 ${lgO} 1 ${f(oE.x)} ${f(oE.y)}` +
      `A${r} ${r} 0 0 1 ${f(rEO.x)} ${f(rEO.y)}` +
      `L${f(rEI.x)} ${f(rEI.y)}` +
      `A${r} ${r} 0 0 1 ${f(iE.x)} ${f(iE.y)}` +
      `A${innerR} ${innerR} 0 ${lgI} 0 ${f(iS.x)} ${f(iS.y)}` +
      `A${r} ${r} 0 0 1 ${f(rSI.x)} ${f(rSI.y)}` +
      `L${f(rSO.x)} ${f(rSO.y)}` +
      `A${r} ${r} 0 0 1 ${f(oS.x)} ${f(oS.y)}` +
      `Z`
    );
  };

  let acc = -Math.PI / 2; // start at 12 o'clock
  return (
    <div className="fg-donut" style={{ width: size, height: size }}>
      <svg viewBox={`0 0 ${size} ${size}`} role="img" aria-label="分类时长占比">
        <circle
          cx={cx}
          cy={cy}
          r={midR}
          fill="none"
          stroke="rgba(128,128,128,.18)"
          strokeWidth={thickness}
        />
        {categories
          .filter((c) => c.seconds > 0)
          .map((c) => {
            const span = (c.seconds / sum) * Math.PI * 2;
            const segStart = acc;
            const segEnd = acc + span;
            acc = segEnd;
            const usePad = span > PAD * 2.2;
            const a0 = usePad ? segStart + PAD / 2 : segStart;
            const a1 = usePad ? segEnd - PAD / 2 : segEnd;
            const d = arcPath(a0, a1);
            if (!d) return null;
            return (
              <path
                key={c.category}
                d={d}
                fill={fgColor(c.category, categoriesMeta)}
                data-tip={`${fgLabel(c.category, categoriesMeta)} · ${duration(c.seconds)}`}
              />
            );
          })}
      </svg>
      <div className="fg-donut-center">
        <strong>{duration(total)}</strong>
        <span>前台总时长</span>
      </div>
    </div>
  );
}
/** Ranked list with real app icons (letter-avatar fallback) and
 * category-tinted progress bars — mirrors Hindsight's usage ranking. */
export function ForegroundRanking({
  apps,
  total,
  icons = {},
  filterCategory,
  categoriesMeta,
}: {
  apps: ForegroundApp[];
  total: number;
  icons?: Record<string, string>;
  /** Current category filter; null shows all apps. */
  filterCategory?: string | null;
  categoriesMeta?: readonly FgCategoryMeta[];
}) {
  const denom = Math.max(1, total);
  // The builtin "other" (No Kind) bucket is the catch-all for unclassified
  // processes; keep its apps out of the top-applications ranking.
  const ranked = apps.filter((a) => a.category !== "other");
  const shown = filterCategory
    ? ranked.filter((a) => a.category === filterCategory)
    : ranked;
  return (
    <>
      {filterCategory && (
        <div className="fg-filter-bar">
          <span>只看 {fgLabel(filterCategory, categoriesMeta)}</span>
          <small>
            {shown.length} / {ranked.length} 个应用
          </small>
        </div>
      )}
      {shown.length > 0 ? (
        <ol className="fg-rank-list">
          {shown.map((app, i) => (
            <li key={app.app} className="fg-rank-item">
              <span className="fg-rank-no">{i + 1}</span>
              <AppIcon
                app={app.app}
                icon={icons[app.app]}
                iconClass="fg-rank-icon"
                letterClass="fg-rank-icon"
                letterStyle={{
                  background: fgColor(app.category, categoriesMeta),
                }}
              />
              <span className="fg-rank-meta">
                <span className="fg-rank-title">
                  <b>{appName(app.app)}</b>
                  {(() => {
                    const cat = fgLabel(app.category, categoriesMeta);
                    const name = appName(app.app);
                    // Same text (e.g. built-in label equals display name):
                    // showing both would render the word twice in a row.
                    return cat.toLowerCase() === name.toLowerCase() ? null : (
                      <small>{cat}</small>
                    );
                  })()}
                </span>
                <span className="fg-rank-track">
                  <i
                    style={{
                      width: `${(app.seconds / denom) * 100}%`,
                      background: fgColor(app.category, categoriesMeta),
                    }}
                  />
                </span>
              </span>
              <span className="fg-rank-secs">{duration(app.seconds)}</span>
            </li>
          ))}
        </ol>
      ) : ranked.length === 0 && apps.length > 0 ? (
        <Empty
          text="仅记录到归入「其它」分类的应用"
          detail="「其它」分类的应用不显示在排行中，可在「偏好设置 → 应用分类」中调整归类。"
        />
      ) : (
        <Empty text="暂无应用记录" />
      )}
    </>
  );
}

/** Category usage cards: icon chip, share bar and total seconds — mirrors
 * Hindsight's "top categories" list. Consumed alongside ForegroundRanking. */
export function ForegroundCategories({
  categories,
  total,
  selected = null,
  onSelect,
  categoriesMeta,
}: {
  categories: { category: string; seconds: number }[];
  total: number;
  /** Currently selected category filter (highlighted row). */
  selected?: string | null;
  /** Click handler; passing a category toggles the filter, null clears it. */
  onSelect?: (category: string | null) => void;
  categoriesMeta?: readonly FgCategoryMeta[];
}) {
  const denom = Math.max(1, total);
  const ICONS: Record<string, ReactNode> = {
    code: <Code2 size={15} />,
    browse: <Globe size={15} />,
    office: <FileText size={15} />,
    talk: <MessageCircle size={15} />,
    design: <Palette size={15} />,
    video: <Clapperboard size={15} />,
    game: <Gamepad2 size={15} />,
    other: <LayoutGrid size={15} />,
  };
  return (
    <ol className="fg-cat-list">
      {categories.map((cat, i) => {
        // Builtin "other" apps are hidden from the ranking, so selecting that
        // bucket could never show any apps; keep the share row visible but
        // disable its filter action.
        const otherBucket = cat.category === "other";
        const filterable = Boolean(onSelect) && !otherBucket;
        return (
          <li key={cat.category} className="fg-cat-item">
            <button
              type="button"
              className={`fg-cat-btn${selected === cat.category ? " selected" : ""}`}
              aria-pressed={selected === cat.category}
              // aria-disabled (not native disabled) keeps the row focusable so
              // keyboard and screen-reader users still reach the data-tip.
              aria-disabled={
                Boolean(onSelect) && otherBucket ? true : undefined
              }
              data-tip={
                otherBucket
                  ? "内置「其它」分类的应用不显示在排行中"
                  : `只看 ${fgLabel(cat.category, categoriesMeta)} 的应用`
              }
              onClick={() => {
                if (!filterable) return;
                onSelect?.(selected === cat.category ? null : cat.category);
              }}
            >
              <span className="fg-rank-no">{i + 1}</span>
              <span
                className="fg-cat-icon"
                style={{ background: fgColor(cat.category, categoriesMeta) }}
              >
                {ICONS[cat.category] ?? ICONS.other}
              </span>
              <span className="fg-rank-meta">
                <b>{fgLabel(cat.category, categoriesMeta)}</b>
                <span className="fg-rank-track">
                  <i
                    style={{
                      width: `${(cat.seconds / denom) * 100}%`,
                      background: fgColor(cat.category, categoriesMeta),
                    }}
                  />
                </span>
              </span>
              <span className="fg-rank-secs">
                {Math.round((cat.seconds / denom) * 100)}%
                <small>{duration(cat.seconds)}</small>
              </span>
            </button>
          </li>
        );
      })}
    </ol>
  );
}
