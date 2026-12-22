// Singleton themed tooltip replacing the browser's native `title` bubble.
// One delegated listener pair handles every [data-tip] element on the page
// (keyboard heatmap renders 100+ keys, the year heatmap 366 cells), so hover
// never touches React state. The bubble reuses the .fg-tip surface (same
// visual language as the dropdown menus); the React-rendered bar-chart tip
// has no data-visible attribute and stays unaffected by the hiding rule.
// Long hints wrap inside the bubble, so the size is measured before placing
// it above the anchor (or below when there is no room above).
//
// Note: this module only runs in a real WebView (needs document); it is
// intentionally untested in the SSR vitest environment.

const TIP_ID = "fg-tip";

let host: HTMLDivElement | null = null;
let installed = false;
// The trigger that currently points aria-describedby at the bubble. Cleared on
// hide so a stale description never lingers on a blurred control.
let described: Element | null = null;

const GAP = 8;
const VIEWPORT_MARGIN = 8;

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
function describe(anchor: Element | null): void {
  if (described === anchor) return;
  described?.removeAttribute("aria-describedby");
  described = null;
  if (anchor && !anchor.hasAttribute("aria-describedby")) {
    anchor.setAttribute("aria-describedby", TIP_ID);
    described = anchor;
  }
}

function show(
  text: string,
  rect: DOMRect,
  anchor: Element | null = null,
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
  describe(anchor);
}

function hide(): void {
  if (host) host.dataset.visible = "0";
  describe(null);
}

/** Show the bubble for an explicit click, e.g. an info/help button. */
export function showTipFor(target: Element | null): void {
  const el = target?.closest?.("[data-tip]") as HTMLElement | null;
  const text = el?.dataset.tip;
  // Describe the clicked control itself: a help button may only inherit
  // data-tip from its wrapper (the Panel title row).
  if (el && text && target) show(text, el.getBoundingClientRect(), target);
}

function onOver(event: MouseEvent): void {
  const el = tipTarget(event.target);
  const text = el?.dataset.tip;
  if (text) show(text, el!.getBoundingClientRect(), el);
  else hide();
}

function onOut(event: MouseEvent): void {
  const el = tipTarget(event.target);
  if (!el) return;
  const next = event.relatedTarget;
  if (next instanceof Node && el.contains(next)) return;
  hide();
}

function onFocusIn(event: FocusEvent): void {
  const target = event.target as Element | null;
  if (!target?.closest?.("[data-tip]")) return;
  // Text fields match :focus-visible on pointer focus too; a shortcut hint
  // should not sit over the search box while typing.
  if (target.matches("input, textarea, select, [contenteditable]")) return;
  try {
    if (!target.matches(":focus-visible")) return;
  } catch {
    return;
  }
  const el = target.closest("[data-tip]") as HTMLElement;
  const text = el.dataset.tip;
  if (text) show(text, el.getBoundingClientRect(), target);
}

function onKeyDown(event: KeyboardEvent): void {
  if (event.key === "Escape") hide();
}

export function installTip(): void {
  if (typeof document === "undefined" || installed) return;
  installed = true;
  document.addEventListener("mouseover", onOver, true);
  document.addEventListener("mouseout", onOut, true);
  document.addEventListener("focusin", onFocusIn, true);
  document.addEventListener("focusout", hide, true);
  document.addEventListener("pointerdown", hide, true);
  document.addEventListener("keydown", onKeyDown, true);
  window.addEventListener("blur", hide);
  window.addEventListener("resize", hide);
  window.addEventListener("scroll", hide, true);
}
