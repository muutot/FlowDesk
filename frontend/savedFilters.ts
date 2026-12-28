import type { TodoInput, TodoItem } from "./types";

/** A saved filter is only a view preference: it never changes todos.json. */
export type TodoSavedFilterField =
  "title" | "notes" | "tags" | "priority" | "due_date" | "status";

export type TodoSavedFilterOperator =
  | "contains"
  | "not_contains"
  | "equals"
  | "not_equals"
  | "gte"
  | "lte"
  | "is_empty"
  | "not_empty"
  | "before"
  | "after"
  | "relative";

export type TodoSavedFilterRelative =
  "today" | "tomorrow" | "this_week" | "overdue" | "soon";

export type TodoSavedFilterCondition = {
  field: TodoSavedFilterField;
  operator: TodoSavedFilterOperator;
  value?: string | number;
};

export type TodoSavedFilter = {
  id: string;
  name: string;
  match: "all" | "any";
  conditions: TodoSavedFilterCondition[];
};

export type TodoSavedFilterView =
  { type: "all" } | { type: "saved"; id: string };

export const TODO_FILTER_KEY = "flowdesk-todo-filters";
export const TODO_FILTER_VIEW_KEY = "flowdesk-todo-filter-view";
export const TODO_FILTER_NAME_MAX = 24;
export const TODO_FILTER_MAX = 20;
export const TODO_FILTER_CONDITIONS_MAX = 8;

const TEXT_FIELDS: TodoSavedFilterField[] = ["title", "notes", "tags"];
const DATE_FIELDS: TodoSavedFilterField[] = ["due_date"];

let savedFilterIdCounter = 0;

/** Fresh, non-empty identifier for a new filter draft; never collides with
 *  an existing id even when Date.now()/Math.random() repeat in one tick. */
export function createSavedFilterId(
  existingIds: Iterable<string> = [],
): string {
  const taken = new Set(existingIds);
  let id = "";
  do {
    savedFilterIdCounter += 1;
    id = `filter-${Date.now().toString(36)}-${savedFilterIdCounter.toString(36)}-${Math.random()
      .toString(36)
      .slice(2, 8)}`;
  } while (taken.has(id));
  return id;
}

export function createSavedFilterDraft(
  existingIds: Iterable<string> = [],
): TodoSavedFilter {
  return {
    id: createSavedFilterId(existingIds),
    name: "",
    match: "all",
    conditions: [{ field: "title", operator: "contains", value: "" }],
  };
}

export type SaveSavedFilterResult =
  | {
      ok: true;
      filters: TodoSavedFilter[];
      saved: TodoSavedFilter;
      created: boolean;
    }
  | { ok: false; error: string };

/** Validate and upsert one draft; write and parse boundaries both require a
 *  non-empty id so an unsaved draft can never overwrite a saved filter. */
export function saveSavedFilter(
  filters: TodoSavedFilter[],
  draft: TodoSavedFilter,
): SaveSavedFilterResult {
  const id = draft.id.trim();
  if (!id) return { ok: false, error: "筛选标识无效，请重新新建" };
  const name = draft.name.trim();
  if (!name) return { ok: false, error: "请填写筛选名称" };
  const conditions: TodoSavedFilterCondition[] = draft.conditions.flatMap(
    (condition): TodoSavedFilterCondition[] => {
      if (
        condition.operator === "is_empty" ||
        condition.operator === "not_empty"
      )
        return [{ field: condition.field, operator: condition.operator }];
      const value = condition.value;
      if (value === undefined || value === "") return [];
      if (!allowsConditionValue(condition.field, condition.operator, value))
        return [];
      return [{ ...condition, value }];
    },
  );
  if (!conditions.length) return { ok: false, error: "至少填写一个有效条件" };
  const saved: TodoSavedFilter = {
    ...draft,
    id,
    name: name.slice(0, TODO_FILTER_NAME_MAX),
    conditions,
  };
  const exists = filters.some((entry) => entry.id === id);
  if (!exists && filters.length >= TODO_FILTER_MAX)
    return { ok: false, error: `最多保存 ${TODO_FILTER_MAX} 个筛选` };
  const nextFilters = exists
    ? filters.map((entry) => (entry.id === id ? saved : entry))
    : [...filters, saved];
  return { ok: true, filters: nextFilters, saved, created: !exists };
}

const pad = (n: number) => String(n).padStart(2, "0");
const dayKey = (d: Date) =>
  `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
const shiftKey = (key: string, days: number) => {
  const d = new Date(`${key}T12:00:00`);
  d.setDate(d.getDate() + days);
  return dayKey(d);
};

const isObject = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

const LEGACY_ABSOLUTE_DATE = /^\d{4}-\d{2}-\d{2}$/;

/** The due_date editor only offers relative words now. Legacy saved filters may
 *  still use before/after/equals, but only with an absolute YYYY-MM-DD value:
 *  comparing a relative word against a date key is meaningless. */
function allowsConditionValue(
  field: TodoSavedFilterField,
  operator: TodoSavedFilterOperator,
  value: string | number,
): boolean {
  if (
    field === "due_date" &&
    (operator === "before" || operator === "after" || operator === "equals")
  )
    return typeof value === "string" && LEGACY_ABSOLUTE_DATE.test(value);
  return true;
}

function parseCondition(raw: unknown): TodoSavedFilterCondition | null {
  if (!isObject(raw)) return null;
  const { field, operator, value } = raw;
  if (
    field !== "title" &&
    field !== "notes" &&
    field !== "tags" &&
    field !== "priority" &&
    field !== "due_date" &&
    field !== "status"
  )
    return null;
  if (
    operator !== "contains" &&
    operator !== "not_contains" &&
    operator !== "equals" &&
    operator !== "not_equals" &&
    operator !== "gte" &&
    operator !== "lte" &&
    operator !== "is_empty" &&
    operator !== "not_empty" &&
    operator !== "before" &&
    operator !== "after" &&
    operator !== "relative"
  )
    return null;
  if (operator === "is_empty" || operator === "not_empty")
    return { field, operator };
  const condition: TodoSavedFilterCondition = { field, operator };
  if (typeof value === "string") condition.value = value.slice(0, 200);
  if (typeof value === "number" && Number.isFinite(value))
    condition.value = value;
  if (condition.value === undefined) return null;
  if (!allowsConditionValue(field, operator, condition.value)) return null;
  return condition;
}

/** Tolerant parser: unknown fields/operators are dropped, not allowed to crash
 *  the list tab. localStorage is user-editable and browser preview may be
 *  restricted, so callers catch storage errors separately. */
export function parseSavedFilters(raw: string | null): TodoSavedFilter[] {
  if (!raw) return [];
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    const seenIds = new Set<string>();
    return parsed.slice(0, TODO_FILTER_MAX).flatMap((entry) => {
      if (!isObject(entry)) return [];
      const id = typeof entry.id === "string" ? entry.id.trim() : "";
      const name = typeof entry.name === "string" ? entry.name.trim() : "";
      if (!id || !name || seenIds.has(id)) return [];
      const conditions = Array.isArray(entry.conditions)
        ? entry.conditions
            .slice(0, TODO_FILTER_CONDITIONS_MAX)
            .map(parseCondition)
            .filter((c): c is TodoSavedFilterCondition => Boolean(c))
        : [];
      if (!conditions.length) return [];
      seenIds.add(id);
      return [
        {
          id,
          name: name.slice(0, TODO_FILTER_NAME_MAX),
          match: entry.match === "any" ? "any" : "all",
          conditions,
        } satisfies TodoSavedFilter,
      ];
    });
  } catch {
    return [];
  }
}

export function formatSavedFilters(filters: TodoSavedFilter[]): string {
  return JSON.stringify(filters.slice(0, TODO_FILTER_MAX));
}

export function parseFilterView(raw: string | null): TodoSavedFilterView {
  if (!raw) return { type: "all" };
  try {
    const parsed: unknown = JSON.parse(raw);
    if (
      isObject(parsed) &&
      parsed.type === "saved" &&
      typeof parsed.id === "string"
    ) {
      const id = parsed.id.trim();
      if (id) return { type: "saved", id };
    }
  } catch {
    // Malformed view preference just falls back to all tasks.
  }
  return { type: "all" };
}

export function formatFilterView(view: TodoSavedFilterView): string {
  return JSON.stringify(view);
}

function fieldValue(
  item: TodoItem | TodoInput,
  field: TodoSavedFilterField,
): string | number {
  switch (field) {
    case "title":
      return item.title ?? "";
    case "notes":
      return "notes" in item ? (item.notes ?? "") : "";
    case "tags":
      return (item.tags ?? []).join(" ");
    case "priority":
      return "priority" in item ? (item.priority ?? 0) : 0;
    case "due_date":
      return item.due_date ?? "";
    case "status":
      return "done" in item ? (item.done ? "done" : "active") : "active";
  }
}

function relativeMatches(
  date: string,
  relative: TodoSavedFilterRelative,
  now: Date,
): boolean {
  const today = dayKey(now);
  switch (relative) {
    case "today":
      return date === today;
    case "tomorrow":
      return date === shiftKey(today, 1);
    case "this_week": {
      const monday = new Date(`${today}T12:00:00`);
      monday.setDate(monday.getDate() - ((monday.getDay() + 6) % 7));
      const start = dayKey(monday);
      const end = shiftKey(start, 6);
      return date >= start && date <= end;
    }
    case "overdue":
      return Boolean(date) && date < today;
    case "soon": {
      const end = shiftKey(today, 7);
      return Boolean(date) && date >= today && date <= end;
    }
  }
}

export function matchesSavedFilterCondition(
  condition: TodoSavedFilterCondition,
  item: TodoItem | TodoInput,
  now: Date = new Date(),
): boolean {
  const raw = fieldValue(item, condition.field);
  const text = String(raw).toLowerCase();
  const value = condition.value;
  // Legacy saved filters may store a numeric priority value while newer ones
  // store the string form from the value dropdown; normalize both so equals /
  // not_equals compare like with like.
  const textValue = value === undefined ? "" : String(value).toLowerCase();
  if (!allowsConditionValue(condition.field, condition.operator, value ?? ""))
    return false;
  switch (condition.operator) {
    case "contains":
      return text.includes(textValue);
    case "not_contains":
      return !text.includes(textValue);
    case "equals":
      return text === textValue;
    case "not_equals":
      return text !== textValue;
    case "gte":
      return (
        typeof raw === "number" && typeof value === "number" && raw >= value
      );
    case "lte":
      return (
        typeof raw === "number" && typeof value === "number" && raw <= value
      );
    case "is_empty":
      return text.length === 0;
    case "not_empty":
      return text.length > 0;
    case "before":
      return Boolean(text) && text < textValue;
    case "after":
      return Boolean(text) && text > textValue;
    case "relative":
      return relativeMatches(text, value as TodoSavedFilterRelative, now);
  }
}

export function matchesSavedFilter(
  filter: TodoSavedFilter,
  item: TodoItem | TodoInput,
  now: Date = new Date(),
): boolean {
  if (!filter.conditions.length) return false;
  const results = filter.conditions.map((c) =>
    matchesSavedFilterCondition(c, item, now),
  );
  return filter.match === "any"
    ? results.some(Boolean)
    : results.every(Boolean);
}

export function filterDescription(filter: TodoSavedFilter): string {
  return filter.conditions
    .map((condition) => {
      const field = {
        title: "标题",
        notes: "备注",
        tags: "标签",
        priority: "优先级",
        due_date: "截止日期",
        status: "状态",
      }[condition.field];
      const operator = {
        contains: "包含",
        not_contains: "不包含",
        equals: "等于",
        not_equals: "不等于",
        gte: "至少",
        lte: "至多",
        is_empty: "为空",
        not_empty: "非空",
        before: "早于",
        after: "晚于",
        relative: "属于",
      }[condition.operator];
      return condition.value === undefined
        ? `${field} ${operator}`
        : `${field} ${operator} ${condition.value}`;
    })
    .join(filter.match === "any" ? " 或 " : " 且 ");
}

export const SAVED_FILTER_OPERATORS: Record<
  TodoSavedFilterField,
  { value: TodoSavedFilterOperator; label: string }[]
> = {
  title: [
    { value: "contains", label: "包含" },
    { value: "not_contains", label: "不包含" },
    { value: "equals", label: "等于" },
    { value: "not_equals", label: "不等于" },
    { value: "is_empty", label: "为空" },
    { value: "not_empty", label: "非空" },
  ],
  notes: [
    { value: "contains", label: "包含" },
    { value: "not_contains", label: "不包含" },
    { value: "is_empty", label: "为空" },
    { value: "not_empty", label: "非空" },
  ],
  tags: [
    { value: "contains", label: "包含" },
    { value: "not_contains", label: "不包含" },
    { value: "is_empty", label: "为空" },
    { value: "not_empty", label: "非空" },
  ],
  priority: [
    { value: "gte", label: "至少" },
    { value: "lte", label: "至多" },
    { value: "equals", label: "等于" },
  ],
  due_date: [
    { value: "relative", label: "相对日期" },
    { value: "is_empty", label: "为空" },
    { value: "not_empty", label: "非空" },
  ],
  status: [
    { value: "equals", label: "等于" },
    { value: "not_equals", label: "不等于" },
  ],
};

export const SAVED_FILTER_VALUES: Record<
  TodoSavedFilterField,
  { value: string; label: string }[]
> = {
  title: [],
  notes: [],
  tags: [],
  priority: [
    { value: "0", label: "无" },
    { value: "1", label: "低" },
    { value: "2", label: "中" },
    { value: "3", label: "高" },
  ],
  due_date: [
    { value: "today", label: "今天" },
    { value: "tomorrow", label: "明天" },
    { value: "this_week", label: "本周" },
    { value: "overdue", label: "已逾期" },
    { value: "soon", label: "未来 7 天" },
  ],
  status: [
    { value: "active", label: "未完成" },
    { value: "done", label: "已完成" },
  ],
};
