import type { TodoInput } from "./types";
import {
  TODO_TAG_MAX,
  TODO_TAGS_MAX,
  TODO_TITLE_MAX,
  formatDueLabel,
  shiftDay,
  todayKeyOf,
  validateDueDate,
  validateDueTime,
  validateTags,
  validateTodoTitle,
  weekStart,
} from "./todos";

export type QuickAddPatch = Pick<
  TodoInput,
  "title" | "due_date" | "due_time" | "repeat_rule" | "priority" | "tags"
>;

export type QuickAddTokenKind = "repeat" | "date" | "time" | "priority" | "tag";

export type QuickAddToken = {
  /** Stable within one unchanged draft: normalized kind/start/end. */
  id: string;
  kind: QuickAddTokenKind;
  start: number;
  end: number;
  label: string;
  /** True when this span was recognized but the user turned it off. */
  cancelled: boolean;
};

export type QuickAddPreview = {
  title: string;
  dueLabel: string | null;
  repeatLabel: string | null;
  priorityLabel: string | null;
  tags: string[];
  warnings: string[];
};

export type QuickAddResult =
  | {
      ok: true;
      patch: QuickAddPatch;
      preview: QuickAddPreview;
      /** Only recognized spans in the original order; duplicates are excluded. */
      tokens: QuickAddToken[];
    }
  | { ok: false; error: string; preview: null };

type Span = { start: number; end: number };
type Candidate = Omit<QuickAddToken, "id" | "cancelled"> & {
  rank: number;
  patch: Partial<QuickAddPatch>;
  warning?: string;
};

type ScanState = {
  date: string | null;
  time: string | null;
  repeat: "daily" | "weekly" | "monthly" | null;
  priority: number | null;
  tags: string[];
  warnings: string[];
  seen: Set<QuickAddTokenKind>;
};

const DATE_LABELS: Record<string, (now: Date) => string> = {
  今天: (now) => todayKeyOf(now),
  今日: (now) => todayKeyOf(now),
  today: (now) => todayKeyOf(now),
  明天: (now) => shiftDay(todayKeyOf(now), 1),
  明日: (now) => shiftDay(todayKeyOf(now), 1),
  tomorrow: (now) => shiftDay(todayKeyOf(now), 1),
  后天: (now) => shiftDay(todayKeyOf(now), 2),
};
const EN_WEEKDAYS = [
  ["sunday", 0],
  ["monday", 1],
  ["tuesday", 2],
  ["wednesday", 3],
  ["thursday", 4],
  ["friday", 5],
  ["saturday", 6],
  ["sun", 0],
  ["mon", 1],
  ["tue", 2],
  ["wed", 3],
  ["thu", 4],
  ["fri", 5],
  ["sat", 6],
] as const;
const DATE_WORDS = Object.keys(DATE_LABELS);

const WEEKDAY_NUM: Record<string, number> = {
  一: 1,
  二: 2,
  三: 3,
  四: 4,
  五: 5,
  六: 6,
  日: 0,
  天: 0,
};
const WEEKDAY_EN: Record<string, number> = {
  mon: 1,
  monday: 1,
  tue: 2,
  tuesday: 2,
  wed: 3,
  wednesday: 3,
  thu: 4,
  thursday: 4,
  fri: 5,
  friday: 5,
  sat: 6,
  saturday: 6,
  sun: 0,
  sunday: 0,
};

const PRIORITY_LABELS: Record<number, string> = {
  1: "低",
  2: "中",
  3: "高",
};

const PRIORITY_WORDS: Record<string, number> = {
  "!高": 3,
  "!中": 2,
  "!低": 1,
  "!high": 3,
  "!medium": 2,
  "!low": 1,
  "!1": 3,
  "!2": 2,
  "!3": 1,
  "!!": 3,
};

const REPEAT_WORDS: Record<string, "daily" | "weekly" | "monthly"> = {
  每天: "daily",
  每日: "daily",
  daily: "daily",
  "every day": "daily",
  每周: "weekly",
  每星期: "weekly",
  weekly: "weekly",
  "every week": "weekly",
  每月: "monthly",
  monthly: "monthly",
  "every month": "monthly",
};

const pad = (n: number) => String(n).padStart(2, "0");
const weekdayDate = (now: Date, target: number, nextWeek: boolean) => {
  const monday = weekStart(todayKeyOf(now));
  if (nextWeek) return shiftDay(monday, 7 + ((target + 6) % 7));
  const today = todayKeyOf(now);
  const offset =
    (target + 6 - ((new Date(today + "T12:00:00").getDay() + 6) % 7) + 7) % 7;
  return shiftDay(today, offset);
};

function at(text: string, i: number, needle: string): boolean {
  return text.startsWith(needle, i);
}

/** IDs stay stable for an unchanged draft, so the UI can toggle by ID. */
const tokenId = (kind: QuickAddTokenKind, start: number, end: number): string =>
  `${kind}:${start}:${end}`;

function matchWord(text: string, i: number, word: string): boolean {
  if (text.toLowerCase().slice(i).indexOf(word.toLowerCase()) !== 0)
    return false;
  const next = text[i + word.length];
  return next === undefined || !/[a-z0-9]/i.test(next);
}

function repeatCandidate(text: string, i: number, now: Date): Candidate | null {
  const lower = text.slice(i).toLowerCase();
  for (const word of ["every month", "every week", "every day"]) {
    if (lower.startsWith(word) && matchWord(text, i, word))
      return {
        kind: "repeat",
        start: i,
        end: i + word.length,
        label: word,
        rank: 0,
        patch: { repeat_rule: REPEAT_WORDS[word] },
      };
  }
  for (const word of ["monthly", "weekly", "daily"]) {
    if (lower.startsWith(word) && matchWord(text, i, word))
      return {
        kind: "repeat",
        start: i,
        end: i + word.length,
        label: text.slice(i, i + word.length),
        rank: 0,
        patch: { repeat_rule: REPEAT_WORDS[word] },
      };
  }
  for (const word of ["每星期", "每月", "每周", "每天", "每日"]) {
    if (at(text, i, word)) {
      if (word === "每周") {
        const wd = text[i + 2];
        if (wd && WEEKDAY_NUM[wd] !== undefined) {
          return {
            kind: "repeat",
            start: i,
            end: i + 3,
            label: text.slice(i, i + 3),
            rank: 0,
            patch: {
              repeat_rule: "weekly",
              due_date: weekdayDate(now, WEEKDAY_NUM[wd], false),
            },
          };
        }
      }
      return {
        kind: "repeat",
        start: i,
        end: i + word.length,
        label: word,
        rank: 0,
        patch: { repeat_rule: REPEAT_WORDS[word] },
      };
    }
  }
  return null;
}

function dateCandidate(text: string, i: number, now: Date): Candidate | null {
  for (const word of [
    "下周一",
    "下周二",
    "下周三",
    "下周四",
    "下周五",
    "下周六",
    "下周日",
    "下星期天",
    "下星期日",
  ]) {
    if (at(text, i, word)) {
      const target = WEEKDAY_NUM[word[word.length - 1]];
      return {
        kind: "date",
        start: i,
        end: i + word.length,
        label: word,
        rank: 1,
        patch: { due_date: weekdayDate(now, target, true) },
      };
    }
  }
  for (const word of ["星期天", "星期日", "星期"]) {
    if (at(text, i, word)) {
      // 星期X / 星期天 / 星期日: the weekday character is always the third one.
      const target = WEEKDAY_NUM[text[i + 2]];
      if (target === undefined) continue;
      return {
        kind: "date",
        start: i,
        end: i + 3,
        label: text.slice(i, i + 3),
        rank: 1,
        patch: { due_date: weekdayDate(now, target, false) },
      };
    }
  }
  for (const word of ["周"]) {
    if (at(text, i, word)) {
      const target = WEEKDAY_NUM[text[i + 1]];
      if (target === undefined) continue;
      return {
        kind: "date",
        start: i,
        end: i + 2,
        label: text.slice(i, i + 2),
        rank: 1,
        patch: { due_date: weekdayDate(now, target, false) },
      };
    }
  }
  for (const word of DATE_WORDS) {
    if (!matchWord(text, i, word)) continue;
    return {
      kind: "date",
      start: i,
      end: i + word.length,
      label: word,
      rank: 1,
      patch: { due_date: DATE_LABELS[word](now) },
    };
  }
  for (const word of [
    "next monday",
    "next tuesday",
    "next wednesday",
    "next thursday",
    "next friday",
    "next saturday",
    "next sunday",
  ]) {
    if (matchWord(text, i, word)) {
      const target = WEEKDAY_EN[word.slice(5)];
      return {
        kind: "date",
        start: i,
        end: i + word.length,
        label: word,
        rank: 1,
        patch: { due_date: weekdayDate(now, target, true) },
      };
    }
  }
  for (const [word, target] of EN_WEEKDAYS) {
    if (!matchWord(text, i, word)) continue;
    return {
      kind: "date",
      start: i,
      end: i + word.length,
      label: word,
      rank: 1,
      patch: { due_date: weekdayDate(now, target, false) },
    };
  }

  const iso = text.slice(i, i + 10);
  if (/^\d{4}-\d{2}-\d{2}(?![-\d])/.test(iso)) {
    const invalid = validateDueDate(iso) !== null;
    return {
      kind: "date",
      start: i,
      end: i + 10,
      label: iso,
      rank: 1,
      patch: invalid ? {} : { due_date: iso },
      warning: invalid ? "日期无效，已保留在标题中" : undefined,
    };
  }
  const short = text.slice(i, i + 5);
  if (/^\d{2}-\d{2}(?![-\d])/.test(short)) {
    const thisYear = `${now.getFullYear()}-${short}`;
    const date =
      validateDueDate(thisYear) === null && thisYear >= todayKeyOf(now)
        ? thisYear
        : `${now.getFullYear() + 1}-${short}`;
    if (validateDueDate(date) === null) {
      return {
        kind: "date",
        start: i,
        end: i + 5,
        label: short,
        rank: 1,
        patch: { due_date: date },
      };
    }
  }
  return null;
}

function timeValue(
  hour: number,
  minute: number,
): { value: string; warning?: string } {
  const value =
    Number.isInteger(hour) && Number.isInteger(minute)
      ? `${pad(hour)}:${pad(minute)}`
      : "";
  if (!value || validateDueTime(value) !== null)
    return { value: "", warning: "时间无效，已保留在标题中" };
  return { value };
}

function meridiemTime(
  rawHour: number,
  minute: number,
  suffix: string,
): { value: string; warning?: string } {
  if (rawHour < 1 || rawHour > 12)
    return { value: "", warning: "时间无效，已保留在标题中" };
  const hour = (rawHour % 12) + (suffix.toLowerCase() === "pm" ? 12 : 0);
  return timeValue(hour, minute);
}

function timeCandidate(text: string, i: number): Candidate | null {
  const rest = text.slice(i);
  const colon = rest.match(/^(\d{1,2}):(\d{2})(?!\d)(?:\s*(am|pm)\b)?/i);
  if (colon) {
    const rawHour = Number(colon[1]);
    const minute = Number(colon[2]);
    const value = colon[3]
      ? meridiemTime(rawHour, minute, colon[3])
      : timeValue(rawHour, minute);
    return {
      kind: "time",
      start: i,
      end: i + colon[0].length,
      label: colon[0],
      rank: 2,
      patch: value.value ? { due_time: value.value } : {},
      warning: value.warning,
    };
  }
  const en = rest.match(/^(\d{1,2})\s*(am|pm)\b/i);
  if (en) {
    const value = meridiemTime(Number(en[1]), 0, en[2]);
    return {
      kind: "time",
      start: i,
      end: i + en[0].length,
      label: en[0],
      rank: 2,
      patch: value.value ? { due_time: value.value } : {},
      warning: value.warning,
    };
  }
  const zh = text
    .slice(i)
    .match(/^(上午|早上|下午|晚上|中午)?\s*(\d{1,2})\s*[点时]\s*(半)?/);
  if (!zh) return null;
  let hour = Number(zh[2]);
  const half = Boolean(zh[3]);
  if (zh[1] === "下午" || zh[1] === "晚上") hour += hour < 12 ? 12 : 0;
  if (zh[1] === "上午" || zh[1] === "早上") hour = hour === 12 ? 0 : hour;
  if (zh[1] === "中午") hour = hour === 12 ? 12 : hour + 12;
  const value = timeValue(hour, half ? 30 : 0);
  return {
    kind: "time",
    start: i,
    end: i + zh[0].length,
    label: zh[0],
    rank: 2,
    patch: value.value ? { due_time: value.value } : {},
    warning:
      value.warning ??
      (!zh[1] && hour >= 1 && hour <= 11
        ? "未指定上午/下午，按 24 小时制解释"
        : undefined),
  };
}

function priorityCandidate(text: string, i: number): Candidate | null {
  for (const word of ["!high", "!medium", "!low"]) {
    if (matchWord(text, i, word)) {
      return {
        kind: "priority",
        start: i,
        end: i + word.length,
        label: text.slice(i, i + word.length),
        rank: 3,
        patch: { priority: PRIORITY_WORDS[word] },
      };
    }
  }
  for (const word of ["!!", "!高", "!中", "!低"]) {
    if (at(text, i, word)) {
      return {
        kind: "priority",
        start: i,
        end: i + word.length,
        label: word,
        rank: 3,
        patch: { priority: PRIORITY_WORDS[word] },
      };
    }
  }
  for (const word of ["!1", "!2", "!3"]) {
    if (matchWord(text, i, word)) {
      return {
        kind: "priority",
        start: i,
        end: i + word.length,
        label: word,
        rank: 3,
        patch: { priority: PRIORITY_WORDS[word] },
      };
    }
  }
  return null;
}

function tagCandidate(text: string, i: number): Candidate | null {
  if (text[i] !== "#") return null;
  const rest = text.slice(i + 1);
  const match = rest.match(/^[\p{L}\p{N}_./-]+/u);
  if (!match) return null;
  const value = match[0];
  const label = `#${value}`;
  const warning =
    value.length > TODO_TAG_MAX
      ? "标签超过 24 个字符，已保留在标题中"
      : undefined;
  return {
    kind: "tag",
    start: i,
    end: i + label.length,
    label,
    rank: 4,
    patch: { tags: [value] },
    warning,
  };
}

export function formatQuickAddPreview(preview: QuickAddPreview): string {
  const parts = [`标题：${preview.title}`];
  if (preview.dueLabel) parts.push(`截止：${preview.dueLabel}`);
  if (preview.repeatLabel) parts.push(`重复：${preview.repeatLabel}`);
  if (preview.priorityLabel) parts.push(`优先级：${preview.priorityLabel}`);
  if (preview.tags.length)
    parts.push(`标签：${preview.tags.map((t) => `#${t}`).join(" ")}`);
  if (preview.warnings.length)
    parts.push(`提示：${preview.warnings.join("；")}`);
  return parts.join(" · ");
}

/** Map normalized indices back to the original string so cancelled tokens can
 *  be restored exactly as typed (including full-width punctuation). NFKC can
 *  change code-point counts; unmapped positions fall back to normalized text. */
function normalizedSourceMap(raw: string, normalized: string): number[] {
  const map: number[] = [];
  let cursor = 0;
  for (let i = 0; i < normalized.length; i++) {
    const char = normalized[i];
    while (cursor < raw.length) {
      const source = raw[cursor];
      if (
        source === char ||
        (/\s/.test(source) && char === " ") ||
        source.normalize("NFKC") === char
      )
        break;
      cursor++;
    }
    if (cursor >= raw.length) return [];
    map.push(cursor++);
  }
  return map;
}

export function parseQuickAdd(
  raw: string,
  now: Date = new Date(),
  cancelledIds: readonly string[] = [],
): QuickAddResult {
  const text = raw.normalize("NFKC").replace(/\s+/g, " ").trim();
  const sourceMap = normalizedSourceMap(raw, text);
  const disabled = new Set(cancelledIds);
  const state: ScanState = {
    date: null,
    time: null,
    repeat: null,
    priority: null,
    tags: [],
    warnings: [],
    seen: new Set(),
  };
  const warning = (message: string) => {
    if (!state.warnings.includes(message)) state.warnings.push(message);
  };
  const keptSpans: Span[] = [];
  const disabledSpans: (Span & { original: string })[] = [];
  const tokens: QuickAddToken[] = [];
  let disabledRepeat = false;
  let disabledDate = false;
  let acceptedTimeSpan: Span | null = null;
  const restoreOriginal = (span: Span): string =>
    sourceMap.length && span.end <= sourceMap.length
      ? raw.slice(sourceMap[span.start], sourceMap[span.end - 1] + 1)
      : "";

  for (let i = 0; i < text.length;) {
    const repeat = repeatCandidate(text, i, now);
    const date = dateCandidate(text, i, now);
    const time = timeCandidate(text, i);
    const priority = priorityCandidate(text, i);
    const tag = tagCandidate(text, i);
    const candidates = [repeat, date, time, priority, tag].filter(
      (c): c is Candidate => Boolean(c),
    );
    const invalidNumeric = candidates.find(
      (c) => /^\d/.test(c.label) && Boolean(c.warning),
    );
    const best =
      invalidNumeric &&
      !candidates.some(
        (c) =>
          c.kind !== invalidNumeric.kind &&
          !c.warning &&
          c.rank > invalidNumeric.rank &&
          Object.keys(c.patch).length > 0,
      )
        ? invalidNumeric
        : [...candidates].sort((a, b) => a.rank - b.rank || b.end - a.end)[0];
    if (!best) {
      i++;
      continue;
    }
    const id = tokenId(best.kind, best.start, best.end);
    const patch = best.patch;
    const accepted =
      best.kind === "date"
        ? !state.seen.has("date") && Boolean(patch.due_date)
        : best.kind === "time"
          ? !state.seen.has("time") && Boolean(patch.due_time)
          : best.kind === "repeat"
            ? !state.seen.has("repeat") && Boolean(patch.repeat_rule)
            : best.kind === "priority"
              ? !state.seen.has("priority") && patch.priority !== undefined
              : !best.warning && state.tags.length < TODO_TAGS_MAX;
    if (disabled.has(id)) {
      if (!tokens.some((token) => token.id === id)) {
        tokens.push({
          id,
          kind: best.kind,
          start: best.start,
          end: best.end,
          label: best.label,
          cancelled: true,
        });
      }
      if (best.kind === "repeat") disabledRepeat = true;
      if (best.kind === "date") disabledDate = true;
      disabledSpans.push({
        start: best.start,
        end: best.end,
        original: restoreOriginal({ start: best.start, end: best.end }),
      });
      // Keep the whole canceled span as text. Skipping only its first character
      // would recognize nested words such as 周一 inside 每周一 again.
      i = best.end;
      continue;
    }
    if (!tokens.some((token) => token.id === id)) {
      tokens.push({
        id,
        kind: best.kind,
        start: best.start,
        end: best.end,
        label: best.label,
        cancelled: false,
      });
    }
    if (accepted) {
      keptSpans.push({ start: best.start, end: best.end });
      if (best.kind === "time")
        acceptedTimeSpan = { start: best.start, end: best.end };
    }
    if (!disabled.has(id)) {
      switch (best.kind) {
        case "date":
          if (state.seen.has("date")) warning("已忽略额外的日期");
          if (accepted && patch.due_date) state.date = patch.due_date;
          state.seen.add("date");
          if (best.warning) warning(best.warning);
          break;
        case "time":
          if (state.seen.has("time")) warning("已忽略额外的时间");
          if (accepted && patch.due_time) state.time = patch.due_time;
          state.seen.add("time");
          if (best.warning) warning(best.warning);
          break;
        case "repeat":
          if (state.seen.has("repeat")) warning("已忽略额外的重复规则");
          if (accepted && patch.repeat_rule)
            state.repeat = patch.repeat_rule as "daily" | "weekly" | "monthly";
          if (accepted && patch.due_date && !state.date)
            state.date = patch.due_date;
          state.seen.add("repeat");
          break;
        case "priority":
          if (state.seen.has("priority")) warning("已忽略额外的优先级");
          if (accepted && patch.priority !== undefined)
            state.priority = patch.priority;
          state.seen.add("priority");
          break;
        case "tag":
          if (accepted) {
            const value = patch.tags?.[0];
            if (
              value &&
              !state.tags.some((t) => t.toLowerCase() === value.toLowerCase())
            )
              state.tags.push(value);
          } else if (best.warning) warning(best.warning);
          else if (state.tags.length >= TODO_TAGS_MAX) warning("标签超过 8 个");
          state.seen.add("tag");
          break;
      }
    }
    i = best.end;
  }

  if (state.repeat && !state.date && !disabledRepeat) {
    state.date = todayKeyOf(now);
    warning("重复任务从今天开始");
  }
  if (state.time && !state.date && !disabledDate) state.date = todayKeyOf(now);
  if (state.time && !state.date && disabledDate) {
    // A cancelled date must not leave a lone due_time behind: the backend
    // contract requires due_time to be paired with due_date. Cancel the time
    // token too and return its original text to the title.
    state.time = null;
    if (acceptedTimeSpan) {
      const span = acceptedTimeSpan;
      const index = keptSpans.findIndex(
        (item) => item.start === span.start && item.end === span.end,
      );
      if (index !== -1) keptSpans.splice(index, 1);
      const token = tokens.find(
        (item) => item.id === tokenId("time", span.start, span.end),
      );
      if (token) token.cancelled = true;
    }
    warning("缺少截止日期，时间已保留在标题中");
  }
  if (state.time && state.date) {
    const [year, month, day] = state.date.split("-").map(Number);
    const [hour, minute] = state.time.split(":").map(Number);
    const due = new Date(year, month - 1, day, hour, minute);
    if (due.getTime() < now.getTime()) {
      warning(
        state.date === todayKeyOf(now) ? "时间已过，仍按今天设置" : "时间已过",
      );
    }
  }
  const keptRawSpans: Span[] = sourceMap.length
    ? keptSpans
        .filter((span) => span.end <= sourceMap.length)
        .map((span) => ({
          start: sourceMap[span.start],
          end: sourceMap[span.end - 1] + 1,
        }))
    : keptSpans;
  let cleaned = "";
  let cursor = 0;
  for (const span of keptRawSpans.sort((a, b) => a.start - b.start)) {
    if (span.start < cursor) continue;
    cleaned += (sourceMap.length ? raw : text).slice(cursor, span.start) + " ";
    cursor = span.end;
  }
  cleaned += (sourceMap.length ? raw : text).slice(cursor);
  cleaned = cleaned
    .replace(/\s+/g, " ")
    .trim()
    .replace(/^[,，。、;；:：\-—]+|[,，。、;；:：\-—]+$/g, "")
    .trim();
  const titleError = validateTodoTitle(cleaned);
  if (titleError) return { ok: false, error: titleError, preview: null };

  const patch: QuickAddPatch = { title: cleaned };
  if (state.date) patch.due_date = state.date;
  if (state.time) patch.due_time = state.time;
  if (state.repeat) patch.repeat_rule = state.repeat;
  if (state.priority !== null) patch.priority = state.priority;
  if (state.tags.length) patch.tags = state.tags;

  // `formatDueLabel` uses month-day plus optional year for dates other than
  // today/tomorrow; the preview must use the same rule.
  const previewDueLabel = state.date
    ? formatDueLabel(
        {
          id: "quick-add",
          title: cleaned,
          notes: "",
          done: false,
          archived: false,
          created_at: new Date(now).toISOString(),
          done_at: null,
          due_date: state.date,
          due_time: state.time,
          repeat_rule: state.repeat,
          duration_minutes: null,
          reminder_lead_seconds: null,
          priority: state.priority ?? 0,
          tags: state.tags,
          parent_id: null,
          progress: [],
        },
        now,
      )
    : null;
  const preview: QuickAddPreview = {
    title: cleaned,
    dueLabel: previewDueLabel,
    repeatLabel: state.repeat
      ? { daily: "每天", weekly: "每周", monthly: "每月" }[state.repeat]
      : null,
    priorityLabel:
      state.priority === null ? null : PRIORITY_LABELS[state.priority],
    tags: state.tags,
    warnings: state.warnings,
  };
  return { ok: true, patch, preview, tokens };
}

export function quickAddToTodoInput(
  patch: QuickAddPatch,
  parentId: string | null = null,
): TodoInput {
  return { ...patch, parent_id: parentId };
}
