import { useEffect, type RefObject } from "react";

/** Tab-able controls inside a modal panel (disabled/hidden/roving skip). */
export const MODAL_FOCUSABLE_SELECTOR =
  'a[href], button:not([disabled]), input:not([disabled]):not([type="hidden"]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"]):not([disabled])';

/**
 * Index of the element Tab/Shift+Tab should move to. `currentIndex` is -1
 * when focus is not on any control in the panel: forward Tab falls back to the
 * first control, backward Tab to the last.
 */
export function nextTabIndex(
  count: number,
  currentIndex: number,
  shiftKey: boolean,
): number {
  if (count <= 0) return -1;
  if (currentIndex < 0 || currentIndex >= count)
    return shiftKey ? count - 1 : 0;
  return (currentIndex + (shiftKey ? -1 : 1) + count) % count;
}

export interface ModalFocusTarget {
  isConnected?: boolean;
  focus(): void;
}

/** Return focus to the element that opened the modal, if it still exists. */
export function restoreModalFocus(previous: ModalFocusTarget | null): boolean {
  if (!previous || previous.isConnected === false) return false;
  previous.focus();
  return true;
}

function focusableElements(panel: HTMLElement): HTMLElement[] {
  return Array.from(
    panel.querySelectorAll<HTMLElement>(MODAL_FOCUSABLE_SELECTOR),
  ).filter((el) => !el.hidden && el.getAttribute("aria-hidden") !== "true");
}

type Layer = { root: Element | null };
const openLayers: Layer[] = [];
const savedAttributes = new Map<
  Element,
  { inert: string | null; ariaHidden: string | null }
>();

function isPopupLayer(el: Element): boolean {
  return (
    el.hasAttribute("data-popup-layer") ||
    el.classList.contains("app-sort-menu")
  );
}

function activeRoot(): Element | null {
  for (let index = openLayers.length - 1; index >= 0; index--) {
    const root = openLayers[index].root;
    if (root) return root;
  }
  return null;
}

function modalRootFor(panel: HTMLElement): Element {
  let root: Element = panel;
  while (root.parentElement && root.parentElement !== document.body)
    root = root.parentElement;
  return root;
}

function collectBackground(root: Element | null): Element[] {
  const out: Element[] = [];
  if (!root || !document.body) return out;
  const add = (el: Element) => {
    if (el === root || el.contains(root)) return;
    if (isPopupLayer(el)) return;
    out.push(el);
  };
  for (const child of Array.from(document.body.children)) {
    if (child.id === "root") {
      // Inert the app tree rather than #root itself so popups portaled into
      // #root stay interactive; a modal rooted at #root has no siblings to mark.
      if (root === child) continue;
      for (const rootChild of Array.from(child.children)) {
        if (isPopupLayer(rootChild)) continue;
        add(rootChild);
      }
      if (child.children.length === 0) add(child);
      continue;
    }
    add(child);
  }
  return out;
}

function applyBackgroundInert(): void {
  const root = activeRoot();
  const next = collectBackground(root);
  for (const [el, saved] of Array.from(savedAttributes.entries())) {
    if (next.includes(el)) continue;
    if (saved.inert === null) el.removeAttribute("inert");
    else el.setAttribute("inert", saved.inert);
    if (saved.ariaHidden === null) el.removeAttribute("aria-hidden");
    else el.setAttribute("aria-hidden", saved.ariaHidden);
    savedAttributes.delete(el);
  }
  for (const el of next) {
    if (!savedAttributes.has(el)) {
      savedAttributes.set(el, {
        inert: el.getAttribute("inert"),
        ariaHidden: el.getAttribute("aria-hidden"),
      });
    }
    el.setAttribute("inert", "");
    el.setAttribute("aria-hidden", "true");
  }
}

type FocusTrap = {
  dispose(): void;
  restore(): void;
};

function installFocusTrap(
  panel: HTMLElement,
  initialFocusRef?: RefObject<HTMLElement | null>,
): FocusTrap {
  const focused = document.activeElement as HTMLElement | null;
  const alreadyInside = !!focused && panel.contains(focused);
  let previous: HTMLElement | null = null;
  if (!alreadyInside) {
    previous = focused;
    const preferred = initialFocusRef?.current;
    const target =
      preferred && !preferred.matches(":disabled")
        ? preferred
        : (focusableElements(panel)[0] ?? panel);
    target?.focus();
  }
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key !== "Tab" || event.defaultPrevented) return;
    const items = focusableElements(panel);
    if (items.length === 0) {
      event.preventDefault();
      return;
    }
    const current = items.indexOf(document.activeElement as HTMLElement);
    const next = nextTabIndex(items.length, current, event.shiftKey);
    if (next < 0) return;
    event.preventDefault();
    items[next].focus();
  };
  panel.addEventListener("keydown", onKeyDown);
  return {
    dispose: () => panel.removeEventListener("keydown", onKeyDown),
    restore: () => {
      if (previous) restoreModalFocus(previous);
    },
  };
}

/**
 * Lightweight focus scope for a conditionally rendered dialog layer (calendar
 * and time popups): focus its first control, trap Tab/Shift+Tab inside it, and
 * restore the trigger when it closes. Unlike `useModalFocus`, it leaves the
 * page's modal/inert stack alone, so a popup opened inside a modal rides on
 * the surrounding modal's background state.
 */
export function useFocusTrap(
  panelRef: RefObject<HTMLElement | null>,
  initialFocusRef?: RefObject<HTMLElement | null>,
  active = true,
): void {
  useEffect(() => {
    if (!active) return;
    const panel = panelRef.current;
    if (!panel) return;
    const trap = installFocusTrap(panel, initialFocusRef);
    return () => {
      trap.dispose();
      trap.restore();
    };
    // `active` marks the conditionally rendered layer mounting/unmounting;
    // initialFocusRef is read once when the layer opens.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [active]);
}

/**
 * Shared modal focus contract: focus the initial target (or the first usable
 * control), keep Tab/Shift+Tab inside the panel, mark the rest of the page
 * inert/aria-hidden while one or more modals are open, and restore the
 * trigger on unmount. A component with its own mount-focus effect can run it
 * first; the hook then sees focus already inside the panel and leaves both the
 * initial focus and the restore to that effect.
 */
export function useModalFocus(
  panelRef: RefObject<HTMLElement | null>,
  initialFocusRef?: RefObject<HTMLElement | null>,
): void {
  useEffect(() => {
    const panel = panelRef.current;
    if (!panel) return;
    const trap = installFocusTrap(panel, initialFocusRef);
    const layer: Layer = { root: modalRootFor(panel) };
    openLayers.push(layer);
    applyBackgroundInert();
    return () => {
      trap.dispose();
      const index = openLayers.indexOf(layer);
      if (index >= 0) openLayers.splice(index, 1);
      applyBackgroundInert();
      trap.restore();
    };
    // Mount/unmount only: initialFocusRef is read once when the modal opens.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
}
