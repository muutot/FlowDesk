import type { LeadUnit } from "../leadTime";
import type { MeetingInput, MeetingItem, MeetingRepeat } from "../types";

export const MEETING_TITLE_MAX = 200;
export const MEETING_LOCATION_MAX = 200;
export const MEETING_NOTES_MAX = 2000;
export const MEETING_SUMMARY_MAX = 10000;
export const MEETING_DURATION_MIN = 1;
export const MEETING_DURATION_MAX = 1440;
export const MEETING_INTERVAL_MIN = 1;
export const MEETING_INTERVAL_MAX = 99;
export const MEETING_TODO_LINKS_MAX = 50;
export const MEETING_TODO_ID_MAX = 128;
export const MEETING_COUNT_MAX = 500;
export const MEETING_OCCURRENCE_RECORDS_MAX = 1000;

export const MEETING_FULL_ERROR = "会议数量已达上限 500 个";
export const MEETING_OCCURRENCE_RECORDS_ERROR =
  "单个会议最多保存 1000 个周期的内容";

export const MEETING_REPEAT_OPTIONS: { value: MeetingRepeat; label: string }[] =
  [
    { value: "none", label: "不重复" },
    { value: "daily", label: "每天" },
    { value: "weekly", label: "每周" },
    { value: "monthly", label: "每月" },
  ];

/** Monday=1 … Sunday=7, matching the Rust wire format. */
export const MEETING_WEEKDAYS: { value: number; label: string }[] = [
  { value: 1, label: "周一" },
  { value: 2, label: "周二" },
  { value: 3, label: "周三" },
  { value: 4, label: "周四" },
  { value: 5, label: "周五" },
  { value: 6, label: "周六" },
  { value: 7, label: "周日" },
];

export const MEETING_REPEAT_UNITS: Record<
  Exclude<MeetingRepeat, "none">,
  string
> = {
  daily: "天",
  weekly: "周",
  monthly: "个月",
};

/** Editor strings; numeric inputs stay as text until validation so partial
 *  typing never gets silently rewritten. */
export type MeetingDraft = {
  title: string;
  date: string;
  /** Explicit occurrence being edited; empty means "first occurrence" for a
   *  new or recurring draft and "date" for a one-off draft. */
  occurrence_date: string;
  start_time: string;
  duration_minutes: string;
  /** Per-series early reminder; empty follows the global setting. */
  lead: string;
  lead_unit: LeadUnit;
  location: string;
  notes: string;
  summary: string;
  repeat: MeetingRepeat;
  repeat_interval: string;
  repeat_weekdays: number[];
  repeat_until: string;
  todo_ids: string[];
};

export type MeetingDraftResult =
  { ok: true; input: MeetingInput } | { ok: false; error: string };

export type MeetingRepeatSpec = Pick<
  MeetingItem,
  "date" | "repeat" | "repeat_interval" | "repeat_weekdays" | "repeat_until"
>;

export type MeetingOccurrence = {
  date: string;
  start: Date;
  end: Date;
  /** The meeting has started and its planned duration has not ended yet. */
  active: boolean;
};
