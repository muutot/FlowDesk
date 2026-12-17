import { describe, expect, it } from "vitest";
import fs from "node:fs";

const read = (path) => fs.readFileSync(new URL(path, import.meta.url), "utf8");

const page = read("./TodoPage.tsx");
const component = read("./TodoMeetings.tsx");
const calendar = read("./TodoCalendar.tsx");
const service = read("./service.ts");
const types = read("./types.ts");
const meetings = read("./meetings.ts");
const todosTs = read("./todos.ts");
const dateTimeFields = read("./DateTimeFields.tsx");
const css = read("./styles.css");
const mainRs = fs.readFileSync(
  new URL("../src-tauri/src/main.rs", import.meta.url),
  "utf8",
);
const meetingRs = fs.readFileSync(
  new URL("../src/meeting.rs", import.meta.url),
  "utf8",
);

describe("会议页签与日历视图接线", () => {
  it("在「清单」后增加第五个「会议」页签并加载会议数据", () => {
    expect(page).toContain(
      'type TodoTab = "workbench" | "calendar" | "quadrants" | "list" | "meetings"',
    );
    expect(page).toContain('{ key: "meetings", label: "会议", icon: UsersRound }');
    expect(page.indexOf('label: "清单"')).toBeLessThan(
      page.indexOf('label: "会议"'),
    );
    expect(page).toContain('from "./TodoMeetings"');
    expect(page).toContain("service.listMeetings()");
    expect(page).toContain("<TodoMeetings meetings={meetings} onChanged={reload} />");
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
      'title={`${item.title}${item.due_date ? " · " + formatDueLabel(item) : ""}`}',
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
    expect(meetings).toContain('return meeting.repeat === "none" ? "once" : "recurring"');
    expect(meetings).toContain('return kind === "recurring" ? "周期会议" : "一次性会议"');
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
    expect(css).toContain(":root[data-theme=\"light\"] .meeting-kind-once");
  });

  it("点击日历中的会议打开编辑弹窗，弹窗支持周期设置与删除确认", () => {
    expect(component).toContain("onClick={() => openEdit(entry.meeting)}");
    expect(component).toContain('mode: "edit"');
    expect(component).toContain("createPortal(");
    expect(component).toContain('role="dialog"');
    expect(component).toContain("data-popup-host");
    expect(component).toContain('className="todo-detail-panel meeting-editor-panel"');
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

  it("会议日期时间精确到分钟，保留待办原有的秒级输入", () => {
    expect(dateTimeFields).toContain("showSeconds = true");
    expect(dateTimeFields).toContain("showSeconds?: boolean;");
    expect(component).toContain("showSeconds={false}");
    expect(dateTimeFields).toContain("showSeconds\n              ? ([\"时\", \"分\", \"秒\"] as const)");
  });

  it("非桌面端禁用会议写入，不使用轮询定时器", () => {
    expect(component).toContain("const editable = service.desktop || service.todosDemo;");
    expect(component).toContain("disabled={!editable}");
    expect(service).toContain('if (!desktop) throw new Error("仅桌面端可保存会议");');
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
    expect(service).toContain("export async function listMeetings(): Promise<MeetingItem[]>");
    expect(service).toContain("export async function createMeeting(input: MeetingInput): Promise<MeetingItem>");
    expect(service).toContain("export async function updateMeeting(");
    expect(service).toContain("export async function deleteMeeting(id: string): Promise<number>");
    expect(service).toContain('invoke<MeetingItem[]>("list_meetings")');
    expect(service).toContain('invoke<MeetingItem>("create_meeting", { input })');
    expect(service).toContain('invoke<MeetingItem>("update_meeting", { id, input })');
    expect(service).toContain('invoke<number>("delete_meeting", { id })');
    expect(service).toContain("function demoMeetingFixtures()");
    expect(service).toContain('title: "项目周会"');
    expect(service).toContain('repeat: "weekly"');
    expect(service).toContain('title: "需求评审"');
    expect(service).toContain('repeat: "none"');
    expect(service).toContain("todosDemoNow()");
    expect(service).toContain("function demoMeetingFields(input: MeetingInput)");
    expect(service).toContain("function sortDemoMeetings(items: MeetingItem[]): MeetingItem[]");
    expect(service).toContain("demoMeetings = sortDemoMeetings([...demoMeetingFixtures(), item]);");
  });

  it("类型与后端字段一致", () => {
    expect(types).toContain('export type MeetingRepeat = "none" | "daily" | "weekly" | "monthly";');
    expect(types).toContain("export type MeetingItem = {");
    expect(types).toContain("export type MeetingInput = {");
    expect(types).toContain("repeat_weekdays: number[]");
    expect(types).toContain("repeat_until: string | null");
  });

  it("Rust 命令已注册，会议单独存于 meetings.json 且带只读保护", () => {
    expect(mainRs).toContain("use flowdesk::meeting::{MeetingInput, MeetingItem, MeetingStore};");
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
    expect(meetingRs).toContain("pub const MEETING_SCHEMA_VERSION: u32 = 1;");
    expect(meetingRs).toContain("pub const MAX_MEETINGS: usize = 500;");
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
    expect(css).toContain(".meeting-repeat-card {");
    expect(css).toContain(".meeting-weekdays {");
    expect(css).toContain(".meeting-preview {");
    expect(css).toContain(".meeting-delete-confirm {");
    expect(css).toContain("@media (prefers-reduced-motion: reduce)");
  });
});
