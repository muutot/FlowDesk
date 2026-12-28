import { createPortal } from "react-dom";
import {
  ChevronDown,
  Code2,
  Globe,
  FileText,
  MessageCircle,
  Palette,
  Clapperboard,
  Gamepad2,
  LayoutGrid,
  Search,
} from "lucide-react";
import { useLiveKeyCounts } from "./useLiveKeyCounts";
import type { LiveCountSnapshot } from "./types";
import { useKeyFeedback } from "./useKeyFeedback";
import {
  memo,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  useEffect,
  useCallback,
} from "react";
import type {
  CSSProperties,
  KeyboardEvent as ReactKeyboardEvent,
  MouseEvent as ReactMouseEvent,
  ReactNode,
  Ref,
} from "react";
import {
  AreaChart,
  Area,
  XAxis,
  YAxis,
  CartesianGrid,
  Tooltip,
  ResponsiveContainer,
  LineChart,
  Line,
} from "recharts";
import {
  ArrowUpRight,
  ArrowDownRight,
  Minus,
  Keyboard,
  Mouse,
  Clock3,
  Activity,
  ChevronRight,
  Info,
} from "lucide-react";
import type { Period, Report } from "./types";
import {
  number,
  delta,
  duration,
  keyboardEntries,
  appName,
  heatRgb,
} from "./lib";
import type { AppInsight, SessionBucket } from "./lib";
import { AppIcon } from "./AppIcon";
import { useEscapeDismiss } from "./escapeLayer";
import { showTipFor } from "./tip";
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
}: {
  value: T;
  options: { value: T; label: string }[];
  onChange: (next: T) => void;
  ariaLabel: string;
  triggerLabel?: string;
  /** Show a filter input at the top of the menu; matches label and value. */
  searchable?: boolean;
  searchPlaceholder?: string;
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
    const width = Math.max(box.width, 180);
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
  }, [visibleOptions.length, searchable]);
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
                {option.label}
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

export function Panel({
  title,
  eyebrow,
  hint,
  action,
  children,
  className = "",
}: {
  title: string;
  eyebrow?: string;
  /** Optional explanation shown in the shared .fg-tip hover popup. */
  hint?: string;
  action?: ReactNode;
  children: ReactNode;
  className?: string;
}) {
  return (
    <section className={"panel " + className}>
      <div className="panel-heading">
        <div>
          {eyebrow && <span className="eyebrow">{eyebrow}</span>}
          <div className="panel-title-row" data-tip={hint || undefined}>
            <h2>{title}</h2>
            {hint && (
              <button
                type="button"
                className="panel-hint"
                aria-label={`${title}说明`}
                onClick={(event) => showTipFor(event.currentTarget)}
              >
                <Info size={13} aria-hidden="true" />
              </button>
            )}
          </div>
        </div>
        {action}
      </div>
      {children}
    </section>
  );
}
/** "低 — 高" heat legend strip; ref receives live-count patching root. */
export function HeatScale({ ref }: { ref?: Ref<HTMLSpanElement> }) {
  return (
    <span className="heat-scale" aria-label="热度从低到高" ref={ref}>
      低 <i /> 高
    </span>
  );
}
export function Change({
  value,
  previous,
}: {
  value: number;
  previous: number;
}) {
  const d = delta(value, previous);
  return (
    <span
      className={
        "change " + (d === null ? "neutral" : d >= 0 ? "positive" : "negative")
      }
    >
      {d === null ? (
        <Minus size={12} />
      ) : d >= 0 ? (
        <ArrowUpRight size={12} />
      ) : (
        <ArrowDownRight size={12} />
      )}{" "}
      {d === null ? "无可比数据" : Math.abs(d).toFixed(1) + "%"}
      <span className="change-caption">较上一时段</span>
    </span>
  );
}
export function Metrics({ report }: { report: Report }) {
  const a = report.current,
    b = report.previous;
  const items = [
    {
      label: "键盘输入",
      value: number(a.totals.keys),
      unit: "次",
      previous: b.totals.keys,
      raw: a.totals.keys,
      icon: Keyboard,
      color: "gold",
      foot: "按键释放计数 · 不记录文字内容",
    },
    {
      label: "鼠标点击",
      value: number(a.totals.clicks),
      unit: "次",
      previous: b.totals.clicks,
      raw: a.totals.clicks,
      icon: Mouse,
      color: "blue",
      foot: "独立计算 · 不包含滚轮事件",
    },
    {
      label: "输入活跃时长",
      value: duration(a.activity.active_seconds).split(" ")[0],
      unit: duration(a.activity.active_seconds).split(" ")[1],
      previous: b.activity.active_seconds,
      raw: a.activity.active_seconds,
      icon: Clock3,
      color: "mint",
      foot: "仅累加有输入的秒 · 非使用时长",
    },
    {
      label: "峰值输入速率",
      value: number(a.peak_kps),
      unit: "键/秒",
      previous: b.peak_kps,
      raw: a.peak_kps,
      icon: Activity,
      color: "silver",
      foot: "1 秒窗口峰值 · 不是打字 WPM",
    },
  ];
  return (
    <div className="metrics">
      {items.map((m) => (
        <article className={"metric " + m.color} key={m.label}>
          <div className="metric-top">
            <span className="metric-label">
              {m.label}
              <button
                type="button"
                className="metric-help"
                aria-label={`${m.label}说明`}
                data-tip={m.foot}
                onClick={(event) => showTipFor(event.currentTarget)}
              >
                <Info size={12} aria-hidden="true" />
              </button>
            </span>
            <span className="metric-icon">
              <m.icon size={17} />
            </span>
          </div>
          <div className="metric-number">
            {m.value}
            <small>{m.unit}</small>
          </div>
          <Change value={m.raw} previous={m.previous} />
        </article>
      ))}
    </div>
  );
}
// Recharts' default tooltip card is styled inline, so it mirrors the shared
// .fg-tip surface (see styles.css): the wrapperClassName adds the class-only
// properties (radius, shadow, typography, wrapping) and these inline values
// replace Recharts' own theme defaults for everything else.
const chartTooltipContentStyle: CSSProperties = {
  background: "var(--tooltip)",
  border: "1px solid rgb(var(--glass-edge-rgb) / var(--glass-edge-alpha))",
  padding: "8px 10px",
  margin: 0,
  whiteSpace: "normal",
  maxWidth: 300,
};
const chartTooltipLabelStyle: CSSProperties = {
  margin: 0,
  marginBottom: 5,
  color: "var(--text)",
  fontWeight: 500,
};
const chartTooltipItemStyle: CSSProperties = {
  paddingTop: 2,
  paddingBottom: 2,
};
function TrendChartImpl({
  report,
  daily = false,
}: {
  report: Report;
  daily?: boolean;
}) {
  const id = useId().replaceAll(":", "");
  const data: {
    label: string;
    current?: number;
    previous?: number;
    keys?: number;
    clicks?: number;
  }[] = daily
    ? report.current.daily.map((d, i) => ({
        label: d.date.slice(5).replace("-", "/"),
        current: d.total,
        previous: report.previous.daily[i]?.total ?? 0,
      }))
    : report.current.activity.hourly.map((p) => ({
        label: p.label,
        keys: p.keys,
        clicks: p.clicks,
      }));
  return (
    <>
      <div
        className="chart"
        role="img"
        aria-label={
          daily
            ? "每日输入趋势，与前一等长时段比较"
            : "24 小时键盘与鼠标活动分布"
        }
      >
        <ResponsiveContainer width="100%" height="100%">
          {daily ? (
            <LineChart
              data={data}
              margin={{ top: 12, right: 10, bottom: 2, left: -20 }}
            >
              <CartesianGrid stroke="var(--grid)" vertical={false} />
              <XAxis
                dataKey="label"
                tick={{ fill: "var(--muted)", fontSize: 12 }}
                axisLine={false}
                tickLine={false}
                minTickGap={30}
              />
              <YAxis
                tick={{ fill: "var(--muted)", fontSize: 12 }}
                axisLine={false}
                tickLine={false}
                tickFormatter={(n) => (n >= 1000 ? n / 1000 + "k" : n)}
              />
              <Tooltip
                wrapperClassName="fg-tip-card"
                contentStyle={chartTooltipContentStyle}
                labelStyle={chartTooltipLabelStyle}
                itemStyle={chartTooltipItemStyle}
              />
              <Line
                name="本时段"
                type="monotone"
                dataKey="current"
                stroke="var(--gold)"
                strokeWidth={2.5}
                dot={false}
                activeDot={{ r: 5 }}
                isAnimationActive={false}
              />
              <Line
                name="上一时段"
                type="monotone"
                dataKey="previous"
                stroke="var(--accent-lavender)"
                strokeWidth={1.5}
                strokeDasharray="5 5"
                dot={false}
                isAnimationActive={false}
              />
            </LineChart>
          ) : (
            <AreaChart
              data={data}
              margin={{ top: 12, right: 10, bottom: 2, left: -20 }}
            >
              <defs>
                <linearGradient id={id} x1="0" y1="0" x2="0" y2="1">
                  <stop
                    offset="0%"
                    stopColor="var(--gold)"
                    stopOpacity={0.22}
                  />
                  <stop offset="100%" stopColor="var(--gold)" stopOpacity={0} />
                </linearGradient>
              </defs>
              <CartesianGrid stroke="var(--grid)" vertical={false} />
              <XAxis
                dataKey="label"
                tick={{ fill: "var(--muted)", fontSize: 12 }}
                axisLine={false}
                tickLine={false}
                interval={3}
              />
              <YAxis
                tick={{ fill: "var(--muted)", fontSize: 12 }}
                axisLine={false}
                tickLine={false}
                tickFormatter={(n) => (n >= 1000 ? n / 1000 + "k" : n)}
              />
              <Tooltip
                wrapperClassName="fg-tip-card"
                contentStyle={chartTooltipContentStyle}
                labelStyle={chartTooltipLabelStyle}
                itemStyle={chartTooltipItemStyle}
              />
              <Area
                name="键盘输入"
                type="monotone"
                dataKey="keys"
                stroke="var(--gold)"
                strokeWidth={2.5}
                fill={"url(#" + id + ")"}
                isAnimationActive={false}
              />
              <Area
                name="鼠标点击"
                type="monotone"
                dataKey="clicks"
                stroke="var(--mint)"
                strokeWidth={1.6}
                fill="transparent"
                isAnimationActive={false}
              />
            </AreaChart>
          )}
        </ResponsiveContainer>
      </div>
      <div className="chart-legend">
        <span>
          <i
            className="chart-swatch"
            style={{ background: "var(--gold)" }}
            aria-hidden="true"
          />
          {daily ? "本时段" : "键盘输入"}
        </span>
        <span>
          <i
            className="chart-swatch"
            style={{
              background: daily ? "var(--accent-lavender)" : "var(--mint)",
            }}
            aria-hidden="true"
          />
          {daily ? "上一时段" : "鼠标点击"}
        </span>
        <small className="chart-legend-note">
          {daily ? "等长时段 · 按相对日序比较" : "本时段按本机小时汇总"}
        </small>
      </div>
    </>
  );
}
// Recharts recomputes layout and scales on every render; the report object is
// stable between data changes, so skip all of that on unrelated state ticks.
export const TrendChart = memo(TrendChartImpl);
type KeyboardKeyDef = {
  key: string;
  label: string;
  size?: number;
  area?: string;
};
const keyboardRows: KeyboardKeyDef[][] = [
  [
    { key: String.fromCharCode(96), label: "~" },
    ...Array.from({ length: 10 }, (_, i) => ({
      key: String((i + 1) % 10),
      label: String((i + 1) % 10),
    })),
    { key: "-", label: "−" },
    { key: "=", label: "=" },
    { key: "backspace", label: "⌫", size: 1.8 },
  ],
  [
    { key: "tab", label: "Tab", size: 1.5 },
    ...Array.from("qwertyuiop", (k) => ({
      key: k,
      label: k.toUpperCase(),
    })),
    { key: "[", label: "[" },
    { key: "]", label: "]" },
    { key: "backslash", label: "\\", size: 1.3 },
  ],
  [
    { key: "caps_lock", label: "Caps", size: 1.8 },
    ...Array.from("asdfghjkl", (k) => ({
      key: k,
      label: k.toUpperCase(),
    })),
    { key: ";", label: ";" },
    { key: "'", label: "'" },
    { key: "enter", label: "Enter", size: 2.1 },
  ],
  [
    { key: "shift_l", label: "Shift", size: 2.2 },
    ...Array.from("zxcvbnm", (k) => ({
      key: k,
      label: k.toUpperCase(),
    })),
    { key: ",", label: "," },
    { key: ".", label: "." },
    { key: "/", label: "/" },
    { key: "shift_r", label: "Shift", size: 2.7 },
  ],
  [
    { key: "ctrl_l", label: "Ctrl", size: 1.4 },
    { key: "meta", label: "Win", size: 1.2 },
    { key: "alt_l", label: "Alt", size: 1.2 },
    { key: "space", label: "Space", size: 5.0 },
    { key: "alt_r", label: "Alt", size: 1.2 },
    { key: "meta_r", label: "Win", size: 1.2 },
    { key: "menu", label: "Menu", size: 1.2 },
    { key: "ctrl_r", label: "Ctrl", size: 1.4 },
  ],
];
const functionKeys: KeyboardKeyDef[] = [
  { key: "esc", label: "Esc" },
  ...Array.from({ length: 12 }, (_, i) => ({
    key: "f" + (i + 1),
    label: "F" + (i + 1),
  })),
];
const systemKeys: KeyboardKeyDef[] = [
  { key: "print_screen", label: "PrtSc" },
  { key: "scroll_lock", label: "Scroll" },
  { key: "pause", label: "Pause" },
];
const navKeys: KeyboardKeyDef[] = [
  { key: "insert", label: "Ins", area: "1 / 1" },
  { key: "home", label: "Home", area: "1 / 2" },
  { key: "page_up", label: "PgUp", area: "1 / 3" },
  { key: "delete", label: "Del", area: "2 / 1" },
  { key: "end", label: "End", area: "2 / 2" },
  { key: "page_down", label: "PgDn", area: "2 / 3" },
];
const arrowKeys: KeyboardKeyDef[] = [
  { key: "up", label: "↑", area: "1 / 2" },
  { key: "left", label: "←", area: "2 / 1" },
  { key: "down", label: "↓", area: "2 / 2" },
  { key: "right", label: "→", area: "2 / 3" },
];
const functionZoneKeys: KeyboardKeyDef[] = [
  ...systemKeys.map((item, i) => ({ ...item, area: `1 / ${i + 1}` })),
  ...navKeys.map((item, i) => ({
    ...item,
    area: `${Math.floor(i / 3) + 2} / ${(i % 3) + 1}`,
  })),
  { ...arrowKeys[0], area: "4 / 2" },
  ...arrowKeys.slice(1).map((item, i) => ({
    ...item,
    area: `5 / ${i + 1}`,
  })),
];
const numpadKeys: KeyboardKeyDef[] = [
  { key: "numpad_lock", label: "Num", area: "1 / 1" },
  { key: "numpad_divide", label: "/", area: "1 / 2" },
  { key: "numpad_multiply", label: "×", area: "1 / 3" },
  { key: "numpad_subtract", label: "−", area: "1 / 4" },
  { key: "numpad7", label: "7", area: "2 / 1" },
  { key: "numpad8", label: "8", area: "2 / 2" },
  { key: "numpad9", label: "9", area: "2 / 3" },
  { key: "numpad_add", label: "+", area: "2 / 4 / 4 / 5" },
  { key: "numpad4", label: "4", area: "3 / 1" },
  { key: "numpad5", label: "5", area: "3 / 2" },
  { key: "numpad6", label: "6", area: "3 / 3" },
  { key: "numpad1", label: "1", area: "4 / 1" },
  { key: "numpad2", label: "2", area: "4 / 2" },
  { key: "numpad3", label: "3", area: "4 / 3" },
  { key: "numpad_enter", label: "Enter", area: "4 / 4 / 6 / 5" },
  { key: "numpad0", label: "0", area: "5 / 1 / 6 / 3" },
  { key: "numpad_decimal", label: ".", area: "5 / 3" },
];
const mouseZones = [
  { key: "m_left", label: "左键", className: "mouse-left" },
  { key: "m_right", label: "右键", className: "mouse-right" },
  { key: "m_middle", label: "中键", className: "mouse-middle" },
  { key: "m_x2", label: "左前侧键", className: "mouse-side-one" },
  { key: "m_x1", label: "左后侧键", className: "mouse-side-two" },
  { key: "m_unknown_3", label: "右前侧键", className: "mouse-right-side-one" },
  { key: "m_unknown_4", label: "右后侧键", className: "mouse-right-side-two" },
  { key: "m_scroll_up", label: "滚轮↑", className: "mouse-scroll-up" },
  { key: "m_scroll_down", label: "滚轮↓", className: "mouse-scroll-down" },
  { key: "m_scroll_left", label: "滚轮←", className: "mouse-scroll-left" },
  { key: "m_scroll_right", label: "滚轮→", className: "mouse-scroll-right" },
];
const mouseCompactLabels: Record<string, string> = {
  m_left: "左键",
  m_right: "右键",
  m_middle: "中键",
  m_x1: "左后",
  m_x2: "左前",
  m_unknown_3: "右前",
  m_unknown_4: "右后",
  m_scroll_up: "滚↑",
  m_scroll_down: "滚↓",
  m_scroll_left: "滚←",
  m_scroll_right: "滚→",
};
const MOUSE_OUTLINE_PATH =
  "M 0.4118 0.0165 C 0.4356 0.0128 0.4275 0.0159 0.4314 0.0165 C 0.4353 0.017 0.434 0.0161 0.4346 0.0201 C 0.4353 0.0242 0.4337 0.0348 0.4346 0.0403 C 0.4356 0.0458 0.4373 0.0527 0.4412 0.0531 C 0.4451 0.0535 0.4412 0.044 0.4575 0.0421 C 0.4739 0.0403 0.5235 0.0416 0.5392 0.0421 C 0.5549 0.0427 0.549 0.044 0.5523 0.0458 C 0.5556 0.0476 0.5572 0.0568 0.5588 0.0531 C 0.5605 0.0495 0.5588 0.0299 0.5621 0.0238 C 0.5654 0.0178 0.5647 0.0161 0.5784 0.0165 C 0.5922 0.0168 0.6056 0.0187 0.6438 0.0256 C 0.682 0.0326 0.7703 0.0507 0.8072 0.0586 C 0.8441 0.0665 0.8546 0.0692 0.866 0.0733 C 0.8775 0.0773 0.8709 0.081 0.8758 0.0824 C 0.8807 0.0839 0.8889 0.0806 0.8954 0.0824 C 0.902 0.0842 0.9101 0.0892 0.915 0.0934 C 0.9199 0.0976 0.9225 0.1022 0.9248 0.1081 C 0.9271 0.1139 0.9281 0.1031 0.9281 0.1282 C 0.9281 0.1533 0.9271 0.2222 0.9248 0.2582 C 0.9225 0.2943 0.9167 0.3037 0.915 0.3443 C 0.9134 0.385 0.9118 0.4474 0.915 0.5018 C 0.9183 0.5562 0.9314 0.626 0.9346 0.6703 C 0.9379 0.7147 0.9363 0.7454 0.9346 0.7674 C 0.933 0.7894 0.9297 0.7903 0.9248 0.8022 C 0.9199 0.8141 0.9134 0.8269 0.9052 0.8388 C 0.8971 0.8507 0.8879 0.8621 0.8758 0.8736 C 0.8637 0.8852 0.8471 0.8989 0.8333 0.9084 C 0.8196 0.9179 0.8127 0.9218 0.7941 0.9304 C 0.7755 0.939 0.7395 0.9533 0.7222 0.9597 C 0.7049 0.9661 0.715 0.9639 0.6895 0.9689 C 0.6641 0.9738 0.6078 0.9853 0.5686 0.989 C 0.5294 0.9927 0.4876 0.9921 0.4542 0.9908 C 0.4209 0.9896 0.3997 0.9872 0.3693 0.9817 C 0.3389 0.9762 0.2964 0.9652 0.2712 0.9579 C 0.2461 0.9505 0.2392 0.9478 0.219 0.9377 C 0.1987 0.9277 0.1699 0.9121 0.1503 0.8974 C 0.1307 0.8828 0.1137 0.8654 0.1013 0.8498 C 0.0889 0.8342 0.0817 0.8201 0.0752 0.804 C 0.0686 0.7879 0.0627 0.8031 0.0621 0.7527 C 0.0614 0.7024 0.0676 0.5471 0.0719 0.5018 C 0.0761 0.4566 0.0856 0.4866 0.0882 0.4817 C 0.0908 0.4767 0.0899 0.4758 0.0882 0.4725 C 0.0866 0.4692 0.081 0.4749 0.0784 0.4615 C 0.0758 0.4482 0.0729 0.4084 0.0719 0.3919 C 0.0709 0.3755 0.0703 0.3705 0.0719 0.3626 C 0.0735 0.3548 0.081 0.3595 0.0817 0.3443 C 0.0824 0.3291 0.0758 0.3119 0.0752 0.2711 C 0.0745 0.2302 0.0742 0.1304 0.0784 0.0989 C 0.0827 0.0674 0.0938 0.0855 0.1013 0.0824 C 0.1088 0.0793 0.1193 0.0821 0.1242 0.0806 C 0.1291 0.0791 0.1036 0.0802 0.1307 0.0733 C 0.1578 0.0663 0.2408 0.048 0.2876 0.0385 C 0.3343 0.0289 0.3879 0.0201 0.4118 0.0165 Z";

function KeyboardMapImpl({
  counts,
  liveCounts,
  liveStart = "",
  liveEnd = "",
  compact = false,
  mainOnly = false,
  hideFunctionRow = false,
  showMouseButtons = false,
  animateInput = true,
  formatCount = number,
}: {
  counts: Record<string, number>;
  liveCounts?: LiveCountSnapshot;
  liveStart?: string;
  liveEnd?: string;
  compact?: boolean;
  mainOnly?: boolean;
  hideFunctionRow?: boolean;
  showMouseButtons?: boolean;
  animateInput?: boolean;
  formatCount?: (count: number) => string;
}) {
  // 纯展示热力图：键位不支持点击选中，但也不渲染成禁用/只读的样子。
  const frameRef = useRef<HTMLDivElement>(null);
  const stageRef = useRef<HTMLDivElement>(null);
  const legendRef = useRef<HTMLSpanElement>(null);
  useLiveKeyCounts(
    stageRef,
    legendRef,
    counts,
    liveCounts,
    liveStart,
    liveEnd,
    formatCount,
  );
  useKeyFeedback(stageRef, animateInput);
  const top = keyboardEntries(counts);
  const max = top[0]?.[1] ?? 0;
  const mouseMax = Math.max(
    ...mouseZones.map((zone) => counts[zone.key] ?? 0),
    1,
  );
  useLayoutEffect(() => {
    const frame = frameRef.current;
    const stage = stageRef.current;
    if (!frame || !stage) return;
    const designWidth = 826;
    const resize = () => {
      const available = frame.clientWidth;
      if (!available) return;
      const scale = available / designWidth;
      stage.style.setProperty("--keyboard-scale", String(scale));
      stage.style.width = designWidth + "px";
      stage.style.transform = "scale(" + scale + ")";
      frame.style.height = stage.offsetHeight * scale + "px";
    };
    const observer = new ResizeObserver(resize);
    observer.observe(frame);
    observer.observe(stage);
    resize();
    return () => observer.disconnect();
  }, [compact, mainOnly, hideFunctionRow, showMouseButtons]);
  const renderKey = (item: KeyboardKeyDef, gridded = false) => {
    const n = counts[item.key] ?? 0;
    return (
      <div
        key={item.key}
        data-input-key={item.key}
        data-input-label={item.label}
        className="key"
        style={
          {
            flex: gridded ? undefined : (item.size ?? 1),
            gridArea: item.area,
            "--heat": max ? Math.sqrt(n / max) : 0,
            "--heat-rgb": heatRgb(n, max),
          } as CSSProperties
        }
        data-tip={item.label + " · " + number(n) + " 次"}
        aria-label={item.label + " 键，" + number(n) + " 次"}
      >
        <span>{item.label}</span>
        {!compact && (
          <small data-live-count={item.key} data-zero-dash="true">
            {n ? formatCount(n) : "—"}
          </small>
        )}
      </div>
    );
  };
  return (
    <>
      <div className="keyboard-scroll">
        <div className="keyboard-frame" ref={frameRef}>
          <div
            className={"heatmap-system" + (compact ? " compact" : "")}
            ref={stageRef}
          >
            <div className="heatmap-zone heatmap-top-zone">
              <section className="keyboard-section keyboard-main-area">
                {!hideFunctionRow && (
                  <div className="keyboard-section-label keyboard-label-row">
                    <span>主键区 · Esc / F 区</span>
                    <HeatScale ref={legendRef} />
                  </div>
                )}
                {showMouseButtons && (
                  <div
                    className="keyboard-mouse-panel"
                    role="group"
                    aria-label="鼠标输入频次"
                  >
                    <div className="keyboard-mouse-row">
                      {mouseZones.map((zone) => {
                        const n = counts[zone.key] ?? 0;
                        return (
                          <div
                            className="keyboard-mouse-key"
                            key={zone.key}
                            data-input-key={zone.key}
                            data-input-label={zone.label}
                            style={
                              {
                                "--heat": Math.sqrt(n / mouseMax),
                                "--heat-rgb": heatRgb(n, mouseMax),
                              } as CSSProperties
                            }
                            data-tip={zone.label + " · " + number(n) + " 次"}
                          >
                            <span>
                              {mouseCompactLabels[zone.key] ?? zone.label}
                            </span>
                            <b data-live-count={zone.key}>{formatCount(n)}</b>
                          </div>
                        );
                      })}
                    </div>
                  </div>
                )}
                <div className="keyboard-map">
                  {!hideFunctionRow && (
                    <div className="key-row function-key-row">
                      {functionKeys.map((item) => renderKey(item))}
                    </div>
                  )}
                  {keyboardRows.map((row, i) => (
                    <div className="key-row" key={i}>
                      {row.map((item) => renderKey(item))}
                    </div>
                  ))}
                </div>
              </section>
            </div>
            {!mainOnly && (
              <div className="heatmap-zone heatmap-bottom-zone">
                <div className="control-stack">
                  <span className="keyboard-section-label function-zone-label">
                    功能区
                  </span>
                  <div className="function-zone-grid">
                    {functionZoneKeys.map((item) => renderKey(item, true))}
                  </div>
                </div>
                <section className="keyboard-cluster numpad-cluster numpad-panel">
                  <span className="keyboard-section-label">数字小键盘</span>
                  <div className="key-grid numpad-grid">
                    {numpadKeys.map((item) => renderKey(item, true))}
                  </div>
                </section>
                <section className="mouse-cluster mouse-panel">
                  <span className="keyboard-section-label">鼠标热区</span>
                  <svg
                    width="0"
                    height="0"
                    style={{ position: "absolute" }}
                    aria-hidden="true"
                  >
                    <defs>
                      <clipPath
                        id="mouse-outline-clip"
                        clipPathUnits="objectBoundingBox"
                      >
                        <path d={MOUSE_OUTLINE_PATH} />
                      </clipPath>
                    </defs>
                  </svg>
                  <div className="mouse-device-layout">
                    <div
                      className="mouse-device"
                      role="group"
                      aria-label="鼠标按键与滚动热区"
                    >
                      {mouseZones.map((zone) => {
                        const n = counts[zone.key] ?? 0;
                        return (
                          <div
                            key={zone.key}
                            data-input-key={zone.key}
                            data-input-label={zone.label}
                            className={"mouse-zone " + zone.className}
                            style={
                              {
                                "--heat": Math.sqrt(n / mouseMax),
                                "--heat-rgb": heatRgb(n, mouseMax),
                              } as CSSProperties
                            }
                            data-tip={zone.label + " · " + number(n) + " 次"}
                          >
                            <span>{zone.label}</span>
                            <b data-live-count={zone.key}>{formatCount(n)}</b>
                          </div>
                        );
                      })}
                      <span className="mouse-wheel" />
                    </div>
                  </div>
                </section>
              </div>
            )}
          </div>
        </div>
      </div>
    </>
  );
}
// ~100 keys recompute heat colors and sort on every render; skip that work
// while the underlying counts object is unchanged (parent re-renders on every
// status tick even when the report is identical).
export const KeyboardMap = memo(KeyboardMapImpl);
function KeyRankingImpl({
  counts,
  limit = 10,
  search = "",
}: {
  counts: Record<string, number>;
  limit?: number;
  search?: string;
}) {
  const all = keyboardEntries(counts);
  const filtered = search
    ? all.filter(([key]) => key.toLowerCase().includes(search.toLowerCase()))
    : all;
  const shown = filtered.slice(0, limit);
  const total = all.reduce((sum, [, value]) => sum + value, 0);
  const max = shown[0]?.[1] ?? 1;
  if (!shown.length) return <Empty text="没有匹配的键位" />;
  return (
    <div
      className="key-rank-grid"
      style={{ "--rank-columns": Math.ceil(limit / 2) } as CSSProperties}
    >
      {shown.map(([key, value], i) => (
        <div
          className="key-rank-card"
          key={key}
          style={
            {
              "--heat": Math.sqrt(value / max),
              "--heat-rgb": heatRgb(value, max),
            } as CSSProperties
          }
          data-tip={key + " · " + number(value) + " 次"}
        >
          <span className="rank-index">{i + 1}</span>
          <kbd>
            {key === "space"
              ? "Space"
              : key === "enter"
                ? "Enter"
                : key.startsWith("numpad")
                  ? "Num " + key.slice(6)
                  : key.toUpperCase()}
          </kbd>
          <b>{number(value)}</b>
          <small>{total ? ((value / total) * 100).toFixed(1) : "0"}%</small>
          <i />
        </div>
      ))}
    </div>
  );
}
export const KeyRanking = memo(KeyRankingImpl);
export function AppList({
  period,
  limit = 5,
  icons = {},
}: {
  period: Period;
  limit?: number;
  /** App icons resolved from running processes (exe -> data URL). */
  icons?: Record<string, string>;
}) {
  const max = period.apps[0]?.total ?? 0;
  return (
    <div className="app-list">
      {period.apps.length === 0 ? (
        <Empty text="还没有应用活动记录" />
      ) : (
        period.apps.slice(0, limit).map((a, i) => (
          <div className="app-row" key={a.app}>
            <AppIcon
              app={a.app}
              icon={icons[a.app]}
              letterClass={"app-avatar app-" + (i % 5)}
              iconClass="app-rank-icon"
            />
            <div className="app-detail">
              <div>
                <span>{appName(a.app)}</span>
                <b>{number(a.total)}</b>
              </div>
              <div className="app-bar">
                <i style={{ width: (max ? (a.total / max) * 100 : 0) + "%" }} />
              </div>
            </div>
          </div>
        ))
      )}
    </div>
  );
}

export function AppComposition({
  apps,
  icons = {},
}: {
  apps: AppInsight[];
  /** App icons resolved from running processes (exe -> data URL). */
  icons?: Record<string, string>;
}) {
  const shown = apps.slice(0, 6);
  if (!shown.length) return <Empty text="还没有应用输入构成" />;
  return (
    <div className="app-composition-list">
      {shown.map((app, index) => {
        const total = app.keys + app.clicks + app.scrolls;
        const keyShare = total ? (app.keys / total) * 100 : 0;
        const clickShare = total ? (app.clicks / total) * 100 : 0;
        return (
          <div className="app-composition-row" key={app.app}>
            <div className="app-rank-app">
              <AppIcon
                app={app.app}
                icon={icons[app.app]}
                letterClass={"app-avatar app-" + (index % 5)}
                iconClass="app-rank-icon"
              />
              <div>
                <b>{appName(app.app)}</b>
                <small>{number(total)} 次输入</small>
              </div>
            </div>
            <div
              className="app-stack-track"
              aria-label={`${appName(app.app)} 输入构成`}
              data-tip={`键盘 ${number(app.keys)} · 点击 ${number(app.clicks)} · 滚动 ${number(app.scrolls)}`}
            >
              <i className="stack-keys" style={{ width: keyShare + "%" }} />
              <i className="stack-clicks" style={{ width: clickShare + "%" }} />
              <i
                className="stack-scrolls"
                style={{ width: 100 - keyShare - clickShare + "%" }}
              />
            </div>
            <span className="app-stack-caption">
              键 {keyShare.toFixed(0)}% · 点 {clickShare.toFixed(0)}%
            </span>
          </div>
        );
      })}
      <div className="app-stack-legend">
        <span>
          <i className="stack-keys" />
          键盘
        </span>
        <span>
          <i className="stack-clicks" />
          点击
        </span>
        <span>
          <i className="stack-scrolls" />
          滚动
        </span>
      </div>
    </div>
  );
}

export function AppIntensity({
  apps,
  icons = {},
}: {
  apps: AppInsight[];
  /** Shared app-icon cache; letter avatar fallback when unresolved. */
  icons?: Record<string, string>;
}) {
  const shown = apps
    .filter((app) => app.active_seconds > 0)
    .slice()
    .sort((a, b) => b.inputs_per_minute - a.inputs_per_minute)
    .slice(0, 6);
  const maxRate = Math.max(...shown.map((app) => app.inputs_per_minute), 1);
  if (!shown.length)
    return (
      <Empty text="暂无活跃强度" detail="需要分钟级活动明细后才能计算。" />
    );
  return (
    <div className="intensity-list">
      {shown.map((app, index) => (
        <div className="intensity-row" key={app.app}>
          <div className="intensity-app">
            <AppIcon
              app={app.app}
              icon={icons[app.app]}
              letterClass={"app-avatar app-" + (index % 5)}
              iconClass="intensity-icon"
            />
            <b>{appName(app.app)}</b>
            <strong>{app.inputs_per_minute.toFixed(1)}</strong>
            <small>次/活跃分钟</small>
          </div>
          <div className="intensity-bars">
            <div data-tip={`输入占比 ${app.share.toFixed(1)}%`}>
              <i
                className="intensity-input"
                style={{ width: app.share + "%" }}
              />
            </div>
            <div data-tip={`活跃占比 ${app.active_share.toFixed(1)}%`}>
              <i
                className="intensity-active"
                style={{ width: app.active_share + "%" }}
              />
            </div>
          </div>
          <div
            className="intensity-rate"
            style={
              { "--rate": app.inputs_per_minute / maxRate } as CSSProperties
            }
          >
            <i />
            <span>{app.active_share.toFixed(1)}% 活跃</span>
          </div>
        </div>
      ))}
      <div className="intensity-legend">
        <span>
          <i className="intensity-input" />
          输入占比
        </span>
        <span>
          <i className="intensity-active" />
          活跃占比
        </span>
      </div>
    </div>
  );
}

export function SessionDuration({ buckets }: { buckets: SessionBucket[] }) {
  const max = Math.max(...buckets.map((bucket) => bucket.count), 1);
  return (
    <div className="session-duration-list">
      {buckets.map((bucket) => (
        <div className="session-duration-row" key={bucket.label}>
          <div>
            <span>{bucket.label}</span>
            <b>{bucket.count} 段</b>
          </div>
          <div className="session-duration-track">
            <i style={{ width: (bucket.count / max) * 100 + "%" }} />
          </div>
          <small>
            {bucket.share.toFixed(0)}% · {duration(bucket.active_seconds)} 活跃
          </small>
        </div>
      ))}
    </div>
  );
}

export function SessionHours({
  bins,
}: {
  bins: { hour: number; label: string; count: number; inputs: number }[];
}) {
  const max = Math.max(...bins.map((bin) => bin.count), 1);
  return (
    <div className="session-hours">
      <div
        className="session-hours-bars"
        role="img"
        aria-label="按开始小时统计的会话分布"
      >
        {bins.map((bin) => (
          <div
            className={"session-hour " + (bin.count ? "has-data" : "")}
            key={bin.hour}
            data-tip={`${bin.label}:00 · ${bin.count} 段 · ${number(bin.inputs)} 次输入`}
          >
            <i
              style={{
                height:
                  Math.max((bin.count / max) * 100, bin.count ? 8 : 2) + "%",
              }}
            />
          </div>
        ))}
      </div>
      <div className="session-hour-axis">
        {bins
          .filter((bin) => bin.hour % 4 === 0)
          .map((bin) => (
            <span key={bin.hour}>{bin.label}</span>
          ))}
      </div>
    </div>
  );
}
export function Empty({
  text = "这个时段还没有记录",
  detail,
}: {
  text?: string;
  detail?: string;
}) {
  return (
    <div className="empty">
      <Activity size={28} />
      <p>{text}</p>
      {detail && <small>{detail}</small>}
    </div>
  );
}
export function Note({ children }: { children: ReactNode }) {
  return (
    <div className="note">
      <Info size={15} />
      <span>{children}</span>
    </div>
  );
}
export function ViewLink({
  onClick,
  children,
}: {
  onClick: () => void;
  children: ReactNode;
}) {
  return (
    <button className="text-button" onClick={onClick}>
      {children}
      <ChevronRight size={14} />
    </button>
  );
}

// ---- Foreground screen-time visualizations (pure DOM/CSS, no chart lib) ----
import { fgColor, fgLabel } from "./fgTheme";
import type { ForegroundApp, ForegroundHour, ForegroundDay } from "./types";

export type Cat = { category: string; seconds: number };

/** Compact axis tick: 45m / 1h / 1.25h style (whole-hour steps stay exact). */
export const fgAxisTick = (seconds: number): string => {
  const m = Math.round(seconds / 60);
  if (m === 0) return "0";
  // Keep labels short enough for the narrow axis: only whole hours use h,
  // everything below 2h stays in minutes (no decimals like 1.5h).
  if (m < 120 || m % 60 !== 0) return `${m}m`;
  return `${m / 60}h`;
};

/** Shared plot skeleton: Y axis ticks + gridlines + columns + X labels.
 *  One renderer for the 24h day view and the per-day week/month view.
 *  Hovering a column opens a portaled tooltip card (period heading +
 *  per-category breakdown + total) in the same surface language as the
 *  dropdown menus; the browser's native `title` bubble is never used. */
function FgBarPlot({
  columns,
  yMax,
  xLabels,
  ticks,
}: {
  columns: {
    key: string;
    /** Tooltip heading: "09:00" for the day view, "2026-11-25 周二" otherwise. */
    title: string;
    categories: Cat[];
    sum: number;
  }[];
  yMax: number;
  xLabels: { key: string; label: string; at: number }[];
  /** Absolute tick values (seconds, ascending, last = yMax). Defaults to quarters. */
  ticks?: number[];
}) {
  const tickVals =
    ticks ?? [0.25, 0.5, 0.75, 1].map((t) => Math.round(yMax * t));
  const [hover, setHover] = useState<{
    key: string;
    x: number;
    y: number;
  } | null>(null);
  const active = hover
    ? (columns.find((c) => c.key === hover.key) ?? null)
    : null;
  // Anchor above the column when there is room, else below; x clamped so the
  // translateX(-50%) card never pokes out of the viewport.
  const onColEnter = (key: string, e: ReactMouseEvent<HTMLDivElement>) => {
    const col = columns.find((c) => c.key === key);
    if (!col || col.sum <= 0) {
      setHover(null);
      return;
    }
    const box = e.currentTarget.getBoundingClientRect();
    const rowCount = col.categories.filter((c) => c.seconds > 0).length;
    // Matches the .fg-tip box: 8px/10px padding + 1px border, 12px text at
    // line-height 1.5, and the 5px head/total gaps around the rows.
    const tipH = 70 + rowCount * 21;
    // 6px gap plus an 8px viewport gutter so the card never clips at the top.
    const up = box.top - tipH - 14 >= 0;
    // Half of .fg-tip's 300px max-width plus a 12px viewport gutter, so the
    // translateX(-50%) card never pokes out of the viewport.
    const tipEdge = 162;
    setHover({
      key,
      x: Math.min(
        Math.max(box.left + box.width / 2, tipEdge),
        window.innerWidth - tipEdge,
      ),
      y: up ? box.top - tipH - 6 : box.bottom + 6,
    });
  };
  const tipRows = active
    ? active.categories
        .filter((c) => c.seconds > 0)
        .sort((a, b) => b.seconds - a.seconds)
    : [];
  const tip =
    active && hover ? (
      <div
        className="fg-tip"
        role="tooltip"
        style={{ left: hover.x, top: hover.y }}
      >
        <div className="fg-tip-head">{active.title}</div>
        {tipRows.map((c) => (
          <div className="fg-tip-row" key={c.category}>
            <i style={{ background: fgColor(c.category) }} />
            <span>{fgLabel(c.category)}</span>
            <b>{duration(c.seconds)}</b>
          </div>
        ))}
        <div className="fg-tip-total">
          <span>合计</span>
          <b>{duration(active.sum)}</b>
        </div>
      </div>
    ) : null;
  return (
    <div className="fg-plot">
      <div className="fg-plot-area">
        <div className="fg-y-axis">
          {tickVals.map((v) => (
            <span key={v} style={{ bottom: `${(v / yMax) * 100}%` }}>
              {fgAxisTick(v)}
            </span>
          ))}
        </div>
        <div className="fg-plot-canvas">
          {tickVals.map((v) => (
            <i
              key={v}
              className="fg-gridline"
              style={{ bottom: `${(v / yMax) * 100}%` }}
              aria-hidden="true"
            />
          ))}
          <div className="fg-bars" onMouseLeave={() => setHover(null)}>
            {columns.map((col) => {
              const sum = Math.max(1, col.sum);
              return (
                <div
                  className="fg-bar-col"
                  key={col.key}
                  onMouseEnter={(e) => onColEnter(col.key, e)}
                >
                  <div
                    className={"fg-bar" + (col.sum === 0 ? " blank" : "")}
                    style={{ height: `${(col.sum / yMax) * 100}%` }}
                  >
                    {col.sum > 0 &&
                      col.categories.map((c) => (
                        <i
                          key={c.category}
                          style={{
                            height: `${(c.seconds / sum) * 100}%`,
                            background: fgColor(c.category),
                          }}
                        />
                      ))}
                  </div>
                </div>
              );
            })}
          </div>
        </div>
      </div>
      <div className="fg-x-axis">
        {xLabels.map((l) => (
          <span key={l.key} style={{ left: `${l.at * 100}%` }}>
            {l.label}
          </span>
        ))}
      </div>
      {tip && createPortal(tip, document.body)}
    </div>
  );
}

/** Day view: 24 hourly stacked columns, X labels every 4 hours (00 06 12 18 24). */
export function HourStackChart({
  hours,
  total,
}: {
  hours: ForegroundHour[];
  total: number;
}) {
  const peak = Math.max(
    0,
    ...hours.map((h) => h.categories.reduce((s, c) => s + c.seconds, 0)),
  );
  // Nice Y scale: coarsest step (15m/30m/1h/2h/3h/4h) with at most 4 divisions,
  // top snapped up to a whole step so every gridline label stays round. A 31m
  // peak gets a 45m axis instead of a mostly-empty 1h one.
  const hour = 3600;
  const step =
    [900, 1800, hour, 2 * hour, 3 * hour, 4 * hour].find(
      (s) => peak <= 4 * s,
    ) ?? 4 * hour;
  const yMax = peak <= 0 ? hour : Math.max(2, Math.ceil(peak / step)) * step;
  const ticks = Array.from({ length: yMax / step }, (_, i) => (i + 1) * step);
  const columns = hours.map((h) => {
    const sum = h.categories.reduce((s, c) => s + c.seconds, 0);
    return {
      key: String(h.hour),
      label: "",
      title: `${String(h.hour).padStart(2, "0")}:00`,
      categories: h.categories,
      sum,
    };
  });
  const xLabels = [0, 6, 12, 18, 24].map((h) => ({
    key: String(h),
    label: String(h).padStart(2, "0"),
    at: h / 24,
  }));
  return (
    <FgBarPlot columns={columns} yMax={yMax} xLabels={xLabels} ticks={ticks} />
  );
}

/** Week/month view: one stacked column per calendar day of the selected range.
 *  Y max snaps to a nice whole-hour step; X labels sparse (Mondays for weeks,
 *  day 1 / every 7th / last for months) so dense months stay readable. */
export function DayStackChart({
  days,
  start,
  end,
  labelMode,
}: {
  days: ForegroundDay[];
  start: string;
  end: string;
  labelMode: "weekday" | "date";
}) {
  const byDate = new Map(days.map((d) => [d.date, d.categories]));
  const WEEKDAYS = ["一", "二", "三", "四", "五", "六", "日"];
  const columns: {
    key: string;
    label: string;
    title: string;
    categories: Cat[];
    sum: number;
  }[] = [];
  for (
    let d = new Date(start + "T12:00:00");
    d <= new Date(end + "T12:00:00");
    d.setDate(d.getDate() + 1)
  ) {
    const key = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
    const categories = byDate.get(key) ?? [];
    const sum = categories.reduce((s, c) => s + c.seconds, 0);
    columns.push({
      key,
      label:
        labelMode === "weekday"
          ? WEEKDAYS[(d.getDay() + 6) % 7]
          : String(d.getDate()),
      title:
        labelMode === "weekday"
          ? `${key} 周${WEEKDAYS[(d.getDay() + 6) % 7]}`
          : key,
      categories,
      sum,
    });
  }
  const peak = Math.max(0, ...columns.map((c) => c.sum));
  const hour = 3600;
  const steps = [
    hour,
    2 * hour,
    3 * hour,
    4 * hour,
    6 * hour,
    8 * hour,
    10 * hour,
    12 * hour,
  ];
  const yMax =
    peak <= 0
      ? 4 * hour
      : (steps.find((s) => peak <= s) ?? Math.ceil(peak / hour) * hour);
  const xLabels = columns
    .map((col, i) => ({ col, i }))
    .filter(({ col, i }) => {
      if (i === columns.length - 1) return true;
      if (labelMode === "weekday") return col.label === "一";
      const day = Number(col.label);
      return day === 1 || day % 7 === 0;
    })
    .map(({ col, i }) => ({
      key: col.key,
      label: col.label,
      at: (i + 0.5) / columns.length,
    }));
  return <FgBarPlot columns={columns} yMax={yMax} xLabels={xLabels} />;
}
/** Category share donut. One filled path per category with pill-shaped ends
 *  (corner radius clamped to half the ring width, so neighbouring segments
 *  never overlap) and a small angular gap between segments. */
export function CategoryDonut({
  categories,
  total,
}: {
  categories: Cat[];
  total: number;
}) {
  const size = 150;
  const thickness = 24;
  const cx = size / 2;
  const cy = size / 2;
  const outerR = size / 2 - 2;
  const innerR = outerR - thickness;
  const midR = (outerR + innerR) / 2;
  const sum = Math.max(
    1,
    total || categories.reduce((s, c) => s + c.seconds, 0),
  );
  const PAD = 0.035; // radians between segments

  const polar = (r: number, a: number) => ({
    x: cx + r * Math.cos(a),
    y: cy + r * Math.sin(a),
  });

  /** Rounded annular sector path (12 o'clock start, clockwise). */
  const arcPath = (startRad: number, endRad: number): string => {
    const da = endRad - startRad;
    if (da <= 0) return "";
    const rc = Math.min(5, thickness / 2); // small corner, not a full pill
    const sinHalf = Math.sin(Math.min(da / 2, Math.PI / 2 - 0.001));
    const rcMax = (innerR * sinHalf) / Math.max(1 - sinHalf, 0.0001);
    const r = Math.max(0, Math.min(rc, (outerR - innerR) / 2, rcMax));
    const f = (v: number) => v.toFixed(3);
    if (r < 0.5) {
      const o0 = polar(outerR, startRad);
      const o1 = polar(outerR, endRad);
      const i0 = polar(innerR, startRad);
      const i1 = polar(innerR, endRad);
      const large = da > Math.PI ? 1 : 0;
      return (
        `M${f(o0.x)} ${f(o0.y)}` +
        `A${outerR} ${outerR} 0 ${large} 1 ${f(o1.x)} ${f(o1.y)}` +
        `L${f(i1.x)} ${f(i1.y)}` +
        `A${innerR} ${innerR} 0 ${large} 0 ${f(i0.x)} ${f(i0.y)}` +
        `Z`
      );
    }
    const thO = Math.asin(r / (outerR - r));
    const thI = Math.asin(r / (innerR + r));
    const oS = polar(outerR, startRad + thO);
    const oE = polar(outerR, endRad - thO);
    const iS = polar(innerR, startRad + thI);
    const iE = polar(innerR, endRad - thI);
    const dO = (outerR - r) * Math.cos(thO);
    const dI = (innerR + r) * Math.cos(thI);
    const rEO = polar(dO, endRad);
    const rEI = polar(dI, endRad);
    const rSI = polar(dI, startRad);
    const rSO = polar(dO, startRad);
    const lgO = da - 2 * thO > Math.PI ? 1 : 0;
    const lgI = da - 2 * thI > Math.PI ? 1 : 0;
    return (
      `M${f(oS.x)} ${f(oS.y)}` +
      `A${outerR} ${outerR} 0 ${lgO} 1 ${f(oE.x)} ${f(oE.y)}` +
      `A${r} ${r} 0 0 1 ${f(rEO.x)} ${f(rEO.y)}` +
      `L${f(rEI.x)} ${f(rEI.y)}` +
      `A${r} ${r} 0 0 1 ${f(iE.x)} ${f(iE.y)}` +
      `A${innerR} ${innerR} 0 ${lgI} 0 ${f(iS.x)} ${f(iS.y)}` +
      `A${r} ${r} 0 0 1 ${f(rSI.x)} ${f(rSI.y)}` +
      `L${f(rSO.x)} ${f(rSO.y)}` +
      `A${r} ${r} 0 0 1 ${f(oS.x)} ${f(oS.y)}` +
      `Z`
    );
  };

  let acc = -Math.PI / 2; // start at 12 o'clock
  return (
    <div className="fg-donut" style={{ width: size, height: size }}>
      <svg viewBox={`0 0 ${size} ${size}`} role="img" aria-label="分类时长占比">
        <circle
          cx={cx}
          cy={cy}
          r={midR}
          fill="none"
          stroke="rgba(128,128,128,.18)"
          strokeWidth={thickness}
        />
        {categories
          .filter((c) => c.seconds > 0)
          .map((c) => {
            const span = (c.seconds / sum) * Math.PI * 2;
            const segStart = acc;
            const segEnd = acc + span;
            acc = segEnd;
            const usePad = span > PAD * 2.2;
            const a0 = usePad ? segStart + PAD / 2 : segStart;
            const a1 = usePad ? segEnd - PAD / 2 : segEnd;
            const d = arcPath(a0, a1);
            if (!d) return null;
            return (
              <path
                key={c.category}
                d={d}
                fill={fgColor(c.category)}
                data-tip={`${fgLabel(c.category)} · ${duration(c.seconds)}`}
              />
            );
          })}
      </svg>
      <div className="fg-donut-center">
        <strong>{duration(total)}</strong>
        <span>前台总时长</span>
      </div>
    </div>
  );
}
/** Ranked list with real app icons (letter-avatar fallback) and
 * category-tinted progress bars — mirrors Hindsight's usage ranking. */
export function ForegroundRanking({
  apps,
  total,
  icons = {},
  filterCategory,
}: {
  apps: ForegroundApp[];
  total: number;
  icons?: Record<string, string>;
  /** Current category filter; null shows all apps. */
  filterCategory?: string | null;
}) {
  const denom = Math.max(1, total);
  const visible = filterCategory
    ? apps.filter((a) => a.category === filterCategory)
    : apps;
  const shown = visible.length > 0 ? visible : [];
  return (
    <>
      {filterCategory && (
        <div className="fg-filter-bar">
          <span>只看 {fgLabel(filterCategory)}</span>
          <small>
            {shown.length} / {apps.length} 个应用
          </small>
        </div>
      )}
      <ol className="fg-rank-list">
        {shown.map((app, i) => (
          <li key={app.app} className="fg-rank-item">
            <span className="fg-rank-no">{i + 1}</span>
            <AppIcon
              app={app.app}
              icon={icons[app.app]}
              iconClass="fg-rank-icon"
              letterClass="fg-rank-icon"
              letterStyle={{ background: fgColor(app.category) }}
            />
            <span className="fg-rank-meta">
              <span className="fg-rank-title">
                <b>{appName(app.app)}</b>
                {(() => {
                  const cat = fgLabel(app.category);
                  const name = appName(app.app);
                  // Same text (e.g. built-in label equals display name):
                  // showing both would render the word twice in a row.
                  return cat.toLowerCase() === name.toLowerCase() ? null : (
                    <small>{cat}</small>
                  );
                })()}
              </span>
              <span className="fg-rank-track">
                <i
                  style={{
                    width: `${(app.seconds / denom) * 100}%`,
                    background: fgColor(app.category),
                  }}
                />
              </span>
            </span>
            <span className="fg-rank-secs">{duration(app.seconds)}</span>
          </li>
        ))}
      </ol>
    </>
  );
}

/** Category usage cards: icon chip, share bar and total seconds — mirrors
 * Hindsight's "top categories" list. Consumed alongside ForegroundRanking. */
export function ForegroundCategories({
  categories,
  total,
  selected = null,
  onSelect,
}: {
  categories: { category: string; seconds: number }[];
  total: number;
  /** Currently selected category filter (highlighted row). */
  selected?: string | null;
  /** Click handler; passing a category toggles the filter, null clears it. */
  onSelect?: (category: string | null) => void;
}) {
  const denom = Math.max(1, total);
  const ICONS: Record<string, ReactNode> = {
    code: <Code2 size={15} />,
    browse: <Globe size={15} />,
    office: <FileText size={15} />,
    talk: <MessageCircle size={15} />,
    design: <Palette size={15} />,
    video: <Clapperboard size={15} />,
    game: <Gamepad2 size={15} />,
    other: <LayoutGrid size={15} />,
  };
  return (
    <ol className="fg-cat-list">
      {categories.map((cat, i) => (
        <li key={cat.category} className="fg-cat-item">
          <button
            type="button"
            className={`fg-cat-btn${selected === cat.category ? " selected" : ""}`}
            aria-pressed={selected === cat.category}
            data-tip={`只看 ${fgLabel(cat.category)} 的应用`}
            onClick={() =>
              onSelect?.(selected === cat.category ? null : cat.category)
            }
          >
            <span className="fg-rank-no">{i + 1}</span>
            <span
              className="fg-cat-icon"
              style={{ background: fgColor(cat.category) }}
            >
              {ICONS[cat.category] ?? ICONS.other}
            </span>
            <span className="fg-rank-meta">
              <b>{fgLabel(cat.category)}</b>
              <span className="fg-rank-track">
                <i
                  style={{
                    width: `${(cat.seconds / denom) * 100}%`,
                    background: fgColor(cat.category),
                  }}
                />
              </span>
            </span>
            <span className="fg-rank-secs">
              {Math.round((cat.seconds / denom) * 100)}%
              <small>{duration(cat.seconds)}</small>
            </span>
          </button>
        </li>
      ))}
    </ol>
  );
}

/** Year heatmap: 7 rows (weekday) x one column per week, 5 shade levels.
 *  Rendered as ONE CSS grid with column flow so every day is a grid item —
 *  no per-week wrapper, which previously stretched/collapsed into vertical
 *  bars whenever a column had fewer than 7 cells. */
/** 图例（少/多 + 空格底色 + 4 档彩色）：渲染在卡片标题行的操作区，
 *  不随热力图网格排版。 */
export function FgHeatLegend() {
  const shades = [
    "var(--heat-l1)",
    "var(--heat-l2)",
    "var(--heat-l3)",
    "var(--heat-l4)",
  ];
  return (
    <div className="fg-heat-legend" aria-label="热力图色阶">
      <span>少</span>
      <i className="blank" />
      {shades.map((c, i) => (
        <i key={i} style={{ background: c }} />
      ))}
      <span>多</span>
    </div>
  );
}

/** 年热力图（Hindsight 式骨架，clean-room 重写）：
 *  - 每列一周、列优先单一 grid，格子 1:1 正方形，minmax(0, 22px) 自适应；
 *  - months 行与 grid 共用同一份列模板，标签写在"该列含 1 号"的那列；
 *  - 分隔线不占宽度：画在格子右侧 3px 缝隙正中的伪元素上，跨月画实线。
 */
export function YearHeatmap({ days }: { days: ForegroundDay[] }) {
  const byDate = new Map(
    days.map((d) => [d.date, d.categories.reduce((s, c) => s + c.seconds, 0)]),
  );
  const max = Math.max(1, ...byDate.values());
  const year = days[0]?.date.slice(0, 4) ?? String(new Date().getFullYear());
  const start = new Date(`${year}-01-01T00:00:00`);
  const end = new Date(`${year}-12-31T00:00:00`);

  type Cell = { date: string; secs: number; level: number } | null;
  const cells: Cell[] = [];
  const lead = (start.getDay() + 6) % 7; // Monday = 0
  for (let i = 0; i < lead; i++) cells.push(null);
  for (let d = new Date(start); d <= end; d.setDate(d.getDate() + 1)) {
    const key = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
    const secs = byDate.get(key) ?? 0;
    const level = secs === 0 ? 0 : Math.min(4, Math.ceil((secs / max) * 4));
    cells.push({ date: key, secs, level });
  }
  while (cells.length % 7 !== 0) cells.push(null);
  const weeks: Cell[][] = [];
  for (let i = 0; i < cells.length; i += 7) weeks.push(cells.slice(i, i + 7));

  const MONTHS = [
    "1月",
    "2月",
    "3月",
    "4月",
    "5月",
    "6月",
    "7月",
    "8月",
    "9月",
    "10月",
    "11月",
    "12月",
  ];
  // 列头标签：该列里有"1 号"的那列写当月；首列不是 1 号开头时补首列月份。
  const monthCols: { month: number; col: number }[] = [];
  weeks.forEach((week, col) => {
    const hit = week.find((c) => c && c.date.endsWith("-01"));
    if (hit) monthCols.push({ month: Number(hit.date.slice(5, 7)) - 1, col });
  });
  const firstReal = weeks[0]?.find((c) => c);
  if (
    firstReal &&
    !firstReal.date.endsWith("-01") &&
    !monthCols.some((m) => m.col <= 2)
  ) {
    monthCols.unshift({
      month: Number(firstReal.date.slice(5, 7)) - 1,
      col: 0,
    });
  }
  // 右缝线：该格与右侧格子不同月。
  const monthLine = (col: number, row: number) =>
    weeks[col][row] &&
    weeks[col][row]!.date.slice(0, 7) !==
      weeks[col + 1]?.[row]?.date.slice(0, 7);
  // 下缝线：该格与下方格子不同月（同列内垂直边界，如 1/31 → 2/1）。
  const monthLineBelow = (col: number, row: number) =>
    !!weeks[col][row] &&
    !!weeks[col][row + 1] && // 最后一行下方无格：不画（否则整条底边冒出来）
    weeks[col][row]!.date.slice(0, 7) !== weeks[col][row + 1]!.date.slice(0, 7);

  const shades = [
    "",
    "var(--heat-l1)",
    "var(--heat-l2)",
    "var(--heat-l3)",
    "var(--heat-l4)",
  ];
  const cols = weeks.length;

  return (
    <div className="fg-heatmap">
      <div className="fg-heat-months" aria-hidden="true">
        {monthCols.map(({ month, col }) => (
          <span key={col} style={{ gridColumnStart: col + 1 }}>
            {MONTHS[month]}
          </span>
        ))}
      </div>
      <div className="fg-heat-weekdays" aria-hidden="true">
        <span>周一</span>
        <span>周四</span>
        <span>周日</span>
      </div>
      <div className="fg-heat-grid" style={{ ["--fg-heat-cols" as any]: cols }}>
        {weeks.flatMap((week, col) =>
          week.map((item, row) => (
            <span
              key={`${col}-${row}`}
              className={`fg-heat-cell${item ? "" : " blank"}`}
              style={{
                ...(item && item.level > 0
                  ? { backgroundColor: shades[item.level] }
                  : {}),
                ...(monthLine(col, row)
                  ? ({ "--heat-month-edge": "1" } as React.CSSProperties)
                  : {}),
                // 月份边界也发生在同一列内垂直方向（1/31 → 2/1 相邻两行），
                // 那条分割线画在该格下缝。
                ...(monthLineBelow(col, row)
                  ? ({ "--heat-month-bottom": "1" } as React.CSSProperties)
                  : {}),
              }}
              data-tip={
                item ? `${item.date} · ${duration(item.secs)}` : undefined
              }
            />
          )),
        )}
      </div>
    </div>
  );
}
