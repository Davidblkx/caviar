import { useEffect, useRef, useState, type Ref } from "react";
import { ChevronRight, X } from "lucide-react";
import type { CustomType, CustomTypeInput } from "../../../api/types.ts";
import { useToast } from "../../../components/Toast.tsx";
import { Button } from "../../../components/ui.tsx";
import { TypeFormBody } from "../../types/TypeFormDrawer.tsx";
import { typeQualifiedName } from "../../types/typeModel.ts";
import { useCreateCustomType, useCustomTypes, useTypeFoldersById, useTypesById, useUpdateCustomType } from "../../types/typesApi.ts";
import type { DockedTypeEntry } from "../studioContext.ts";

/** Asks before dropping unsaved type edits. */
export const confirmDiscardType = (dirty: boolean) => !dirty || window.confirm("Discard unsaved type edits?");

export interface DockedTypePaneProps {
  workflowId: string;
  /** Breadcrumbs: each type was opened from the one before it; the last is being edited. */
  stack: DockedTypeEntry[];
  /** Whether the form has unsaved edits, as last told through `onDirtyChange`. */
  dirty: boolean;
  onDirtyChange: (dirty: boolean) => void;
  onStack: (stack: DockedTypeEntry[]) => void;
  className?: string;
  ref?: Ref<HTMLElement>;
}

const entryId = (entry: DockedTypeEntry | undefined) => (entry?.mode === "edit" ? entry.typeId : "new");

/**
 * Edits a Complex Type beside the node inspector, without covering it. Saving keeps the pane
 * open; nested types open on top of the one that refers to them.
 */
export default function DockedTypePane({ workflowId, stack, dirty, onDirtyChange, onStack, className = "", ref }: DockedTypePaneProps) {
  const typesById = useTypesById(workflowId);
  const foldersById = useTypeFoldersById();
  const current = stack[stack.length - 1];
  const currentId = entryId(current);
  const formKey = `${stack.length}:${currentId}`;

  const goTo = (next: DockedTypeEntry[]) => {
    if (!confirmDiscardType(dirty)) return;
    onDirtyChange(false);
    onStack(next);
  };
  const close = () => goTo([]);

  // Opening a type (not refreshing it) moves the focus to its form.
  const body = useRef<HTMLDivElement>(null);
  useEffect(() => {
    body.current?.querySelector<HTMLElement>("input, select, textarea")?.focus();
  }, [formKey]);

  const label = (entry: DockedTypeEntry) => {
    if (entry.mode === "new") return "New type";
    const t = typesById.get(entry.typeId);
    return t ? typeQualifiedName(t, foldersById) : "Deleted type";
  };

  return (
    <aside ref={ref} className={`flex min-h-0 flex-col bg-surface ${className}`} aria-label="Type editor">
      <header className="flex h-10 shrink-0 items-center gap-2 border-b border-subtle px-4">
        <nav aria-label="Open types" className="flex min-w-0 flex-1 items-center gap-1 overflow-x-auto font-mono text-[12px]">
          {stack.map((entry, i) => (
            <span key={i} className="flex shrink-0 items-center gap-1">
              {i > 0 && <ChevronRight className="size-3 text-muted" aria-hidden />}
              {i < stack.length - 1 ? (
                <button type="button" onClick={() => goTo(stack.slice(0, i + 1))} className="text-accent-blue hover:underline">
                  {label(entry)}
                </button>
              ) : (
                <span className="font-semibold text-bright" aria-current="true">
                  {label(entry)}
                </span>
              )}
            </span>
          ))}
        </nav>
        <button type="button" onClick={close} aria-label="Close type editor" title="Close" className="text-muted hover:text-bright">
          <X className="size-4" />
        </button>
      </header>
      <div ref={body} className="flex min-h-0 flex-1 flex-col">
        {current && (
          <DockedTypeForm
            key={formKey}
            workflowId={workflowId}
            entry={current}
            dirty={dirty}
            onDirtyChange={onDirtyChange}
            onCreated={(t) => {
              onDirtyChange(false);
              onStack([...stack.slice(0, -1), { mode: "edit", typeId: t.id }]);
            }}
            onOpenNestedType={(typeId) => goTo([...stack, { mode: "edit", typeId }])}
            onBack={stack.length > 1 ? () => goTo(stack.slice(0, -1)) : undefined}
            onClose={close}
          />
        )}
      </div>
    </aside>
  );
}

function DockedTypeForm({
  workflowId,
  entry,
  dirty,
  onDirtyChange,
  onCreated,
  onOpenNestedType,
  onBack,
  onClose,
}: {
  workflowId: string;
  entry: DockedTypeEntry;
  dirty: boolean;
  onDirtyChange: (dirty: boolean) => void;
  onCreated: (type: CustomType) => void;
  onOpenNestedType: (typeId: string) => void;
  onBack?: () => void;
  onClose: () => void;
}) {
  const types = useCustomTypes(workflowId);
  const typesById = useTypesById(workflowId);
  const foldersById = useTypeFoldersById();
  const create = useCreateCustomType();
  const update = useUpdateCustomType();
  const toast = useToast();
  const latest = entry.mode === "edit" ? (typesById.get(entry.typeId) ?? null) : null;

  // The version being edited. One saved elsewhere (the inline editor, another tab) replaces it
  // right away unless that would drop unsaved edits.
  const [base, setBase] = useState(latest);
  const [revision, setRevision] = useState(0);
  const changed = !!latest && (!base || Date.parse(latest.updated_at) > Date.parse(base.updated_at));
  const reload = () => {
    setBase(latest);
    setRevision((r) => r + 1);
  };
  if (changed && !dirty && !update.isPending) reload();

  if (entry.mode === "edit" && (!base || (types.isSuccess && !latest))) {
    return (
      <div className="flex flex-col items-start gap-3 p-4 text-[13px] text-muted">
        <p>{types.isSuccess ? "This type no longer exists." : "Loading type…"}</p>
        <Button size="sm" onClick={onBack ?? onClose}>
          {onBack ? "Back" : "Close"}
        </Button>
      </div>
    );
  }

  const save = (body: CustomTypeInput) => {
    if (entry.mode === "new") {
      create.mutate(body, {
        onSuccess: (t) => {
          toast({ kind: "success", message: `Type ${typeQualifiedName(t, foldersById)} created` });
          entry.onCreated?.(t);
          onCreated(t);
        },
      });
    } else {
      update.mutate(
        { id: entry.typeId, body },
        {
          onSuccess: (t) => {
            toast({ kind: "success", message: `Type ${typeQualifiedName(t, foldersById)} saved` });
            // Same form, new baseline: focus, scroll and anything typed meanwhile stay.
            setBase(t);
          },
        },
      );
    }
  };

  return (
    <TypeFormBody
      key={revision}
      type={base}
      defaultKind={entry.mode === "new" ? entry.defaultKind : undefined}
      lockKind={entry.mode === "new" && entry.lockKind}
      workflowId={workflowId}
      typesById={typesById}
      busy={create.isPending || update.isPending}
      error={entry.mode === "new" ? create.error : update.error}
      onSave={save}
      onCancel={onClose}
      onDirtyChange={onDirtyChange}
      onOpenNestedType={onOpenNestedType}
      notice={
        changed && !update.isPending ? (
          <p className="rounded border border-accent-amber/40 bg-accent-amber/10 p-2 text-[12px] text-accent-amber">
            This type was changed elsewhere. Saving replaces that version.{" "}
            <button type="button" onClick={reload} className="underline hover:no-underline">
              Discard my edits and reload
            </button>
          </p>
        ) : undefined
      }
    />
  );
}
