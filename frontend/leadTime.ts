/** Lead-time units for editors that override the global reminder lead; the
 *  stored value is always seconds. */
export type LeadUnit = "second" | "minute" | "hour" | "day";

export const LEAD_UNIT_SECONDS: Record<LeadUnit, number> = {
  second: 1,
  minute: 60,
  hour: 3600,
  day: 86400,
};

/** Largest per-item early reminder, matching `MAX_REMINDER_LEAD_SECONDS`. */
export const MAX_REMINDER_LEAD_SECONDS = 86400;

export const REMINDER_LEAD_TOO_LONG = "提前提醒不能超过 1 天";

/** Pick the largest whole unit so 7200 -> "2 小时", 90 -> "90 秒". */
export function leadUnitFor(seconds: number): {
  value: string;
  unit: LeadUnit;
} {
  if (seconds > 0 && seconds % 86400 === 0)
    return { value: String(seconds / 86400), unit: "day" };
  if (seconds > 0 && seconds % 3600 === 0)
    return { value: String(seconds / 3600), unit: "hour" };
  if (seconds > 0 && seconds % 60 === 0)
    return { value: String(seconds / 60), unit: "minute" };
  return { value: String(seconds), unit: "second" };
}

/** Three-state editor draft: null/undefined = follow global, 0 = at due time. */
export function leadDraftFor(seconds: number | null | undefined): {
  lead: string;
  lead_unit: LeadUnit;
} {
  if (seconds === null || seconds === undefined)
    return { lead: "", lead_unit: "second" };
  const { value, unit } = leadUnitFor(seconds);
  return { lead: value, lead_unit: unit };
}

/** Convert an editor value+unit to the stored second count. */
export function leadToSeconds(value: string, unit: LeadUnit): number | null {
  const trimmed = value.trim();
  if (!trimmed) return null;
  const n = Number(trimmed);
  if (!Number.isFinite(n)) return null;
  return Math.round(n * LEAD_UNIT_SECONDS[unit]);
}

/** Validate an editor value+unit before converting it to seconds. Empty means
 *  "follow global"; non-numeric, negative and over-one-day values are rejected
 *  with the same message as the Rust validator. */
export function validateLeadDraft(
  value: string,
  unit: LeadUnit,
): string | null {
  const trimmed = value.trim();
  if (!trimmed) return null;
  const n = Number(trimmed);
  if (!Number.isFinite(n) || n < 0) return REMINDER_LEAD_TOO_LONG;
  const seconds = leadToSeconds(trimmed, unit);
  if (seconds === null || seconds > MAX_REMINDER_LEAD_SECONDS)
    return REMINDER_LEAD_TOO_LONG;
  return null;
}

/** Validate a stored/wire second count. */
export function validateReminderLeadSeconds(
  seconds: number | null | undefined,
): string | null {
  if (seconds === null || seconds === undefined) return null;
  if (
    !Number.isInteger(seconds) ||
    seconds < 0 ||
    seconds > MAX_REMINDER_LEAD_SECONDS
  )
    return REMINDER_LEAD_TOO_LONG;
  return null;
}
