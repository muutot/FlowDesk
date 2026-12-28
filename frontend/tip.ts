// Singleton themed tooltip replacing the browser's native `title` bubble.
// One delegated listener set handles every [data-tip] element on the page
// (keyboard heatmap renders 100+ keys, the year heatmap 366 cells), so hover
// never touches React state. The bubble reuses the .fg-tip surface (same
// visual language as the dropdown menus); the React-rendered bar-chart tip
// has no data-visible attribute and stays unaffected by the hiding rule.
// Long hints wrap inside the bubble, so the size is measured before placing
// it above the anchor (or below when there is no room above).
//
// Note: this module's DOM wiring only runs in a real WebView (needs document);
// the pure hit-test and state helpers are unit-tested without a DOM.

const TIP_ID = "fg-tip";
// Disabled form controls swallow mouse events (the event targets an ancestor
// instead), so hover on them is resolved by hit-testing these boxes.
const DISABLED_TIP_SELECTOR =
  "button[data-tip]:disabled, input[data-tip]:disabled, select[data-tip]:disabled, textarea[data-tip]:disabled, fieldset[data-tip]:disabled";

export type TipSource = "hover" | "focus" | "click";

export type DisabledTipRect = {
  left: number;
  top: number;
  right: number;
  bottom: number;
};

export type DisabledTipEntry = DisabledTipRect & { el: HTMLElement };

let host: HTMLDivElement | null = null;
let installed = false;
// The trigger that currently points aria-describedby at the bubble. Cleared on
// hide so a stale description never lingers on a blurred control.
let described: Element | null = null;
// What opened the visible bubble; hover, focus and click have different hide
// rules so an unrelated pointer or focus change never dismisses the others.
let source: TipSource | null = null;
// The [data-tip] element whose box the visible bubble is attached to.
let activeAnchor: HTMLElement | null = null;
// The [data-tip] element currently under the pointer, if any.
let hovered: HTMLElement | null = null;
// Disabled controls are cached and re-measured only after the layout or DOM
// can have changed, instead of querying and forcing layout on every mousemove.
let disabledTips: DisabledTipEntry[] = [];
let disabledTipsDirty = true;
let disabledTipsObserver: MutationObserver | null = null;

const GAP = 8;
const VIEWPORT_MARGIN = 8;

/** First cached disabled-control box containing the point. Pure for tests. */
export function hitDisabledTip<T extends DisabledTipRect>(
  point: { x: number; y: number },
  rects: readonly T[],
): T | null {
  for (const rect of rects) {
    if (
      point.x >= rect.left &&
      point.x <= rect.right &&
      point.y >= rect.top &&
      point.y <= rect.bottom
    )
      return rect;
  }
  return null;
}

/** Whether a mousemove over a trigger must re-run syncHover instead of trusting
 *  the visible hover bubble. Hidden, focus/click-sourced or re-targeted states
 *  all need a resync so the same trigger can show again after Escape/scroll. */
export function tipMoveNeedsSync(
  target: HTMLElement | null,
  source: TipSource | null,
  visible: boolean,
  currentHovered: HTMLElement | null,
): boolean {
  return !(
    target !== null &&
    source === "hover" &&
    visible &&
    currentHovered === target
  );
}

/** Whether focus leaving the trigger should hide the visible bubble: focus-
 *  opened hints always close on blur; click-opened hints close unless focus
 *  moves inside their trigger. */
export function tipHidesOnFocusOut(
  source: TipSource | null,
  relatedInsideAnchor: boolean,
): boolean {
  if (source === "focus") return true;
  return source === "click" && !relatedInsideAnchor;
}

function ensureHost(): HTMLDivElement {
  if (host) return host;
  host = document.createElement("div");
  host.id = TIP_ID;
  host.className = "fg-tip";
  host.setAttribute("role", "tooltip");
  host.dataset.visible = "0";
  document.body.appendChild(host);
  return host;
}

function tipTarget(target: EventTarget | null): HTMLElement | null {
  const el = (target as Element | null)?.closest?.("[data-tip]");
  return (el as HTMLElement | null) ?? null;
}

/** Link the visible bubble as the trigger's accessible description. */
function describe(el: Element | null): void {
  if (described === el) return;
  described?.removeAttribute("aria-describedby");
  described = null;
  if (el && !el.hasAttribute("aria-describedby")) {
    el.setAttribute("aria-describedby", TIP_ID);
    described = el;
  }
}

function show(
  text: string,
  rect: DOMRect,
  describedAnchor: Element | null = null,
  nextSource: TipSource = "hover",
  nextAnchor: HTMLElement | null = null,
): void {
  const el = ensureHost();
  // Measure at the origin so a previous right-edge placement never squeezes
  // the shrink-to-fit width; visibility:hidden keeps the bubble measurable.
  el.style.left = "0px";
  el.style.top = "0px";
  el.textContent = text;
  const width = el.offsetWidth;
  const height = el.offsetHeight;
  const half = width / 2;
  const minX = VIEWPORT_MARGIN + half;
  const maxX = Math.max(minX, window.innerWidth - VIEWPORT_MARGIN - half);
  const x = Math.min(Math.max(rect.left + rect.width / 2, minX), maxX);
  const above = rect.top - height - GAP;
  const below = rect.bottom + GAP;
  const top =
    above >= VIEWPORT_MARGIN
      ? above
      : below + height <= window.innerHeight - VIEWPORT_MARGIN
        ? below
        : Math.max(
            VIEWPORT_MARGIN,
            Math.min(above, window.innerHeight - VIEWPORT_MARGIN - height),
          );
  el.style.left = `${x}px`;
  el.style.top = `${top}px`;
  el.dataset.visible = "1";
  source = nextSource;
  activeAnchor = nextAnchor;
  describe(describedAnchor);
}

function hide(): void {
  if (host) host.dataset.visible = "0";
  source = null;
  activeAnchor = null;
  hovered = null;
  describe(null);
}

/** Show the bubble for an explicit click, e.g. an info/help button. */
export function showTipFor(target: Element | null): void {
  const el = target?.closest?.("[data-tip]") as HTMLElement | null;
  const text = el?.dataset.tip;
  // Describe the clicked control itself: a help button may only inherit
  // data-tip from its wrapper (the Panel title row).
  if (el && text && target)
    show(text, el.getBoundingClientRect(), target, "click", el);
}

/** Re-anchor a focus-opened bubble whose trigger moved without scrolling
 *  (for example after a keyboard reorder moved the focused row). */
export function refreshTip(): void {
  if (source !== "focus" || !activeAnchor?.isConnected) return;
  const active = document.activeElement;
  const text = activeAnchor.dataset.tip;
  if (active && activeAnchor.contains(active) && text)
    show(
      text,
      activeAnchor.getBoundingClientRect(),
      active,
      "focus",
      activeAnchor,
    );
  else hide();
}

function invalidateDisabledTips(): void {
  disabledTips = [];
  disabledTipsDirty = true;
}

function disabledTipEntries(): DisabledTipEntry[] {
  if (!disabledTipsDirty) return disabledTips;
  disabledTipsDirty = false;
  disabledTips = Array.from(
    document.querySelectorAll<HTMLElement>(DISABLED_TIP_SELECTOR),
  ).map((el) => {
    const rect = el.getBoundingClientRect();
    return {
      el,
      left: rect.left,
      top: rect.top,
      right: rect.right,
      bottom: rect.bottom,
    };
  });
  return disabledTips;
}

function disabledTipAt(x: number, y: number): HTMLElement | null {
  const entries = disabledTipEntries();
  if (entries.length === 0) return null;
  const target = document.elementFromPoint(x, y);
  const direct = target?.closest(DISABLED_TIP_SELECTOR) as HTMLElement | null;
  if (direct) return direct;
  const hit = hitDisabledTip({ x, y }, entries);
  return hit && hit.el.isConnected ? hit.el : null;
}

function syncHover(el: HTMLElement | null): void {
  const text = el?.dataset.tip;
  if (el && text) {
    hovered = el;
    show(text, el.getBoundingClientRect(), el, "hover", el);
    return;
  }
  hovered = null;
  // A focus- or click-opened hint stays while its trigger keeps focus.
  if (source === "hover") hide();
}

function onOver(event: MouseEvent): void {
  const el = tipTarget(event.target);
  if (el) {
    syncHover(el);
    return;
  }
  // The event may have been retargeted off a disabled control; resolve it.
  syncHover(disabledTipAt(event.clientX, event.clientY));
}

function onMove(event: MouseEvent): void {
  const target = tipTarget(event.target);
  // A visible hover bubble on the same trigger stays put; otherwise (hidden
  // after Escape/scroll/pointerdown, focus/click source, or a different
  // trigger) re-sync so the same [data-tip] element can show again.
  if (!tipMoveNeedsSync(target, source, host?.dataset.visible === "1", hovered))
    return;
  if (target) {
    syncHover(target);
    return;
  }
  const el = disabledTipAt(event.clientX, event.clientY);
  if (el === hovered) return;
  syncHover(el);
}

function onOut(event: MouseEvent): void {
  const el = hovered ?? tipTarget(event.target);
  if (!el) return;
  const next = event.relatedTarget;
  if (next instanceof Node && el.contains(next)) return;
  hovered = null;
  if (source === "hover") hide();
}

function onFocusIn(event: FocusEvent): void {
  const target = event.target as Element | null;
  const el = target?.closest?.("[data-tip]") as HTMLElement | null;
  if (!el || !target) return;
  // Text fields match :focus-visible on pointer focus too; a shortcut hint
  // should not sit over the search box while typing.
  if (target.matches("input, textarea, select, [contenteditable]")) return;
  try {
    if (!target.matches(":focus-visible")) return;
  } catch {
    return;
  }
  const text = el.dataset.tip;
  if (text) show(text, el.getBoundingClientRect(), target, "focus", el);
}

function onFocusOut(event: FocusEvent): void {
  const next = event.relatedTarget;
  const relatedInside =
    activeAnchor !== null &&
    next instanceof Node &&
    activeAnchor.contains(next);
  if (tipHidesOnFocusOut(source, relatedInside)) hide();
}

function onKeyDown(event: KeyboardEvent): void {
  if (event.key === "Escape") {
    hide();
    return;
  }
  // Enter/Space activates the focused control, which may replace or cover it;
  // a focused node removed from the DOM never fires focusout.
  if ((event.key === "Enter" || event.key === " ") && source === "focus") {
    hide();
  }
}

function onScroll(): void {
  invalidateDisabledTips();
  // Tabbing to an off-screen control scrolls it into view right after
  // focusin; keep the focus bubble attached to its trigger instead of hiding.
  if (source === "focus" && activeAnchor?.isConnected) {
    const active = document.activeElement;
    const text = activeAnchor.dataset.tip;
    if (active && activeAnchor.contains(active) && text) {
      show(
        text,
        activeAnchor.getBoundingClientRect(),
        active,
        "focus",
        activeAnchor,
      );
      return;
    }
  }
  hide();
}

export function installTip(): void {
  if (typeof document === "undefined" || installed) return;
  installed = true;
  document.addEventListener("mouseover", onOver, true);
  document.addEventListener("mousemove", onMove, true);
  document.addEventListener("mouseout", onOut, true);
  document.addEventListener("focusin", onFocusIn, true);
  document.addEventListener("focusout", onFocusOut, true);
  document.addEventListener("pointerdown", hide, true);
  document.addEventListener("pointerdown", invalidateDisabledTips, true);
  document.addEventListener("keydown", onKeyDown, true);
  window.addEventListener("blur", hide);
  window.addEventListener("resize", hide);
  window.addEventListener("resize", invalidateDisabledTips);
  window.addEventListener("scroll", onScroll, true);
  if (typeof MutationObserver !== "undefined" && document.documentElement) {
    disabledTipsObserver = new MutationObserver(invalidateDisabledTips);
    disabledTipsObserver.observe(document.documentElement, {
      subtree: true,
      childList: true,
      attributes: true,
      attributeFilter: ["disabled", "data-tip"],
    });
  }
}
