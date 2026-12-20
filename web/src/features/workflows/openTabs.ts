// The workflows open as Studio tabs, remembered for the browser tab's session.

const KEY = "caviar.studio.openTabs";
/** Opening more closes the oldest one without unsaved changes. */
const MAX_TABS = 10;

export function loadTabs(): string[] {
  try {
    const raw: unknown = JSON.parse(sessionStorage.getItem(KEY) ?? "[]");
    return Array.isArray(raw) ? [...new Set(raw.filter((id): id is string => typeof id === "string" && id !== ""))] : [];
  } catch {
    return [];
  }
}

export function saveTabs(ids: string[]): void {
  try {
    sessionStorage.setItem(KEY, JSON.stringify(ids));
  } catch {
    // Ignore unavailable storage.
  }
}

/** `ids` with `id` open. Tabs with unsaved changes stay even over the limit. */
export function withTab(ids: string[], id: string, isDirty: (id: string) => boolean): string[] {
  if (ids.includes(id)) return ids;
  const next = [...ids, id];
  const oldest = next.length > MAX_TABS ? next.find((t) => t !== id && !isDirty(t)) : undefined;
  return oldest === undefined ? next : next.filter((t) => t !== oldest);
}

/** The tab to show once `id` closes: its right neighbour, else the left one, else the list. */
export function neighbour(ids: string[], id: string): string | null {
  const i = ids.indexOf(id);
  return ids[i + 1] ?? ids[i - 1] ?? null;
}
