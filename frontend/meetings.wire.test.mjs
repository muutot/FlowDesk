import { describe, expect, it } from "vitest";
import fs from "node:fs";
import { readRustModule, readRustTree } from "./rustModule.mjs";
import { readModuleSources } from "./sourceFiles.mjs";
import { todoPageSource } from "./todoPageSource.mjs";
import { todoDetailSource } from "./todoDetailSource.mjs";
import { todoMeetingsSource } from "./todoMeetingsSource.mjs";

const read = (path) => fs.readFileSync(new URL(path, import.meta.url), "utf8");

const page = todoPageSource;
const component = todoMeetingsSource;
const calendar = read("./TodoCalendar.tsx");
const service = readModuleSources(new URL("./service.ts", import.meta.url));
const types = read("./types.ts");
const meetings = readModuleSources(new URL("./meetings.ts", import.meta.url));
const todosTs = readModuleSources(new URL("./todos.ts", import.meta.url));
const dateTimeFields = read("./DateTimeFields.tsx");
const css = read("./styles.css");
const mainRs = readRustTree(new URL("../src-tauri/src/", import.meta.url));
const meetingRs = readRustModule(
  new URL("../todo/src/meeting.rs", import.meta.url),
);

describe("会议页签与日历视图接线", () => {
  it("在「清单」后增加第五个「会议」页签并加载会议数据", () => {
    expect(page).toMatch(
      /type TodoTab =\s*\|?\s*"workbench"\s*\|\s*"calendar"\s*\|\s*"quadrants"\s*\|\s*"list"\s*\|\s*"archive"\s*\|\s*"meetings";/,
    );
    expect(page).toContain('{ key: "archive", label: "归档", icon: Archive }');
    expect(page).toContain(
      '{ key: "meetings", label: "会议", icon: UsersRound }',
    );
    expect(page.indexOf('label: "清单"')).toBeLessThan(
      page.indexOf('label: "归档"'),
    );
    expect(page.indexOf('label: "归档"')).toBeLessThan(
      page.indexOf('label: "会议"'),
    );
    expect(page).toContain('from "./TodoMeetings"');
    expect(page).toContain("service.listMeetings()");
    expect(page).toContain("<TodoMeetings");
    expect(page).toContain("meetings={meetings}");
    expect(page).toContain("todos={items}");
    expect(page).toContain("onChanged={refreshCurrent}");
  });

  it("会议页是日/周/月日历，右上角提供「增加会议」", () => {
    expect(component).toContain('title="会议日历"');
    expect(component).toContain("MEETING_CALENDAR_SCALES.map");
    expect(component).toContain("meetingCalendarWindow(scale, anchor)");
    expect(component).toContain("meetingMonthGrid(anchor)");
    expect(component).toContain("shiftMeetingAnchor(scale, anchor, -1)");
    expect(component).toContain("shiftMeetingAnchor(scale, anchor, 1)");
    expect(component).toContain('title="会议日历"');
    expect(component).toContain("增加会议");
    expect(component).toContain("openCreate");
    expect(component).toContain("meeting-day-view");
    expect(component).toContain("meeting-week-grid");
    expect(component).toContain("meeting-month-view");
  });

  it("日历与会议周视图都改为四列：周一单列，其余两天一列", () => {
    expect(component).toContain("calendarWeekColumns(start)");
    expect(component).toContain("meeting-week-pair");
    expect(component).toContain("data-week-column={columnIndex}");
    expect(calendar).toContain("calendarWeekColumns(start)");
    expect(calendar).toContain("meeting-week-pair");
    expect(calendar).toContain("data-week-column={columnIndex}");
    expect(css).toMatch(
      /\.meeting-week-grid \{[^}]*grid-template-columns: repeat\(4, minmax\(0, 1fr\)\)/,
    );
    expect(css).toContain(".meeting-week-pair {");
  });

  it("月视图 chip 按单元格容器宽度分档，待办与会议共用同一套预算", () => {
    expect(component).toContain("todo-month-cell meeting-month-cell");
    expect(calendar).toContain("todo-month-cell meeting-month-cell");
    expect(component).toContain("meeting-chip-time");
    expect(calendar).toContain("meeting-chip-time");
    expect(css).toContain("container-name: month-cell");
    expect(css).toContain("@container month-cell (max-width: 120px)");
    expect(css).toContain(
      ".meeting-month-cell .meeting-chip-time { display: none; }",
    );
  });

  it("待办日历接入会议日历的视图外观并保留待办交互", () => {
    expect(calendar).toContain('title="待办日历"');
    expect(calendar).toContain('eyebrow="CALENDAR"');
    expect(calendar).toContain("meeting-calendar-panel todo-calendar-panel");
    expect(calendar).toContain("meeting-calendar-bar");
    expect(calendar).toContain("meeting-event-chip todo-cal-chip");
    expect(calendar).toContain("meeting-day-card todo-cal-day-card");
    expect(calendar).toContain("meeting-week-grid todo-cal-week-grid");
    expect(calendar).toContain("todo-month-grid meeting-month-grid");
    expect(calendar).toContain("todo-calendar-legend");
    expect(calendar).toContain("onClick={() => onOpen(item)}");
    expect(calendar).toContain("onDrop={(e) => onDropDay(day, e)}");
    expect(css).toContain(".todo-cal-chip,");
    expect(css).toContain(".todo-cal-day-card");
    expect(css).toContain(".todo-legend-overdue");
  });

  it("待办日历日视图卡片不把截止标签单独占一行", () => {
    // 左栏已显示时间与状态（今天/逾期/已完成/无截止），卡片正文不再重复一行。
    expect(calendar).not.toContain("meeting-day-meta");
    expect(calendar).not.toContain("未设截止日期");
    expect(calendar).toContain(
      'data-tip={`${item.title}${item.due_date ? " · " + formatDueLabel(item) : ""}${historical ? " · 当日计划" : ""}`}',
    );
  });

  it("待办日历已移除无用的日程尺度", () => {
    expect(todosTs).toContain('CalendarScale = "day" | "week" | "month"');
    expect(todosTs).not.toContain('"agenda"');
    expect(calendar).not.toContain("agenda");
    expect(calendar).not.toContain('title="日程"');
    expect(css).not.toContain(".todo-agenda-");
  });

  it("用蓝色周期会议与金色一次性会议区分，并提供文字图例", () => {
    expect(meetings).toContain(
      'return meeting.repeat === "none" ? "once" : "recurring"',
    );
    expect(meetings).toContain(
      'return kind === "recurring" ? "周期会议" : "一次性会议"',
    );
    expect(component).toContain("meeting-kind-");
    expect(component).toContain("meeting-kind-recurring");
    expect(component).toContain("meeting-kind-once");
    expect(component).toContain("周期会议");
    expect(component).toContain("一次性会议");
    expect(component).toContain('aria-label="会议类型图例"');
    expect(css).toContain(".meeting-kind-recurring {");
    expect(css).toContain(".meeting-kind-once {");
    expect(css).toContain("--meeting-color: var(--accent-blue);");
    expect(css).toContain("--meeting-color: var(--gold);");
    expect(css).toContain(':root[data-theme="light"] .meeting-kind-once');
  });

  it("点击日历中的会议打开编辑弹窗，弹窗支持周期设置与删除确认", () => {
    expect(component).toContain(
      "onClick={() => openEdit(entry.meeting, entry.occurrence.date)}",
    );
    expect(component).toContain("data-meeting-date={entry.occurrence.date}");
    expect(component).toContain('mode: "edit"');
    expect(component).toContain("occurrenceDate: string");
    expect(component).toContain("createPortal(");
    expect(component).toContain('role="dialog"');
    expect(component).toContain("data-popup-host");
    expect(component).toContain(
      'className="todo-detail-panel meeting-editor-panel"',
    );
    expect(component).toContain("编辑会议");
    expect(component).toContain("保存修改");
    expect(component).toContain("删除会议");
    expect(component).toContain("确认删除会议");
    expect(component).toContain("整个周期会议系列");
    expect(component).toContain("MEETING_REPEAT_OPTIONS.map");
    expect(component).toContain("MEETING_WEEKDAYS.map");
    expect(component).toContain('aria-label="重复规则"');
    expect(component).toContain('aria-label="每周重复日期"');
    expect(component).toContain('aria-label="重复间隔"');
    expect(component).toContain('ariaLabel="结束日期"');
    expect(component).toContain("draftToMeetingInput(draft)");
    expect(component).toContain("service.createMeeting");
    expect(component).toContain("service.updateMeeting");
    expect(component).toContain("service.deleteMeeting");
  });

  it("会议编辑弹窗按基本信息/关联待办/会议总结/周期与预览分页签", () => {
    expect(component).toContain("MEETING_EDITOR_TABS.map");
    expect(component).toContain('aria-label="会议编辑分组"');
    expect(component).toContain('role="tablist"');
    expect(component).toContain('role="tab"');
    expect(component).toContain("aria-selected={selected}");
    expect(component).toContain(
      "aria-controls={`${tabBaseId}-${entry.value}-panel`}",
    );
    expect(component).toContain("onTabKeyDown");
    expect(component).toContain('{tab === "basic" && (');
    expect(component).toContain('{tab === "links" && (');
    expect(component).toContain('{tab === "summary" && (');
    expect(component).toContain('{tab === "schedule" && (');
    expect(component).toContain('{ value: "summary", label: "会议总结" }');
    expect(component).toContain('aria-label="会议总结"');
    expect(component).toContain("meeting-summary-input");
    expect(component).toContain("MEETING_SUMMARY_MAX");
    expect(component).toContain("会议总结只保存在");
    expect(component).toContain('role="tabpanel"');
    expect(component).toContain("基本信息");
    expect(component).toContain("周期与预览");
    expect(component).toContain("meetingErrorTab(result.error)");
    expect(component).toContain(
      'if (message.includes("总结")) return "summary";',
    );
    expect(css).toContain(".meeting-editor-tabs {");
    expect(css).toContain(".meeting-editor-tab-panel {");
    expect(css).toContain(".meeting-occurrence-chip {");
    expect(css).toContain(".meeting-occurrence-warn {");
    expect(css).toContain(".todo-field textarea.meeting-summary-input {");
  });

  it("周期会议编辑弹窗展示单次上下文与提醒，并为每段日程分别保存内容", () => {
    expect(component).toContain("meeting-editor-head");
    expect(component).toContain("meeting-occurrence-chip");
    expect(component).toContain("meeting-occurrence-notes");
    expect(component).toContain("本次：");
    expect(component).toContain("首次会议：");
    expect(component).toContain("不会与其他周期共享");
    expect(component).toContain(
      "const [occurrenceHintOpen, setOccurrenceHintOpen] = useState(false);",
    );
    expect(component).toContain('className="meeting-occurrence-help"');
    expect(component).toContain('aria-label="修改范围说明"');
    expect(component).toContain("aria-expanded={occurrenceHintOpen}");
    expect(component).toContain("setOccurrenceHintOpen((open) => !open)");
    expect(component).toContain("{occurrenceHintOpen && (");
    expect(component).toContain("地点（仅本次，可选）");
    expect(component).toContain("备注（仅本次，可选）");
    expect(component).toContain("会议总结（仅本次）");
    expect(component).toContain("editedOccurrenceMissing");
    expect(component).toContain("orphanedDates");
    expect(component).toContain("collapseDroppedDates");
    expect(component).toContain("isMeetingOccurrenceDate(preview.spec");
    expect(component).toContain(
      "meetingOccurrenceData(entry.meeting, entry.occurrence.date)",
    );
    expect(component).toContain("已填写会议总结");
    expect(component).toContain("meeting-day-summary");
    expect(component).toContain(
      "meetingToDraft(editor.meeting, editor.occurrenceDate)",
    );
    expect(component).toContain(
      "edit-${editor.meeting.id}-${editor.occurrenceDate}",
    );
    expect(component).toContain('summary: ""');
  });

  it("会议日期时间精确到分钟，保留待办原有的秒级输入", () => {
    expect(dateTimeFields).toContain("showSeconds = true");
    expect(dateTimeFields).toContain("showSeconds?: boolean;");
    expect(component).toContain("showSeconds={false}");
    expect(dateTimeFields).toMatch(
      /showSeconds\s*\?\s*\(\["时", "分", "秒"\] as const\)/,
    );
  });

  it("非桌面端禁用会议写入，不使用轮询定时器", () => {
    expect(component).toContain(
      "const editable = service.desktop || service.todosDemo;",
    );
    expect(component).toContain("disabled={!editable}");
    expect(service).toContain(
      'if (!desktop) throw new Error("仅桌面端可保存会议");',
    );
    expect(component).not.toContain("setInterval");
    expect(component).not.toContain("setTimeout");
  });

  it("弹窗预览优先显示接下来/进行中的会议，并标出已结束周期", () => {
    expect(component).toContain("upcomingMeetingOccurrences(spec, baseNow, 3)");
    expect(component).toContain('"接下来的会议"');
    expect(component).toContain('"周期已结束"');
    expect(component).toContain('"会议时间（已结束）"');
    expect(component).toContain('role="group" aria-label="开始日期与时间"');
  });
});

describe("会议持久化与 IPC 接线", () => {
  it("前端 service 调用四个会议 IPC，并在浏览器演示里用内存数据", () => {
    expect(service).toContain(
      "export async function listMeetings(): Promise<MeetingItem[]>",
    );
    expect(service).toContain(
      "export async function createMeeting(input: MeetingInput): Promise<MeetingItem>",
    );
    expect(service).toContain("export async function updateMeeting(");
    expect(service).toContain(
      "export async function deleteMeeting(id: string): Promise<number>",
    );
    expect(service).toContain('invoke<MeetingItem[]>("list_meetings")');
    expect(service).toContain(
      'invoke<MeetingItem>("create_meeting", { input })',
    );
    expect(service).toContain(
      'invoke<MeetingItem>("update_meeting", { id, input })',
    );
    expect(service).toContain('invoke<number>("delete_meeting", { id })');
    expect(service).toContain("function demoMeetingFixtures()");
    expect(service).toContain('title: "项目周会"');
    expect(service).toContain('repeat: "weekly"');
    expect(service).toContain('title: "需求评审"');
    expect(service).toContain('repeat: "none"');
    expect(service).toContain("todosDemoNow()");
    expect(service).toContain(
      "function demoMeetingFields(input: MeetingInput)",
    );
    expect(service).toContain(
      "function sortDemoMeetings(items: MeetingItem[]): MeetingItem[]",
    );
    expect(service).toContain(
      "demoMeetings = sortDemoMeetings([...demoMeetingFixtures(), item]);",
    );
  });

  it("类型与后端字段一致", () => {
    expect(types).toContain(
      'export type MeetingRepeat = "none" | "daily" | "weekly" | "monthly";',
    );
    expect(types).toContain("export type MeetingOccurrenceData = {");
    expect(types).toContain("export type MeetingOccurrenceInput = {");
    expect(types).toContain("export type MeetingItem = {");
    expect(types).toContain("export type MeetingInput = {");
    expect(types).toContain("repeat_weekdays: number[]");
    expect(types).toContain("repeat_until: string | null");
    expect(types).toContain(
      "occurrences: Record<string, MeetingOccurrenceData>",
    );
    expect(types).toContain("occurrence_date?: string | null");
    expect(types).toContain("occurrence?: MeetingOccurrenceInput");
    expect(types).toContain("summary: string");
    expect(types).toContain("todo_ids: string[]");
    expect(types).toContain("todo_ids?: string[]");
    expect(types).toContain("reminder_lead_seconds: number | null;");
    expect(types).toContain("reminder_lead_seconds?: number | null;");
    // 会议系列本身不再有顶层地点/备注/待办关联字段。
    const meetingItemType =
      types.match(/export type MeetingItem = \{([\s\S]*?)\n\};/)?.[1] ?? "";
    expect(meetingItemType).toContain("occurrences:");
    expect(meetingItemType).not.toMatch(/\blocation\s*:/);
    expect(meetingItemType).not.toMatch(/\bnotes\s*:/);
    expect(meetingItemType).not.toMatch(/\btodo_ids\s*:/);
  });

  it("Rust 命令已注册，会议单独存于 meetings.json 且带只读保护", () => {
    expect(mainRs).toContain(
      "use flowdesk::meeting::{MeetingInput, MeetingItem, MeetingStore};",
    );
    expect(mainRs).toContain("fn list_meetings(");
    expect(mainRs).toContain("fn create_meeting(");
    expect(mainRs).toContain("fn update_meeting(");
    expect(mainRs).toContain("fn delete_meeting(");
    expect(mainRs).toContain("list_meetings,");
    expect(mainRs).toContain("create_meeting,");
    expect(mainRs).toContain("update_meeting,");
    expect(mainRs).toContain("delete_meeting,");
    expect(mainRs).toContain('rt.data_dir.join("meetings.json")');
    expect(mainRs).toContain("MeetingStore::load(meeting_file)");
    expect(meetingRs).toContain("pub const MEETING_SCHEMA_VERSION: u32 = 4;");
    expect(meetingRs).toContain("pub const MAX_MEETINGS: usize = 500;");
    expect(meetingRs).toContain("pub const MAX_LINKED_TODOS: usize = 50;");
    expect(meetingRs).toContain("pub const MAX_SUMMARY_CHARS: usize = 10000;");
    expect(meetingRs).toContain(
      "pub const MAX_OCCURRENCE_RECORDS: usize = 1000;",
    );
    expect(meetingRs).toContain("pub struct MeetingOccurrenceData");
    expect(meetingRs).toContain("pub struct MeetingOccurrenceInput");
    expect(meetingRs).toContain(
      "pub occurrences: BTreeMap<String, MeetingOccurrenceData>",
    );
    expect(meetingRs).toContain("pub todo_ids: Vec<String>");
    // MeetingItem 不再包含顶层 location / notes / todo_ids。
    const meetingItemStruct =
      meetingRs.match(/pub struct MeetingItem \{([\s\S]*?)\n\}/)?.[1] ?? "";
    expect(meetingItemStruct).toContain("pub occurrences:");
    expect(meetingItemStruct).toContain(
      "pub reminder_lead_seconds: Option<u32>,",
    );
    expect(meetingItemStruct).not.toMatch(/\bpub location\s*:/);
    expect(meetingItemStruct).not.toMatch(/\bpub notes\s*:/);
    expect(meetingItemStruct).not.toMatch(/\bpub todo_ids\s*:/);
    expect(meetingRs).toContain("ERR_READ_ONLY");
    expect(meetingRs).toContain("已暂停写入以保护原文件");
    expect(meetingRs).toContain("每周重复至少选择一天");
    expect(meetingRs).toContain("结束日期前没有符合条件的会议日期");
    expect(meetingRs).toContain("mod tests");
  });

  it("会议样式覆盖日历、弹窗、周期控件与浅色主题", () => {
    expect(css).toContain(".meeting-add-button {");
    expect(css).toContain(".meeting-legend {");
    expect(css).toContain(".meeting-event-chip {");
    expect(css).toContain(".meeting-week-grid {");
    expect(css).toContain(".meeting-month-cell {");
    expect(css).toContain(".meeting-day-card {");
    expect(css).toContain(".meeting-day-summary {");
    expect(css).toContain(".meeting-repeat-card {");
    expect(css).toContain(".meeting-weekdays {");
    expect(css).toContain(".meeting-preview {");
    expect(css).toContain(".meeting-delete-confirm {");
    expect(css).toContain(".meeting-link-card {");
    expect(css).toContain(".meeting-link-row.selected {");
    expect(css).toContain(".meeting-editor-tabs {");
    expect(css).toContain(".meeting-editor-head {");
    expect(css).toContain(".meeting-occurrence-chip {");
    expect(css).toContain(".meeting-occurrence-chip-text {");
    expect(css).toContain(".meeting-occurrence-help {");
    expect(css).toContain(".meeting-occurrence-help:focus-visible {");
    expect(css).toContain(".meeting-occurrence-notes {");
    expect(css).toContain(".meeting-occurrence-hint {");
    expect(css).toContain(".meeting-occurrence-warn {");
    expect(css).toContain(".meeting-summary-input {");
    expect(css).toContain(".meeting-orphan-tag {");
    expect(css).toContain(".meeting-link-dialog {");
    expect(css).toContain(".meeting-link-row-meta {");
    expect(css).toContain("@media (prefers-reduced-motion: reduce)");
  });

  it("关联选择弹窗的列表滚动时行高不被压缩，内容不溢出边框", () => {
    // .meeting-link-list 限高滚动；行默认 flex-shrink:1 且 min-height 只有 42px，
    // 会被压扁导致标题/标签盖住边框和下一行。行必须保持自身内容高度。
    const row = css.match(/\.meeting-link-row \{([^}]*)\}/)?.[1] ?? "";
    expect(row).toContain("flex: 0 0 auto");
  });

  it("关联选择弹窗的复选框使用玻璃风格自绘样式而非原生控件", () => {
    const input = css.match(/\.meeting-link-row input \{([^}]*)\}/)?.[1] ?? "";
    expect(input).toContain("appearance: none");
    expect(input).toContain("width: 18px");
    expect(input).toContain("min-height: 18px"); // 覆盖全局 input 的 min-height: 42px
    expect(input).toContain("border-radius: var(--radius-xs)");
    expect(css).toContain(".meeting-link-row input:checked {");
    expect(css).toMatch(
      /\.meeting-link-row input:checked \{[^}]*background-image:\s*url\("data:image\/svg\+xml/,
    );
    expect(css).toMatch(
      /:root\[data-theme="light"\] \.meeting-link-row input:not\(:checked\)/,
    );
  });
});

describe("待办与会议双向关联", () => {
  const detail = todoDetailSource;

  it("会议编辑弹窗只列已关联待办，并通过搜索弹窗添加关联", () => {
    expect(component).toContain("todos: TodoItem[]");
    expect(component).toContain("todos={mergedTodos}");
    expect(component).toContain(".getTodoSubtrees(missing)");
    expect(component).toContain('className="meeting-link-card"');
    expect(component).toContain("关联清单事项");
    expect(component).toContain("linkedTodos.map(");
    expect(component).toContain("添加关联");
    expect(component).toContain('className="meeting-link-overlay"');
    expect(component).toContain('aria-label="添加关联待办"');
    expect(component).toContain("todoPickerOpen");
    expect(component).toContain("linkableTodos");
    expect(component).toContain("todoSelected");
    expect(component).toContain('aria-label="搜索关联待办"');
    expect(component).toContain('aria-label="选择关联待办"');
    expect(component).toContain("setTodoLink(draft.todo_ids, todoId, linked)");
    expect(component).toContain("MEETING_TODO_LINKS_MAX");
    expect(component).toContain("清理 {staleTodoCount} 条失效关联");
    expect(component).toContain("draftToMeetingInput(draft)");
    expect(component).toContain("关联 {linkedTodoCount} 条待办");
  });

  it("待办详情「关联会议」只列已关联会议，并通过搜索弹窗添加关联", () => {
    expect(page).toContain("<TodoMeetings");
    expect(page).toContain("onChanged={refreshCurrent}");
    expect(page).toContain("meetings={meetings}");
    expect(detail).toContain("meetings: MeetingItem[]");
    expect(detail).toContain('tab === "meetings"');
    expect(detail).toContain("关联会议");
    expect(detail).toContain("linkedMeetingsForTodo(meetings, item.id)");
    expect(detail).toContain("linkedMeetings.map(");
    expect(detail).toContain("添加关联");
    expect(detail).toContain('className="meeting-link-overlay"');
    expect(detail).toContain('role="dialog"');
    expect(detail).toContain('aria-label="添加关联会议"');
    expect(detail).toContain('aria-label="搜索会议"');
    expect(detail).toContain('aria-label="选择关联会议"');
    expect(detail).toContain("linkableMeetings");
    expect(detail).toContain("meetingSelected");
    expect(detail).toContain("meetingOccurrenceOptions(meetings)");
    expect(detail).toContain("meetingOccurrenceLabel(meeting, occurrenceDate)");
    expect(detail).toContain(
      "isMeetingOccurrenceDate(meeting, occurrenceDate)",
    );
    expect(detail).toContain("不在当前周期");
    expect(detail).toContain("setMeetingTodoLink(");
    expect(detail).toContain("target.occurrenceDate,");
    expect(detail).toContain("knownLinkIds,");
    expect(detail).toContain("meetingTodoLinkState");
    expect(detail).toContain("cleanMeetingTodoLinks");
    expect(detail).toContain("service.getTodoSubtrees(missing)");
    expect(detail).toContain("service.updateMeeting(");
    expect(detail).toContain("MEETING_TODO_LINKS_MAX");
    expect(detail).not.toContain("还没有关联会议，勾选下方会议即可关联");
    expect(css).toContain(".meeting-links-toolbar {");
    expect(css).toContain(".meeting-linked-list {");
    expect(css).toContain(".meeting-link-dialog {");
  });

  it("关联 ID 按周期日期保存在 occurrences.todo_ids，旧会议文件可读取并在写入时升级", () => {
    expect(meetings).toContain("MEETING_TODO_LINKS_MAX = 50");
    expect(meetings).toContain("export function meetingOccurrenceData(");
    expect(meetings).toContain("todo_ids: [...(data?.todo_ids ?? [])]");
    expect(meetings).toContain("export function meetingToInput(");
    expect(meetings).toContain("export function setMeetingTodoLink(");
    expect(meetings).toContain("export function linkedMeetingsForTodo(");
    expect(meetings).toContain(
      "const nextIds = setTodoLink(baseIds, todoId, linked);",
    );
    expect(meetings).toContain("todo_ids: nextIds,");
    expect(meetings).toContain("meetingValidTodoIds(data.todo_ids, knownIds)");
    expect(service).toContain("todo_ids: [...(data.todo_ids ?? [])]");
    expect(service).toContain("function applyDemoOccurrence(");
    expect(service).toContain(": Array.from(");
    expect(meetingRs).toContain(
      "(1..=MEETING_SCHEMA_VERSION).contains(&header.version)",
    );
    expect(meetingRs).toContain("pub const MEETING_SCHEMA_VERSION: u32 = 4;");
    expect(meetingRs).toContain("fn clean_todo_ids(");
    expect(meetingRs).toContain("MAX_LINKED_TODOS");
    expect(meetingRs).toContain(
      "fn v1_file_loads_and_is_upgraded_to_v4_on_next_write",
    );
    expect(meetingRs).toContain(
      "fn v2_file_migrates_series_content_to_next_or_last_occurrence",
    );
    expect(meetingRs).toContain(
      "fn v3_file_preserves_occurrences_and_defaults_reminder_lead",
    );
  });
});

describe("关联项双向跳转", () => {
  const detail = todoDetailSource;

  it("待办详情点击关联会议跳转到会议页并打开对应编辑弹窗", () => {
    expect(detail).toContain(
      "onOpenMeeting: (meeting: MeetingItem, occurrenceDate: string) => void",
    );
    expect(detail).toContain(
      'className="meeting-linked-main meeting-linked-jump"',
    );
    expect(detail).toContain("aria-label={`打开会议：${label}`}");
    expect(detail).toContain(
      "onClick={() => onOpenMeeting(meeting, occurrenceDate)}",
    );
    expect(detail).toContain("点击会议可打开对应日期的编辑");
    expect(page).toContain("onOpenMeeting={openMeeting}");
    expect(page).toContain(
      "const openMeeting = (meeting: MeetingItem, occurrenceDate: string) => {",
    );
    expect(page).toContain("setDetailId(null);");
    expect(page).toContain(
      "setOpenMeetingTarget({ id: meeting.id, date: occurrenceDate });",
    );
    expect(page).toContain('setTab("meetings");');
    expect(page).toContain("openMeetingTarget={openMeetingTarget}");
    expect(page).toContain("onOpenMeetingHandled={clearOpenMeeting}");
    expect(component).toContain(
      "openMeetingTarget?: { id: string; date: string } | null",
    );
    expect(component).toContain(
      "(meeting) => meeting.id === openMeetingTarget.id",
    );
    expect(component).toContain("setAnchor(openMeetingTarget.date);");
    expect(component).toContain("openEdit(target, openMeetingTarget.date);");
    expect(component).toContain("onOpenMeetingHandled?.();");
  });

  it("会议编辑弹窗点击关联待办跳转到对应待办详情", () => {
    expect(component).toContain("onOpenTodo: (todo: TodoItem) => void");
    expect(component).toContain(
      'className="meeting-linked-main meeting-linked-jump"',
    );
    expect(component).toContain("aria-label={`打开待办：${todo.title}`}");
    expect(component).toContain("onClick={() => onOpenTodo(todo)}");
    expect(component).toContain(
      "const openTodoFromEditor = (todo: TodoItem) => {",
    );
    expect(component).toContain("setEditor(null);");
    expect(component).toContain("onOpenTodo={openTodoFromEditor}");
    expect(component).toContain("点击待办可打开详情");
    expect(page).toContain(
      'onOpenTodo={(todo) => openDetail(todo.id, "detail", todo)}',
    );
    expect(css).toContain(".meeting-linked-jump {");
    expect(css).toContain(".meeting-link-jump-icon {");
    expect(css).toContain(
      ".meeting-linked-item:has(.meeting-linked-jump:hover:not(:disabled)) {",
    );
  });
});

describe("待办刷新与会议数据解耦", () => {
  const detail = todoDetailSource;

  it("待办刷新只拉活动清单与摘要，会议独立加载且首屏并行", () => {
    const reloadStart = page.indexOf("const reload = useCallback(");
    const reloadEnd = page.indexOf("const reloadMeetings = useCallback(");
    expect(reloadStart).toBeGreaterThan(-1);
    expect(reloadEnd).toBeGreaterThan(reloadStart);
    const reloadBlock = page.slice(reloadStart, reloadEnd);
    expect(reloadBlock).toContain("service.listTodos()");
    expect(reloadBlock).toContain("service.getTodoSummary()");
    expect(reloadBlock).not.toContain("service.listMeetings()");
    const meetingsStart = reloadEnd;
    const meetingsEnd = page.indexOf("useEffect(() => {", meetingsStart);
    expect(meetingsEnd).toBeGreaterThan(meetingsStart);
    const meetingsBlock = page.slice(meetingsStart, meetingsEnd);
    expect(meetingsBlock).toContain("service.listMeetings()");
    expect(page).toContain(
      "void Promise.all([reload(false), reloadMeetings(false)]).then(",
    );
    expect(page).toContain(
      'async (scope: "todos" | "meetings" = "todos") => {',
    );
    expect(page).toContain('if (scope === "meetings") {');
    expect(page).toContain("await reloadMeetings();");
  });

  it("会议写操作通知会议域刷新，待办详情只在会议页签计算候选项", () => {
    expect(component).toContain(
      'onChanged: (scope?: "todos" | "meetings") => Promise<void>;',
    );
    expect(component.match(/await onChanged\("meetings"\)/g)).toHaveLength(2);
    expect(detail).toContain(
      'onChanged: (scope?: "todos" | "meetings") => Promise<void>;',
    );
    expect(detail).toContain("await onChanged(scope);");
    const toggleStart = detail.indexOf(
      "const toggleMeetingLink = (target: LinkedMeeting, linked: boolean) => {",
    );
    const toggleEnd = detail.indexOf("const openMeetingPicker", toggleStart);
    expect(toggleStart).toBeGreaterThan(-1);
    expect(toggleEnd).toBeGreaterThan(toggleStart);
    expect(detail.slice(toggleStart, toggleEnd)).toContain('"meetings",');
    const confirmStart = detail.indexOf(
      "const confirmMeetingLinks = async () => {",
    );
    const confirmEnd = detail.indexOf("const validateDraft", confirmStart);
    expect(confirmStart).toBeGreaterThan(-1);
    expect(confirmEnd).toBeGreaterThan(confirmStart);
    expect(
      detail
        .slice(confirmStart, confirmEnd)
        .match(/await onChanged\("meetings"\)/g) ?? [],
    ).toHaveLength(2);
    const linkableStart = detail.indexOf("const linkableMeetings = useMemo(");
    const linkableEnd = detail.indexOf("const filteredMeetings", linkableStart);
    const linkableBlock = detail.slice(linkableStart, linkableEnd);
    expect(linkableBlock).toContain('tab === "meetings"');
    expect(linkableBlock).toContain("meetingOccurrenceOptions(meetings)");
    expect(linkableBlock).toContain("[tab, meetings, item.id]");
  });

  it("会议页解析缺失待办时按排序后的缺失 id 串去重", () => {
    const start = component.indexOf("const missingTodoIds = useMemo(");
    const keyStart = component.indexOf(
      "const missingTodoKey = missingTodoIds.join(",
      start,
    );
    const end = component.indexOf("const mergedTodos", start);
    expect(start).toBeGreaterThan(-1);
    expect(keyStart).toBeGreaterThan(start);
    expect(end).toBeGreaterThan(keyStart);
    const idsBlock = component.slice(start, keyStart);
    expect(idsBlock).toContain(".sort()");
    const effectBlock = component.slice(keyStart, end);
    expect(effectBlock).toContain(
      "const missingTodoKey = missingTodoIds.join(",
    );
    expect(effectBlock).toContain(".getTodoSubtrees(missing)");
    expect(effectBlock).toContain("}, [missingTodoKey]);");
    expect(effectBlock).not.toContain("[linkedTodoIds, todos]");
  });

  it("Rust 更新会议先借用旧项再一次性克隆列表替换", () => {
    const start = meetingRs.indexOf(
      "pub fn update(&self, id: &str, input: MeetingInput)",
    );
    const end = meetingRs.indexOf("pub fn delete", start);
    expect(start).toBeGreaterThan(-1);
    expect(end).toBeGreaterThan(start);
    const update = meetingRs.slice(start, end);
    expect(update).toContain("let old = &items[index];");
    expect(update).not.toContain("let old = next[index].clone();");
    expect(update.match(/items\.clone\(\)/g)).toHaveLength(1);
  });
});
