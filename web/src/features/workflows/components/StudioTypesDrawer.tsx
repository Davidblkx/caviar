import { useMemo, useState } from "react";
import { Braces, Pencil, Plus } from "lucide-react";
import type { CustomType, CustomTypeInput } from "../../../api/types.ts";
import Drawer from "../../../components/Drawer.tsx";
import { useToast } from "../../../components/Toast.tsx";
import { Button, EmptyState, ErrorBanner, Spinner, inputClass } from "../../../components/ui.tsx";
import JsonImportDrawer from "../../types/JsonImportDrawer.tsx";
import TypeFormDrawer from "../../types/TypeFormDrawer.tsx";
import { TypeContents, TypeKindBadge, typeSize } from "../../types/TypeSummary.tsx";
import { sortTypesByPath, typeFolderPath, typeQualifiedName, type TypesById } from "../../types/typeModel.ts";
import { useCreateCustomType, useCustomTypes, useTypeFoldersById, useTypesById, useUpdateCustomType } from "../../types/typesApi.ts";

export interface StudioTypesDrawerProps {
  /** Type IDs referenced by this workflow (its input type and nodes' output types). */
  usedTypeIds: Set<string>;
  onClose: () => void;
}

/**
 * Browse, create, import and edit Complex Types from Workflow Studio, with the types this
 * workflow uses pinned on top. Unsaved canvas edits are untouched.
 */
export default function StudioTypesDrawer({ usedTypeIds, onClose }: StudioTypesDrawerProps) {
  const types = useCustomTypes();
  const typesById = useTypesById();
  const foldersById = useTypeFoldersById();
  const create = useCreateCustomType();
  const update = useUpdateCustomType();
  const toast = useToast();
  const [query, setQuery] = useState("");
  const [editing, setEditing] = useState<CustomType | "new" | null>(null);
  const [importing, setImporting] = useState(false);

  const { used, others } = useMemo(() => {
    const q = query.trim().toLowerCase();
    const matches = (t: CustomType) =>
      !q || [typeQualifiedName(t, foldersById), ...t.fields.map((f) => f.name), ...t.enum_values.map((o) => o.value)].some((s) => s.toLowerCase().includes(q));
    const all = sortTypesByPath((types.data ?? []).filter(matches), foldersById);
    return { used: all.filter((t) => usedTypeIds.has(t.id)), others: all.filter((t) => !usedTypeIds.has(t.id)) };
  }, [types.data, query, usedTypeIds, foldersById]);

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

  return (
    <Drawer title="Types" onClose={onClose} width="max-w-xl">
      <div className="flex flex-col gap-3">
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
        ) : used.length + others.length === 0 ? (
          <EmptyState>{query ? "No type matches." : "No types yet."}</EmptyState>
        ) : (
          <>
            {usedTypeIds.size > 0 && used.length > 0 && (
              <TypeSection title="Used in this workflow" types={used} typesById={typesById} onEdit={open} />
            )}
            {others.length > 0 && (
              <TypeSection
                title={usedTypeIds.size > 0 ? "All other types" : "All types"}
                types={others}
                typesById={typesById}
                onEdit={open}
              />
            )}
          </>
        )}
      </div>
      {editing && (
        <TypeFormDrawer
          key={editing === "new" ? "new" : editing.id}
          type={editing === "new" ? null : editing}
          typesById={typesById}
          busy={create.isPending || update.isPending}
          error={editing === "new" ? create.error : update.error}
          onSave={save}
          onClose={() => setEditing(null)}
        />
      )}
      {importing && <JsonImportDrawer onClose={() => setImporting(false)} />}
    </Drawer>
  );
}

function TypeSection({
  title,
  types,
  typesById,
  onEdit,
}: {
  title: string;
  types: CustomType[];
  typesById: TypesById;
  onEdit: (t: CustomType) => void;
}) {
  const foldersById = useTypeFoldersById();
  return (
    <section className="flex flex-col gap-1.5">
      <h3 className="text-[11px] font-semibold tracking-wide text-muted uppercase">{title}</h3>
      <ul className="flex flex-col divide-y divide-subtle rounded border border-subtle">
        {types.map((t) => {
          const folder = typeFolderPath(t.folder_id, foldersById);
          return (
            <li key={t.id} className="flex items-start gap-2 px-3 py-2 hover:bg-hover/40">
              <div className="flex min-w-0 flex-1 flex-col gap-1">
                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    onClick={() => onEdit(t)}
                    className="truncate font-mono text-[13px] text-bright hover:text-accent-blue"
                  >
                    {folder && <span className="text-muted">{folder}/</span>}
                    {t.name}
                  </button>
                  <TypeKindBadge kind={t.kind} />
                  <span className="text-[11px] text-muted">{typeSize(t)}</span>
                </div>
                {t.description && <p className="text-[12px] text-muted">{t.description}</p>}
                <TypeContents type={t} typesById={typesById} />
              </div>
              <Button size="sm" variant="ghost" icon={Pencil} onClick={() => onEdit(t)} aria-label={`Edit ${typeQualifiedName(t, foldersById)}`} />
            </li>
          );
        })}
      </ul>
    </section>
  );
}
