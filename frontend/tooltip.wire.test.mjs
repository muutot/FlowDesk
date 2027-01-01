import { describe, expect, it } from "vitest";
import fs from "node:fs";
import { readModuleSources } from "./sourceFiles.mjs";
import { appSource } from "./appSource.mjs";

const read = (path) => fs.readFileSync(new URL(path, import.meta.url), "utf8");

const css = read("./styles.css");
const tip = read("./tip.ts");
const components = readModuleSources(
  new URL("./components.tsx", import.meta.url),
);
// The archive tab is part of the todo views; a missing file must fail loudly
// rather than silently skipping its tooltip checks.
const archive = read("./TodoArchive.tsx");

const app = appSource;
const TODO_VIEWS = [
  "TodoWorkbench.tsx",
  "TodoPage.tsx",
  "TodoPageHeader.tsx",
  "TodoPageDialogs.tsx",
  "TodoListPanel.tsx",
  "TodoListTree.tsx",
  "TodoDetail.tsx",
  "TodoDetailFieldsTab.tsx",
  "TodoDetailSubsTab.tsx",
  "TodoDetailProgressTab.tsx",
  "TodoDetailMeetingsTab.tsx",
  "TodoMeetingPicker.tsx",
  "MeetingEditor.tsx",
  "MeetingEditorBasicsTab.tsx",
  "MeetingEditorLinksTab.tsx",
  "MeetingEditorSummaryTab.tsx",
  "MeetingEditorScheduleTab.tsx",
  "MeetingOccurrenceContext.tsx",
  "MeetingKindIcon.tsx",
  "MeetingTodoPicker.tsx",
  "TodoMeetings.tsx",
  "TodoCalendar.tsx",
  "TodoQuadrants.tsx",
  "TodoArchive.tsx",
  "TodoModal.tsx",
  "TodoDeleteDialog.tsx",
  "TodoListRow.tsx",
  "TodoCreateDialog.tsx",
  "TodoFilterDialog.tsx",
  "TodoReviewDialog.tsx",
];

const fgTipRule = () => {
  const rules = css.match(/^\.fg-tip\s*\{[^}]*\}/gm) ?? [];
  expect(rules).toHaveLength(1);
  return rules[0];
};

// 列出 JSX 里直接写在原生标签上的 title 属性（会变成浏览器原生气泡）。
// 组件属性（<Panel title="…">）不算；属性值里的 {...} 表达式和字符串跳过，
// 所以 `disabled={count > 1}` 或嵌套 JSX 既不会截断扫描也不会误报。
function intrinsicTitleTags(src) {
  const hits = [];
  const tag = /<([a-z][a-zA-Z0-9-]*)(?=[\s/>])/g;
  let m;
  while ((m = tag.exec(src))) {
    let i = tag.lastIndex;
    const stack = [];
    let quote = null;
    let text = "";
    for (; i < src.length; i++) {
      const ch = src[i];
      if (quote) {
        if (ch === "\\") {
          if (stack.length === 0) text += ch + (src[i + 1] ?? "");
          i++;
          continue;
        }
        if (quote === "`" && ch === "$" && src[i + 1] === "{") {
          stack.push("tpl");
          quote = null;
          i++;
          continue;
        }
        if (ch === quote) quote = null;
        if (stack.length === 0) text += ch;
        continue;
      }
      if (ch === '"' || ch === "'" || ch === "`") {
        quote = ch;
        if (stack.length === 0) text += ch;
        continue;
      }
      if (ch === "{") {
        stack.push("brace");
        continue;
      }
      if (ch === "}") {
        if (stack.pop() === "tpl") quote = "`";
        continue;
      }
      if (
        stack.length === 0 &&
        (ch === ">" || (ch === "/" && src[i + 1] === ">"))
      ) {
        break;
      }
      if (stack.length === 0) text += ch;
    }
    if (/(?<![-\w])title\s*=/.test(text)) {
      hits.push(`${m[0]} ${text.trim().slice(0, 80)}`);
    }
    tag.lastIndex = Math.max(tag.lastIndex, i);
  }
  return hits;
}

const APP_VIEWS = fs
  .readdirSync(new URL(".", import.meta.url))
  .filter((name) => name.endsWith(".tsx") && !name.endsWith(".test.tsx"))
  .sort();

describe("统一的自绘悬浮提示", () => {
  it("所有提示复用同一份 .fg-tip 卡片样式并支持多行换行", () => {
    const rule = fgTipRule();
    expect(rule).toMatch(/max-width:\s*300px/);
    expect(rule).toContain("line-height: 1.5");
    expect(rule).toContain("white-space: normal");
    expect(rule).toContain("overflow-wrap: anywhere");
  });

  it("应用启动时安装单例提示并监听悬停", () => {
    expect(app).toContain('from "./tip"');
    expect(app).toContain("installTip()");
    expect(tip).toContain(
      'document.addEventListener("mouseover", onOver, true)',
    );
  });

  it("指标说明改用共享 data-tip，不再自带一套悬浮样式", () => {
    expect(css).not.toContain(".metric-help-tip");
    expect(components).toContain('className="metric-help"');
    expect(components).toContain("data-tip={m.foot}");
    expect(components).not.toContain("metric-help-tip");
  });

  it("Panel 标题说明收进 info 按钮，由共享提示浮层展示", () => {
    expect(components).toContain(
      'className="panel-title-row" data-tip={hint || undefined}',
    );
    expect(components).toContain('className="panel-hint"');
    expect(components).toContain("aria-label={`${title}说明`}");
    // 两个帮助按钮都通过 showTipFor 在点击（含 pointerdown 隐藏后）重新弹出。
    expect(
      components.match(
        /onClick=\{\(event\) => showTipFor\(event\.currentTarget\)\}/g,
      ),
    ).toHaveLength(2);
    expect(css).toMatch(/\.panel-title-row\s*\{/);
    expect(css).toMatch(/\.panel-hint\s*\{/);
  });

  it("单例提示按内容测量宽高后再定位，并支持键盘聚焦、读屏描述与 Esc 关闭", () => {
    expect(tip).toContain('host.className = "fg-tip"');
    expect(tip).toContain('const TIP_ID = "fg-tip";');
    expect(tip).toContain("host.id = TIP_ID");
    expect(tip).toContain("el.offsetWidth");
    expect(tip).toContain("el.offsetHeight");
    expect(tip).toContain("const GAP = 8;");
    expect(tip).toContain("const VIEWPORT_MARGIN = 8;");
    expect(tip).toContain("above >= VIEWPORT_MARGIN");
    expect(tip).toContain("el.contains(next)");
    expect(tip).toContain('"input, textarea, select, [contenteditable]"');
    expect(tip).toContain('addEventListener("mouseout"');
    expect(tip).toContain('addEventListener("focusin"');
    expect(tip).toContain(":focus-visible");
    expect(tip).toContain('addEventListener("focusout"');
    expect(tip).toContain('addEventListener("pointerdown", hide, true)');
    expect(tip).toContain('addEventListener("keydown", onKeyDown, true)');
    expect(tip).toContain('event.key === "Escape"');
    expect(tip).toContain('addEventListener("scroll", onScroll, true)');
    // 弹出时把气泡登记为触发元素的读屏描述，隐藏时清理，且不覆盖已有描述。
    expect(tip).toContain('setAttribute("aria-describedby", TIP_ID)');
    expect(tip).toContain('removeAttribute("aria-describedby")');
    expect(tip).toContain('hasAttribute("aria-describedby")');
    expect(tip).toContain("export function showTipFor(");
    // 触发元素在 DOM 中移动后（如键盘重排）按新位置重新锚定聚焦提示。
    expect(tip).toContain("export function refreshTip(");
    expect(tip).toContain(
      'if (source !== "focus" || !activeAnchor?.isConnected) return;',
    );
    expect(tip).toContain("activeAnchor.getBoundingClientRect()");
    expect(components).toContain('className="fg-tip"');
    // 先清空坐标、写入文本并量出宽高，再夹取 x / 翻转上下位置，最后显示。
    const order = [
      'el.style.left = "0px"',
      "el.textContent = text",
      "el.offsetWidth",
      "Math.min(Math.max(rect.left + rect.width / 2, minX), maxX)",
      "below + height <= window.innerHeight - VIEWPORT_MARGIN",
      'el.dataset.visible = "1"',
    ].map((token) => tip.indexOf(token));
    expect(order.every((index) => index >= 0)).toBe(true);
    expect(order).toEqual([...order].sort((a, b) => a - b));
    // 隐藏时同时复位可见标记并解除读屏描述。
    expect(tip).toContain('host.dataset.visible = "0"');
    expect(tip).toContain("describe(null)");
    expect(tip).toContain('window.addEventListener("blur", hide)');
    expect(tip).toContain('window.addEventListener("resize", hide)');
  });

  it("悬停、聚焦与禁用控件下的提示状态互不误伤", () => {
    // 禁用的表单控件不派发鼠标事件（事件落到祖先上），改为按坐标命中它们的盒子。
    expect(tip).toContain("DISABLED_TIP_SELECTOR");
    expect(tip).toContain(":disabled");
    expect(tip).toContain("disabledTipAt(event.clientX, event.clientY)");
    expect(tip).toContain(
      'document.addEventListener("mousemove", onMove, true)',
    );
    // 只有同来源的提示会被对应的离开事件关闭：移开鼠标不关聚焦/点击提示，
    // Tab 移走焦点也不关仍悬停着的提示。
    expect(tip).toContain('if (source === "hover") hide()');
    expect(tip).toContain('if (source === "focus") return true;');
    // 聚焦到屏外控件触发的滚动只重新贴靠触发器，不隐藏聚焦提示。
    expect(tip).toContain("activeAnchor?.isConnected");
    expect(tip).toContain("activeAnchor.contains(active)");
    // 回车/空格会激活聚焦控件（可能移除它或打开遮罩），此时收起聚焦提示。
    expect(tip).toContain('event.key === "Enter"');
    expect(tip).toContain('event.key === " "');
  });

  it("禁用控件的提示命中优先 O(1) 且只在缓存失效时扫描 DOM", () => {
    expect(tip).toContain(
      "export function hitDisabledTip<T extends DisabledTipRect>(",
    );
    expect(tip).toContain("export type DisabledTipRect");
    expect(tip).toContain("document.elementFromPoint(x, y)");
    expect(tip).toContain("hitDisabledTip({ x, y }, entries)");
    expect(tip).toContain("disabledTipEntries()");
    expect(tip).toContain("if (entries.length === 0) return null;");
    const disabledAt =
      tip.match(/function disabledTipAt\([\s\S]*?\n\}/)?.[0] ?? "";
    expect(disabledAt).toContain("disabledTipEntries()");
    expect(disabledAt).toContain("elementFromPoint");
    expect(disabledAt).not.toContain("querySelectorAll");
    const onMoveBody = tip.match(/function onMove\([\s\S]*?\n\}/)?.[0] ?? "";
    expect(onMoveBody).not.toContain("querySelectorAll");
    // querySelectorAll 只出现在缓存刷新函数中。
    const entriesBody =
      tip.match(/function disabledTipEntries\([\s\S]*?\n\}/)?.[0] ?? "";
    expect(entriesBody).toContain("document.querySelectorAll<HTMLElement>(");
    expect(entriesBody).toContain("disabledTipsDirty");
    expect(tip.match(/document\.querySelectorAll/g)).toHaveLength(1);
    // 缓存按 pointerdown / scroll / resize / DOM 变化失效。
    expect(tip).toContain("function invalidateDisabledTips()");
    expect(tip).toContain(
      'document.addEventListener("pointerdown", invalidateDisabledTips, true)',
    );
    expect(tip).toContain(
      'window.addEventListener("resize", invalidateDisabledTips)',
    );
    expect(tip).toContain("new MutationObserver(invalidateDisabledTips)");
    expect(tip).toContain('attributeFilter: ["disabled", "data-tip"]');
    const onScrollBody =
      tip.match(/function onScroll\([\s\S]*?\n\}/)?.[0] ?? "";
    expect(onScrollBody).toContain("invalidateDisabledTips();");
  });

  it("点击打开的提示移焦后隐藏，隐藏后同一触发器移动可重新显示", () => {
    expect(tip).toContain("export function tipMoveNeedsSync(");
    expect(tip).toContain("export function tipHidesOnFocusOut(");
    expect(tip).toContain('return source === "click" && !relatedInsideAnchor;');
    expect(tip).toContain("function onFocusOut(event: FocusEvent)");
    expect(tip).toContain("tipHidesOnFocusOut(source, relatedInside)");
    expect(tip).toContain("activeAnchor.contains(next)");
    const hideBody =
      tip.match(/function hide\(\): void \{[\s\S]*?\n\}/)?.[0] ?? "";
    expect(hideBody).toContain("hovered = null;");
    expect(hideBody).toContain("describe(null)");
    expect(tip).toContain(
      '!tipMoveNeedsSync(target, source, host?.dataset.visible === "1", hovered)',
    );
    expect(tip).toContain("syncHover(target);");
  });

  it("Recharts 趋势图提示卡片与 .fg-tip 共用同一套表面语言", () => {
    expect(css).toMatch(
      /\.fg-tip-card\s*\{[^}]*border-radius:\s*var\(--radius-md\)/,
    );
    expect(css).toMatch(/\.fg-tip-card\s*\{[^}]*color:\s*var\(--muted\)/);
    expect(css).toMatch(/\.fg-tip-card\s*\{[^}]*line-height:\s*1\.5/);
    expect(css).toMatch(/\.fg-tip-card\s*\{[^}]*overflow-wrap:\s*anywhere/);
    expect(css).toMatch(/:root\[data-theme="light"\] \.fg-tip-card\s*\{/);
    expect(
      components.match(/wrapperClassName="fg-tip-card"/g) ?? [],
    ).toHaveLength(2);
    expect(components).toContain('background: "var(--tooltip)"');
    expect(components).toContain(
      'border: "1px solid rgb(var(--glass-edge-rgb) / var(--glass-edge-alpha))"',
    );
    expect(components).toContain("maxWidth: 300");
    expect(components).toContain('whiteSpace: "normal"');
    expect(components).not.toContain("borderRadius: 14");
  });

  it("共享卡片里的合计行使用达到对比度要求的 --muted", () => {
    const total = css.match(/\.fg-tip-total\s*\{[^}]*\}/)?.[0] ?? "";
    expect(total).toContain("color: var(--muted)");
  });

  it("柱图提示的横向夹取与 .fg-tip 最大宽度保持同步", () => {
    const maxWidth = Number(
      fgTipRule().match(/max-width:\s*(\d+)px/)?.[1] ?? NaN,
    );
    expect(maxWidth).toBeGreaterThan(0);
    // 卡片以 translateX(-50%) 居中：夹取半径 = 半宽 + 12px 视口边距。
    expect(components).toContain(`const tipEdge = ${maxWidth / 2 + 12};`);
    expect(components).toContain("window.innerWidth - tipEdge");
  });

  it("柱图提示的上下翻转按 .fg-tip 实际高度与顶部视口边距估算", () => {
    // 8px/10px 内边距 + 1px 边框 + 12px×1.5 文本 + 5px 标题/合计间距。
    expect(components).toContain("const tipH = 70 + rowCount * 21;");
    expect(components).toContain("const up = box.top - tipH - 14 >= 0;");
  });

  it("待办视图不再用原生 title 属性做悬浮提示", () => {
    for (const name of TODO_VIEWS) {
      expect(intrinsicTitleTags(read("./" + name)), name).toEqual([]);
    }
  });

  it("整个前端界面没有残留的原生 title 悬浮气泡", () => {
    // 扫描器自检：能识别常见写法的原生 title，且不把组件属性当成 DOM title。
    expect(
      intrinsicTitleTags(
        '<button disabled={n > 1} title="提示">x</button><Panel title="面板" />',
      ),
    ).toEqual(['<button disabled= title="提示"']);
    for (const name of APP_VIEWS) {
      expect(intrinsicTitleTags(read("./" + name)), name).toEqual([]);
    }
  });

  it("待办日历与归档的悬浮提示也走 data-tip", () => {
    const calendar = read("./TodoCalendar.tsx");
    expect(calendar).toContain('data-tip="移出今天，只清除计划日期"');
    expect(calendar).toContain("data-tip={`查看 ${day} 的待办`}");
    expect(archive).toContain('data-tip="恢复到待办清单"');
    expect(archive).toContain("data-tip={`原属于：${openParent.title}`}");
  });

  it("面板里的常显说明统一收进标题旁的信息按钮", () => {
    const noteBlocks = (src) =>
      [...src.matchAll(/<Note>([\s\S]*?)<\/Note>/g)].map((m) =>
        m[1].replace(/\s+/g, " ").trim(),
      );
    // 应用里剩下的常显 Note 只有随状态出现的浏览器预览提示和破坏性操作
    // 弹窗里的确认警告；其余静态说明都改为 Panel 的 hint 悬浮卡片。
    const appNotes = noteBlocks(app);
    expect(appNotes).toHaveLength(9);
    expect(appNotes.some((t) => t.includes("桌面端可用"))).toBe(true);
    expect(
      appNotes.some((t) => t.includes("修改采集排除列表需要在桌面端进行")),
    ).toBe(true);
    expect(
      appNotes.some((t) => t.includes("导入会用文件内容整体替换当前清单")),
    ).toBe(true);
    expect(appNotes.some((t) => t.includes("这会用上一次导入"))).toBe(true);
    expect(
      appNotes.some((t) => t.includes("导入将替换文件中所含日期的日统计")),
    ).toBe(true);
    expect(
      appNotes.some((t) =>
        t.includes("文件中没有的日期保持不变；晚于今天的记录会被忽略"),
      ),
    ).toBe(true);
    expect(appNotes.some((t) => t.includes("跨数据库并非单一事务"))).toBe(true);
    expect(
      appNotes.some((t) => t.includes("基础偏好已变更，请重启 FlowDesk")),
    ).toBe(true);
    expect(appNotes.some((t) => t.includes("旧版待办快照只包含待办清单"))).toBe(
      true,
    );
    const appHints = [
      "提醒按待办截止时间与会议开始时间计算；待办只填日期时算到当天 23:59，周期会议按每次发生时间提醒。已完成的待办与已结束的会议不提醒，重启后不再补发已错过的提醒。",
      "分钟活动明细保存在 activity.sqlite，仅本机存储，暂不参与原有 MongoDB 同步。恢复前会再次确认覆盖范围。",
      "活动明细仅保存在本机。若手动启用 MongoDB，日统计会按你的配置同步。",
      "被忽略应用在前台时，不统计键鼠输入与前台时长；网络流量按整机总量采集，不按应用区分。",
      "与等长前一时段按相对日序比较，零基期不显示增长百分比；超过一年的时段不对比前一时段，也不显示每日趋势图。",
      "旧数据库没有分钟明细，不能回填历史活跃时长。活跃秒数跨应用去重；速率是输入计数，不能等同于 WPM 或专注时长。",
      "完整热力页包含 F 区、导航/方向键、数字小键盘和鼠标全部热区；总览只保留主键盘与鼠标输入摘要。",
      "应用名称取自前台进程，不记录窗口标题。输入强度按应用内输入的活跃秒计算；活跃时长不等于应用运行时长。",
      "前台占用 = 应用处于焦点的时间，不要求有键鼠输入；空闲超过 3 分钟或系统睡眠不计入。与「应用洞察」页的输入活跃是两种口径，互不混用。仅记录进程名，不读取窗口标题。",
      "不显示归入内置「其它」（No Kind）分类的应用，可在「偏好设置 → 应用分类」中调整归类。",
      "按最近 ${current.activity.sessions.length} 段会话的输入活跃时长分组（完整时段共 ${number(current.activity.session_count)} 段）；会话跨度包含停顿，不作为专注时间。",
      "按本机时间统计最近 ${current.activity.sessions.length} 段会话的开始时段，用于观察开始工作的高频时段。",
      "连续 5 分钟无输入则划分为新会话。时间边界精确到分钟，活跃时长只累加有输入的秒；不将会话跨度当成专注时间。",
    ];
    for (const text of appHints) {
      const quoted = `hint="${text}"`;
      const template = "hint={`" + text + "`}";
      expect(app.includes(quoted) || app.includes(template), text).toBe(true);
    }
    expect(app.match(/hint=/g) ?? []).toHaveLength(appHints.length);

    const todoHints = [
      [
        "TodoArchive.tsx",
        "归档待办只在打开归档时读取，不会进入日常清单；移回已完成会放回「已完成」，恢复会重新回到待办清单，清空会先在本机保存快照。",
      ],
      [
        "TodoCalendar.tsx",
        "拖动顶层条目到其他日期可改期；格子按截止日期落位，没有截止日期的条目落在创建当天，方便回看“那天加了什么”。“加入今天”会把条目的计划日期设为当天并随条目保存，计划日期是今天的条目（含子项）显示在今天的格子里并排在最前，以淡紫色左侧标记区分，★ 为今日重点；已完成但仍计划在今天的条目留在「我的今天」里并显示删除线。其他日期按计划日期显示「当日计划」（淡紫色虚线，只读，已按截止或创建日期落在那天的条目仍可拖动，已完成的条目不可拖动）。点条目上的 × 或「移出今天」只清除计划日期，不改截止日期；从今天的格子拖到其他日期会在改期成功后同时移出“我的今天”。子项请在详情中改期，点击条目打开详情。",
      ],
      [
        "TodoMeetings.tsx",
        "点击会议可打开编辑弹窗；周期会议用蓝色、一次性会议用金色区分。每次会议的地点、备注、会议总结和关联待办分别保存、互不共享，主题、时间、提前提醒与周期规则作用于整个系列。弹窗里可以关联清单待办，待办详情也能查看和调整关联。会议只保存在本机 meetings.json，不进入键鼠统计与备份文件。",
      ],
      [
        "TodoListPanel.tsx",
        "待办只存本机 todos.json，不进入键鼠统计与备份文件；只记录你写的文字，绝不读取输入内容。",
      ],
    ];
    for (const [name, text] of todoHints) {
      const src = read("./" + name);
      expect(src, name).toContain(`hint="${text}"`);
      expect(noteBlocks(src), name).toEqual([]);
    }
    const quadrants = read("./TodoQuadrants.tsx");
    expect(quadrants).toContain("const QUADRANT_HINT =");
    expect(quadrants).toContain("priority >= 3");
    expect(quadrants).toContain("hint={QUADRANT_HINT}");
    expect(noteBlocks(quadrants)).toEqual([]);
    // 工作台的日期回拨提示是随状态出现的，保留为常显 Note。
    expect(
      noteBlocks(read("./TodoWorkbench.tsx")).some((t) =>
        t.includes("系统日期早于上次选择日期"),
      ),
    ).toBe(true);
  });
});
