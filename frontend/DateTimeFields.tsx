import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { createPortal } from "react-dom";
import { CalendarDays, Clock3 } from "lucide-react";
import { useEscapeDismiss } from "./escapeLayer";
import { useFocusTrap } from "./modalFocus";

const pad = (n: number, w = 2) => String(n).padStart(w, "0");
const inRange = (raw: string, min: number, max: number, width: number) =>
  new RegExp("^\\d{1," + width + "}$").test(raw) &&
  Number(raw) >= min &&
  Number(raw) <= max;
const maxDaysInMonth = (year: number, month: number) =>
  month >= 1 && month <= 12 ? new Date(year, month, 0).getDate() : 31;

export type DateTimeSegment =
  "year" | "month" | "day" | "hour" | "minute" | "second";

export type DateTimeDraft = Record<DateTimeSegment, string>;

export type DateTimeValue = { date: string; time: string };

const SEGMENT_LIMITS: Record<
  DateTimeSegment,
  { width: number; min: number; max: number }
> = {
  year: { width: 4, min: 1, max: 9999 },
  month: { width: 2, min: 1, max: 12 },
  day: { width: 2, min: 1, max: 31 },
  hour: { width: 2, min: 0, max: 23 },
  minute: { width: 2, min: 0, max: 59 },
  second: { width: 2, min: 0, max: 59 },
};

/** Split a wire value into the six typed segments. Missing parts stay empty so
 *  a partially set date or time can be edited field by field. Exported for
 *  tests. */
export function dateTimeDraftFromValue(
  date: string,
  time: string,
): DateTimeDraft {
  const [year = "", month = "", day = ""] = date.split("-");
  const [hour = "", minute = "", second = ""] = time.split(":");
  return { year, month, day, hour, minute, second };
}

function draftDate(draft: DateTimeDraft): string {
  if (!/^\d{4}$/.test(draft.year)) return "";
  if (
    !inRange(draft.year, 1, 9999, 4) ||
    !inRange(draft.month, 1, 12, 2) ||
    !inRange(draft.day, 1, 31, 2)
  )
    return "";
  const month = Number(draft.month);
  const day = Number(draft.day);
  if (day > maxDaysInMonth(Number(draft.year), month)) return "";
  return `${draft.year}-${pad(month)}-${pad(day)}`;
}

function draftTime(draft: DateTimeDraft, showSeconds: boolean): string {
  if (!inRange(draft.hour, 0, 23, 2) || !inRange(draft.minute, 0, 59, 2))
    return "";
  if (draft.second !== "" && !inRange(draft.second, 0, 59, 2)) return "";
  if (!showSeconds)
    return `${pad(Number(draft.hour))}:${pad(Number(draft.minute))}`;
  return `${pad(Number(draft.hour))}:${pad(Number(draft.minute))}:${pad(Number(draft.second || "0"))}`;
}

/** Wire value implied by the six segment drafts. A partial or impossible date
 *  counts as empty; while the date is empty the time is forced empty too, so
 *  the model never holds a time without a date. Exported for tests. */
export function dateTimeValueFromDraft(
  draft: DateTimeDraft,
  showSeconds = true,
): DateTimeValue {
  const date = draftDate(draft);
  if (!date) return { date: "", time: "" };
  return { date, time: draftTime(draft, showSeconds) };
}

export type DateTimeSegmentResult = {
  draft: DateTimeDraft;
  /** Wire value to emit, or null when the model value is unchanged. */
  value: DateTimeValue | null;
};

/** Apply a complete draft (popup pick / calendar day) and report the wire
 *  value to emit, or null when the committed value did not change. Exported
 *  for tests. */
export function applyDateTimeDraft(
  draft: DateTimeDraft,
  next: DateTimeDraft,
  showSeconds = true,
): DateTimeSegmentResult {
  const before = dateTimeValueFromDraft(draft, showSeconds);
  const value = dateTimeValueFromDraft(next, showSeconds);
  const changed = value.date !== before.date || value.time !== before.time;
  return { draft: next, value: changed ? value : null };
}

/** Select one hour/minute/second column value in the time popup. Keeping the
 *  date empty never emits a time-only model value. Exported for tests. */
export function selectDateTimeColumn(
  draft: DateTimeDraft,
  column: number,
  value: number,
  showSeconds = true,
): DateTimeSegmentResult {
  if (column !== 0 && column !== 1 && column !== 2)
    return { draft, value: null };
  const max = column === 0 ? 23 : 59;
  if (!Number.isInteger(value) || value < 0 || value > max)
    return { draft, value: null };
  const vals = [
    draft.hour || "0",
    draft.minute || "0",
    showSeconds ? draft.second || "0" : "0",
  ];
  vals[column] = pad(value);
  return applyDateTimeDraft(
    draft,
    {
      ...draft,
      hour: pad(Number(vals[0])),
      minute: pad(Number(vals[1])),
      second: pad(Number(vals[2])),
    },
    showSeconds,
  );
}

/** Pick a day from the calendar popup, keeping the typed time intact. */
export function selectDateTimeDay(
  draft: DateTimeDraft,
  year: number,
  month: number,
  day: number,
  showSeconds = true,
): DateTimeSegmentResult {
  if (
    !Number.isInteger(year) ||
    year < 1 ||
    year > 9999 ||
    !Number.isInteger(month) ||
    month < 1 ||
    month > 12 ||
    !Number.isInteger(day) ||
    day < 1 ||
    day > maxDaysInMonth(year, month)
  )
    return { draft, value: null };
  return applyDateTimeDraft(
    draft,
    {
      ...draft,
      year: pad(year, 4),
      month: pad(month),
      day: pad(day),
    },
    showSeconds,
  );
}

/** Replace the visible draft when the parent sends a new value, but keep
 *  partially typed segments for the echo of our own onChange. */
export function resolveDateTimeSync(
  previous: DateTimeValue,
  next: DateTimeValue,
  emitted: DateTimeValue | null,
): DateTimeDraft | null {
  if (previous.date === next.date && previous.time === next.time) return null;
  if (emitted && emitted.date === next.date && emitted.time === next.time)
    return null;
  return dateTimeDraftFromValue(next.date, next.time);
}

/** Apply one typed segment to the draft. Non-digits and text beyond the
 *  segment width are ignored; impossible values leave the draft untouched.
 *  Completed segments stay in the draft when focus moves on, so a value can be
 *  assembled from an empty date or time one field at a time. Exported for
 *  tests. */
export function editDateTimeSegment(
  draft: DateTimeDraft,
  segment: DateTimeSegment,
  rawInput: string,
  showSeconds = true,
): DateTimeSegmentResult {
  const spec = SEGMENT_LIMITS[segment];
  const raw = rawInput.replace(/\D/g, "").slice(0, spec.width);
  if (raw !== "" && !inRange(raw, spec.min, spec.max, spec.width))
    return { draft, value: null };
  if (
    raw !== "" &&
    segment === "day" &&
    /^\d{4}$/.test(draft.year) &&
    inRange(draft.month, 1, 12, 2) &&
    Number(raw) > maxDaysInMonth(Number(draft.year), Number(draft.month))
  )
    return { draft, value: null };
  let next: DateTimeDraft = { ...draft };
  next[segment] = raw;
  // A month/year change can invalidate an existing day (Jan 31 -> Feb).
  // Clear the local segment so the visible input matches the model.
  if (
    next.day !== "" &&
    /^\d{4}$/.test(next.year) &&
    inRange(next.month, 1, 12, 2) &&
    Number(next.day) > maxDaysInMonth(Number(next.year), Number(next.month))
  ) {
    next = { ...next, day: "" };
  }
  return applyDateTimeDraft(draft, next, showSeconds);
}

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
  const firstDow = (new Date(view.year, view.month - 1, 1).getDay() + 6) % 7;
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
  // The six segments are one draft: the parent model only receives a value
  // once the draft forms a complete, valid date/time (see editDateTimeSegment).
  // External prop changes replace the draft unless they are the echo of our
  // own onChange, in which case partially typed segments must survive.
  const [draft, setDraft] = useState<DateTimeDraft>(() =>
    dateTimeDraftFromValue(date, time),
  );
  const emittedRef = useRef<DateTimeValue | null>(null);
  const propsRef = useRef<DateTimeValue>({ date, time });
  useEffect(() => {
    const previous = propsRef.current;
    if (previous.date === date && previous.time === time) return;
    const next = { date, time };
    propsRef.current = next;
    const emitted = emittedRef.current;
    emittedRef.current = null;
    const reset = resolveDateTimeSync(previous, next, emitted);
    if (reset) setDraft(reset);
  }, [date, time]);
  const [open, setOpen] = useState<null | "time" | "date">(null);
  const [viewMonth, setViewMonth] = useState<CalendarMonth | null>(null);
  const boxRef = useRef<HTMLDivElement>(null);
  const dateTrigRef = useRef<HTMLButtonElement>(null);
  const timeTrigRef = useRef<HTMLButtonElement>(null);
  const activeTrig = () =>
    (open === "time" ? timeTrigRef : dateTrigRef).current;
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

  const emitValue = (value: DateTimeValue) => {
    emittedRef.current = value;
    onChange(value.date, value.time);
  };

  const applyUpdate = (update: DateTimeSegmentResult) => {
    if (update.draft !== draft) setDraft(update.draft);
    if (update.value) emitValue(update.value);
  };

  const applySegment = (segment: DateTimeSegment, raw: string) => {
    applyUpdate(editDateTimeSegment(draft, segment, raw, showSeconds));
  };

  const place = () => {
    const box = activeTrig()?.getBoundingClientRect();
    const pop = popRef.current?.getBoundingClientRect();
    if (!box) return;
    const vw = window.innerWidth,
      vh = window.innerHeight;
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
  // Outside a modal panel's DOM, the popups are their own focus-trapped dialog:
  // this keeps Tab inside them and restores the trigger when they close. Wait
  // until the portal host is resolved so the popup ref is populated.
  useFocusTrap(popRef, undefined, open !== null && host !== null);
  useLayoutEffect(() => {
    if (open && host) place();
  }, [open, host]);
  const backdropRef = useRef<HTMLDivElement>(null);
  const bindBackdrop = useCallback((el: HTMLDivElement | null) => {
    backdropRef.current = el;
    if (!el) return;
    el.addEventListener("mousedown", (e) => {
      e.preventDefault();
      e.stopPropagation();
      closingPressRef.current = true;
      setOpen(null);
    });
  }, []);
  useEffect(() => {
    window.addEventListener("resize", place);
    return () => {
      window.removeEventListener("resize", place);
    };
  }, [open]);
  useEscapeDismiss(open !== null, () => {
    setOpen(null);
    activeTrig()?.focus();
  });

  const segmentBox = (
    segment: DateTimeSegment,
    label: string,
    width: number,
  ) => (
    <input
      type="text"
      inputMode="numeric"
      aria-label={label}
      className="dt-seg"
      value={draft[segment]}
      maxLength={width}
      placeholder={pad(0, width)}
      onChange={(e) => applySegment(segment, e.target.value)}
    />
  );

  const view = (() => {
    if (!open) return null;
    const backdrop = (
      <div ref={bindBackdrop} className="dt-backdrop" data-popup-layer />
    );
    if (open === "time") {
      return (
        <>
          {backdrop}
          <div
            ref={popRef}
            className="app-sort-menu portal dt-time-pop"
            data-popup-layer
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
                const cur = [draft.hour, draft.minute, draft.second][ci];
                return (
                  <div className="dt-time-col" key={label}>
                    <b>{label}</b>
                    <div className="dt-time-list">
                      {Array.from({ length: max + 1 }, (_, n) => (
                        <button
                          type="button"
                          key={n}
                          className={
                            cur !== "" && Number(cur) === n ? "selected" : ""
                          }
                          onClick={() =>
                            applyUpdate(
                              selectDateTimeColumn(draft, ci, n, showSeconds),
                            )
                          }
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
          data-popup-layer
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
              applyUpdate(
                selectDateTimeDay(
                  draft,
                  calendarView.year,
                  calendarView.month,
                  day,
                  showSeconds,
                ),
              );
              setOpen(null);
              activeTrig()?.focus();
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
          {segmentBox("year", "年", 4)}
          <span className="dt-sep">/</span>
          {segmentBox("month", "月", 2)}
          <span className="dt-sep">/</span>
          {segmentBox("day", "日", 2)}
          <button
            type="button"
            ref={dateTrigRef}
            className="dt-clock-btn"
            aria-label="选择日期"
            aria-haspopup="dialog"
            aria-expanded={open === "date"}
            onPointerDown={() => {
              closingPressRef.current = false;
            }}
            onClick={() => {
              if (closingPressRef.current) {
                closingPressRef.current = false;
                return;
              }
              if (open !== "date") {
                setViewMonth(
                  calendarMonthFromDate(
                    date && validDateTime(date, "") ? date : "",
                  ),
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
          {segmentBox("hour", "时", 2)}
          <span className="dt-sep">:</span>
          {segmentBox("minute", "分", 2)}
          {showSeconds && (
            <>
              <span className="dt-sep">:</span>
              {segmentBox("second", "秒", 2)}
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
            onPointerDown={() => {
              closingPressRef.current = false;
            }}
            onClick={() => {
              if (closingPressRef.current) {
                closingPressRef.current = false;
                return;
              }
              setOpen("time");
            }}
          >
            <Clock3 size={14} />
          </button>
        </div>
      </div>
      {view && host && createPortal(view, host)}
    </div>
  );
}
