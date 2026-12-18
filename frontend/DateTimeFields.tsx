import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { CalendarDays, Clock3 } from "lucide-react";
import { useEscapeDismiss } from "./escapeLayer";

const pad = (n: number, w = 2) => String(n).padStart(w, "0");
const inRange = (raw: string, min: number, max: number, width: number) =>
  new RegExp("^\\d{1," + width + "}$").test(raw) &&
  Number(raw) >= min && Number(raw) <= max;
const maxDaysInMonth = (year: number, month: number) =>
  month >= 1 && month <= 12 ? new Date(year, month, 0).getDate() : 31;

/** Full wire-format validation for typed date/time segments. Exported for tests. */
export function validDateTime(date: string, time: string): boolean {
  if (!date) return time === "";
  if (!/^\d{4}-\d{2}-\d{2}$/.test(date)) return false;
  const [y, m, d] = date.split("-").map(Number);
  if (m < 1 || m > 12 || d < 1 || d > maxDaysInMonth(y, m)) return false;
  if (!time) return true;
  return /^([01]\d|2[0-3]):[0-5]\d:[0-5]\d$/.test(time);
}

const WEEKDAYS = ["一", "二", "三", "四", "五", "六", "日"];

export type CalendarMonth = { year: number; month: number };

/** Month shown by the calendar popup when it opens from a committed date. */
export function calendarMonthFromDate(
  date: string,
  now = new Date(),
): CalendarMonth {
  if (date && validDateTime(date, "")) {
    const [year, month] = date.split("-").map(Number);
    return { year, month };
  }
  return { year: now.getFullYear(), month: now.getMonth() + 1 };
}

/** Browse to another month without deriving or emitting a committed date. */
export function shiftCalendarMonth(
  view: CalendarMonth,
  delta: number,
): CalendarMonth {
  const total = Math.max(
    12,
    Math.min(9999 * 12 + 11, view.year * 12 + (view.month - 1) + delta),
  );
  return { year: Math.floor(total / 12), month: (total % 12) + 1 };
}

export function calendarMonthCells(view: CalendarMonth): (number | null)[] {
  const firstDow =
    (new Date(view.year, view.month - 1, 1).getDay() + 6) % 7;
  const daysInMonth = new Date(view.year, view.month, 0).getDate();
  return [
    ...Array.from({ length: firstDow }, () => null),
    ...Array.from({ length: daysInMonth }, (_, i) => i + 1),
  ];
}

export function formatCalendarDate(view: CalendarMonth, day: number): string {
  return `${pad(view.year, 4)}-${pad(view.month)}-${pad(day)}`;
}

/** Pure calendar body: navigation only moves the view, selection commits a day. */
export function DateCalendarPanel({
  view,
  selectedDate,
  today,
  onShiftMonth,
  onSelectDay,
}: {
  view: CalendarMonth;
  selectedDate: string;
  today: string;
  onShiftMonth: (delta: number) => void;
  onSelectDay: (day: number) => void;
}) {
  const cells = calendarMonthCells(view);
  return (
    <>
      <div className="dt-cal-head">
        <button
          type="button"
          className="dt-cal-nav"
          aria-label="上一月"
          onClick={() => onShiftMonth(-1)}
        >
          ‹
        </button>
        <b>
          {view.year} 年 {view.month} 月
        </b>
        <button
          type="button"
          className="dt-cal-nav"
          aria-label="下一月"
          onClick={() => onShiftMonth(1)}
        >
          ›
        </button>
      </div>
      <div className="dt-cal-grid">
        {WEEKDAYS.map((w) => (
          <span className="dt-cal-wd" key={w}>
            {w}
          </span>
        ))}
        {cells.map((day, i) =>
          day === null ? (
            <span className="dt-cal-empty" key={"e" + i} />
          ) : (
            <button
              type="button"
              key={day}
              className={[
                selectedDate === formatCalendarDate(view, day)
                  ? "selected"
                  : "",
                today === formatCalendarDate(view, day) ? "today" : "",
              ]
                .filter(Boolean)
                .join(" ")}
              onClick={() => onSelectDay(day)}
            >
              {day}
            </button>
          ),
        )}
      </div>
    </>
  );
}

/**
 * Split date+time into two fields — the date shell (年/月/日) and the time
 * shell (时/分/秒) — each with fixed in-field separators and its own themed
 * popup: a month calendar on the date shell, an H/M/S grid on the time shell.
 * The user only types digits; wire format stays YYYY-MM-DD / HH:MM:SS.
 */
export function DateTimeFields({
  date,
  time,
  disabledTime,
  showSeconds = true,
  onChange,
}: {
  date: string;
  time: string;
  disabledTime?: boolean;
  /** Meetings only schedule to the minute; todo deadlines keep their legacy
   *  HH:MM:SS editor. */
  showSeconds?: boolean;
  onChange: (date: string, time: string) => void;
}) {
  const [y, m, d] = date.split("-");
  const [hh, mm, ss] = time.split(":");
  const [open, setOpen] = useState<null | "time" | "date">(null);
  const [viewMonth, setViewMonth] = useState<CalendarMonth | null>(null);
  const boxRef = useRef<HTMLDivElement>(null);
  const dateTrigRef = useRef<HTMLButtonElement>(null);
  const timeTrigRef = useRef<HTMLButtonElement>(null);
  const activeTrig = () => (open === "time" ? timeTrigRef : dateTrigRef).current;
  const popRef = useRef<HTMLDivElement>(null);
  const [host, setHost] = useState<HTMLElement | null>(null);
  const [pos, setPos] = useState<{ left: number; top: number } | null>(null);
  // True while the closing press is still in flight. The backdrop's pointerdown
  // closes the popup, and that SAME physical press can deliver its click on the
  // re-exposed trigger; without this flag the click would instantly reopen. Only
  // that one click is swallowed: a genuine follow-up press begins with its own
  // pointerdown on the trigger, which clears the flag first, so a fast
  // double-click on the button still closes then reopens — no time window.
  const closingPressRef = useRef(false);

  const emit = (nextY = y ?? "", nextM = m ?? "", nextD = d ?? "", nextH = hh ?? "", nextMi = mm ?? "", nextS = ss ?? "") => {
    // Validate the whole date/time before writing to draft: a partly typed
    // segment stays in the input, but impossible values never reach the model.
    const fullDate = nextY && nextM && nextD &&
      Number(nextM) >= 1 && Number(nextM) <= 12 &&
      Number(nextD) >= 1 && Number(nextD) <= maxDaysInMonth(Number(nextY), Number(nextM));
    const day = fullDate
      ? `${nextY.padStart(4, "0")}-${pad(Number(nextM))}-${pad(Number(nextD))}`
      : "";
    const fullTime = nextH !== "" && nextMi !== "" &&
      Number(nextH) >= 0 && Number(nextH) <= 23 &&
      Number(nextMi) >= 0 && Number(nextMi) <= 59 &&
      (nextS === "" || (Number(nextS) >= 0 && Number(nextS) <= 59));
    const clock = fullTime
      ? showSeconds
        ? `${pad(Number(nextH))}:${pad(Number(nextMi))}:${pad(Number(nextS || 0))}`
        : `${pad(Number(nextH))}:${pad(Number(nextMi))}`
      : "";
    onChange(day, clock);
    // A month/year change can invalidate an existing day (Jan 31 -> Feb).
    // Clear the local segment so the visible input matches the model.
    if (!day && nextY && nextM && nextD) {
      setSeg((s) => {
        if (s["日"] === undefined) return s;
        const next = { ...s };
        delete next["日"];
        return next;
      });
    }
  };

  const place = () => {
    const box = activeTrig()?.getBoundingClientRect();
    const pop = popRef.current?.getBoundingClientRect();
    if (!box) return;
    const vw = window.innerWidth, vh = window.innerHeight;
    const popW = pop?.width ?? 216;
    const popH = pop?.height ?? 230;
    const left = box.left + box.width / 2 - popW / 2;
    const clamped = Math.min(Math.max(left, 8), Math.max(8, vw - popW - 8));
    const below = box.bottom + 8;
    const up = below + popH > vh;
    setPos({ left: clamped, top: up ? box.top - popH - 8 : below });
  };

  useEffect(() => {
    // The popup must live outside every panel (they use backdrop-filter, which
    // turns position:fixed into a containing block and shifted the popup), but it
    // MUST stay inside #root: React delegates events at its root container, and a
    // body-level portal sits outside that path — real clicks hit the elements while
    // every React handler inside silently never fired. #root itself is not inside
    // any panel, so escaping the panels still works.
    if (open) setHost(document.getElementById("root") ?? document.body);
  }, [open]);
  useLayoutEffect(() => { if (open && host) place(); }, [open, host]);
  const backdropRef = useRef<HTMLDivElement>(null);
  const bindBackdrop = useCallback((el: HTMLDivElement | null) => {
    backdropRef.current = el;
    if (!el) return;
    el.addEventListener("mousedown", (e) => {
      e.preventDefault(); e.stopPropagation();
      closingPressRef.current = true;
      setOpen(null);
    });
  }, []);
  useEffect(() => {
    window.addEventListener("resize", place);
    return () => {
      window.removeEventListener("resize", place);
    };
  }, []);
  useEscapeDismiss(open !== null, () => {
    setOpen(null);
    activeTrig()?.focus();
  });

  // Local drafts keep partially typed segments visible. The parent only
  // receives values once the whole date/time passes validation in emit().
  const [seg, setSeg] = useState<Record<string, string>>({});
  const segValue = (label: string, value: string | undefined) => seg[label] ?? value ?? "";
  const box = (value: string | undefined, width: number, min: number, max: number, change: (v: string) => void, label: string) => {
    const text = segValue(label, value);
    return (
    <input
      type="text"
      inputMode="numeric"
      aria-label={label}
      className="dt-seg"
      value={text}
      maxLength={width}
      placeholder={pad(0, width)}
      onChange={(e) => {
        const raw = e.target.value.replace(/\D/g, "").slice(0, width);
        if (raw !== "" && !inRange(raw, min, max, width)) return;
        setSeg((s) => ({ ...s, [label]: raw }));
        if (raw === "") change("");
        else if (label === "年") { if (raw.length === 4) change(raw); }
        else if (label === "日") {
          const maxDay = maxDaysInMonth(Number(segValue("年", y)), Number(segValue("月", m)));
          if (Number(raw) <= maxDay) change(raw);
        } else change(raw);
      }}
      onBlur={() => setSeg((s) => { const next = { ...s }; delete next[label]; return next; })}
    />
    );
  };

  const view = (() => {
    if (!open) return null;
    const backdrop = (
      <div
        ref={bindBackdrop}
        className="dt-backdrop"
      />
    );
    if (open === "time") {
      return (
        <>
          {backdrop}
          <div
            ref={popRef}
            className="app-sort-menu portal dt-time-pop"
          role="dialog"
          aria-label="选择时间"
          style={{ left: pos?.left ?? 0, top: pos?.top ?? 0 }}
        >
          <div className="dt-time-cols">
            {(showSeconds
              ? (["时", "分", "秒"] as const)
              : (["时", "分"] as const)
            ).map((label, ci) => {
              const max = ci === 0 ? 23 : 59;
              const cur = [hh, mm, ss][ci];
              return (
                <div className="dt-time-col" key={label}>
                  <b>{label}</b>
                  <div className="dt-time-list">
                    {Array.from({ length: max + 1 }, (_, n) => (
                      <button
                        type="button"
                        key={n}
                        className={pad(n) === cur ? "selected" : ""}
                        onClick={() => {
                          const vals = [hh || "0", mm || "0", showSeconds ? ss || "0" : "0"];
                          vals[ci] = pad(n);
                          emit(undefined, undefined, undefined, vals[0], vals[1], vals[2]);
                        }}
                      >
                        {pad(n)}
                      </button>
                    ))}
                  </div>
                </div>
              );
            })}
          </div>
        </div>
        </>
      );
    }
    const selectedDate = date && validDateTime(date, "") ? date : "";
    const calendarView = viewMonth ?? calendarMonthFromDate(selectedDate);
    const now = new Date();
    const today = formatCalendarDate(
      { year: now.getFullYear(), month: now.getMonth() + 1 },
      now.getDate(),
    );
    return (
      <>
        {backdrop}
        <div
          ref={popRef}
          className="app-sort-menu portal dt-date-pop"
          role="dialog"
          aria-label="选择日期"
          style={{ left: pos?.left ?? 0, top: pos?.top ?? 0 }}
        >
          <DateCalendarPanel
            view={calendarView}
            selectedDate={selectedDate}
            today={today}
            onShiftMonth={(delta) =>
              setViewMonth(shiftCalendarMonth(calendarView, delta))
            }
            onSelectDay={(day) => {
              emit(
                pad(calendarView.year, 4),
                pad(calendarView.month),
                pad(day),
              );
              setOpen(null);
            }}
          />
        </div>
      </>
    );
  })();

  return (
    <div className="dt-fields" ref={boxRef}>
      <div className="dt-shell">
        <div className="dt-segs">
          {box(y, 4, 1, 9999, (v) => emit(v), "年")}
          <span className="dt-sep">/</span>
          {box(m, 2, 1, 12, (v) => emit(undefined, v), "月")}
          <span className="dt-sep">/</span>
          {box(d, 2, 1, 31, (v) => emit(undefined, undefined, v), "日")}
          <button
            type="button"
            ref={dateTrigRef}
            className="dt-clock-btn"
            aria-label="选择日期"
            aria-haspopup="dialog"
            aria-expanded={open === "date"}
            onPointerDown={() => { closingPressRef.current = false; }}
            onClick={() => {
              if (closingPressRef.current) { closingPressRef.current = false; return; }
              if (open !== "date") {
                setViewMonth(
                  calendarMonthFromDate(date && validDateTime(date, "") ? date : ""),
                );
              }
              setOpen("date");
            }}
          >
            <CalendarDays size={14} />
          </button>
        </div>
      </div>
      <div className="dt-shell">
        <div className="dt-segs">
          {box(hh, 2, 0, 23, (v) => emit(undefined, undefined, undefined, v), "时")}
          <span className="dt-sep">:</span>
          {box(mm, 2, 0, 59, (v) => emit(undefined, undefined, undefined, undefined, v), "分")}
          {showSeconds && (
            <>
              <span className="dt-sep">:</span>
              {box(ss, 2, 0, 59, (v) => emit(undefined, undefined, undefined, undefined, undefined, v), "秒")}
            </>
          )}
          <button
            type="button"
            ref={timeTrigRef}
            className="dt-clock-btn"
            aria-label="选择时间"
            aria-haspopup="dialog"
            aria-expanded={open === "time"}
            disabled={disabledTime}
            onPointerDown={() => { closingPressRef.current = false; }}
            onClick={() => { if (closingPressRef.current) { closingPressRef.current = false; return; } setOpen("time"); }}
          >
            <Clock3 size={14} />
          </button>
        </div>
      </div>
      {view && host && createPortal(view, host)}
    </div>
  );
}
