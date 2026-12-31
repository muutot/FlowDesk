import { useRef } from "react";
import type { KeyboardEvent as ReactKeyboardEvent, ReactNode } from "react";

/** One tab entry in the shared Tabs strip. */
export type TabEntry<T extends string> = {
  key: T;
  label: ReactNode;
};

/** Element id of a tab button for the given tab strip base id. */
export const tabId = (baseId: string, key: string): string =>
  `${baseId}-${key}-tab`;

/** Element id of the panel controlled by a tab button. */
export const tabPanelId = (baseId: string, key: string): string =>
  `${baseId}-${key}-panel`;

/** Roving-tabindex target for a key press, or null when the key is not a tab
 *  navigation key. Left/Right wrap, Home/End jump to the ends. */
export function nextTabIndexForKey(
  key: string,
  currentIndex: number,
  count: number,
): number | null {
  if (count <= 0) return null;
  if (key === "Home") return 0;
  if (key === "End") return count - 1;
  if (currentIndex < 0 || currentIndex >= count) return null;
  if (key === "ArrowRight") return (currentIndex + 1) % count;
  if (key === "ArrowLeft") return (currentIndex - 1 + count) % count;
  return null;
}

/**
 * Shared ARIA tab strip: one selected tab is in the Tab order, the rest are
 * reachable with Left/Right/Home/End, and each button points at its panel via
 * aria-controls. Callers render the active panel with `tabPanelId`/`tabId` so
 * the panel is labelled by the selected tab.
 */
export function Tabs<T extends string>({
  idBase,
  items,
  value,
  onChange,
  ariaLabel,
  className = "settings-tabs",
}: {
  /** Shared with the matching panels (tabId / tabPanelId). */
  idBase: string;
  items: readonly TabEntry<T>[];
  value: T;
  onChange: (key: T) => void;
  ariaLabel: string;
  className?: string;
}) {
  const listRef = useRef<HTMLDivElement>(null);
  const onKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    const currentIndex = items.findIndex((entry) => entry.key === value);
    const nextIndex = nextTabIndexForKey(event.key, currentIndex, items.length);
    if (nextIndex === null) return;
    event.preventDefault();
    onChange(items[nextIndex].key);
    listRef.current
      ?.querySelectorAll<HTMLButtonElement>('[role="tab"]')
      [nextIndex]?.focus();
  };
  return (
    <div
      ref={listRef}
      className={className}
      role="tablist"
      aria-label={ariaLabel}
      onKeyDown={onKeyDown}
    >
      {items.map((entry) => {
        const selected = entry.key === value;
        return (
          <button
            key={entry.key}
            id={tabId(idBase, entry.key)}
            type="button"
            role="tab"
            aria-selected={selected}
            aria-controls={tabPanelId(idBase, entry.key)}
            tabIndex={selected ? 0 : -1}
            className={selected ? "selected" : ""}
            onClick={() => onChange(entry.key)}
          >
            {entry.label}
          </button>
        );
      })}
    </div>
  );
}
