// Pure helpers over the flat list of workflow folders. A folder id of `null` is the root.

import type { WorkflowFolder } from "../../api/types.ts";

export type FolderMap = Map<string, WorkflowFolder>;

export const ROOT_LABEL = "Root";

/** Folders from the outermost one down to `folderId` (empty at the root). */
export function folderBreadcrumbs(folderId: string | null, byId: FolderMap): WorkflowFolder[] {
  const path: WorkflowFolder[] = [];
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
export function folderPathLabel(folderId: string | null, byId: FolderMap): string {
  return folderBreadcrumbs(folderId, byId).map((f) => f.name).join(" / ") || ROOT_LABEL;
}

/** `folderId` and every folder inside it. */
export function folderDescendantIds(folderId: string, folders: WorkflowFolder[]): Set<string> {
  const ids = new Set([folderId]);
  // A set visits what is added while iterating, so this walks down the tree.
  for (const id of ids) {
    for (const f of folders) if (f.parent_id === id) ids.add(f.id);
  }
  return ids;
}

/** Every folder labeled with its path, parents before their children, for a `<select>`. */
export function folderTreeOptions(folders: WorkflowFolder[], excludeSubtreeOf?: string): { id: string; label: string }[] {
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

/** `base`, or "base (2)", "base (3)"… until no existing name matches (ignoring case). */
export function uniqueWorkflowName(base: string, existingNames: Iterable<string>): string {
  const taken = new Set([...existingNames].map((n) => n.trim().toLowerCase()));
  let name = base;
  for (let n = 2; taken.has(name.trim().toLowerCase()); n += 1) name = `${base} (${n})`;
  return name;
}
