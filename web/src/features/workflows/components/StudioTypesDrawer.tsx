import { useMemo, useState, type ReactNode } from "react";
import { Braces, Globe, Pencil, Plus, Trash2 } from "lucide-react";
import { Link } from "react-router-dom";
import { errorMessage } from "../../../api/client.ts";
import type { CustomType, CustomTypeInput } from "../../../api/types.ts";
import Drawer from "../../../components/Drawer.tsx";
import { FolderSelect } from "../../../components/FolderModals.tsx";
import { useToast } from "../../../components/Toast.tsx";
import { Button, EmptyState, ErrorBanner, Field, Modal, Spinner, inputClass } from "../../../components/ui.tsx";
import JsonImportDrawer from "../../types/JsonImportDrawer.tsx";
import TypeFormDrawer from "../../types/TypeFormDrawer.tsx";
import { TypeContents, TypeKindBadge, typeSize } from "../../types/TypeSummary.tsx";
import { localDependencies, sortTypesByPath, typeFolderPath, typeQualifiedName, type TypesById } from "../../types/typeModel.ts";
import type { DockedTypeEntry } from "../studioContext.ts";
import {
  useCreateCustomType,
  useCustomTypes,
  useDeleteCustomType,
  usePromoteCustomType,
  useTypeFolders,
  useTypeFoldersById,
  useTypesById,
  useUpdateCustomType,
} from "../../types/typesApi.ts";

export interface StudioTypesDrawerProps {
  /** The workflow being edited, which owns the local types. */
  workflowId: string;
  /** Type IDs referenced by this workflow (its input type and nodes' output types). */
  usedTypeIds: Set<string>;
  /** Edits types in Studio's docked pane instead of a drawer on top of this one. */
  onOpenTypeEditor?: (entry: DockedTypeEntry) => boolean | void;
  onClose: () => void;
}

/**
 * Create, import, edit, promote and delete the types local to a workflow from Studio, and edit
 * the global ones (those this workflow uses first). Unsaved canvas edits are untouched.
 */
export default function StudioTypesDrawer({ workflowId, usedTypeIds, onOpenTypeEditor, onClose }: StudioTypesDrawerProps) {
  const types = useCustomTypes(workflowId);
  const typesById = useTypesById(workflowId);
  const foldersById = useTypeFoldersById();
  const create = useCreateCustomType();
  const update = useUpdateCustomType();
  const remove = useDeleteCustomType();
  const toast = useToast();
  const [query, setQuery] = useState("");
  const [editing, setEditing] = useState<CustomType | "new" | null>(null);
  const [importing, setImporting] = useState(false);
  const [promoting, setPromoting] = useState<CustomType | null>(null);

  const { local, global } = useMemo(() => {
    const q = query.trim().toLowerCase();
    const matches = (t: CustomType) =>
      !q || [typeQualifiedName(t, foldersById), ...t.fields.map((f) => f.name), ...t.enum_values.map((o) => o.value)].some((s) => s.toLowerCase().includes(q));
    const all = sortTypesByPath((types.data ?? []).filter(matches), foldersById);
    const shared = all.filter((t) => !t.workflow_id);
    return {
      local: all.filter((t) => t.workflow_id),
      global: [...shared.filter((t) => usedTypeIds.has(t.id)), ...shared.filter((t) => !usedTypeIds.has(t.id))],
    };
  }, [types.data, query, usedTypeIds, foldersById]);

  const open = (target: CustomType | "new") => {
    if (onOpenTypeEditor) {
      if (onOpenTypeEditor(target === "new" ? { mode: "new" } : { mode: "edit", typeId: target.id }) !== false) {
        onClose();
      }
      return;
    }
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
  const del = (t: CustomType) => {
    const used = usedTypeIds.has(t.id) ? " This workflow uses it: choose another type there afterwards." : "";
    if (!window.confirm(`Delete workflow type “${t.name}”?${used}`)) return;
    remove.mutate(t.id, {
      onSuccess: () => toast({ kind: "success", message: `Type ${t.name} deleted` }),
      onError: (e) => toast({ kind: "error", message: errorMessage(e) }),
    });
  };

  return (
    <Drawer title="Types" onClose={onClose} width="max-w-xl">
      <div className="flex flex-col gap-4">
        <div className="flex items-center gap-2">
          <input
            className={inputClass}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search types, fields or options…"
            aria-label="Search types"
          />
          <Button size="sm" icon={Plus} onClick={() => open("new")}>
            New
          </Button>
          <Button size="sm" icon={Braces} onClick={() => setImporting(true)}>
            From JSON
          </Button>
        </div>
        {types.error ? (
          <ErrorBanner error={types.error} onRetry={() => void types.refetch()} />
        ) : !types.data ? (
          <Spinner />
        ) : query && local.length + global.length === 0 ? (
          <EmptyState>No type matches.</EmptyState>
        ) : (
          <>
            {(local.length > 0 || !query) && (
              <section className="flex flex-col gap-1.5">
                <h3 className={HEADING}>This workflow</h3>
                {local.length > 0 ? (
                  <ul className={LIST}>
                    {local.map((t) => (
                      <TypeRow key={t.id} type={t} typesById={typesById} used={usedTypeIds.has(t.id)} onEdit={() => open(t)}>
                        <Button size="sm" variant="ghost" icon={Globe} title="Promote to global" onClick={() => setPromoting(t)} aria-label={`Promote ${t.name} to global`} />
                        <Button size="sm" variant="ghost" icon={Trash2} title="Delete" onClick={() => del(t)} aria-label={`Delete ${t.name}`} />
                      </TypeRow>
                    ))}
                  </ul>
                ) : (
                  <p className="text-[12px] text-muted">
                    No workflow-local types yet. Use New or From JSON to create one that only this workflow sees.
                  </p>
                )}
              </section>
            )}
            {global.length > 0 && (
              <section className="flex flex-col gap-1.5">
                <div className="flex items-center justify-between">
                  <h3 className={HEADING}>Global types</h3>
                  <Link to="/types" target="_blank" className="text-[11px] text-accent-blue hover:underline">
                    Manage ↗
                  </Link>
                </div>
                <ul className={LIST}>
                  {global.map((t) => (
                    <TypeRow key={t.id} type={t} typesById={typesById} used={usedTypeIds.has(t.id)} onEdit={() => open(t)} />
                  ))}
                </ul>
              </section>
            )}
          </>
        )}
      </div>
      {editing && (
        <TypeFormDrawer
          key={editing === "new" ? "new" : editing.id}
          type={editing === "new" ? null : editing}
          workflowId={workflowId}
          typesById={typesById}
          busy={create.isPending || update.isPending}
          error={editing === "new" ? create.error : update.error}
          onSave={save}
          onClose={() => setEditing(null)}
        />
      )}
      {importing && <JsonImportDrawer workflowId={workflowId} onClose={() => setImporting(false)} />}
      {promoting && <PromoteTypeModal type={promoting} typesById={typesById} onClose={() => setPromoting(null)} />}
    </Drawer>
  );
}

const HEADING = "text-[11px] font-semibold tracking-wide text-muted uppercase";
const LIST = "flex flex-col divide-y divide-subtle rounded border border-subtle";

function TypeRow({
  type: t,
  typesById,
  used,
  onEdit,
  children,
}: {
  type: CustomType;
  typesById: TypesById;
  /** Whether the workflow refers to it. */
  used: boolean;
  onEdit: () => void;
  /** More actions, after Edit. */
  children?: ReactNode;
}) {
  const foldersById = useTypeFoldersById();
  const folder = typeFolderPath(t.folder_id, foldersById);
  return (
    <li className="flex items-start gap-2 px-3 py-2 hover:bg-hover/40">
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <div className="flex items-center gap-2">
          <button type="button" onClick={onEdit} className="truncate font-mono text-[13px] text-bright hover:text-accent-blue">
            {folder && <span className="text-muted">{folder}/</span>}
            {t.name}
          </button>
          <TypeKindBadge kind={t.kind} />
          <span className="text-[11px] whitespace-nowrap text-muted">{typeSize(t)}</span>
          {used && <span className="text-[11px] whitespace-nowrap text-accent-green">In use</span>}
        </div>
        {t.description && <p className="text-[12px] text-muted">{t.description}</p>}
        <TypeContents type={t} typesById={typesById} />
      </div>
      <div className="flex shrink-0">
        <Button size="sm" variant="ghost" icon={Pencil} title="Edit" onClick={onEdit} aria-label={`Edit ${typeQualifiedName(t, foldersById)}`} />
        {children}
      </div>
    </li>
  );
}

/** Picks the folder a local type goes to, and says which types go with it. */
function PromoteTypeModal({ type, typesById, onClose }: { type: CustomType; typesById: TypesById; onClose: () => void }) {
  const folders = useTypeFolders();
  const foldersById = useTypeFoldersById();
  const promote = usePromoteCustomType();
  const toast = useToast();
  const [folderId, setFolderId] = useState<string | null>(null);
  const nested = localDependencies(type.id, typesById);
  const submit = () =>
    promote.mutate(
      { id: type.id, folder_id: folderId },
      {
        onSuccess: (promoted) => {
          const extra = promoted.length > 1 ? ` (+${promoted.length - 1} nested)` : "";
          toast({ kind: "success", message: `Promoted ${typeQualifiedName(promoted[0] ?? type, foldersById)}${extra} to global` });
          onClose();
        },
      },
    );
  return (
    <Modal
      title={`Promote “${type.name}” to global`}
      onClose={onClose}
      width="max-w-md"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" icon={Globe} busy={promote.isPending} onClick={submit}>
            Promote
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        {promote.error && <ErrorBanner error={promote.error} />}
        <p className="text-[13px] text-muted">Every workflow will be able to use it. This one keeps using it, and it stays when this workflow is deleted.</p>
        {nested.length > 0 && (
          <p className="text-[13px]">
            Also promotes nested local types: <span className="font-mono text-bright">{nested.map((t) => t.name).join(", ")}</span>
          </p>
        )}
        <Field label="Folder">
          <FolderSelect folders={folders.data ?? []} value={folderId} onChange={setFolderId} />
        </Field>
      </div>
    </Modal>
  );
}
