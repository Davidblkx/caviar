import { useMemo, useState } from "react";
import { AlertTriangle, ArrowLeft, Braces, Plus, Trash2 } from "lucide-react";
import type { CustomType, TypeFieldKind } from "../../api/types.ts";
import Drawer from "../../components/Drawer.tsx";
import { FolderSelect } from "../../components/FolderModals.tsx";
import { useToast } from "../../components/Toast.tsx";
import { Button, ErrorBanner, Field, Spinner, inputCls, inputClass, textareaClass } from "../../components/ui.tsx";
import {
  activeDraftIds,
  buildBatchPayload,
  canInferTypeFromValue,
  inferTypesFromJson,
  newClientId,
  suggestRootName,
  takenTypeNames,
  targetLabel,
  typeNameKey,
  validateDrafts,
  type DraftField,
  type InferredTypeDraft,
  type TypeTarget,
} from "./jsonInfer.ts";
import type { FolderMap } from "../../lib/folderUtils.ts";
import { EnumValuesInput } from "./TypeFormDrawer.tsx";
import { ScopeToggle, type TypeScope } from "./TypeScope.tsx";
import { KINDS, TYPE_NAME_RE, blankKind, sortTypesByPath, typeQualifiedName, type Kind, type TypesById } from "./typeModel.ts";
import { useBatchCreateCustomTypes, useCustomTypes, useTypeFolders, useTypeFoldersById, useTypesById } from "./typesApi.ts";

export interface JsonImportDrawerProps {
  /** Pre-filled JSON text (e.g. from a node's output in Job History or Studio Debug). */
  initialJson?: string;
  /** Suggested root type name (e.g. "ParseInvoiceOutput"). */
  initialRootName?: string;
  /** Folder the types are created in unless another is chosen. */
  defaultFolderId?: string | null;
  /** Create the types local to this workflow unless switched to global. */
  workflowId?: string;
  /** Called after the batch is created; `created[0]` is always the root type. */
  onCreated?: (created: CustomType[]) => void;
  onClose: () => void;
}

const PLACEHOLDER = `{
  "provider": "ACME Energy",
  "total_cents": 4210,
  "lines": [{ "label": "Power", "cents": 4210 }]
}`;

/**
 * Paste JSON → review the inferred root type and nested types → create them all at once.
 * Opens straight on the review step when `initialJson` infers cleanly.
 */
export default function JsonImportDrawer(props: JsonImportDrawerProps) {
  const types = useCustomTypes(props.workflowId);
  const typesById = useTypesById(props.workflowId);
  // Wait for the existing types so suggested names avoid them from the start.
  if (!types.data && !types.error) {
    return (
      <Drawer title="Import type from JSON" onClose={props.onClose} width="max-w-3xl">
        <Spinner />
      </Drawer>
    );
  }
  return <ImportForm {...props} typesById={typesById} />;
}

type Step = "input" | "review";

/** What drafts are inferred from: while it stays the same, edits to them are kept. */
const inputKey = (target: TypeTarget, rootName: string, rawJson: string) =>
  [target.workflowId ?? "", target.folderId ?? "", rootName, rawJson].join("\n");

function ImportForm({
  initialJson,
  initialRootName,
  defaultFolderId = null,
  workflowId,
  onCreated,
  onClose,
  typesById,
}: JsonImportDrawerProps & { typesById: TypesById }) {
  const toast = useToast();
  const batch = useBatchCreateCustomTypes();
  const folders = useTypeFolders();
  const foldersById = useTypeFoldersById();
  const [scope, setScope] = useState<TypeScope>(workflowId ? "local" : "global");
  const [folderId, setFolderId] = useState<string | null>(defaultFolderId);
  const target = useMemo(
    (): TypeTarget => (scope === "local" && workflowId ? { workflowId, folderId: null } : { workflowId: null, folderId }),
    [scope, workflowId, folderId],
  );
  const [rawJson, setRawJson] = useState(initialJson ?? "");
  const [rootName, setRootName] = useState(initialRootName ?? "");
  // Inference runs once on open for pre-filled JSON, then on "Analyze".
  const [initial] = useState(() =>
    initialJson ? inferTypesFromJson(initialJson, initialRootName ?? "ImportedType", typesById, target) : null,
  );
  const [step, setStep] = useState<Step>(initial?.ok ? "review" : "input");
  const [inputError, setInputError] = useState<string | null>(initial && !initial.ok ? initial.error : null);
  const [drafts, setDrafts] = useState<InferredTypeDraft[]>(initial?.ok ? initial.drafts : []);
  const [analyzed, setAnalyzed] = useState(initial?.ok ? inputKey(target, initialRootName ?? "", initialJson ?? "") : null);
  const [touched, setTouched] = useState(false);

  const active = useMemo(() => activeDraftIds(drafts), [drafts]);
  const errors = useMemo(() => validateDrafts(drafts, typesById, target), [drafts, typesById, target]);
  // A global type only refers to global ones.
  const usable = useMemo(
    () => sortTypesByPath(typesById.values(), foldersById).filter((t) => !t.workflow_id || t.workflow_id === target.workflowId),
    [typesById, foldersById, target],
  );
  const toCreate = drafts.filter((d) => active.has(d.clientId));

  const analyze = () => {
    const key = inputKey(target, rootName, rawJson);
    if (key === analyzed && drafts.length > 0) {
      setStep("review");
      return;
    }
    const result = inferTypesFromJson(rawJson, rootName || "ImportedType", typesById, target);
    if (!result.ok) {
      setInputError(result.error);
      return;
    }
    setInputError(null);
    setDrafts(result.drafts);
    setAnalyzed(key);
    setTouched(false);
    setStep("review");
  };

  const create = () => {
    setTouched(true);
    if (Object.keys(errors).length > 0 || toCreate.length === 0) return;
    batch.mutate(buildBatchPayload(drafts, target), {
      onSuccess: (created) => {
        const [root] = created;
        if (root) {
          const extra = created.length > 1 ? ` (+${created.length - 1} inner)` : "";
          toast({ kind: "success", message: `Created ${typeQualifiedName(root, foldersById)}${extra}` });
        }
        onCreated?.(created);
        onClose();
      },
    });
  };

  const updateDraft = (clientId: string, patch: Partial<InferredTypeDraft>) =>
    setDrafts((all) => all.map((d) => (d.clientId === clientId ? { ...d, ...patch } : d)));

  const innerCount = toCreate.filter((d) => !d.isRoot).length;
  const changeScope = (next: TypeScope) => {
    setScope(next);
    // Local types are not offered to global ones: create those inner types instead.
    if (next === "global") {
      setDrafts((all) => all.map((d) => (typesById.get(d.reuseTypeId ?? "")?.workflow_id ? { ...d, reuseTypeId: null } : d)));
    }
  };
  const targetFields = (
    <>
      {workflowId && <ScopeToggle value={scope} onChange={changeScope} />}
      {!target.workflowId && (
        <Field label="Folder">
          <FolderSelect folders={folders.data ?? []} value={folderId} onChange={setFolderId} />
        </Field>
      )}
    </>
  );
  const reusedCount = drafts.filter((d) => d.reuseTypeId !== null).length;

  return (
    <Drawer
      title="Import type from JSON"
      onClose={onClose}
      onSubmit={step === "input" ? analyze : create}
      width="max-w-3xl"
      footer={
        step === "input" ? (
          <>
            <Button onClick={onClose}>Cancel</Button>
            <Button type="submit" variant="primary" icon={Braces}>
              Analyze JSON
            </Button>
          </>
        ) : (
          <>
            <Button variant="ghost" icon={ArrowLeft} onClick={() => setStep("input")} className="mr-auto">
              Back to JSON
            </Button>
            <Button onClick={onClose}>Cancel</Button>
            <Button type="submit" variant="primary" busy={batch.isPending} disabled={toCreate.length === 0}>
              Create {toCreate.length} type{toCreate.length === 1 ? "" : "s"}
            </Button>
          </>
        )
      }
    >
      {step === "input" ? (
        <div className="flex flex-col gap-4">
          <Field label="Root type name" hint="Letters, digits, _ or -. Inner types are named after their keys.">
            <input
              className={inputCls("font-mono")}
              value={rootName}
              onChange={(e) => setRootName(e.target.value)}
              placeholder="InvoiceExtract"
            />
          </Field>
          {targetFields}
          <Field
            label="JSON sample"
            required
            error={inputError}
            hint="A JSON object, or an array of sample objects (keys missing from some samples become optional)."
          >
            <textarea
              className={textareaClass}
              rows={14}
              value={rawJson}
              onChange={(e) => setRawJson(e.target.value)}
              placeholder={PLACEHOLDER}
              spellCheck={false}
            />
          </Field>
        </div>
      ) : (
        <div className="flex flex-col gap-3">
          {batch.error && <ErrorBanner error={batch.error} />}
          <p className="text-[12px] text-muted">
            {toCreate.length} type{toCreate.length === 1 ? "" : "s"} to create (1 root, {innerCount} inner)
            {reusedCount > 0 && `, reusing ${reusedCount} existing`}. Review names and fields before creating.
          </p>
          {targetFields}
          {drafts.map((d) => (
            <DraftCard
              key={d.clientId}
              draft={d}
              drafts={drafts}
              active={active}
              usable={usable}
              target={target}
              typesById={typesById}
              foldersById={foldersById}
              errors={touched ? (errors[d.clientId] ?? []) : []}
              onChange={(patch) => updateDraft(d.clientId, patch)}
            />
          ))}
        </div>
      )}
    </Drawer>
  );
}

interface Choice {
  id: string;
  label: string;
}

/** Types a field may refer to, by what it expects. */
type RefChoices = Record<"struct" | "enum_ref", Choice[]>;

function DraftCard({
  draft,
  drafts,
  active,
  usable,
  target,
  typesById,
  foldersById,
  errors,
  onChange,
}: {
  draft: InferredTypeDraft;
  drafts: InferredTypeDraft[];
  /** Client ids of the drafts that will be created. */
  active: Set<string>;
  /** Stored types the new ones may refer to. */
  usable: CustomType[];
  target: TypeTarget;
  typesById: TypesById;
  foldersById: FolderMap;
  errors: string[];
  onChange: (patch: Partial<InferredTypeDraft>) => void;
}) {
  const skipped = !active.has(draft.clientId) && draft.reuseTypeId === null;
  const name = draft.name.trim();
  const nameExists = takenTypeNames(typesById, target).has(typeNameKey(name));
  const nameDuplicated = drafts.some((o) => o.clientId !== draft.clientId && active.has(o.clientId) && typeNameKey(o.name) === typeNameKey(name));
  const nameTaken = nameExists || nameDuplicated;
  const nameInvalid = !TYPE_NAME_RE.test(name);

  const structs = useMemo(() => usable.filter((t) => t.kind === "struct"), [usable]);
  // Struct targets: other drafts of this import, then existing types.
  const choices: RefChoices = useMemo(() => {
    const refName = (t: CustomType | undefined) => (t ? typeQualifiedName(t, foldersById) : "?");
    return {
      struct: [
        ...drafts
          .filter((o) => o.clientId !== draft.clientId)
          .map((o) => ({
            id: o.clientId,
            label: o.reuseTypeId !== null ? `${refName(typesById.get(o.reuseTypeId))} (existing)` : `${o.name} (new)`,
          })),
        ...structs.map((t) => ({ id: t.id, label: refName(t) })),
      ],
      enum_ref: usable.filter((t) => t.kind === "enum").map((t) => ({ id: t.id, label: refName(t) })),
    };
  }, [drafts, draft.clientId, structs, usable, typesById, foldersById]);

  const updateField = (key: string, patch: Partial<DraftField>) =>
    onChange({ fields: draft.fields.map((f) => (f.key === key ? { ...f, ...patch } : f)) });
  const addField = () =>
    onChange({
      fields: [
        ...draft.fields,
        { key: newClientId(), name: "", description: "", required: false, field_type: { kind: "string" } },
      ],
    });

  const reusing = draft.reuseTypeId !== null;
  return (
    <section
      className={`flex flex-col gap-2 rounded border bg-elevated/40 p-3 ${errors.length > 0 ? "border-accent-red" : "border-subtle"} ${skipped ? "opacity-50" : ""}`}
    >
      <header className="flex flex-wrap items-center gap-2">
        <span
          className={`rounded px-1.5 py-0.5 text-[10px] font-semibold tracking-wide uppercase ${draft.isRoot ? "bg-accent-blue/20 text-accent-blue" : "bg-hover text-muted"}`}
        >
          {draft.isRoot ? "Root" : "Inner"}
        </span>
        {!reusing && (
          <input
            className={inputCls(`min-w-0 flex-1 font-mono ${nameTaken || nameInvalid ? "border-accent-red" : ""}`)}
            value={draft.name}
            onChange={(e) => onChange({ name: e.target.value })}
            aria-label="Type name"
            disabled={skipped}
          />
        )}
        {!draft.isRoot && (
          <select
            className={inputCls(reusing ? "min-w-0 flex-1" : "w-56")}
            value={draft.reuseTypeId ?? ""}
            onChange={(e) => onChange({ reuseTypeId: e.target.value || null })}
            aria-label="Create new or reuse an existing type"
            disabled={skipped}
          >
            <option value="">Create new</option>
            {structs.map((t) => (
              <option key={t.id} value={t.id}>
                Reuse existing: {typeQualifiedName(t, foldersById)}
              </option>
            ))}
          </select>
        )}
      </header>
      {nameTaken && !reusing && !skipped && (
        <p className="text-[11px] text-accent-red">
          {nameExists
            ? `A type named "${name}" already exists in ${targetLabel(target)}: rename it or reuse that type.`
            : `"${name}" is used by another type in this import: pick a distinct name.`}
        </p>
      )}
      {skipped ? (
        <p className="text-[12px] text-muted">Skipped (no type being created uses it).</p>
      ) : reusing ? (
        <p className="text-[12px] text-muted">Fields pointing here will use the existing type instead.</p>
      ) : (
        <>
          <input
            className={inputClass}
            value={draft.description}
            onChange={(e) => onChange({ description: e.target.value })}
            placeholder="Description (optional)"
            aria-label="Type description"
          />
          <div className="flex flex-col gap-1.5">
            {draft.fields.map((f) => (
              <FieldRow
                key={f.key}
                field={f}
                choices={choices}
                canRemove={draft.fields.length > 1}
                onChange={(patch) => updateField(f.key, patch)}
                onRemove={() => onChange({ fields: draft.fields.filter((x) => x.key !== f.key) })}
              />
            ))}
          </div>
          <Button icon={Plus} size="sm" variant="ghost" onClick={addField} className="self-start">
            Add field
          </Button>
        </>
      )}
      {errors.length > 0 && (
        <ul className="list-disc pl-4 text-[11px] text-accent-red">
          {errors.map((e) => (
            <li key={e}>{e}</li>
          ))}
        </ul>
      )}
    </section>
  );
}

function FieldRow({
  field,
  choices,
  canRemove,
  onChange,
  onRemove,
}: {
  field: DraftField;
  choices: RefChoices;
  canRemove: boolean;
  onChange: (patch: Partial<DraftField>) => void;
  onRemove: () => void;
}) {
  return (
    <div className="flex flex-col gap-1">
      <div className="grid grid-cols-[minmax(0,1fr)_7rem_minmax(0,1.5fr)_auto_auto] items-center gap-2">
        <input
          className={inputCls("font-mono")}
          value={field.name}
          onChange={(e) => onChange({ name: e.target.value })}
          placeholder="field_name"
          aria-label="Field name"
        />
        <select
          className={inputClass}
          value={field.field_type.kind}
          onChange={(e) => onChange({ field_type: blankKind(e.target.value as Kind), warning: undefined })}
          aria-label={`Type of ${field.name}`}
        >
          {KINDS.map((k) => (
            <option key={k.kind} value={k.kind}>
              {k.label}
            </option>
          ))}
        </select>
        <KindDetail
          kind={field.field_type}
          choices={choices}
          onChange={(field_type) => onChange({ field_type })}
        />
        <label className="flex items-center gap-1.5 text-[12px]">
          <input
            type="checkbox"
            checked={field.required === true}
            onChange={(e) => onChange({ required: e.target.checked })}
            className="size-4 accent-[var(--accent-blue)]"
          />
          Required
        </label>
        <button
          type="button"
          onClick={onRemove}
          disabled={!canRemove}
          aria-label={`Remove ${field.name}`}
          title="Remove field"
          className="flex size-8 items-center justify-center rounded text-muted hover:bg-hover hover:text-accent-red disabled:opacity-30"
        >
          <Trash2 className="size-3.5" />
        </button>
      </div>
      {field.warning && (
        <p className="flex items-center gap-1 text-[11px] text-accent-amber">
          <AlertTriangle className="size-3 shrink-0" aria-hidden />
          {field.warning}
        </p>
      )}
    </div>
  );
}

/** The kind's extra setting: enum values, array item kind, or the type it refers to. */
function KindDetail({
  kind,
  choices,
  onChange,
}: {
  kind: TypeFieldKind;
  choices: RefChoices;
  onChange: (kind: TypeFieldKind) => void;
}) {
  if (kind.kind === "enum") {
    return <EnumValuesInput values={kind.values} onChange={(values) => onChange({ kind: "enum", values })} />;
  }
  if (kind.kind === "struct" || kind.kind === "enum_ref") {
    return <RefSelect value={kind.type_id} choices={choices[kind.kind]} onChange={(type_id) => onChange({ kind: kind.kind, type_id })} />;
  }
  if (kind.kind === "array") {
    const items = kind.items;
    return (
      <div className="flex min-w-0 items-center gap-1">
        <select
          className={inputCls("w-24 shrink-0")}
          value={items.kind}
          onChange={(e) => onChange({ kind: "array", items: blankKind(e.target.value as Kind) })}
          aria-label="Array item type"
        >
          {KINDS.map((k) => (
            <option key={k.kind} value={k.kind}>
              {k.label}[]
            </option>
          ))}
        </select>
        {(items.kind === "struct" || items.kind === "enum_ref") && (
          <RefSelect
            value={items.type_id}
            choices={choices[items.kind]}
            onChange={(type_id) => onChange({ kind: "array", items: { kind: items.kind, type_id } })}
          />
        )}
        {items.kind === "enum" && (
          <EnumValuesInput values={items.values} onChange={(values) => onChange({ kind: "array", items: { kind: "enum", values } })} />
        )}
      </div>
    );
  }
  return <span />;
}

function RefSelect({ value, choices, onChange }: { value: string; choices: Choice[]; onChange: (id: string) => void }) {
  return (
    <select className={inputCls("min-w-0 flex-1")} value={value} onChange={(e) => onChange(e.target.value)} aria-label="Nested type">
      <option value="">Choose a type…</option>
      {choices.map((c) => (
        <option key={c.id} value={c.id}>
          {c.label}
        </option>
      ))}
    </select>
  );
}

/**
 * The part of a node output to infer a type from: for LLM envelopes such as
 * `{ text, parsed, usage }`, the `parsed` object is what users want typed.
 */
export function typeSourceOf(value: unknown): { value: unknown; parsed: boolean } {
  if (value && typeof value === "object" && !Array.isArray(value)) {
    const parsed = (value as Record<string, unknown>).parsed;
    if (canInferTypeFromValue(parsed)) return { value: parsed, parsed: true };
  }
  return { value, parsed: false };
}

/**
 * "Create type" shortcut for a JSON value (node output, job input…): opens the importer
 * pre-filled with it. Renders nothing unless the value is an object or array of objects.
 * With `preferParsed`, an LLM output's `parsed` object is used instead of the envelope.
 */
export function CreateTypeFromJsonButton({
  value,
  suggestedName,
  workflowId,
  onCreated,
  preferParsed = false,
  size = "sm",
}: {
  value: unknown;
  suggestedName?: string;
  /** Create it local to this workflow unless switched to global. */
  workflowId?: string;
  onCreated?: (created: CustomType[]) => void;
  preferParsed?: boolean;
  size?: "sm" | "md";
}) {
  const [open, setOpen] = useState(false);
  const source = preferParsed ? typeSourceOf(value) : { value, parsed: false };
  if (!canInferTypeFromValue(source.value)) return null;
  return (
    <>
      <Button
        size={size}
        variant="ghost"
        icon={Braces}
        onClick={() => setOpen(true)}
        title={source.parsed ? "Infer a Complex Type from this output's parsed object" : "Infer a Complex Type from this JSON"}
      >
        {source.parsed ? "Create type (parsed)" : "Create type"}
      </Button>
      {open && (
        <JsonImportDrawer
          initialJson={JSON.stringify(source.value, null, 2)}
          initialRootName={suggestRootName(suggestedName)}
          workflowId={workflowId}
          onCreated={onCreated}
          onClose={() => setOpen(false)}
        />
      )}
    </>
  );
}
