import { useState } from "react";
import { Link, useSearchParams } from "react-router-dom";
import { Braces, Folder, FolderInput, FolderPlus, Pencil, Plus, Search, Trash2, X } from "lucide-react";
import { errorMessage } from "../api/client.ts";
import type { CustomType, CustomTypeInput, TypeFolder } from "../api/types.ts";
import { FolderBadge, FolderCrumbs, folderContents, useFolderDrag, type DragEntry } from "../components/FolderExplorer.tsx";
import { FolderFormModal, MoveToFolderModal } from "../components/FolderModals.tsx";
import PageHeader from "../components/PageHeader.tsx";
import { useToast } from "../components/Toast.tsx";
import { Button, EmptyState, ErrorBanner, Spinner, inputCls } from "../components/ui.tsx";
import JsonImportDrawer from "../features/types/JsonImportDrawer.tsx";
import TypeFormDrawer from "../features/types/TypeFormDrawer.tsx";
import { TypeContents, TypeKindBadge, typeSize } from "../features/types/TypeSummary.tsx";
import { typeQualifiedName } from "../features/types/typeModel.ts";
import {
  useCreateCustomType,
  useCreateTypeFolder,
  useCustomTypes,
  useDeleteCustomType,
  useDeleteTypeFolder,
  useMoveCustomTypeFolder,
  useTypeFolders,
  useTypeFoldersById,
  useTypesById,
  useUpdateCustomType,
  useUpdateTypeFolder,
} from "../features/types/typesApi.ts";
import { folderBreadcrumbs, folderPathLabel } from "../lib/folderUtils.ts";

/** A row that can be moved to another folder. */
type Item = DragEntry & { name: string };

const typeItem = (t: CustomType): Item => ({ kind: "item", id: t.id, name: t.name, parentId: t.folder_id ?? null });
const folderItem = (f: TypeFolder): Item => ({ kind: "folder", id: f.id, name: f.name, parentId: f.parent_id ?? null });

const DRAG_TYPE = "application/x-caviar-type-item";

const folderUrl = (folderId: string | null) => (folderId ? `/types?folder=${folderId}` : "/types");

const byName = (a: { name: string }, b: { name: string }) => a.name.localeCompare(b.name);

/** Global Complex Types: reusable structs and enums for workflows, forms and LLM schemas. */
export default function TypesPage() {
  const types = useCustomTypes();
  const typesById = useTypesById();
  const folders = useTypeFolders();
  const foldersById = useTypeFoldersById();
  const create = useCreateCustomType();
  const update = useUpdateCustomType();
  const remove = useDeleteCustomType();
  const moveType = useMoveCustomTypeFolder();
  const createFolder = useCreateTypeFolder();
  const updateFolder = useUpdateTypeFolder();
  const removeFolder = useDeleteTypeFolder();
  const toast = useToast();
  const [params] = useSearchParams();
  const [query, setQuery] = useState("");
  const [editing, setEditing] = useState<CustomType | "new" | null>(null);
  const [importing, setImporting] = useState(false);
  const [editingFolder, setEditingFolder] = useState<TypeFolder | "new" | null>(null);
  const [moving, setMoving] = useState<Item | null>(null);

  const allTypes = types.data ?? [];
  const allFolders = folders.data ?? [];
  // A folder deleted meanwhile shows the root.
  const requested = params.get("folder");
  const currentId = requested && foldersById.has(requested) ? requested : null;

  const q = query.trim().toLowerCase();
  const searching = q !== "";
  const matches = (...texts: string[]) => texts.some((s) => s.toLowerCase().includes(q));
  const pathOf = (folderId: string | null | undefined) => folderPathLabel(folderId, foldersById, "/");
  const shownFolders = allFolders
    .filter((f) => (searching ? matches(pathOf(f.id)) : (f.parent_id ?? null) === currentId))
    .sort(byName);
  const shownTypes = allTypes
    .filter((t) =>
      searching
        ? matches(
            t.folder_id ? `${pathOf(t.folder_id)}/${t.name}` : t.name,
            t.description,
            ...t.fields.map((f) => f.name),
            ...t.enum_values.map((o) => o.value),
          )
        : (t.folder_id ?? null) === currentId,
    )
    .sort(byName);

  const saving = create.isPending || update.isPending;
  const saveError = editing === "new" ? create.error : update.error;
  const open = (target: CustomType | "new") => {
    create.reset();
    update.reset();
    setEditing(target);
  };
  const save = (body: CustomTypeInput) => {
    const done = (t: CustomType, verb: string) => {
      toast({ kind: "success", message: `Type ${typeQualifiedName(t, foldersById)} ${verb}` });
      setEditing(null);
    };
    if (editing === "new") create.mutate(body, { onSuccess: (t) => done(t, "created") });
    else if (editing) update.mutate({ id: editing.id, body }, { onSuccess: (t) => done(t, "saved") });
  };

  /** Awaits a change and reports failures. Resolves to whether it worked. */
  const attempt = async (change: Promise<unknown>, success?: string): Promise<boolean> => {
    try {
      await change;
      if (success) toast({ kind: "success", message: success });
      return true;
    } catch (e) {
      toast({ kind: "error", message: errorMessage(e) });
      return false;
    }
  };
  const del = (t: CustomType) => {
    const label = typeQualifiedName(t, foldersById);
    if (!window.confirm(`Delete type ${label}? Workflows using it as their input type lose it.`)) return;
    void attempt(remove.mutateAsync(t.id), `Type ${label} deleted`);
  };
  const delFolder = (f: TypeFolder) => {
    const parent = folderPathLabel(f.parent_id, foldersById);
    const message =
      `Delete folder “${f.name}”? Types and subfolders inside will be moved to ${parent}. ` +
      "Types whose name is taken there get a suffix, e.g. _2.";
    if (window.confirm(message)) void attempt(removeFolder.mutateAsync(f.id));
  };
  const saveFolder = (name: string, parent_id: string | null) => {
    const body = { name, parent_id };
    return attempt(
      editingFolder && editingFolder !== "new"
        ? updateFolder.mutateAsync({ id: editingFolder.id, body })
        : createFolder.mutateAsync(body),
    );
  };
  const move = (item: Item, target: string | null) =>
    attempt(
      item.kind === "item"
        ? moveType.mutateAsync({ id: item.id, folder_id: target })
        : updateFolder.mutateAsync({ id: item.id, body: { name: item.name, parent_id: target } }),
      `Moved ${item.kind === "folder" ? "folder " : ""}“${item.name}” to ${folderPathLabel(target, foldersById)}`,
    );
  const drag = useFolderDrag<Item>(DRAG_TYPE, allFolders, (item, target) => void move(item, target));

  const ready = !!types.data && !!folders.data;
  const error = types.error ?? folders.error;
  const clearSearch = () => setQuery("");

  return (
    <>
      <PageHeader
        title="Types"
        actions={
          <>
            <Button icon={FolderPlus} disabled={!ready} onClick={() => setEditingFolder("new")}>
              New folder
            </Button>
            <Button icon={Braces} disabled={!ready} onClick={() => setImporting(true)}>
              Import from JSON
            </Button>
            <Button variant="primary" icon={Plus} disabled={!ready} onClick={() => open("new")}>
              New type
            </Button>
          </>
        }
      />
      <div className="flex flex-col gap-3 p-6">
        <p className="text-[12px] text-muted">
          Complex Types describe structured data once and reuse it everywhere: as a workflow's input (typed run
          forms), a node's output (variable hints) or an LLM's structured output. Enums are option lists that
          structs can share.
        </p>
        <div className="flex flex-wrap items-center justify-between gap-3">
          <FolderCrumbs
            rootLabel="Types"
            path={folderBreadcrumbs(currentId, foldersById)}
            urlOf={folderUrl}
            onNavigate={clearSearch}
            drag={drag}
          />
          <div className="relative">
            <Search className="pointer-events-none absolute top-1/2 left-2 size-3.5 -translate-y-1/2 text-muted" aria-hidden />
            <input
              className={inputCls("w-64 px-7")}
              placeholder="Search types & folders…"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              aria-label="Search types and folders"
            />
            {query && (
              <button type="button" onClick={clearSearch} aria-label="Clear search" className="absolute top-1/2 right-2 -translate-y-1/2 text-muted hover:text-bright">
                <X className="size-3.5" />
              </button>
            )}
          </div>
        </div>
        {error ? (
          <ErrorBanner error={error} onRetry={() => void Promise.all([types.refetch(), folders.refetch()])} />
        ) : !ready ? (
          <Spinner />
        ) : shownFolders.length + shownTypes.length === 0 ? (
          <EmptyState>
            {searching ? (
              "No type or folder matches."
            ) : currentId ? (
              <>
                This folder is empty.
                <span className="mt-3 flex justify-center gap-2">
                  <Button size="sm" icon={FolderPlus} onClick={() => setEditingFolder("new")}>
                    Add subfolder
                  </Button>
                  <Button size="sm" icon={Plus} onClick={() => open("new")}>
                    Add type
                  </Button>
                </span>
              </>
            ) : (
              "No types yet. Create one to get typed forms and variable hints."
            )}
          </EmptyState>
        ) : (
          <div className="overflow-x-auto rounded-md border border-subtle">
            <table className="w-full text-[13px]">
              <thead className="bg-elevated/50 text-left text-[11px] tracking-wide text-muted uppercase">
                <tr>
                  <th className="px-3 py-2 font-semibold">Name</th>
                  <th className="px-3 py-2 font-semibold">Contents</th>
                  <th className="w-32 px-3 py-2" />
                </tr>
              </thead>
              <tbody>
                {shownFolders.map((f) => (
                  <tr
                    key={f.id}
                    className={`border-t border-subtle hover:bg-hover/40 ${drag.dropClass(f.id)}`}
                    {...drag.dragProps(folderItem(f))}
                    {...drag.dropProps(f.id)}
                  >
                    <td className="max-w-[360px] px-3 py-2">
                      <Link
                        to={folderUrl(f.id)}
                        draggable={false}
                        onClick={clearSearch}
                        className="flex min-w-0 items-center gap-2 font-medium text-bright hover:text-accent-blue"
                      >
                        <Folder className="size-4 shrink-0 text-accent-amber" aria-hidden />
                        <span className="truncate">{f.name}</span>
                      </Link>
                      {searching && <FolderBadge to={folderUrl(f.parent_id ?? null)} label={pathOf(f.parent_id)} onOpen={clearSearch} />}
                    </td>
                    <td className="px-3 py-2 text-xs text-muted">
                      {folderContents(
                        allFolders.filter((c) => c.parent_id === f.id).length,
                        allTypes.filter((t) => t.folder_id === f.id).length,
                        "type",
                      )}
                    </td>
                    <td className="px-3 py-2">
                      <div className="flex justify-end gap-1">
                        <Button size="sm" variant="ghost" icon={Pencil} title="Rename" aria-label={`Rename folder ${f.name}`} onClick={() => setEditingFolder(f)} />
                        <Button size="sm" variant="ghost" icon={FolderInput} title="Move to folder" aria-label={`Move folder ${f.name}`} onClick={() => setMoving(folderItem(f))} />
                        <Button
                          size="sm"
                          variant="ghost"
                          icon={Trash2}
                          busy={removeFolder.isPending && removeFolder.variables === f.id}
                          title="Delete"
                          aria-label={`Delete folder ${f.name}`}
                          onClick={() => delFolder(f)}
                        />
                      </div>
                    </td>
                  </tr>
                ))}
                {shownTypes.map((t) => (
                  <tr key={t.id} className="border-t border-subtle align-top hover:bg-hover/40" {...drag.dragProps(typeItem(t))}>
                    <td className="px-3 py-2">
                      <div className="flex items-center gap-2">
                        <button type="button" onClick={() => open(t)} className="font-mono text-bright hover:text-accent-blue">
                          {t.name}
                        </button>
                        <TypeKindBadge kind={t.kind} />
                        <span className="text-[11px] whitespace-nowrap text-muted">{typeSize(t)}</span>
                      </div>
                      {t.description && <p className="text-[12px] text-muted">{t.description}</p>}
                      {searching && <FolderBadge to={folderUrl(t.folder_id ?? null)} label={pathOf(t.folder_id)} onOpen={clearSearch} />}
                    </td>
                    <td className="px-3 py-2">
                      <TypeContents type={t} typesById={typesById} />
                    </td>
                    <td className="px-3 py-2">
                      <div className="flex justify-end gap-1">
                        <Button size="sm" variant="ghost" icon={Pencil} title="Edit" onClick={() => open(t)} aria-label={`Edit ${t.name}`} />
                        <Button size="sm" variant="ghost" icon={FolderInput} title="Move to folder" onClick={() => setMoving(typeItem(t))} aria-label={`Move ${t.name}`} />
                        <Button
                          size="sm"
                          variant="ghost"
                          icon={Trash2}
                          busy={remove.isPending && remove.variables === t.id}
                          title="Delete"
                          onClick={() => del(t)}
                          aria-label={`Delete ${t.name}`}
                        />
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </div>
      {editing && (
        <TypeFormDrawer
          key={editing === "new" ? "new" : editing.id}
          type={editing === "new" ? null : editing}
          defaultFolderId={currentId}
          typesById={typesById}
          busy={saving}
          error={saveError}
          onSave={save}
          onClose={() => setEditing(null)}
        />
      )}
      {importing && <JsonImportDrawer defaultFolderId={currentId} onClose={() => setImporting(false)} />}
      {editingFolder && (
        <FolderFormModal
          folder={editingFolder === "new" ? null : editingFolder}
          parentId={editingFolder === "new" ? currentId : (editingFolder.parent_id ?? null)}
          folders={allFolders}
          placeholder="email"
          onClose={() => setEditingFolder(null)}
          onSubmit={saveFolder}
        />
      )}
      {moving && (
        <MoveToFolderModal
          title={`Move “${moving.name}”`}
          currentFolderId={moving.parentId}
          excludeFolderId={moving.kind === "folder" ? moving.id : undefined}
          folders={allFolders}
          onClose={() => setMoving(null)}
          onMove={(target) => move(moving, target)}
        />
      )}
    </>
  );
}
