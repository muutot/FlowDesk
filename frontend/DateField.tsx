import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { CalendarDays, ChevronLeft, ChevronRight } from "lucide-react";
import { isValidDateKey } from "./lib";
import { useEscapeDismiss } from "./escapeLayer";
import { useFocusTrap } from "./modalFocus";

const WEEKDAYS = ["一", "二", "三", "四", "五", "六", "日"];

function ymd(d: Date): string {
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

/** Theme-native date picker replacing <input type="date"> (whose calendar is
 *  drawn by the OS and ignores our theme). Layout mirrors the custom-range
 *  dialog: label text, field trigger, portaled month grid, Monday start,
 *  `max` clamped. Keeps a hidden input[name] so the surrounding FormData
 *  form keeps working untouched. */
export function DateField({
  name,
  value,
  max,
  ariaLabel,
  resetKey,
  actions,
  onChange,
}: {
  name: string;
  value: string;
  max?: string;
  ariaLabel: string;
  /** Bump to force the field back to empty (used by "clear date" shortcut). */
  resetKey?: number;
  /** Optional inline actions shown inside the field, before the calendar icon. */
  actions?: React.ReactNode;
  /** Called whenever the typed text changes, so the parent draft stays in sync. */
  onChange?: (value: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const [picked, setPicked] = useState(value);
  // `picked` must follow external value changes (e.g. the parent resetting
  // the range on open); reading it only at mount left stale dates behind.
  useEffect(() => {
    setPicked(value);
  }, [value, resetKey]);
  const [view, setView] = useState(() => {
    const [y, m] = value.split("-").map(Number);
    return {
      y: y || new Date().getFullYear(),
      m: m || new Date().getMonth() + 1,
    };
  });
  const [panel, setPanel] = useState<"day" | "month" | "year">("day");
  const boxRef = useRef<HTMLDivElement>(null);
  const popRef = useRef<HTMLDivElement>(null);
  const trigRef = useRef<HTMLButtonElement>(null);
  const [pos, setPos] = useState<{
    left: number;
    top: number;
    up: boolean;
  } | null>(null);
  // The calendar is appended to a positioned host and placed in that host's
  // coordinate space, because a backdrop-filtered ancestor (modal <dialog> or
  // any other overlay) turns `position: fixed` coordinates into host-relative
  // ones. A native <dialog> is the usual host, but a React overlay is a plain
  // <div role="dialog"> — so the host is also found by the explicit
  // [data-popup-host] marker instead of guessing from the element type.
  const [portalTarget, setPortalTarget] = useState<HTMLElement | null>(null);

  const place = () => {
    const box = trigRef.current?.getBoundingClientRect();
    const hostEl = trigRef.current?.closest<HTMLElement>(
      "dialog, [data-popup-host]",
    );
    const host = hostEl?.getBoundingClientRect();
    const pop = popRef.current?.getBoundingClientRect();
    if (!box) return;
    // No positioned host (plain page): fall back to the document origin so the
    // popup still lands next to its trigger instead of the window corner.
    if (!host || !hostEl) {
      setPos({
        left: Math.max(8, box.left + window.scrollX),
        top: box.bottom + window.scrollY + 8,
        up: false,
      });
      return;
    }
    // Use the rendered popup height (months differ by one row); the old fixed
    // 300px estimate lifted the calendar away from its trigger.
    const gridH = pop?.height ?? 280;
    // An absolutely positioned child is anchored to the host's *padding box*
    // and scrolls with its content: drop the border width and add the scroll
    // offset, or the calendar drifts by a pixel per scrollable panel and by the
    // full border once the panel is scrolled.
    const originX = hostEl.clientLeft - hostEl.scrollLeft;
    const originY = hostEl.clientTop - hostEl.scrollTop;
    const left = box.left - host.left - originX;
    const below = box.bottom - host.top - originY + 8;
    const up = below + gridH > host.height;
    setPos({
      left: Math.min(Math.max(left, 8), Math.max(8, hostEl.clientWidth - 268)),
      top: up ? box.top - host.top - originY - gridH - 8 : below,
      up,
    });
  };

  useLayoutEffect(() => {
    if (open)
      setPortalTarget(
        trigRef.current?.closest<HTMLElement>("dialog, [data-popup-host]") ??
          document.body,
      );
  }, [open]);

  // The calendar is a real dialog: while open it keeps Tab inside it and
  // returns focus to the trigger when it closes. Activate only once the portal
  // has mounted so the ref is non-null on install.
  useFocusTrap(popRef, undefined, open && portalTarget !== null);

  // Wait until the portal is actually mounted, then measure its real height
  // before paint. Measuring in the previous effect used a 280px fallback and
  // left the calendar floating above the field for five-row months.
  useLayoutEffect(() => {
    if (open && portalTarget) place();
  }, [open, portalTarget, view.y, view.m, panel]);

  // Picking a year/month swaps the focused grid button out for another panel;
  // move focus to that panel's selected (or first enabled) control instead of
  // dropping it to <body>.
  useLayoutEffect(() => {
    if (!open) return;
    const popup = popRef.current;
    if (!popup || popup.contains(document.activeElement)) return;
    const target =
      popup.querySelector<HTMLElement>(
        ".fg-datepicker-grid button.selected:not([disabled])",
      ) ??
      popup.querySelector<HTMLElement>(
        ".fg-datepicker-grid button:not([disabled])",
      );
    target?.focus();
    // Only a panel swap removes the focused grid button.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [panel]);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: PointerEvent) => {
      const t = e.target as Node;
      if (!boxRef.current?.contains(t) && !popRef.current?.contains(t))
        setOpen(false);
    };
    document.addEventListener("pointerdown", onDown);
    window.addEventListener("resize", place);
    window.addEventListener("scroll", place, true);
    return () => {
      document.removeEventListener("pointerdown", onDown);
      window.removeEventListener("resize", place);
      window.removeEventListener("scroll", place, true);
    };
  }, [open]);
  useEscapeDismiss(open, () => {
    setOpen(false);
    trigRef.current?.focus();
  });

  // Month grid: leading blanks pad to Monday, trailing days fill the last row.
  const first = new Date(view.y, view.m - 1, 1);
  const lead = (first.getDay() + 6) % 7;
  const daysInMonth = new Date(view.y, view.m, 0).getDate();
  const cells: (number | null)[] = [
    ...Array.from({ length: lead }, () => null),
    ...Array.from({ length: daysInMonth }, (_, i) => i + 1),
  ];
  const maxDate = max ?? "9999-12-31";
  const [maxYear, maxMonth] = maxDate.split("-").map(Number);
  const viewISO = (day: number) =>
    `${view.y}-${String(view.m).padStart(2, "0")}-${String(day).padStart(2, "0")}`;
  const yearStart = Math.floor((view.y - 1) / 12) * 12 + 1;
  const years = Array.from({ length: 12 }, (_, i) => yearStart + i);
  const step = (delta: number) => {
    if (panel === "year") setView((v) => ({ ...v, y: v.y + delta * 12 }));
    else if (panel === "month") setView((v) => ({ y: v.y + delta, m: v.m }));
    else
      setView((v) => {
        const next = new Date(v.y, v.m - 1 + delta, 1);
        return { y: next.getFullYear(), m: next.getMonth() + 1 };
      });
  };

  const grid = open ? (
    <div
      ref={popRef}
      className="app-sort-menu portal fg-datepicker"
      role="dialog"
      aria-label={ariaLabel}
      style={{ left: pos?.left ?? 0, top: pos?.top ?? 0 }}
    >
      <div className="fg-datepicker-head">
        <button
          type="button"
          className="fg-datepicker-nav"
          aria-label={
            panel === "year"
              ? "上十二年"
              : panel === "month"
                ? "上一年"
                : "上一月"
          }
          onClick={() => step(-1)}
        >
          <ChevronLeft size={13} />
        </button>
        <div className="fg-datepicker-title">
          <button
            type="button"
            aria-label="选择年份"
            onClick={() => setPanel(panel === "year" ? "day" : "year")}
          >
            {view.y} 年
          </button>
          <button
            type="button"
            aria-label="选择月份"
            onClick={() => setPanel(panel === "month" ? "day" : "month")}
          >
            {view.m} 月
          </button>
        </div>
        <button
          type="button"
          className="fg-datepicker-nav"
          aria-label={
            panel === "year"
              ? "下十二年"
              : panel === "month"
                ? "下一年"
                : "下一月"
          }
          onClick={() => step(1)}
        >
          <ChevronRight size={13} />
        </button>
      </div>
      {panel === "day" ? (
        <>
          <div className="fg-datepicker-week">
            {WEEKDAYS.map((w) => (
              <i key={w}>{w}</i>
            ))}
          </div>
          <div className="fg-datepicker-grid">
            {cells.map((day, i) =>
              day === null ? (
                <span key={`p${i}`} />
              ) : (
                <button
                  type="button"
                  key={day}
                  className={
                    viewISO(day) === picked
                      ? "selected"
                      : viewISO(day) > maxDate
                        ? "disabled"
                        : ""
                  }
                  disabled={viewISO(day) > maxDate}
                  onClick={() => {
                    const next = viewISO(day);
                    setPicked(next);
                    setOpen(false);
                    // Clicking a calendar day is a real commit too: keep the
                    // parent draft (and any hidden form value) in sync.
                    onChange?.(next);
                    // The clicked day button disappears with the popup; keep
                    // keyboard focus on the trigger.
                    trigRef.current?.focus();
                  }}
                >
                  {day}
                </button>
              ),
            )}
          </div>
        </>
      ) : panel === "month" ? (
        <div
          className="fg-datepicker-grid fg-datepicker-months"
          style={{ gridTemplateColumns: "repeat(4, 1fr)" }}
        >
          {Array.from({ length: 12 }, (_, i) => i + 1).map((m) => (
            <button
              key={m}
              type="button"
              className={m === view.m ? "selected" : ""}
              disabled={view.y === maxYear && m > maxMonth}
              onClick={() => {
                setView((v) => ({ ...v, m }));
                setPanel("day");
              }}
            >
              {m} 月
            </button>
          ))}
        </div>
      ) : (
        <div
          className="fg-datepicker-grid fg-datepicker-years"
          style={{ gridTemplateColumns: "repeat(4, 1fr)" }}
        >
          {years.map((y) => (
            <button
              key={y}
              type="button"
              className={y === view.y ? "selected" : ""}
              disabled={y > maxYear}
              onClick={() => {
                setView((v) => ({ ...v, y }));
                setPanel("month");
              }}
            >
              {y}
            </button>
          ))}
        </div>
      )}
    </div>
  ) : null;

  const commitText = (text: string) => {
    const normalized = text.trim();
    setPicked(normalized);
    onChange?.(normalized);
    if (isValidDateKey(normalized)) {
      const [y, m] = normalized.split("-").map(Number);
      setView({ y, m });
    }
  };

  return (
    <div ref={boxRef} className="fg-datefield">
      <div
        className={"fg-datefield-input-wrap" + (actions ? " has-actions" : "")}
      >
        <input
          type="text"
          inputMode="numeric"
          autoComplete="off"
          spellCheck={false}
          className="fg-datefield-input"
          aria-label={`${ariaLabel}（可输入 YYYY-MM-DD）`}
          placeholder="YYYY-MM-DD"
          value={picked}
          max={max}
          onChange={(e) => commitText(e.target.value)}
        />
        {actions ? (
          <span className="fg-datefield-tools">
            {actions}
            <button
              type="button"
              ref={trigRef}
              className="fg-datefield-calendar"
              aria-haspopup="dialog"
              aria-expanded={open}
              aria-label={`打开${ariaLabel}`}
              onClick={() => setOpen((v) => !v)}
            >
              <CalendarDays size={15} />
            </button>
          </span>
        ) : (
          <button
            type="button"
            ref={trigRef}
            className="fg-datefield-calendar"
            aria-haspopup="dialog"
            aria-expanded={open}
            aria-label={`打开${ariaLabel}`}
            onClick={() => setOpen((v) => !v)}
          >
            <CalendarDays size={15} />
          </button>
        )}
      </div>
      {/* Hidden input keeps the FormData contract of the surrounding form. */}
      <input type="hidden" name={name} value={picked} />
      {grid && portalTarget && createPortal(grid, portalTarget)}
    </div>
  );
}
