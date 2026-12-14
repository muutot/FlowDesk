import { useEffect, useLayoutEffect, useRef } from "react";
import type { RefObject } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { LiveCountSnapshot, LiveCountUpdate } from "./types";
import { createKeyCountDisplay, createLiveCountStore } from "./liveKeyCounts";

let commands = Promise.resolve();
function setEnabled(enabled: boolean) {
  commands = commands
    .then(() => invoke<void>("set_live_key_counts", { enabled }))
    .catch(() => {});
}
export function useLiveKeyCounts(
  stage: RefObject<HTMLElement | null>,
  legend: RefObject<HTMLElement | null>,
  counts: Record<string, number>,
  snapshot: LiveCountSnapshot | undefined,
  start: string,
  end: string,
  formatCount: (n: number) => string,
) {
  const store = useRef<ReturnType<typeof createLiveCountStore> | null>(null);
  if (!store.current) store.current = createLiveCountStore();
  const display = useRef<ReturnType<typeof createKeyCountDisplay> | null>(null);
  // The DOM index (querySelectorAll over every key) only depends on the
  // root elements; rebuilding it on every render -- including pure
  // selection-only renders -- is wasted work. Reconcile still runs each
  // render, but reuses the index while the roots are the same elements.
  const rootsRef = useRef<readonly HTMLElement[] | null>(null);
  const formatRef = useRef(formatCount);
  formatRef.current = formatCount;
  // Reconcile even selection-only renders: React may restore report text,
  // but a delayed report must never overwrite a newer authoritative count.
  useLayoutEffect(() => {
    store.current!.rebase(counts, snapshot, start, end);
    const roots = [stage.current, legend.current].filter(
      (root): root is HTMLElement => root !== null,
    );
    const previous = rootsRef.current;
    const sameRoots =
      previous !== null &&
      previous.length === roots.length &&
      previous.every((root, index) => root === roots[index]);
    if (!sameRoots) {
      rootsRef.current = roots;
      display.current = createKeyCountDisplay(roots, (n) =>
        formatRef.current(n),
      );
    }
    display.current?.patch(display.current.keys(), (key) =>
      store.current!.get(key),
    );
  });
  const enabled =
    isTauri() &&
    snapshot !== undefined &&
    Object.keys(snapshot.days).length > 0;
  useEffect(() => {
    if (!enabled) return;
    let disposed = false,
      ready = false;
    let off: (() => void) | undefined;
    const sync = () => {
      if (ready) setEnabled(!disposed && !document.hidden);
    };
    void listen<LiveCountUpdate[]>("input-counts", ({ payload }) => {
      if (disposed || document.hidden) return;
      const changed = store.current!.apply(payload);
      display.current?.patch(changed, (key) => store.current!.get(key));
    })
      .then((unlisten) => {
        if (disposed) {
          unlisten();
          return;
        }
        off = unlisten;
        ready = true;
        sync();
      })
      .catch(() => {});
    document.addEventListener("visibilitychange", sync);
    return () => {
      disposed = true;
      off?.();
      if (ready) setEnabled(false);
      document.removeEventListener("visibilitychange", sync);
    };
  }, [enabled]);
}
