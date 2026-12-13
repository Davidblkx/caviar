import { useState } from "react";
import { Braces, Pencil, Plus, Trash2 } from "lucide-react";
import { errorMessage } from "../api/client.ts";
import type { CustomType, CustomTypeInput } from "../api/types.ts";
import PageHeader from "../components/PageHeader.tsx";
import { useToast } from "../components/Toast.tsx";
import { Button, EmptyState, ErrorBanner, Spinner } from "../components/ui.tsx";
import JsonImportDrawer from "../features/types/JsonImportDrawer.tsx";
import TypeFormDrawer from "../features/types/TypeFormDrawer.tsx";
import { kindLabel } from "../features/types/typeModel.ts";
import {
  useCreateCustomType,
  useCustomTypes,
  useDeleteCustomType,
  useTypesById,
  useUpdateCustomType,
} from "../features/types/typesApi.ts";

/** Global Complex Types: reusable structs for workflow inputs, node outputs and LLM schemas. */
export default function TypesPage() {
  const types = useCustomTypes();
  const typesById = useTypesById();
  const create = useCreateCustomType();
  const update = useUpdateCustomType();
  const remove = useDeleteCustomType();
  const toast = useToast();
  const [editing, setEditing] = useState<CustomType | "new" | null>(null);
  const [importing, setImporting] = useState(false);

  const saving = create.isPending || update.isPending;
  const saveError = editing === "new" ? create.error : update.error;
  const open = (target: CustomType | "new") => {
    create.reset();
    update.reset();
    setEditing(target);
  };
  const save = (body: CustomTypeInput) => {
    const done = (t: CustomType, verb: string) => {
      toast({ kind: "success", message: `Type ${t.name} ${verb}` });
      setEditing(null);
    };
    if (editing === "new") create.mutate(body, { onSuccess: (t) => done(t, "created") });
    else if (editing) update.mutate({ id: editing.id, body }, { onSuccess: (t) => done(t, "saved") });
  };
  const del = (t: CustomType) => {
    if (!window.confirm(`Delete type ${t.name}? Workflows using it as their input type lose it.`)) return;
    remove.mutate(t.id, {
      onSuccess: () => toast({ kind: "success", message: `Type ${t.name} deleted` }),
      onError: (e) => toast({ kind: "error", message: errorMessage(e) }),
    });
  };

  return (
    <>
      <PageHeader
        title="Types"
        actions={
          <>
            <Button icon={Braces} onClick={() => setImporting(true)}>
              Import from JSON
            </Button>
            <Button variant="primary" icon={Plus} onClick={() => open("new")}>
              New type
            </Button>
          </>
        }
      />
      <div className="flex flex-col gap-3 p-6">
        <p className="text-[12px] text-muted">
          Complex Types describe structured data once and reuse it everywhere: as a workflow's input (typed run
          forms), a node's output (variable hints) or an LLM's structured output.
        </p>
        {types.error ? (
          <ErrorBanner error={types.error} onRetry={() => void types.refetch()} />
        ) : !types.data ? (
          <Spinner />
        ) : types.data.length === 0 ? (
          <EmptyState>No types yet. Create one to get typed forms and variable hints.</EmptyState>
        ) : (
          <div className="overflow-x-auto rounded-md border border-subtle">
            <table className="w-full text-[13px]">
              <thead className="bg-elevated/50 text-left text-[11px] tracking-wide text-muted uppercase">
                <tr>
                  <th className="px-3 py-2 font-semibold">Name</th>
                  <th className="px-3 py-2 font-semibold">Fields</th>
                  <th className="w-24 px-3 py-2" />
                </tr>
              </thead>
              <tbody>
                {types.data.map((t) => (
                  <tr key={t.id} className="border-t border-subtle align-top hover:bg-hover/40">
                    <td className="px-3 py-2">
                      <button type="button" onClick={() => open(t)} className="font-mono text-bright hover:text-accent-blue">
                        {t.name}
                      </button>
                      {t.description && <p className="text-[12px] text-muted">{t.description}</p>}
                    </td>
                    <td className="px-3 py-2">
                      <div className="flex flex-wrap gap-1">
                        {t.fields.map((f) => (
                          <span
                            key={f.name}
                            className="rounded border border-subtle bg-elevated px-1.5 py-0.5 font-mono text-[11px]"
                            title={f.description}
                          >
                            <span className="text-bright">{f.name}</span>
                            {f.required && <span className="text-accent-red">*</span>}
                            <span className="text-muted">: {kindLabel(f.field_type, typesById)}</span>
                          </span>
                        ))}
                      </div>
                    </td>
                    <td className="px-3 py-2">
                      <div className="flex justify-end gap-1">
                        <Button size="sm" variant="ghost" icon={Pencil} onClick={() => open(t)} aria-label={`Edit ${t.name}`} />
                        <Button
                          size="sm"
                          variant="ghost"
                          icon={Trash2}
                          busy={remove.isPending && remove.variables === t.id}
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
          typesById={typesById}
          busy={saving}
          error={saveError}
          onSave={save}
          onClose={() => setEditing(null)}
        />
      )}
      {importing && <JsonImportDrawer onClose={() => setImporting(false)} />}
    </>
  );
}
