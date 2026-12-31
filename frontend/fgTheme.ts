// Foreground screen-time category palette and labels.
// Macaron-style hues with light/dark variants via CSS color-mix fallbacks.
// Colours resolve through CSS variables so each theme can pick a contrast-safe
// value: the macaron palette reads fine on the dark glass surface but washes
// out on the light one, where a deeper variant is used instead.
export const FG_CATEGORY_COLOR: Record<string, string> = {
  code: "var(--fg-code)", // purple
  browse: "var(--fg-browse)", // blue
  office: "var(--fg-office)", // amber
  talk: "var(--fg-talk)", // green
  design: "var(--fg-design)", // rose
  video: "var(--fg-video)", // violet
  game: "var(--fg-game)", // pink
  other: "var(--fg-other)", // slate
};
export const FG_CATEGORY_LABEL: Record<string, string> = {
  code: "开发",
  browse: "浏览",
  office: "办公",
  talk: "沟通",
  design: "设计",
  video: "影音",
  game: "游戏",
  other: "其它",
};

/** Category metadata shipped on each foreground report. */
export type FgCategoryMeta = { id: string; name: string; color: string };

const findMeta = (
  category: string,
  meta?: readonly FgCategoryMeta[],
): FgCategoryMeta | undefined => meta?.find((c) => c.id === category);

/** Colour for a category in a specific report; built-ins remain the fallback
 *  when the report has no metadata (or no entry for a custom id). */
export function fgColor(
  category: string,
  meta?: readonly FgCategoryMeta[],
): string {
  return (
    findMeta(category, meta)?.color ??
    FG_CATEGORY_COLOR[category] ??
    FG_CATEGORY_COLOR.other
  );
}

/** Display label for a category in a specific report. */
export function fgLabel(
  category: string,
  meta?: readonly FgCategoryMeta[],
): string {
  return (
    findMeta(category, meta)?.name ?? FG_CATEGORY_LABEL[category] ?? category
  );
}
