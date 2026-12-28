/** Rust `create_category` accepts at most 32 characters for custom ids. */
export const CATEGORY_ID_MAX_LENGTH = 32;

/**
 * Pick an unused custom category id derived from `base`.
 * Same-slug categories get `-2`, `-3`, … suffixes; the base is truncated when
 * needed so the returned id never exceeds the Rust 32-character limit.
 */
export function nextCategoryId(
  base: string,
  existingIds: Iterable<string>,
): string {
  const taken = new Set(existingIds);
  const first = base.slice(0, CATEGORY_ID_MAX_LENGTH);
  if (!taken.has(first)) return first;
  for (let n = 2; ; n++) {
    const suffix = `-${n}`;
    const candidate = `${base.slice(0, CATEGORY_ID_MAX_LENGTH - suffix.length)}${suffix}`;
    if (!taken.has(candidate)) return candidate;
  }
}
