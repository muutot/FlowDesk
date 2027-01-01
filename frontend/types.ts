import type { FgCategoryMeta } from "./fgTheme";

export type Totals = {
  keys: number;
  clicks: number;
  scrolls: number;
  total: number;
};
export type Point = {
  label: string;
  keys: number;
  clicks: number;
  scrolls: number;
  active_seconds: number;
};
export type Session = {
  start: string;
  end: string;
  keys: number;
  clicks: number;
  active_seconds: number;
};
export type AppStat = {
  app: string;
  keys: number;
  clicks: number;
  total: number;
};
export type Activity = {
  active_seconds: number;
  active_minutes: number;
  keys_per_active_minute: number;
  hourly: Point[];
  daily: Point[];
  apps: (AppStat & { active_seconds: number; scrolls: number })[];
  sessions: Session[];
  session_count: number;
  longest_session_seconds: number;
  coverage_start: string | null;
};
export type LiveCountUpdate = {
  key: string;
  count: number;
  date: string;
  revision: number;
};
export type LiveCountSnapshot = {
  revision: number;
  days: Record<string, Record<string, number>>;
};
export type Period = {
  live_counts?: LiveCountSnapshot;
  totals: Totals;
  counts: Record<string, number>;
  daily: { date: string; total: number }[];
  apps: AppStat[];
  peak_kps: number;
  peak_cps: number;
  active_days: number;
  activity: Activity;
};
export type Report = {
  start: string;
  end: string;
  compare: boolean;
  previous_start: string | null;
  previous_end: string | null;
  current: Period;
  previous: Period | null;
};
export type ForegroundApp = {
  app: string;
  seconds: number;
  category: string;
};
export type ForegroundCategory = {
  category: string;
  seconds: number;
};
export type ForegroundDay = {
  date: string;
  categories: ForegroundCategory[];
};
export type ForegroundHour = {
  hour: number;
  categories: ForegroundCategory[];
};
export type ForegroundReport = {
  start: string;
  end: string;
  total_seconds: number;
  apps: ForegroundApp[];
  categories: ForegroundCategory[];
  by_date: ForegroundDay[];
  by_hour: ForegroundHour[];
  categories_meta?: FgCategoryMeta[];
  assignments?: { app: string; category: string }[];
};
export type NetworkInterfaceInfo = {
  id: string;
  name: string;
  description: string;
  if_type: number;
  is_up: boolean;
  is_hardware: boolean;
  link_speed_bps: number;
  in_octets: number;
  out_octets: number;
  down_bytes_per_sec: number;
  up_bytes_per_sec: number;
};
export type NetworkSelectionMode = "auto" | "all" | "specific";
export type NetworkSelection = {
  mode: NetworkSelectionMode;
  adapter: string | null;
};
/** Formats FlowDesk can export its daily network traffic in. */
export type NetworkTrafficExportFormat = "trafficmonitor" | "csv";
export type NetworkDaily = {
  date: string;
  up_bytes: number;
  down_bytes: number;
};
export type NetworkLive = {
  up_bytes_per_sec: number;
  down_bytes_per_sec: number;
  today_date: string;
  today_up_bytes: number;
  today_down_bytes: number;
  at_ms: number;
  paused: boolean;
  enabled: boolean;
  sampling: boolean;
  error: string | null;
};
export type NetworkBudgetBasis = "total" | "download" | "upload";
export type NetworkBudgetForecastMode = "off" | "rolling7" | "current_rate";
export type NetworkBudgetSettings = {
  enabled: boolean;
  limit_bytes: number;
  cycle_start_day: number;
  basis: NetworkBudgetBasis;
  forecast_mode: NetworkBudgetForecastMode;
};
export type NetworkBudgetForecast = {
  mode: NetworkBudgetForecastMode;
  available: boolean;
  projected_bytes: number | null;
  over_limit: boolean;
  reason: string | null;
};
export type NetworkBudgetStatus = NetworkBudgetSettings & {
  cycle_start: string;
  cycle_end: string;
  days_in_cycle: number;
  elapsed_days: number;
  up_bytes: number;
  down_bytes: number;
  used_bytes: number;
  remaining_bytes: number;
  used_percent: number;
  triggered: string[];
  forecast: NetworkBudgetForecast;
};
export type NetworkReport = {
  start: string;
  end: string;
  days: NetworkDaily[];
  range_up_bytes: number;
  range_down_bytes: number;
  today: NetworkDaily;
  month: { month: string; up_bytes: number; down_bytes: number };
  total: { up_bytes: number; down_bytes: number };
  interfaces: NetworkInterfaceInfo[];
  selection: NetworkSelection;
  live: NetworkLive;
  enabled: boolean;
  sampling: boolean;
  paused: boolean;
  budget: NetworkBudgetStatus;
};
/** Result of previewing or applying a TrafficMonitor `history_traffic.dat` import. */
export type TrafficMonitorImportSummary = {
  days: number;
  first_date: string;
  last_date: string;
  up_bytes: number;
  down_bytes: number;
  /** Dates already recorded by FlowDesk that the import replaces. */
  existing_days: number;
};
export type PrivacySettings = {
  ignored_apps: string[];
};
/** Inclusive local-date range carried by an archive or restore point. */
export type TaskSessionStatus =
  "running" | "paused" | "interrupted" | "completed";
export type TaskSessionSource = "timer" | "manual";
export type TaskSessionIdleStatus = "pending" | "counted" | "rest" | "deducted";
export type TaskSessionIdleResolution = Exclude<
  TaskSessionIdleStatus,
  "pending"
>;
/** One long no-input span inside a timer session, pending user confirmation. */
export type TaskSessionIdleSegment = {
  id: string;
  startMs: number;
  endMs: number;
  seconds: number;
  status: TaskSessionIdleStatus;
  resolvedAtMs: number | null;
};
/** One task timing session. Mirrors Rust `sessions::TaskSession`. */
export type TaskSession = {
  id: string;
  todoId: string;
  status: TaskSessionStatus;
  source: TaskSessionSource;
  startedAtMs: number;
  endedAtMs: number | null;
  updatedAtMs: number;
  note: string;
  /** Wall time recorded by timer or manual entry, including pending idle. */
  rawSeconds: number;
  /** Raw time excluding unresolved/rest/deducted idle segments. */
  confirmedSeconds: number;
  pendingIdleSeconds: number;
  /** Independent observation from existing minute activity; never added to task time. */
  inputActiveSeconds: number;
  idleThresholdSeconds: number;
  segmentStartedAtMs: number | null;
  computedAtMs: number;
  idleSegments: TaskSessionIdleSegment[];
};
export type TaskSessionSettings = { idleThresholdSeconds: number };
export type StartTaskSessionInput = {
  todoId: string;
  note?: string;
  idleThresholdSeconds?: number;
  replaceActive?: boolean;
};
export type ManualTaskSessionInput = {
  todoId: string;
  startedAtMs: number;
  endedAtMs: number;
  note?: string;
};
export type UpdateTaskSessionInput = {
  startedAtMs?: number;
  endedAtMs?: number;
  note?: string;
};
export type ArchiveDateRange = { start: string; end: string };
/** One module listed in a complete archive manifest preview. */
export type ArchiveModulePreview = {
  name: string;
  file: string;
  /** `ok` | `newer` | `missing` | `unknown` */
  status: string;
  schemaVersion: number | null;
  supportedSchemaVersion: number | null;
  bytes: number;
  count: number | null;
  dateRange: ArchiveDateRange | null;
  detail: string | null;
};
/** Read-only preview of a `.flowdesk-archive.zip` before restoring it. */
export type ArchivePreview = {
  format: string;
  formatVersion: number;
  appVersion: string;
  generatedAt: string;
  archiveBytes: number;
  secretsIncluded: boolean;
  dataDateRange: ArchiveDateRange | null;
  modules: ArchiveModulePreview[];
  unknownModules: string[];
  missingModules: string[];
  warnings: string[];
  compatible: boolean;
  blockedReason: string | null;
};
/** Per-module outcome reported after restoring an archive. */
export type ArchiveRestoreModuleResult = {
  name: string;
  /** `restored` | `failed` */
  status: string;
  detail: string | null;
  error: string | null;
};
/** One automatic restore point (or the legacy todo import snapshot). */
export type RestorePointInfo = {
  id: string;
  /** `archive` | `legacy-todo-snapshot` */
  kind: string;
  createdAt: string;
  createdAtMs: number;
  reason: string;
  sizeBytes: number;
  dateRange: ArchiveDateRange | null;
};
/** Maintenance-mode restore report; a restore point is kept either way. */
export type ArchiveRestoreResult = {
  restoredAt: string;
  restorePoint: RestorePointInfo | null;
  modules: ArchiveRestoreModuleResult[];
  skippedUnknown: string[];
  skippedMissing: string[];
  restartRequired: boolean;
  warnings: string[];
  failedCount: number;
};
/** One hour of aggregate foreground usage for one app (old/imported days). */
export type TimelineHourly = {
  hour: number;
  app: string;
  seconds: number;
};
/** One precise foreground app segment, clipped to the local day (unix seconds). */
export type TimelineSegment = {
  startSecs: number;
  endSecs: number;
  app: string;
};
/** Per-app day metrics; the three time metrics are independent. */
export type TimelineApp = {
  app: string;
  category: string;
  categoryName: string;
  color: string;
  foregroundSeconds: number;
  activeSeconds: number;
  keys: number;
  clicks: number;
  scrolls: number;
};
/** One minute with aggregated input activity (minuteOfDay is 0–1439). */
export type TimelineMinute = {
  minuteOfDay: number;
  keys: number;
  clicks: number;
  scrolls: number;
  activeSeconds: number;
};
/** One meeting occurrence on the selected day. */
export type DayMeeting = {
  id: string;
  title: string;
  startTime: string;
  durationMinutes: number;
  startMinute: number;
  endMinute: number;
};
/** One planned/due/completed todo mark; minuteOfDay is null for all-day marks. */
export type TimelineTodoMarker = {
  id: string;
  title: string;
  kind: string;
  minuteOfDay: number | null;
  done: boolean;
};
/** One user-declared task session clipped to the selected day. */
export type DaySessionSpan = {
  id: string;
  todoId: string;
  title: string | null;
  status: string;
  source: string;
  startSecs: number;
  endSecs: number;
  startMinute: number;
  endMinute: number;
  seconds: number;
};
/** One day's timeline; granularity `segments` | `hourly` | `none`. */
export type DayTimeline = {
  date: string;
  granularity: "segments" | "hourly" | "none";
  aggregateOnly: boolean;
  dayStartSecs: number;
  dayEndSecs: number;
  foregroundSeconds: number;
  inputActiveSeconds: number;
  hourly: TimelineHourly[];
  segments: TimelineSegment[];
  apps: TimelineApp[];
  minutes: TimelineMinute[];
  meetings: DayMeeting[];
  todos: TimelineTodoMarker[];
  sessions: DaySessionSpan[];
  hasData: boolean;
};
export type ReportNetwork = {
  date: string;
  upBytes: number;
  downBytes: number;
  hasData: boolean;
};
export type ReportCategory = {
  id: string;
  name: string;
  color: string;
  seconds: number;
};
export type ReportTodo = {
  id: string;
  title: string;
  done: boolean;
  dueTime: string | null;
  doneTime: string | null;
};
export type DayReportSummary = {
  date: string;
  keys: number;
  clicks: number;
  scrolls: number;
  inputActiveSeconds: number;
  foregroundSeconds: number;
  sessionSeconds: number;
  plannedTodoCount: number;
  completedTodoCount: number;
  meetingCount: number;
  networkUpBytes: number;
  networkDownBytes: number;
  hasData: boolean;
};
export type DailyReportData = {
  date: string;
  summary: DayReportSummary;
  previousSevenDays: DayReportSummary[];
  lastWeekSameDay: DayReportSummary | null;
  apps: TimelineApp[];
  categories: ReportCategory[];
  plannedTodos: ReportTodo[];
  completedTodos: ReportTodo[];
  meetings: DayMeeting[];
  sessions: DaySessionSpan[];
  network: ReportNetwork;
  hasAnyData: boolean;
};
export type DayOverview = {
  timeline: DayTimeline;
  report: DailyReportData;
};
export type Status = {
  integrity?: { rid: number; label: string; desktop_access: boolean };
  capture_enabled?: boolean;
  /** Effective pause state (manual, lock/session or internal operation). */
  paused: boolean;
  /** Optional on older desktop builds; absent means legacy manual-only pause. */
  manual_paused?: boolean;
  session_paused?: boolean;
  session_locked?: boolean;
  session_disconnected?: boolean;
  pause_reason?: "both" | "manual" | "session" | null;
  backend: string;
  listener: string;
  data_dir: string;
  last_saved: string | null;
  save_error: string | null;
  save_interval_secs: number;
};
export type Page =
  | "overview"
  | "timeline"
  | "reports"
  | "analytics"
  | "keyboard"
  | "apps"
  | "foreground"
  | "network"
  | "sessions"
  | "todos"
  | "settings";
/** One appended progress note on a todo. */
export type TodoProgress = { at: string; text: string };
/** Series-level content and rule snapshot copied into generated occurrences. */
export type TodoRecurrenceTemplate = {
  title: string;
  notes: string;
  due_time: string | null;
  duration_minutes: number | null;
  reminder_lead_seconds: number | null;
  priority: number;
  tags: string[];
  manual_complete: boolean;
  repeat_rule: string | null;
  repeat_interval: number;
  repeat_weekdays: number[];
  recurrence_anchor_day: number | null;
  repeat_month_mode: string | null;
  repeat_month_nth: number | null;
  repeat_month_weekday: number | null;
  repeat_basis: string | null;
  repeat_catch_up: string | null;
  repeat_until: string | null;
  repeat_count: number | null;
  repeat_paused: boolean;
};
/** One local todo. Mirrors the Rust `todo::TodoItem` wire shape (v11). */
export type TodoItem = {
  id: string;
  title: string;
  notes: string;
  done: boolean;
  /** Completed rows become archived only after an explicit archive action. */
  archived: boolean;
  created_at: string;
  done_at: string | null;
  due_date: string | null;
  due_time: string | null;
  /** Local calendar day (YYYY-MM-DD) planned by 加入今天; null when unplanned.
   *  Completed rows keep it so that day's plan can still show them. */
  planned_date?: string | null;
  repeat_rule: string | null;
  /** Every N days/weeks/months (1–99); older rows default to 1. */
  repeat_interval?: number;
  /** Monday=1 … Sunday=7; only for weekly rules, empty keeps the anchor day. */
  repeat_weekdays?: number[];
  /** "day" | "nth_weekday" | "last_day"; null/absent means day. */
  repeat_month_mode?: string | null;
  /** 1–5; 5 uses the last matching weekday when a month has only four. */
  repeat_month_nth?: number | null;
  /** Monday=1 … Sunday=7 for nth_weekday. */
  repeat_month_weekday?: number | null;
  /** "due" | "completion"; null/absent means due. */
  repeat_basis?: string | null;
  /** "keep_all" | "latest_only" | "wait_done"; null/absent means keep_all. */
  repeat_catch_up?: string | null;
  /** Inclusive final schedule date (YYYY-MM-DD), or null for no date end. */
  repeat_until?: string | null;
  /** Total occurrences including the first (1–999), or null for endless. */
  repeat_count?: number | null;
  /** Paused series stay visible but stop generating next occurrences. */
  repeat_paused?: boolean;
  /** Stable id shared by every occurrence of one series. */
  recurrence_series_id?: string | null;
  /** 1-based occurrence index within the series. */
  recurrence_index?: number | null;
  /** Scheduled date this occurrence occupies before a this-only due override. */
  recurrence_cursor_date?: string | null;
  /** Series-level content/rule snapshot used when generating the next cycle. */
  recurrence_template?: TodoRecurrenceTemplate | null;
  /** Day of month (1–31) kept by monthly series across short months. */
  recurrence_anchor_day?: number | null;
  /** Planned duration in minutes; null means a single point in time. */
  duration_minutes: number | null;
  /** Per-task early reminder in seconds; null uses the global setting. */
  reminder_lead_seconds: number | null;
  /** 0 = none, 1 = low, 2 = medium, 3 = high. */
  priority: number;
  tags: string[];
  parent_id: string | null;
  /** Explicit sibling position; older files fall back to their array order. */
  sort_order?: number | null;
  /** When true, finishing every child leaves this item open until clicked. */
  manual_complete?: boolean;
  progress: TodoProgress[];
};
/** Direct-child completion counts for one parent. */
export type TodoChildStat = { total: number; done: number };
/** Lightweight counts for normal views that never load completed or archived items. */
export type TodoSummary = {
  active: number;
  completed: number;
  archived: number;
  done_today: number;
  /** Non-archived top-level rows; mirrors the backend capacity quota. */
  top_level: number;
  children: Record<string, TodoChildStat>;
};
/** Load-time health of one local JSON store (`todos.json` / `meetings.json`). */
export type StoreHealth = {
  path: string;
  read_only: boolean;
  load_error: string | null;
  quarantined_to: string | null;
};
/** Fields accepted when creating a todo; every field but `title` is optional. */
export type TodoInput = {
  title: string;
  notes?: string;
  due_date?: string | null;
  due_time?: string | null;
  planned_date?: string | null;
  repeat_rule?: string | null;
  repeat_interval?: number;
  repeat_weekdays?: number[];
  repeat_month_mode?: string | null;
  repeat_month_nth?: number | null;
  repeat_month_weekday?: number | null;
  repeat_basis?: string | null;
  repeat_catch_up?: string | null;
  repeat_until?: string | null;
  repeat_count?: number | null;
  repeat_paused?: boolean;
  duration_minutes?: number | null;
  reminder_lead_seconds?: number | null;
  priority?: number;
  tags?: string[];
  parent_id?: string | null;
  /** Omitted defaults to manual completion on for newly created items. */
  manual_complete?: boolean;
};
/** Sparse update. An omitted key leaves the field alone, `null` clears it. */
export type TodoPatch = {
  title?: string;
  notes?: string;
  due_date?: string | null;
  due_time?: string | null;
  /** `null` clears the planned day (移出今天); omitted leaves it alone. */
  planned_date?: string | null;
  repeat_rule?: string | null;
  repeat_interval?: number;
  repeat_weekdays?: number[];
  repeat_month_mode?: string | null;
  repeat_month_nth?: number | null;
  repeat_month_weekday?: number | null;
  repeat_basis?: string | null;
  repeat_catch_up?: string | null;
  repeat_until?: string | null;
  repeat_count?: number | null;
  repeat_paused?: boolean;
  /** "this" edits only this occurrence; omitted/"future" edits the series. */
  recurrence_scope?: "this" | "future";
  duration_minutes?: number | null;
  reminder_lead_seconds?: number | null;
  priority?: number;
  tags?: string[];
  manual_complete?: boolean;
  /** `null` moves the todo to the top level; omitted leaves the parent alone. */
  parent_id?: string | null;
};
/** `cascaded` holds every other todo the backend changed as a side effect. */
export type TodoDoneResult = { item: TodoItem; cascaded: TodoItem[] };
/** Repeat cadence for a meeting; `none` is a single meeting. */
export type MeetingRepeat = "none" | "daily" | "weekly" | "monthly";
/** Content that belongs to one occurrence date only. Mirrors `MeetingOccurrenceData`. */
export type MeetingOccurrenceData = {
  location: string;
  notes: string;
  summary: string;
  /** Linked todo ids, stored on the meeting side per occurrence. */
  todo_ids: string[];
};
/** One local meeting series. Mirrors the Rust `meeting::MeetingItem` wire shape. */
export type MeetingItem = {
  id: string;
  title: string;
  /** Start anchor date, `YYYY-MM-DD`. */
  date: string;
  /** Local wall-clock start time, `HH:MM`. */
  start_time: string;
  /** Planned duration in minutes, 1–1440. */
  duration_minutes: number;
  /** Per-meeting early reminder in seconds; null uses the global setting. */
  reminder_lead_seconds: number | null;
  repeat: MeetingRepeat;
  repeat_interval: number;
  /** Monday=1 … Sunday=7; only present for weekly meetings. */
  repeat_weekdays: number[];
  /** Inclusive final date of a repeating series, or null. */
  repeat_until: string | null;
  /** Per-occurrence content keyed by `YYYY-MM-DD`; occurrences never share it. */
  occurrences: Record<string, MeetingOccurrenceData>;
  created_at: string;
  updated_at: string;
};
/** Content for one occurrence date in a create/update request. Omitted fields
 *  keep the stored value; an explicit empty string / list clears them. */
export type MeetingOccurrenceInput = {
  location?: string;
  notes?: string;
  summary?: string;
  /** Complete desired linked todo ids; omitted keeps the stored links. */
  todo_ids?: string[];
};
/** Complete editable state required to create or replace a meeting. */
export type MeetingInput = {
  title: string;
  date: string;
  start_time: string;
  duration_minutes: number;
  /** Per-meeting early reminder in seconds; omitted or null follows global. */
  reminder_lead_seconds?: number | null;
  repeat?: MeetingRepeat;
  repeat_interval?: number;
  repeat_weekdays?: number[];
  repeat_until?: string | null;
  /** Occurrence whose content is being edited; defaults to the first real
   *  occurrence (one-off meetings use their own date). */
  occurrence_date?: string | null;
  /** Content for `occurrence_date`; omitted leaves stored content untouched. */
  occurrence?: MeetingOccurrenceInput;
};

/** Navigation target carried by a reminder 打开/tap notification action. */
export type ReminderOpenTarget = {
  todoId: string | null;
  meetingId: string | null;
  meetingDate: string | null;
};
