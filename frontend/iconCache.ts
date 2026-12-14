export const MAX_ICON_CACHE_ENTRIES = 256;
export const MAX_ICON_CACHE_BYTES = 2 * 1024 * 1024;

/** Bounded LRU; string byte accounting includes UTF-16 names and data URLs. */
export class IconCache {
  private readonly entries = new Map<string, string>();
  private bytes = 0;

  constructor(
    private readonly maxEntries = MAX_ICON_CACHE_ENTRIES,
    private readonly maxBytes = MAX_ICON_CACHE_BYTES,
  ) {}

  get(name: string): string | undefined {
    const value = this.entries.get(name);
    if (value !== undefined) {
      this.entries.delete(name);
      this.entries.set(name, value);
    }
    return value;
  }

  set(name: string, value: string): void {
    const bytes = (name.length + value.length) * 2;
    if (this.maxEntries <= 0 || bytes > this.maxBytes) return;
    const old = this.entries.get(name);
    if (old !== undefined) {
      this.entries.delete(name);
      this.bytes -= (name.length + old.length) * 2;
    }
    this.entries.set(name, value);
    this.bytes += bytes;
    while (this.entries.size > this.maxEntries || this.bytes > this.maxBytes) {
      const oldest = this.entries.keys().next().value as string | undefined;
      if (oldest === undefined) break;
      const oldValue = this.entries.get(oldest)!;
      this.entries.delete(oldest);
      this.bytes -= (oldest.length + oldValue.length) * 2;
    }
  }

  snapshot(): Record<string, string> {
    return Object.fromEntries(this.entries);
  }

  clear(): void {
    this.entries.clear();
    this.bytes = 0;
  }
}

/** Keep the React state bounded as well as the shared request cache. */
export function mergeIconState(
  previous: Record<string, string>,
  updates: Record<string, string>,
  touchedNames: string[] = [],
): Record<string, string> {
  const next = new IconCache();
  for (const [name, value] of Object.entries(previous)) next.set(name, value);
  for (const name of touchedNames) next.get(name);
  for (const [name, value] of Object.entries(updates)) next.set(name, value);
  const result = next.snapshot();
  if (
    Object.keys(result).length === Object.keys(previous).length &&
    Object.entries(result).every(([name, value]) => previous[name] === value)
  ) {
    return previous;
  }
  return result;
}
