// Pure helpers over a flat list of folders (of workflows or types). A folder id of `null`
// is the root.

export interface FolderLike {
  id: string;
  name: string;
  parent_id?: string | null;
}

export type FolderMap<T extends FolderLike = FolderLike> = ReadonlyMap<string, T>;

export const ROOT_LABEL = "Root";

/** Folders from the outermost one down to `folderId` (empty at the root). */
export function folderBreadcrumbs<T extends FolderLike>(folderId: string | null | undefined, byId: FolderMap<T>): T[] {
  const path: T[] = [];
  const seen = new Set<string>();
  let current = folderId ? byId.get(folderId) : undefined;
  while (current && !seen.has(current.id)) {
    seen.add(current.id);
    path.unshift(current);
    current = current.parent_id ? byId.get(current.parent_id) : undefined;
  }
  return path;
}

/** "Finance / Invoices", or "Root". */
export function folderPathLabel(folderId: string | null | undefined, byId: FolderMap, separator = " / "): string {
  return folderBreadcrumbs(folderId, byId).map((f) => f.name).join(separator) || ROOT_LABEL;
}

/** `folderId` and every folder inside it. */
export function folderDescendantIds(folderId: string, folders: readonly FolderLike[]): Set<string> {
  const ids = new Set([folderId]);
  // A set visits what is added while iterating, so this walks down the tree.
  for (const id of ids) {
    for (const f of folders) if (f.parent_id === id) ids.add(f.id);
  }
  return ids;
}

/** Every folder labeled with its path, parents before their children, for a `<select>`. */
export function folderTreeOptions(folders: readonly FolderLike[], excludeSubtreeOf?: string): { id: string; label: string }[] {
  const byId: FolderMap = new Map(folders.map((f) => [f.id, f]));
  const excluded = excludeSubtreeOf ? folderDescendantIds(excludeSubtreeOf, folders) : new Set<string>();
  return folders
    .filter((f) => !excluded.has(f.id))
    .map((f) => ({ id: f.id, path: folderBreadcrumbs(f.id, byId).map((p) => p.name) }))
    .sort((a, b) => comparePaths(a.path, b.path))
    .map(({ id, path }) => ({ id, label: path.join(" / ") }));
}

function comparePaths(a: string[], b: string[]): number {
  for (let i = 0; i < Math.min(a.length, b.length); i += 1) {
    const order = a[i]!.localeCompare(b[i]!);
    if (order !== 0) return order;
  }
  return a.length - b.length;
}
