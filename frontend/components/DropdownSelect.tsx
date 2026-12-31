import { createPortal } from "react-dom";
import { ChevronDown, Search } from "lucide-react";
import { useCallback, useEffect, useId, useRef, useState } from "react";
import type { KeyboardEvent as ReactKeyboardEvent } from "react";
import { useEscapeDismiss } from "../escapeLayer";

/**
 * Theme-native dropdown. The native <select> popup is drawn by the OS and
 * ignores the app theme entirely; this keeps every visual layer in-app.
 * The menu renders through a portal into document.body so it escapes the
 * panel's `overflow:hidden` clipping context (which also clips fixed
 * descendants because `.panel` carries `backdrop-filter`), is anchored to the
 * trigger with viewport coordinates, and opens downward unless there is no
 * room below in the viewport.
 */
const DROPDOWN_ITEM_HEIGHT = 30;
const DROPDOWN_MENU_PADDING = 8;
const DROPDOWN_SEARCH_HEIGHT = 36;
const DROPDOWN_MAX_HEIGHT = 320;

/** 下拉搜索：同时匹配显示标签和原始值（例如 exe 名）。 */
export function filterDropdownOptions<T extends string | number>(
  options: { value: T; label: string }[],
  query: string,
): { value: T; label: string }[] {
  const needle = query.trim().toLowerCase();
  if (!needle) return options;
  return options.filter(
    (option) =>
      option.label.toLowerCase().includes(needle) ||
      String(option.value).toLowerCase().includes(needle),
  );
}

/** Next active option index, wrapping at both ends. Home/End clamp directly;
 *  an empty option list has no active index. */
export function nextOptionIndex(
  current: number,
  delta: number | "home" | "end",
  count: number,
): number {
  if (count <= 0) return -1;
  if (delta === "home") return 0;
  if (delta === "end") return count - 1;
  const valid = Number.isInteger(current) && current >= 0 && current < count;
  if (!valid) return delta < 0 ? count - 1 : 0;
  return (((current + delta) % count) + count) % count;
}

export function DropdownSelect<T extends string | number>({
  value,
  options,
  onChange,
  ariaLabel,
  triggerLabel,
  searchable = false,
  searchPlaceholder,
  menuMinWidth = 180,
  ariaInvalid = false,
  ariaDescribedBy,
}: {
  value: T;
  options: { value: T; label: string }[];
  onChange: (next: T) => void;
  ariaLabel: string;
  triggerLabel?: string;
  /** Show a filter input at the top of the menu; matches label and value. */
  searchable?: boolean;
  searchPlaceholder?: string;
  /** Minimum menu width in px for long option labels (clamped to the viewport). */
  menuMinWidth?: number;
  ariaInvalid?: boolean;
  ariaDescribedBy?: string;
}) {
  const listboxId = useId();
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [activeIndex, setActiveIndex] = useState(-1);
  const rootRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const activeOptionRef = useRef<HTMLButtonElement | null>(null);
  const [menuPos, setMenuPos] = useState<{
    left: number;
    top: number;
    width: number;
    maxHeight: number;
    up: boolean;
  } | null>(null);
  const visibleOptions = searchable
    ? filterDropdownOptions(options, query)
    : options;
  const effectiveActiveIndex =
    visibleOptions.length === 0
      ? -1
      : activeIndex >= 0 && activeIndex < visibleOptions.length
        ? activeIndex
        : 0;
  const optionId = (index: number) => `${listboxId}-option-${index}`;
  const activeOptionId =
    open && effectiveActiveIndex >= 0
      ? optionId(effectiveActiveIndex)
      : undefined;
  useEscapeDismiss(open, () => {
    setOpen(false);
    triggerRef.current?.focus();
  });
  const openMenu = (edge?: "start" | "end") => {
    setQuery("");
    const selectedIndex = options.findIndex((option) => option.value === value);
    setActiveIndex(
      edge === "start"
        ? 0
        : edge === "end"
          ? Math.max(0, options.length - 1)
          : selectedIndex >= 0
            ? selectedIndex
            : 0,
    );
    setOpen(true);
  };
  const closeMenu = () => {
    setOpen(false);
    setQuery("");
    triggerRef.current?.focus();
  };
  const choose = (next: T) => {
    onChange(next);
    closeMenu();
  };
  const moveActive = (delta: number | "home" | "end") => {
    const next = nextOptionIndex(
      effectiveActiveIndex,
      delta,
      visibleOptions.length,
    );
    if (next >= 0) setActiveIndex(next);
  };
  const handleMenuKeyDown = (event: ReactKeyboardEvent<HTMLElement>) => {
    switch (event.key) {
      case "ArrowDown":
        event.preventDefault();
        moveActive(1);
        return;
      case "ArrowUp":
        event.preventDefault();
        moveActive(-1);
        return;
      case "Home":
        event.preventDefault();
        moveActive("home");
        return;
      case "End":
        event.preventDefault();
        moveActive("end");
        return;
      case "Enter": {
        const target =
          visibleOptions[effectiveActiveIndex] ?? visibleOptions[0];
        if (target) {
          event.preventDefault();
          choose(target.value);
        }
        return;
      }
      case "Escape":
        event.preventDefault();
        event.stopPropagation();
        closeMenu();
        return;
    }
  };
  const onTriggerKeyDown = (event: ReactKeyboardEvent<HTMLButtonElement>) => {
    if (open) {
      handleMenuKeyDown(event);
      return;
    }
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      openMenu();
      return;
    }
    if (event.key === "Home" || event.key === "End") {
      event.preventDefault();
      openMenu(event.key === "Home" ? "start" : "end");
    }
  };
  const place = useCallback(() => {
    const box = triggerRef.current?.getBoundingClientRect();
    if (!box) return;
    const viewportPad = 8;
    const rowHeight = DROPDOWN_ITEM_HEIGHT;
    const fullHeight = Math.min(
      visibleOptions.length * rowHeight +
        DROPDOWN_MENU_PADDING +
        (searchable ? DROPDOWN_SEARCH_HEIGHT : 0),
      DROPDOWN_MAX_HEIGHT,
    );
    const below = window.innerHeight - box.bottom - viewportPad;
    const above = box.top - viewportPad;
    // Prefer the side with more space, and only open upward when the full
    // menu does not fit below. Both directions are clamped to the viewport.
    const up = below < Math.min(fullHeight, above);
    const maxHeight = Math.max(
      rowHeight,
      Math.min(fullHeight, up ? above : below),
    );
    const width = Math.min(
      Math.max(box.width, menuMinWidth),
      window.innerWidth - viewportPad * 2,
    );
    // Keep the menu inside the window for right-edge triggers such as the
    // app-merge picker in the categories panel.
    const left = Math.max(
      viewportPad,
      Math.min(box.left, window.innerWidth - width - viewportPad),
    );
    setMenuPos({
      left,
      top: up ? box.top - viewportPad - maxHeight : box.bottom + 6,
      width,
      maxHeight,
      up,
    });
  }, [visibleOptions.length, searchable, menuMinWidth]);
  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target as Node;
      // The portaled menu lives outside rootRef in document.body; count
      // pointerdowns inside it as "inside" or the click would close the
      // menu before the option's onClick fires.
      if (
        !rootRef.current?.contains(target) &&
        !menuRef.current?.contains(target)
      )
        setOpen(false);
    };
    document.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("resize", place);
    window.addEventListener("scroll", place, true);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("resize", place);
      window.removeEventListener("scroll", place, true);
    };
  }, [open, place]);
  useEffect(() => {
    if (open) place();
  }, [open, place]);
  useEffect(() => {
    if (!open) {
      if (query) setQuery("");
      return;
    }
    if (searchable) searchRef.current?.focus();
  }, [open, searchable]);
  useEffect(() => {
    if (open) activeOptionRef.current?.scrollIntoView?.({ block: "nearest" });
  }, [open, activeIndex]);
  const current = options.find((option) => option.value === value);
  const menu = open ? (
    <div
      ref={menuRef}
      className="app-sort-menu portal"
      data-popup-layer
      style={{
        left: menuPos?.left ?? 0,
        top: menuPos?.top ?? 0,
        width: menuPos?.width,
        maxHeight: menuPos?.maxHeight ?? DROPDOWN_MAX_HEIGHT,
      }}
      onKeyDown={handleMenuKeyDown}
    >
      {searchable && (
        <div className="app-sort-search">
          <Search size={12} aria-hidden="true" />
          <input
            ref={searchRef}
            role="combobox"
            aria-label={`搜索${ariaLabel}`}
            aria-expanded={open}
            aria-controls={listboxId}
            aria-autocomplete="list"
            aria-activedescendant={activeOptionId}
            placeholder={searchPlaceholder ?? "搜索…"}
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setActiveIndex(0);
            }}
          />
        </div>
      )}
      <ul
        id={listboxId}
        className="app-sort-list"
        role="listbox"
        aria-label={ariaLabel}
        aria-activedescendant={activeOptionId}
      >
        {visibleOptions.length === 0 ? (
          <li className="app-sort-empty">无匹配项</li>
        ) : (
          visibleOptions.map((option, index) => (
            <li key={option.value} role="presentation">
              <button
                ref={
                  index === effectiveActiveIndex ? activeOptionRef : undefined
                }
                id={optionId(index)}
                type="button"
                role="option"
                aria-selected={option.value === value}
                tabIndex={-1}
                style={
                  index === effectiveActiveIndex
                    ? {
                        background: "var(--selected-bg)",
                        color: "var(--selected-text)",
                      }
                    : undefined
                }
                className={
                  option.value === value
                    ? "selected"
                    : index === effectiveActiveIndex
                      ? "active"
                      : ""
                }
                onMouseEnter={() => setActiveIndex(index)}
                onClick={() => choose(option.value)}
              >
                <span className="app-sort-label">{option.label}</span>
              </button>
            </li>
          ))
        )}
      </ul>
    </div>
  ) : null;
  return (
    <div
      className={"app-sort-box" + (open ? " open" : "")}
      ref={rootRef}
      data-window-drag-block
      onBlur={(event) => {
        const next = event.relatedTarget;
        if (
          next instanceof Node &&
          !rootRef.current?.contains(next) &&
          !menuRef.current?.contains(next)
        )
          setOpen(false);
      }}
    >
      <button
        type="button"
        ref={triggerRef}
        role="combobox"
        className="app-sort-trigger"
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={listboxId}
        aria-activedescendant={activeOptionId}
        aria-label={ariaLabel}
        aria-invalid={ariaInvalid ? true : undefined}
        aria-describedby={ariaDescribedBy}
        onClick={() => (open ? closeMenu() : openMenu())}
        onKeyDown={onTriggerKeyDown}
      >
        {triggerLabel ?? current?.label ?? ""}
        <ChevronDown size={12} aria-hidden="true" />
      </button>
      {menu && createPortal(menu, document.body)}
    </div>
  );
}
