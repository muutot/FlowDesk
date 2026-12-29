import type {
  MeetingInput,
  MeetingItem,
  MeetingOccurrenceData,
  MeetingOccurrenceInput,
  MeetingRepeat,
} from "../../types";
import {
  MEETING_COUNT_MAX,
  MEETING_FULL_ERROR,
  MEETING_OCCURRENCE_RECORDS_ERROR,
  MEETING_OCCURRENCE_RECORDS_MAX,
  firstOccurrenceDate,
  isMeetingOccurrenceDate,
  validateMeetingInput,
  validateMeetingOccurrence,
} from "../../meetings";
import { dateKey } from "../../lib";

let demoMeetings: MeetingItem[] | null = null;

export function cloneMeeting(item: MeetingItem): MeetingItem {
  const occurrences: Record<string, MeetingOccurrenceData> = {};
  for (const [date, data] of Object.entries(item.occurrences ?? {})) {
    occurrences[date] = { ...data, todo_ids: [...(data.todo_ids ?? [])] };
  }
  return {
    ...item,
    repeat_weekdays: [...item.repeat_weekdays],
    occurrences,
  };
}

function demoOccurrence(
  location: string,
  notes: string,
  summary = "",
  todoIds: string[] = [],
): MeetingOccurrenceData {
  return { location, notes, summary, todo_ids: [...todoIds] };
}

export function demoMeetingFixtures(): MeetingItem[] {
  if (demoMeetings) return demoMeetings;
  const now = new Date();
  const stamp = now.toISOString();
  const today = dateKey(now);
  const weekday = ((now.getDay() + 6) % 7) + 1;
  const day = (offset: number) => {
    const d = new Date(
      now.getFullYear(),
      now.getMonth(),
      now.getDate() + offset,
      12,
    );
    return dateKey(d);
  };
  const weekdayOf = (date: string) => {
    const d = new Date(date + "T12:00:00");
    return ((d.getDay() + 6) % 7) + 1;
  };
  const weekStart = day(-((now.getDay() + 6) % 7));
  const monthStart = today.slice(0, 7) + "-01";
  const endedStart = day(-14);
  const endedWeekday = weekdayOf(endedStart);
  const forumDate = today.slice(0, 7) + "-10";
  const onceDate = day(1);
  const demoDate = day(6);
  demoMeetings = [
    {
      id: "demo-meeting-weekly",
      title: "项目周会",
      date: today,
      start_time: "10:00",
      duration_minutes: 60,
      reminder_lead_seconds: 900,
      repeat: "weekly",
      repeat_interval: 1,
      repeat_weekdays: [weekday],
      repeat_until: null,
      occurrences: {
        [today]: demoOccurrence(
          "会议室 A / 线上",
          "同步进度、风险与下周计划",
          "本周结论：范围不变，风险项继续跟踪。",
          ["demo-torch", "demo-profile"],
        ),
        [day(7)]: demoOccurrence("会议室 B", "下周：评审发布清单"),
      },
      created_at: stamp,
      updated_at: stamp,
    },
    {
      id: "demo-meeting-once",
      title: "需求评审",
      date: onceDate,
      start_time: "14:30",
      duration_minutes: 90,
      reminder_lead_seconds: null,
      repeat: "none",
      repeat_interval: 1,
      repeat_weekdays: [],
      repeat_until: null,
      occurrences: {
        [onceDate]: demoOccurrence(
          "3F 会议室",
          "确认本期范围与负责人，输出评审结论与待办。",
          "",
          ["demo-review"],
        ),
      },
      created_at: stamp,
      updated_at: stamp,
    },
    {
      id: "demo-meeting-daily",
      title: "每日站会",
      date: today,
      start_time: "09:30",
      duration_minutes: 15,
      reminder_lead_seconds: null,
      repeat: "daily",
      repeat_interval: 1,
      repeat_weekdays: [],
      repeat_until: day(14),
      occurrences: {
        [today]: demoOccurrence(
          "线上 · 会议链接",
          "同步昨日进展与今日阻塞。",
          "",
          ["demo-torch-hif8"],
        ),
      },
      created_at: stamp,
      updated_at: stamp,
    },
    {
      id: "demo-meeting-biweekly-design",
      title: "双周设计评审",
      date: weekStart,
      start_time: "11:00",
      duration_minutes: 60,
      reminder_lead_seconds: null,
      repeat: "weekly",
      repeat_interval: 2,
      repeat_weekdays: [1, 3, 5],
      repeat_until: day(60),
      occurrences: {
        [weekStart]: demoOccurrence(
          "设计工坊",
          "隔周一/三/五评审设计稿与交互细节。",
          "",
          ["demo-paper"],
        ),
      },
      created_at: stamp,
      updated_at: stamp,
    },
    {
      id: "demo-meeting-monthly",
      title: "月度回顾会",
      date: monthStart,
      start_time: "16:00",
      duration_minutes: 120,
      reminder_lead_seconds: null,
      repeat: "monthly",
      repeat_interval: 1,
      repeat_weekdays: [],
      repeat_until: day(90),
      occurrences: {
        [monthStart]: demoOccurrence(
          "大会议室",
          "回顾本月目标完成情况，确定下月计划。",
        ),
      },
      created_at: stamp,
      updated_at: stamp,
    },
    {
      id: "demo-meeting-bimonthly-forum",
      title: "双月架构论坛",
      date: forumDate,
      start_time: "19:00",
      duration_minutes: 90,
      reminder_lead_seconds: null,
      repeat: "monthly",
      repeat_interval: 2,
      repeat_weekdays: [],
      repeat_until: null,
      occurrences: {
        [forumDate]: demoOccurrence("报告厅", "双月一次的技术分享与架构讨论。"),
      },
      created_at: stamp,
      updated_at: stamp,
    },
    {
      id: "demo-meeting-ended-sprint",
      title: "冲刺复盘",
      date: endedStart,
      start_time: "17:00",
      duration_minutes: 45,
      reminder_lead_seconds: null,
      repeat: "weekly",
      repeat_interval: 1,
      repeat_weekdays: [endedWeekday],
      repeat_until: day(-3),
      occurrences: {
        [endedStart]: demoOccurrence(
          "线上 · 回顾板",
          "上一轮冲刺的复盘与改进项跟踪。",
        ),
      },
      created_at: stamp,
      updated_at: stamp,
    },
    {
      id: "demo-meeting-once-demo",
      title: "客户演示与培训",
      date: demoDate,
      start_time: "15:00",
      duration_minutes: 120,
      reminder_lead_seconds: null,
      repeat: "none",
      repeat_interval: 1,
      repeat_weekdays: [],
      repeat_until: null,
      occurrences: {
        [demoDate]: demoOccurrence(
          "客户现场 / 线上",
          "演示新版本功能并培训管理员。",
        ),
      },
      created_at: stamp,
      updated_at: stamp,
    },
  ];
  return demoMeetings;
}

type DemoMeetingFields = {
  title: string;
  date: string;
  start_time: string;
  duration_minutes: number;
  reminder_lead_seconds: number | null;
  repeat: MeetingRepeat;
  repeat_interval: number;
  repeat_weekdays: number[];
  repeat_until: string | null;
  occurrence_date: string | null;
  occurrence?: MeetingOccurrenceInput;
};

export function demoMeetingFields(input: MeetingInput): DemoMeetingFields {
  const result = validateMeetingInput(input);
  if (!result.ok) throw new Error(result.error);
  const next = result.input;
  const requested = (input.occurrence_date ?? "").trim();
  return {
    title: next.title,
    date: next.date,
    start_time: next.start_time,
    duration_minutes: next.duration_minutes,
    reminder_lead_seconds: next.reminder_lead_seconds ?? null,
    repeat: next.repeat ?? "none",
    repeat_interval: next.repeat_interval ?? 1,
    repeat_weekdays: next.repeat_weekdays ?? [],
    repeat_until: next.repeat_until ?? null,
    occurrence_date: requested || null,
    ...(next.occurrence !== undefined ? { occurrence: next.occurrence } : {}),
  };
}

/** Mirror `apply_occurrence` in src/meeting.rs: omitted fields keep the stored
 *  value, explicit empty strings/lists clear them. */
export function applyDemoOccurrence(
  existing: MeetingOccurrenceData | undefined,
  input: MeetingOccurrenceInput,
): MeetingOccurrenceData {
  const result = validateMeetingOccurrence(input);
  if (!result.ok) throw new Error(result.error);
  const next = result.occurrence;
  const base: MeetingOccurrenceData = existing ?? {
    location: "",
    notes: "",
    summary: "",
    todo_ids: [],
  };
  return {
    location: next.location === undefined ? base.location : next.location,
    notes: next.notes === undefined ? base.notes : next.notes,
    summary: next.summary === undefined ? base.summary : next.summary,
    todo_ids:
      next.todo_ids === undefined
        ? [...base.todo_ids]
        : Array.from(next.todo_ids),
  };
}

export function demoOccurrenceEmpty(data: MeetingOccurrenceData): boolean {
  return (
    !data.location && !data.notes && !data.summary && data.todo_ids.length === 0
  );
}

export function demoFirstOccurrenceDate(fields: {
  date: string;
  repeat: MeetingRepeat;
  repeat_interval: number;
  repeat_weekdays: number[];
}): string {
  if (fields.repeat === "none") return fields.date;
  return (
    firstOccurrenceDate(
      fields.date,
      fields.repeat,
      fields.repeat_interval,
      fields.repeat_weekdays,
    ) ?? fields.date
  );
}

export function sortDemoMeetings(items: MeetingItem[]): MeetingItem[] {
  return [...items].sort(
    (a, b) =>
      a.date.localeCompare(b.date) ||
      a.start_time.localeCompare(b.start_time) ||
      a.title.localeCompare(b.title) ||
      a.id.localeCompare(b.id),
  );
}

let demoMeetingSeq = 0;

export function demoMeetingFromInput(
  id: string,
  fields: DemoMeetingFields,
): MeetingItem {
  const stamp = new Date().toISOString();
  const occurrences: Record<string, MeetingOccurrenceData> = {};
  // Creation content always belongs to the first real occurrence (one-off:
  // its own date), matching `MeetingStore::create`.
  if (fields.occurrence) {
    const content = applyDemoOccurrence(undefined, fields.occurrence);
    if (!demoOccurrenceEmpty(content)) {
      occurrences[demoFirstOccurrenceDate(fields)] = content;
    }
  }
  return {
    id,
    title: fields.title,
    date: fields.date,
    start_time: fields.start_time,
    duration_minutes: fields.duration_minutes,
    reminder_lead_seconds: fields.reminder_lead_seconds,
    repeat: fields.repeat,
    repeat_interval: fields.repeat_interval,
    repeat_weekdays: fields.repeat_weekdays,
    repeat_until: fields.repeat_until,
    occurrences,
    created_at: stamp,
    updated_at: stamp,
  };
}

export function demoListMeetings(): MeetingItem[] {
  return sortDemoMeetings(demoMeetingFixtures()).map(cloneMeeting);
}

export function demoCreateMeeting(input: MeetingInput): MeetingItem {
  const fields = demoMeetingFields(input);
  if (demoMeetingFixtures().length >= MEETING_COUNT_MAX)
    throw new Error(MEETING_FULL_ERROR);
  demoMeetingSeq += 1;
  const item = demoMeetingFromInput(
    "demo-meeting-" + Date.now() + "-" + demoMeetingSeq,
    fields,
  );
  demoMeetings = sortDemoMeetings([...demoMeetingFixtures(), item]);
  return cloneMeeting(item);
}

export function demoUpdateMeeting(
  id: string,
  input: MeetingInput,
): MeetingItem {
  const fields = demoMeetingFields(input);
  const items = demoMeetingFixtures();
  const item = items.find((entry) => entry.id === id);
  if (!item) throw new Error("会议不存在");
  const oldRepeat = item.repeat;
  const oldDate = item.date;
  const newRepeat = fields.repeat;
  // Mirror src/meeting.rs: collapsing to a one-off drops other dates, and
  // expanding a one-off seeds only the first occurrence of the new series.
  const occurrences: Record<string, MeetingOccurrenceData> =
    oldRepeat === "none" || newRepeat === "none"
      ? {}
      : cloneMeeting(item).occurrences;
  const requested = fields.occurrence_date;
  let targetDate: string;
  if (newRepeat === "none") {
    targetDate = fields.date;
  } else if (oldRepeat === "none") {
    targetDate = demoFirstOccurrenceDate(fields);
  } else if (requested) {
    const oldSpec = {
      date: item.date,
      repeat: item.repeat,
      repeat_interval: item.repeat_interval,
      repeat_weekdays: item.repeat_weekdays,
      repeat_until: item.repeat_until,
    };
    const allowed =
      isMeetingOccurrenceDate(fields, requested) ||
      item.occurrences[requested] !== undefined ||
      isMeetingOccurrenceDate(oldSpec, requested);
    if (!allowed) throw new Error("会议周期日期不在该会议的日程内");
    targetDate = requested;
  } else {
    targetDate = demoFirstOccurrenceDate(fields);
  }
  const existing =
    oldRepeat === "none"
      ? item.occurrences[oldDate]
      : item.occurrences[targetDate];
  if (fields.occurrence) {
    const content = applyDemoOccurrence(existing, fields.occurrence);
    if (demoOccurrenceEmpty(content)) delete occurrences[targetDate];
    else occurrences[targetDate] = content;
  } else if (oldRepeat === "none") {
    if (existing) {
      occurrences[targetDate] = {
        ...existing,
        todo_ids: [...existing.todo_ids],
      };
    }
  } else if (newRepeat === "none") {
    const kept = item.occurrences[fields.date];
    if (kept) {
      occurrences[fields.date] = {
        ...kept,
        todo_ids: [...kept.todo_ids],
      };
    }
  }
  if (Object.keys(occurrences).length > MEETING_OCCURRENCE_RECORDS_MAX)
    throw new Error(MEETING_OCCURRENCE_RECORDS_ERROR);
  item.title = fields.title;
  item.date = fields.date;
  item.start_time = fields.start_time;
  item.duration_minutes = fields.duration_minutes;
  item.reminder_lead_seconds = fields.reminder_lead_seconds;
  item.repeat = fields.repeat;
  item.repeat_interval = fields.repeat_interval;
  item.repeat_weekdays = fields.repeat_weekdays;
  item.repeat_until = fields.repeat_until;
  item.occurrences = occurrences;
  item.updated_at = new Date().toISOString();
  demoMeetings = sortDemoMeetings(items);
  return cloneMeeting(item);
}

export function demoDeleteMeeting(id: string): number {
  const items = demoMeetingFixtures();
  const before = items.length;
  const next = items.filter((item) => item.id !== id);
  if (next.length === before) throw new Error("会议不存在");
  demoMeetings = next;
  return 1;
}
