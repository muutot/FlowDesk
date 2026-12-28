import type { LiveCountSnapshot, LiveCountUpdate } from "./types";
import { number } from "./lib";

/** Absolute day counts + the report's same-instant baseline: no guesses on
 * key-down, no duplicate +1 when a slower report catches up. */
export function createLiveCountStore() {
  let base: Record<string, number> = {};
  let snapshot: LiveCountSnapshot | undefined;
  let start = "",
    end = "";
  const pending = new Map<string, Map<string, LiveCountUpdate>>();
  return {
    rebase(
      counts: Record<string, number>,
      next: LiveCountSnapshot | undefined,
      from: string,
      to: string,
    ) {
      if (
        snapshot &&
        next &&
        from === start &&
        to === end &&
        next.revision < snapshot.revision
      )
        return;
      base = counts;
      snapshot = next;
      start = from;
      end = to;
      for (const [date, keys] of pending) {
        for (const [key, update] of keys) {
          if (
            !next ||
            update.revision <= next.revision ||
            date < from ||
            date > to
          )
            keys.delete(key);
        }
        if (!keys.size) pending.delete(date);
      }
    },
    apply(updates: LiveCountUpdate[]) {
      const changed = new Set<string>();
      if (!snapshot) return changed;
      for (const update of updates) {
        if (
          update.revision <= snapshot.revision ||
          update.date < start ||
          update.date > end
        )
          continue;
        if (!Number.isSafeInteger(update.count) || update.count < 0) continue;
        let keys = pending.get(update.date);
        if (!keys) {
          keys = new Map();
          pending.set(update.date, keys);
        }
        const previous = keys.get(update.key);
        if (previous && previous.revision >= update.revision) continue;
        keys.set(update.key, update);
        changed.add(update.key);
      }
      return changed;
    },
    get(key: string) {
      let value = base[key] ?? 0;
      for (const [date, keys] of pending) {
        const update = keys.get(key);
        if (update) value += update.count - (snapshot?.days[date]?.[key] ?? 0);
      }
      return Math.max(0, value);
    },
  };
}

/** Patch only the affected text/accessible labels, never re-render the
 * keyboard, recalculate its heat colors/ranking, or query a report per key. */
export function createKeyCountDisplay(
  roots: Pick<HTMLElement, "querySelectorAll">[],
  formatCount: (n: number) => string,
) {
  const texts = new Map<string, HTMLElement[]>();
  const labels = new Map<string, HTMLElement[]>();
  for (const root of roots) {
    for (const [selector, attribute, index] of [
      ["[data-live-count]", "liveCount", texts],
      ["[data-input-label]", "inputKey", labels],
    ] as const) {
      root.querySelectorAll<HTMLElement>(selector).forEach((element) => {
        const key = element.dataset[attribute];
        if (!key) return;
        const entries = index.get(key) ?? [];
        entries.push(element);
        index.set(key, entries);
      });
    }
  }
  return {
    patch(keys: Iterable<string>, count: (key: string) => number) {
      for (const key of keys) {
        const n = count(key);
        for (const text of texts.get(key) ?? []) {
          const next =
            n === 0 && text.dataset.zeroDash === "true" ? "—" : formatCount(n);
          if (text.textContent !== next) text.textContent = next;
        }
        for (const label of labels.get(key) ?? []) {
          const name = label.dataset.inputLabel;
          // Route through the themed data-tip system: the key div already
          // carries data-tip from render, and overwriting `title` would
          // resurrect the browser native bubble next to it.
          const tip = `${name} · ${number(n)} 次`;
          if (label.getAttribute("data-tip") !== tip)
            label.setAttribute("data-tip", tip);
          if (label.hasAttribute("aria-label")) {
            const aria = `${name} 键，${number(n)} 次`;
            if (label.getAttribute("aria-label") !== aria)
              label.setAttribute("aria-label", aria);
          }
        }
      }
    },
    keys() {
      return new Set([...texts.keys(), ...labels.keys()]);
    },
  };
}
