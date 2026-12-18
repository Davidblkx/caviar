// Building blocks of the folder views (workflows and types): breadcrumbs, search-result
// badges and drag-and-drop moving.

import { useState, type DragEvent } from "react";
import { Link } from "react-router-dom";
import { ChevronRight, Folder } from "lucide-react";
import { folderDescendantIds, type FolderLike } from "../lib/folderUtils.ts";

/** Something that can be dragged to another folder. */
export interface DragEntry {
  kind: "item" | "folder";
  id: string;
  parentId: string | null;
}

/**
 * Drag-and-drop moving. The dragged entry is kept in state because browsers hide the drag
 * data until the drop, while targets must decide during `dragover`.
 */
export function useFolderDrag<T extends DragEntry>(dragType: string, folders: readonly FolderLike[], onMove: (entry: T, target: string | null) => void) {
  const [dragged, setDragged] = useState<T | null>(null);
  // The hovered drop target; `undefined` when there is none (`null` is the root).
  const [dropTarget, setDropTarget] = useState<string | null | undefined>(undefined);

  const canDrop = (target: string | null): boolean => {
    if (!dragged || dragged.parentId === target) return false;
    return dragged.kind === "item" || target === null || !folderDescendantIds(dragged.id, folders).has(target);
  };
  const stop = () => {
    setDragged(null);
    setDropTarget(undefined);
  };

  return {
    dragProps: (entry: T) => ({
      draggable: true,
      onDragStart: (e: DragEvent) => {
        e.dataTransfer.setData(dragType, JSON.stringify({ kind: entry.kind, id: entry.id }));
        e.dataTransfer.effectAllowed = "move";
        setDragged(entry);
      },
      onDragEnd: stop,
    }),
    dropProps: (target: string | null) => ({
      onDragOver: (e: DragEvent) => {
        if (!canDrop(target)) return;
        e.preventDefault();
        e.dataTransfer.dropEffect = "move";
        setDropTarget(target);
      },
      onDragLeave: (e: DragEvent) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) {
          setDropTarget((cur) => (cur === target ? undefined : cur));
        }
      },
      onDrop: (e: DragEvent) => {
        if (!dragged || !canDrop(target)) return;
        e.preventDefault();
        stop();
        onMove(dragged, target);
      },
    }),
    dropClass: (target: string | null) => (dropTarget === target ? "bg-accent-blue/10 ring-1 ring-accent-blue ring-inset" : ""),
  };
}

/** Path of the open folder. Every segment, the root included, is a drop target. */
export function FolderCrumbs({
  rootLabel,
  path,
  urlOf,
  onNavigate,
  drag,
}: {
  rootLabel: string;
  /** From the outermost folder down to the open one; empty at the root. */
  path: FolderLike[];
  urlOf: (folderId: string | null) => string;
  onNavigate: () => void;
  drag: Pick<ReturnType<typeof useFolderDrag>, "dropProps" | "dropClass">;
}) {
  const crumb = (id: string | null, label: string, here: boolean) => (
    <Link
      to={urlOf(id)}
      draggable={false}
      onClick={onNavigate}
      aria-current={here ? "page" : undefined}
      className={`max-w-56 truncate rounded px-1.5 py-1 ${here ? "font-medium text-bright" : "text-muted hover:text-accent-blue"} ${drag.dropClass(id)}`}
      {...drag.dropProps(id)}
    >
      {label}
    </Link>
  );
  return (
    <nav aria-label="Folder path" className="flex min-w-0 flex-wrap items-center text-[13px]">
      {crumb(null, rootLabel, path.length === 0)}
      {path.map((f, i) => (
        <span key={f.id} className="flex min-w-0 items-center">
          <ChevronRight className="size-3.5 shrink-0 text-muted" aria-hidden />
          {crumb(f.id, f.name, i === path.length - 1)}
        </span>
      ))}
    </nav>
  );
}

/** Where a search result lives; opens that folder. */
export function FolderBadge({ to, label, onOpen }: { to: string; label: string; onOpen: () => void }) {
  return (
    <Link
      to={to}
      draggable={false}
      onClick={onOpen}
      className="mt-0.5 inline-flex max-w-full items-center gap-1 text-[11px] text-muted hover:text-accent-blue"
    >
      <Folder className="size-3 shrink-0" aria-hidden />
      <span className="truncate">{label}</span>
    </Link>
  );
}

const count = (n: number, noun: string) => `${n} ${noun}${n === 1 ? "" : "s"}`;

/** "2 folders · 4 types", or "Empty". */
export function folderContents(folders: number, items: number, noun: string): string {
  if (folders + items === 0) return "Empty";
  return [...(folders ? [count(folders, "folder")] : []), ...(items ? [count(items, noun)] : [])].join(" · ");
}
