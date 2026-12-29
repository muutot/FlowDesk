import { describe, expect, it } from "vitest";
import css from "./styles.css?raw";
import floatingCss from "./floating-panel.css?raw";

/**
 * 浅色模式的 --selected-* 曾被后段「活泼色板」块重新抄成深色主题的 #7dd3fc：
 * 浅蓝字压在浅蓝选中底上（对比度约 1.3:1），待办页签和主按钮几乎看不清。
 * 单测看不到层叠结果，这里按 CSS 级联（选择器优先级 + 源码顺序）解析出最终生效的
 * 变量值，锁住选中态文字与底色的对比度，防止再次被后段同名声明覆盖。
 */
type Theme = "light" | "dark";
type Rgba = { r: number; g: number; b: number; a: number };

const cleanCss = css.replace(/\/\*[\s\S]*?\*\//g, "");
const cleanFloatingCss = floatingCss.replace(/\/\*[\s\S]*?\*\//g, "");

function parseColor(value: string): Rgba {
  const text = value.trim();
  const hex = text.match(/^#([0-9a-fA-F]{6})$/);
  if (hex) {
    const n = parseInt(hex[1], 16);
    return { r: (n >> 16) & 255, g: (n >> 8) & 255, b: n & 255, a: 1 };
  }
  const fn = text.match(
    /^rgba?\(\s*([\d.]+)\s*,\s*([\d.]+)\s*,\s*([\d.]+)(?:\s*,\s*([\d.]+))?\s*\)$/,
  );
  if (!fn) throw new Error(`unsupported color: ${value}`);
  return {
    r: Number(fn[1]),
    g: Number(fn[2]),
    b: Number(fn[3]),
    a: fn[4] === undefined ? 1 : Number(fn[4]),
  };
}

/** Specificity of a `:root` / `:root[data-theme="…"]` selector list for the given theme, or -1 if it doesn't apply. */
function rootSpecificity(selectorList: string, theme: Theme): number {
  let best = -1;
  for (const raw of selectorList.split(",")) {
    const match = raw.trim().match(/^:root(?:\[data-theme="(light|dark)"\])?$/);
    if (!match) continue;
    const want = match[1] as Theme | undefined;
    if (want && want !== theme) continue;
    // :root[data-theme] (0,2,0) beats plain :root (0,1,0) regardless of order.
    best = Math.max(best, want ? 2 : 1);
  }
  return best;
}

function effectiveVar(theme: Theme, name: string): string {
  const pattern = new RegExp(`${name}\\s*:\\s*([^;]+);`);
  let winner = { specificity: -1, order: -1, value: "" };
  let order = 0;
  for (const block of cleanCss.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    const specificity = rootSpecificity(block[1], theme);
    if (specificity < 0) continue;
    const decl = block[2].match(pattern);
    if (!decl) continue;
    order += 1;
    if (
      specificity > winner.specificity ||
      (specificity === winner.specificity && order > winner.order)
    ) {
      winner = { specificity, order, value: decl[1].trim() };
    }
  }
  if (winner.specificity < 0) {
    throw new Error(`${name} is not defined for ${theme} theme`);
  }
  return winner.value;
}

function over(fg: Rgba, bg: Rgba): Rgba {
  return {
    r: fg.r * fg.a + bg.r * (1 - fg.a),
    g: fg.g * fg.a + bg.g * (1 - fg.a),
    b: fg.b * fg.a + bg.b * (1 - fg.a),
    a: 1,
  };
}

function luminance({ r, g, b }: Rgba): number {
  const linear = (v: number) => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
  };
  return 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
}

function contrast(a: Rgba, b: Rgba): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

// 页签条叠在面板玻璃上；浅色约 #f0f0ee，深色约 #2a2c2e。
const surfaces: Record<Theme, Rgba> = {
  light: { r: 240, g: 240, b: 238, a: 1 },
  dark: { r: 42, g: 44, b: 46, a: 1 },
};

describe("选中态文字对比度（--selected-*）", () => {
  it.each(["light", "dark"] as const)(
    "%s 主题下选中文字与选中底色对比度不低于 WCAG AA 4.5:1",
    (theme) => {
      const text = parseColor(effectiveVar(theme, "--selected-text"));
      const fill = parseColor(effectiveVar(theme, "--selected-bg"));
      expect(text.a).toBe(1);
      expect(
        contrast(text, over(fill, surfaces[theme])),
      ).toBeGreaterThanOrEqual(4.5);
    },
  );

  it("浅色主题的选中文字不再沿用深色主题的浅天蓝", () => {
    expect(effectiveVar("light", "--selected-text").toLowerCase()).not.toBe(
      effectiveVar("dark", "--selected-text").toLowerCase(),
    );
  });

  it("待办页签（复用 .settings-tabs）的选中文字与底色取自 --selected-*", () => {
    const rule =
      cleanCss.match(/\.settings-tabs button\.selected\s*\{([^}]*)\}/)?.[1] ??
      "";
    expect(rule).toContain("color: var(--selected-text)");
    expect(rule).toContain("background: var(--selected-bg)");
  });
});

/**
 * .danger-button 的基色 #e8b7a8 只适合深色面板；浅色模式曾直接沿用，
 * 浅橙红字压在浅灰底上（对比度约 1.1:1），待办详情的「删除」几乎看不见。
 * 这里分别锁住深色基色与浅色覆盖两套文字/底色组合。
 */
function ruleBodies(selector: RegExp): string[] {
  return [...cleanCss.matchAll(selector)].map((match) => match[1]);
}

function declaration(body: string, prop: string): string {
  const match = body.match(new RegExp(`(?:^|[;\\s])${prop}\\s*:\\s*([^;]+);`));
  if (!match) throw new Error(`${prop} is missing in: ${body}`);
  return match[1].trim();
}

describe("危险操作按钮（.danger-button）对比度", () => {
  const [base] = ruleBodies(/\.danger-button\s*\{([^}]*)\}/g);

  it("浅色主题有独立覆盖，深红文字压在浅红底上仍达到 4.5:1", () => {
    const [light] = ruleBodies(
      /:root\[data-theme="light"\]\s*\.danger-button\s*\{([^}]*)\}/g,
    );
    expect(light).toBeTruthy();
    const text = parseColor(declaration(light, "color"));
    const fill = parseColor(declaration(light, "background"));
    // 详情面板的浅色玻璃实测约 #cfd7db～#eef0f0，取较暗一端做保守校验。
    const panel: Rgba = { r: 207, g: 215, b: 219, a: 1 };
    expect(contrast(text, over(fill, panel))).toBeGreaterThanOrEqual(4.5);
  });

  it("深色主题基色在深色面板上依然达标", () => {
    const text = parseColor(declaration(base, "color"));
    const fill = parseColor(declaration(base, "background"));
    expect(contrast(text, over(fill, surfaces.dark))).toBeGreaterThanOrEqual(
      4.5,
    );
  });
});

/**
 * 浅色主题的高饱和 accent 直接当 12px 文字时只有 2.1-3.8:1。现在拆成两层：
 * --accent-* 只负责填充/边框/装饰，--accent-*-text（以及 --gold-text）负责文字与图标。
 * 这里同时锁住 token 本身对面板与着色底的对比度，以及关键元素确实引用了 text token。
 */
const accentPairs = [
  { name: "blue", accent: "--accent-blue", text: "--accent-blue-text" },
  { name: "mint", accent: "--accent-mint", text: "--accent-mint-text" },
  {
    name: "lavender",
    accent: "--accent-lavender",
    text: "--accent-lavender-text",
  },
  { name: "peach", accent: "--accent-peach", text: "--accent-peach-text" },
  { name: "rose", accent: "--accent-rose", text: "--accent-rose-text" },
  { name: "gold", accent: "--gold", text: "--gold-text" },
] as const;

const lightBackdrops: Rgba[] = [
  surfaces.light,
  // 主界面浅色面板常落在 #f4f3f1 附近；与 #f0f0ee 一起校验两端。
  { r: 244, g: 243, b: 241, a: 1 },
];

function selectorBody(source: string, selector: string, prop?: string): string {
  const pattern = selector
    .trim()
    .split(/\s+/)
    .map((part) => part.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"))
    .join("\\s*");
  const bodies = [
    ...source.matchAll(
      new RegExp(`(?:^|})\\s*${pattern}\\s*\\{([^}]*)\\}`, "g"),
    ),
  ].map((match) => match[1]);
  const candidates = prop
    ? bodies.filter((body) => new RegExp(`(?:^|[;\\s])${prop}\\s*:`).test(body))
    : bodies;
  if (!candidates.length) {
    throw new Error(
      `selector not found: ${selector}${prop ? ` (${prop})` : ""}`,
    );
  }
  return candidates[candidates.length - 1];
}

describe("强调色文字 token（--accent-*-text / --gold-text）对比度", () => {
  it.each(["light", "dark"] as const)(
    "%s 主题下所有文字 token 在面板与 10-22% 同色着色底上均 >= 4.5:1",
    (theme) => {
      const backdrops = theme === "light" ? lightBackdrops : [surfaces[theme]];
      for (const pair of accentPairs) {
        const text = effectiveVar(theme, pair.text);
        const accent = parseColor(effectiveVar(theme, pair.accent));
        expect(parseColor(text).a).toBe(1);
        for (const backdrop of backdrops) {
          for (const alpha of [0, 0.1, 0.12, 0.22]) {
            // Tint the surface with the decorative accent, matching chip / badge fills.
            const tinted = over({ ...accent, a: alpha }, backdrop);
            expect(
              contrast(parseColor(text), tinted),
              `${theme} ${pair.name} on ${alpha * 100}% tint`,
            ).toBeGreaterThanOrEqual(4.5);
          }
        }
      }
    },
  );

  it("浅色文字 token 已与装饰 accent 分离，避免再次直接复用亮色", () => {
    for (const pair of accentPairs) {
      expect(effectiveVar("light", pair.text).toLowerCase()).not.toBe(
        effectiveVar("light", pair.accent).toLowerCase(),
      );
    }
  });

  it("样式表中的前景色不再引用亮色 accent 或 --meeting-color", () => {
    const rawForeground =
      /(?:^|[;{}\s])color\s*:\s*var\(--(?:accent-(?:blue|mint|lavender|peach|rose)|gold|mint|blue|meeting-color)\s*\)/;
    expect(rawForeground.test(cleanCss)).toBe(false);
    expect(rawForeground.test(cleanFloatingCss)).toBe(false);
  });

  it("待办/日历/会议关键元素都引用 text token", () => {
    const src = cleanCss;
    const expectations: Array<[string, string]> = [
      [".todo-due.overdue", "var(--accent-rose-text)"],
      [".todo-due.today", "var(--accent-peach-text)"],
      [".todo-due.soon", "var(--accent-blue-text)"],
      [".todo-overview > div:nth-child(1) strong", "var(--accent-blue-text)"],
      [".todo-overview > div:nth-child(2) strong", "var(--accent-mint-text)"],
      [
        ".todo-overview > div:nth-child(3) strong",
        "var(--accent-lavender-text)",
      ],
      [".todo-overview > div:nth-child(4) strong", "var(--accent-peach-text)"],
      [".eyebrow", "var(--accent-blue-text)"],
      [".todo-quick-token", "var(--accent-blue-text)"],
      [".todo-review-selected", "var(--accent-mint-text)"],
      [".meeting-legend-item", "var(--meeting-text)"],
      [".meeting-chip-time", "var(--meeting-text)"],
      [".meeting-day-time small", "var(--meeting-text)"],
      [".meeting-repeat-summary", "var(--meeting-text)"],
      [".todo-stat-grid svg", "var(--accent-blue-text)"],
      [".todo-cal-focus", "var(--gold-text)"],
      [".todo-cal-myday", "var(--accent-lavender-text)"],
      [".todo-cal-history", "var(--accent-lavender-text)"],
      [".todo-cal-unplan-day", "var(--accent-lavender-text)"],
    ];
    for (const [selector, expected] of expectations) {
      expect(declaration(selectorBody(src, selector, "color"), "color")).toBe(
        expected,
      );
    }
    expect(
      declaration(
        selectorBody(src, ".todo-legend-spine", "background"),
        "background",
      ),
    ).toContain("var(--accent-lavender-text)");
    expect(
      declaration(
        selectorBody(src, ".meeting-kind-badge, .meeting-kind-pill", "color"),
        "color",
      ),
    ).toBe("var(--meeting-text)");
    expect(
      selectorBody(src, ".meeting-kind-recurring", "--meeting-text"),
    ).toContain("--meeting-text: var(--accent-blue-text)");
    expect(selectorBody(src, ".meeting-kind-once", "--meeting-text")).toContain(
      "--meeting-text: var(--gold-text)",
    );
    for (const selector of [
      ".todo-cal-chip, .todo-cal-day-card",
      ".todo-cal-chip.today, .todo-cal-day-card.today",
      ".todo-cal-chip.overdue, .todo-cal-day-card.overdue",
    ]) {
      expect(selectorBody(src, selector, "--meeting-text")).toContain(
        "--meeting-text:",
      );
    }
    for (const selector of [
      ".todo-legend-normal",
      ".todo-legend-today",
      ".todo-legend-overdue",
      ".todo-legend-myday",
      ".todo-legend-history",
      ".todo-legend-focus",
    ]) {
      expect(selectorBody(src, selector, "--meeting-text")).toContain(
        "--meeting-text:",
      );
    }
  });

  it("核心受影响的浅色文字在真实面板/着色底上达到正文 4.5:1", () => {
    const checks: Array<[string, string, Rgba]> = [
      [".todo-due.overdue", "--accent-rose-text", surfaces.light],
      [".todo-due.today", "--accent-peach-text", surfaces.light],
      [".todo-due.soon", "--accent-blue-text", surfaces.light],
      [
        ".todo-overview > div:nth-child(1) strong",
        "--accent-blue-text",
        surfaces.light,
      ],
      [
        ".todo-overview > div:nth-child(2) strong",
        "--accent-mint-text",
        surfaces.light,
      ],
      [
        ".todo-overview > div:nth-child(4) strong",
        "--accent-peach-text",
        surfaces.light,
      ],
      [".eyebrow", "--accent-blue-text", surfaces.light],
      [".todo-review-selected", "--accent-mint-text", surfaces.light],
    ];
    for (const [selector, tokenName, backdrop] of checks) {
      const body = selectorBody(cleanCss, selector, "color");
      expect(declaration(body, "color")).toBe(`var(${tokenName})`);
      const text = parseColor(effectiveVar("light", tokenName));
      expect(
        contrast(text, backdrop),
        `${selector} on light panel`,
      ).toBeGreaterThanOrEqual(4.5);
    }

    // 会议 chip 时间/图例：蓝/金文字压在对应 meeting-soft 着色底上。
    for (const [kind, tokenName] of [
      [".meeting-kind-recurring", "--accent-blue-text"],
      [".meeting-kind-once", "--gold-text"],
    ] as const) {
      const kindBody = selectorBody(cleanCss, kind, "--meeting-soft");
      const soft = parseColor(declaration(kindBody, "--meeting-soft"));
      const text = parseColor(effectiveVar("light", tokenName));
      expect(
        contrast(text, over(soft, lightBackdrops[1])),
        `${kind} meeting-soft`,
      ).toBeGreaterThanOrEqual(4.5);
    }

    // 待办日历优先级胶囊：真实 rgba 着色的 12% 底色。
    for (const [selector, tokenName] of [
      [".todo-cal-priority.p3", "--accent-rose-text"],
      [".todo-cal-priority.p2", "--accent-peach-text"],
      [".todo-cal-priority.p1", "--accent-blue-text"],
      [".todo-cal-focus", "--gold-text"],
      [".todo-cal-myday", "--accent-lavender-text"],
      [".todo-cal-unplan-day", "--accent-lavender-text"],
    ] as const) {
      const body = selectorBody(cleanCss, selector, "color");
      expect(declaration(body, "color")).toBe(`var(${tokenName})`);
      const fill = parseColor(declaration(body, "background"));
      const text = parseColor(effectiveVar("light", tokenName));
      expect(
        contrast(text, over(fill, surfaces.light)),
        `${selector} tinted pill`,
      ).toBeGreaterThanOrEqual(4.5);
    }
  });

  it("我的今天用左侧强调条和浅紫渐变代替额外描边，两种主题下与条目底色对比度 >= 3:1", () => {
    const spine = selectorBody(
      cleanCss,
      ".todo-cal-chip.my-day, .todo-cal-day-card.my-day",
      "border-left-color",
    );
    expect(declaration(spine, "border-left-color")).toBe(
      "var(--accent-lavender-text)",
    );
    expect(declaration(spine, "background-image")).toContain(
      "rgba(167,139,250",
    );
    expect(spine).not.toContain("outline");
    const soft = parseColor(
      declaration(
        selectorBody(
          cleanCss,
          ".todo-cal-chip, .todo-cal-day-card",
          "--meeting-soft",
        ),
        "--meeting-soft",
      ),
    );
    for (const theme of ["light", "dark"] as const) {
      const spineColor = parseColor(
        effectiveVar(theme, "--accent-lavender-text"),
      );
      expect(
        contrast(spineColor, over(soft, surfaces[theme])),
        `${theme} My Today spine`,
      ).toBeGreaterThanOrEqual(3);
    }
  });

  it("当日计划历史用虚线淡紫强调条标记，和我的今天共用可读的淡紫文字", () => {
    const history = selectorBody(
      cleanCss,
      ".todo-cal-chip.planned-history, .todo-cal-day-card.planned-history",
      "border-left-color",
    );
    expect(declaration(history, "border-left-color")).toBe(
      "var(--accent-lavender-text)",
    );
    expect(declaration(history, "border-left-style")).toBe("dashed");
    expect(history).not.toContain("outline");
    const legendSwatch = selectorBody(
      cleanCss,
      ".todo-legend-spine.history",
      "border-left",
    );
    expect(declaration(legendSwatch, "border-left")).toContain(
      "dashed var(--accent-lavender-text)",
    );
    expect(
      selectorBody(cleanCss, ".todo-legend-history", "--meeting-text"),
    ).toContain("--meeting-text: var(--accent-lavender-text)");
  });

  it("我的今天渐变在 12px 时间/状态文字处仍保持两种主题 4.5:1", () => {
    const rest = declaration(
      selectorBody(
        cleanCss,
        ".todo-cal-chip.my-day, .todo-cal-day-card.my-day",
        "background-image",
      ),
      "background-image",
    );
    const hover = declaration(
      selectorBody(
        cleanCss,
        ".todo-cal-chip.my-day:hover, .todo-cal-day-card.my-day:hover",
        "background-image",
      ),
      "background-image",
    );
    // 浅紫叠加在强调条旁的 18px 内落下，文字区域不再加深。
    expect(rest).toContain("rgba(167,139,250,.22) 0");
    expect(rest).toContain("rgba(167,139,250,.08) 18px");
    expect(hover).toContain("rgba(167,139,250,.28) 0");
    expect(hover).toContain("rgba(167,139,250,.10) 18px");
    // 渐变起点在边框内侧：日视图卡片状态文字距起点约 12px，悬停叠加约 0.16，
    // 底色仍为 soft；周/月 chip 的时间文字距起点约 18–20px，悬停叠加约 0.10，
    // 底色为 strong。按这两处上限分别校验，均不低于 4.5:1。
    const washes: Array<[string, Rgba]> = [
      ["soft", { r: 167, g: 139, b: 250, a: 0.16 }],
      ["strong", { r: 167, g: 139, b: 250, a: 0.1 }],
    ];
    for (const theme of ["light", "dark"] as const) {
      for (const [selector, token] of [
        [".todo-cal-chip, .todo-cal-day-card", "--accent-blue-text"],
        [
          ".todo-cal-chip.today, .todo-cal-day-card.today",
          "--accent-peach-text",
        ],
        [
          ".todo-cal-chip.overdue, .todo-cal-day-card.overdue",
          "--accent-rose-text",
        ],
      ] as const) {
        const body = selectorBody(cleanCss, selector, "--meeting-soft");
        const fills: Record<string, Rgba> = {
          soft: parseColor(declaration(body, "--meeting-soft")),
          strong: parseColor(declaration(body, "--meeting-strong")),
        };
        const text = parseColor(effectiveVar(theme, token));
        for (const [fillName, wash] of washes) {
          expect(
            contrast(text, over(wash, over(fills[fillName], surfaces[theme]))),
            `${theme} ${selector} ${fillName}`,
          ).toBeGreaterThanOrEqual(4.5);
        }
      }
    }
  });

  it("清单「加入今天」按下态在两种主题下清晰可辨", () => {
    const toggle = selectorBody(
      cleanCss,
      '.todo-actions button.todo-my-day-toggle[aria-pressed="true"]',
      "color",
    );
    expect(declaration(toggle, "color")).toBe("var(--accent-lavender-text)");
    const toggleFill = parseColor(declaration(toggle, "background"));
    for (const theme of ["light", "dark"] as const) {
      const ink = parseColor(effectiveVar(theme, "--accent-lavender-text"));
      expect(
        contrast(ink, over(toggleFill, surfaces[theme])),
        `${theme} My Today toggle`,
      ).toBeGreaterThanOrEqual(3);
    }
  });

  it("浮动面板 capture 模式提示在浅色底上达到 4.5:1", () => {
    const capture = selectorBody(
      cleanFloatingCss,
      ".capture-mode-notice",
      "color",
    );
    expect(declaration(capture, "color")).toBe("var(--accent-peach-text)");
    const fill = parseColor(declaration(capture, "background"));
    const text = parseColor(effectiveVar("light", "--accent-peach-text"));
    // floating-panel 浅色渐变最亮端约 #f3f2f0。
    const panel: Rgba = { r: 243, g: 242, b: 240, a: 1 };
    expect(contrast(text, over(fill, panel))).toBeGreaterThanOrEqual(4.5);
  });
});
