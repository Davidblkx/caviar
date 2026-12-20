import { useEffect, useMemo, useRef, useState } from "react";
import { Braces, Pencil, Plus, type LucideIcon } from "lucide-react";
import type { CustomType, CustomTypeInput, CustomTypeKind } from "../../api/types.ts";
import { useToast } from "../../components/Toast.tsx";
import { inputCls } from "../../components/ui.tsx";
import { useStudio } from "../workflows/studioContext.ts";
import JsonImportDrawer from "./JsonImportDrawer.tsx";
import TypeFormDrawer from "./TypeFormDrawer.tsx";
import TypeOptions from "./TypeOptions.tsx";
import { typeQualifiedName } from "./typeModel.ts";
import { useCreateCustomType, useCustomTypes, useTypeFoldersById, useTypesById, useUpdateCustomType } from "./typesApi.ts";

export interface TypePickerProps {
  /** Currently selected CustomType ID, or null/empty for none. */
  value: string | null;
  onChange: (typeId: string | null) => void;
  /** The workflow being edited: offers its local types too, and creates new ones there. */
  workflowId?: string;
  /** Kind of type to offer (default: structs). */
  filterKind?: CustomTypeKind;
  /** Label for the empty option (default: "None"). */
  emptyLabel?: string;
  /** Accessible label for the <select>. */
  ariaLabel?: string;
  /** Optional className for the wrapper. */
  className?: string;
  /** In Studio, edit types in a modal drawer instead of the docked pane (inside other modals). */
  preferModal?: boolean;
}

/**
 * A Complex Type `<select>` with inline actions: edit the selected type, create a new one
 * or import a struct from JSON (both auto-selected once created), without leaving the page.
 */
export default function TypePicker({
  value,
  onChange,
  workflowId,
  filterKind = "struct",
  emptyLabel = "None",
  ariaLabel,
  className = "",
  preferModal = false,
}: TypePickerProps) {
  const { onOpenTypeEditor } = useStudio();
  const openDocked = preferModal ? undefined : onOpenTypeEditor;
  // The docked pane outlives the render that opened it: select a new type through the current
  // `onChange`, which knows the edits made meanwhile, or not at all once the picker is gone.
  const latestOnChange = useRef<typeof onChange | null>(null);
  useEffect(() => {
    latestOnChange.current = onChange;
    return () => {
      latestOnChange.current = null;
    };
  });
  const types = useCustomTypes(workflowId);
  const typesById = useTypesById(workflowId);
  const foldersById = useTypeFoldersById();
  const create = useCreateCustomType();
  const update = useUpdateCustomType();
  const toast = useToast();
  const [open, setOpen] = useState<"edit" | "new" | "json" | null>(null);

  // A selected type of the other kind (set through the API) stays visible.
  const offered = useMemo(
    () => (types.data ?? []).filter((t) => t.kind === filterKind || t.id === value),
    [types.data, filterKind, value],
  );
  const selected = value ? typesById.get(value) : undefined;
  const missing = !!value && !!types.data && !selected;

  const openForm = (which: "edit" | "new") => {
    if (openDocked) {
      if (which === "new") {
        openDocked({ mode: "new", defaultKind: filterKind, lockKind: true, onCreated: (t) => latestOnChange.current?.(t.id) });
      } else if (selected) {
        openDocked({ mode: "edit", typeId: selected.id });
      }
      return;
    }
    create.reset();
    update.reset();
    setOpen(which);
  };
  const save = (body: CustomTypeInput) => {
    const done = (t: CustomType, verb: string) => {
      toast({ kind: "success", message: `Type ${typeQualifiedName(t, foldersById)} ${verb}` });
      setOpen(null);
    };
    if (open === "new") {
      create.mutate(body, {
        onSuccess: (t) => {
          onChange(t.id);
          done(t, "created");
        },
      });
    } else if (open === "edit" && selected) {
      update.mutate({ id: selected.id, body }, { onSuccess: (t) => done(t, "saved") });
    }
  };

  return (
    <div className={`flex min-w-0 items-center gap-0.5 ${className}`}>
      <select
        className={inputCls("min-w-0 flex-1")}
        value={value ?? ""}
        onChange={(e) => onChange(e.target.value || null)}
        aria-label={ariaLabel}
      >
        <option value="">{emptyLabel}</option>
        {missing && <option value={value ?? ""}>Deleted type</option>}
        <TypeOptions types={offered} folders={foldersById} />
      </select>
      <PickerButton label={selected ? `Edit ${typeQualifiedName(selected, foldersById)}` : "Edit type"} icon={Pencil} disabled={!selected} onClick={() => openForm("edit")} />
      <PickerButton label="New type" icon={Plus} onClick={() => openForm("new")} />
      {filterKind === "struct" && <PickerButton label="New type from JSON" icon={Braces} onClick={() => setOpen("json")} />}

      {(open === "new" || (open === "edit" && selected)) && (
        <TypeFormDrawer
          key={open === "edit" && selected ? selected.id : "new"}
          type={open === "edit" ? (selected ?? null) : null}
          defaultKind={filterKind}
          lockKind
          workflowId={workflowId}
          typesById={typesById}
          busy={create.isPending || update.isPending}
          error={open === "new" ? create.error : update.error}
          onSave={save}
          onClose={() => setOpen(null)}
        />
      )}
      {open === "json" && (
        <JsonImportDrawer
          workflowId={workflowId}
          onCreated={(created) => {
            if (created[0]) onChange(created[0].id);
          }}
          onClose={() => setOpen(null)}
        />
      )}
    </div>
  );
}

function PickerButton({
  label,
  icon: Icon,
  onClick,
  disabled,
}: {
  label: string;
  icon: LucideIcon;
  onClick: () => void;
  disabled?: boolean;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      disabled={disabled}
      aria-label={label}
      title={label}
      className="flex size-7 shrink-0 items-center justify-center rounded text-muted hover:bg-hover hover:text-bright disabled:opacity-30 disabled:hover:bg-transparent"
    >
      <Icon className="size-3.5" />
    </button>
  );
}
