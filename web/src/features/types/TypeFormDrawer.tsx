import { useEffect, useMemo, useState, type FormEvent, type ReactNode } from "react";
import { ArrowDown, ArrowUp, ChevronDown, ChevronRight, Pencil, Plus, Trash2 } from "lucide-react";
import type { CustomType, CustomTypeInput, CustomTypeKind, TypeFieldKind, TypeFieldSpec } from "../../api/types.ts";
import Drawer from "../../components/Drawer.tsx";
import { FolderSelect } from "../../components/FolderModals.tsx";
import { Button, ErrorBanner, Field, JsonView, SegmentedControl, inputCls, inputClass } from "../../components/ui.tsx";
import type { FolderMap } from "../../lib/folderUtils.ts";
import TypeOptions from "./TypeOptions.tsx";
import { LocalBadge, ScopeToggle, type TypeScope } from "./TypeScope.tsx";
import { TypeKindBadge } from "./TypeSummary.tsx";
import {
  FIELD_NAME_RE,
  KINDS,
  TYPE_NAME_RE,
  blankField,
  blankKind,
  canonicalField,
  compileSchema,
  sortTypesByPath,
  typeQualifiedName,
  typeToInput,
  typesContaining,
  type Kind,
  type TypesById,
} from "./typeModel.ts";
import { useTypeFolders, useTypeFoldersById } from "./typesApi.ts";

interface Row {
  key: number;
  spec: TypeFieldSpec;
}

interface OptionRow {
  key: number;
  value: string;
  description: string;
}

/** Types a field may refer to, by what it expects. */
type RefChoices = Record<"struct" | "enum_ref", CustomType[]>;

/** The option listed first: local types come before global ones. */
const firstChoice = (kind: Kind, choices: RefChoices) => {
  if (kind !== "struct" && kind !== "enum_ref") return undefined;
  return (choices[kind].find((t) => t.workflow_id) ?? choices[kind][0])?.id;
};

function moved<T>(list: T[], index: number, by: -1 | 1): T[] {
  const next = [...list];
  const [item] = next.splice(index, 1);
  if (item !== undefined) next.splice(index + by, 0, item);
  return next;
}

const DRAFT_ID = "__draft__";

/** Problems with a field kind (enum without values, reference to a type not on offer). */
function kindError(kind: TypeFieldKind, choices: RefChoices): string | null {
  if (kind.kind === "enum" && kind.values.length === 0) return "Add at least one value";
  if ((kind.kind === "struct" || kind.kind === "enum_ref") && !choices[kind.kind].some((t) => t.id === kind.type_id)) return "Choose a type";
  if (kind.kind === "array") return kindError(kind.items, choices);
  return null;
}

export interface TypeFormProps {
  type: CustomType | null;
  /** Kind a new type starts as. */
  defaultKind?: CustomTypeKind;
  /** Keep the kind fixed (used when creating a type from a kind-filtered picker). */
  lockKind?: boolean;
  /** Folder a new type starts in. */
  defaultFolderId?: string | null;
  /** The workflow being edited, when opened from Studio. */
  workflowId?: string;
  /** Every type the new or edited one may see. */
  typesById: TypesById;
  busy: boolean;
  error: unknown;
  onSave: (body: CustomTypeInput) => void;
  /** Jumps to the struct or enum type a field refers to. */
  onOpenNestedType?: (typeId: string) => void;
}

/** Form state shared by the modal drawer and Studio's docked pane. */
function useTypeForm({
  type,
  defaultKind = "struct",
  lockKind = false,
  defaultFolderId = null,
  workflowId,
  typesById,
  error,
  onSave,
  onOpenNestedType,
}: TypeFormProps): { fields: ReactNode; dirty: boolean; submit: () => void } {
  const [name, setName] = useState(type?.name ?? "");
  const [description, setDescription] = useState(type?.description ?? "");
  const [kind, setKind] = useState<CustomTypeKind>(type?.kind ?? defaultKind);
  const folders = useTypeFolders();
  const foldersById = useTypeFoldersById();
  const [folderId, setFolderId] = useState<string | null>(type ? (type.folder_id ?? null) : defaultFolderId);
  const [newScope, setNewScope] = useState<TypeScope>(workflowId ? "local" : "global");
  const ownerId = type ? (type.workflow_id ?? null) : newScope === "local" ? (workflowId ?? null) : null;
  const [nextKey, setNextKey] = useState(() => (type?.fields.length ?? 0) + 1);
  const [rows, setRows] = useState<Row[]>(() =>
    type ? type.fields.map((spec, i) => ({ key: i, spec })) : [{ key: 0, spec: blankField() }],
  );
  const [options, setOptions] = useState<OptionRow[]>(() =>
    type ? type.enum_values.map((o, i) => ({ key: i, value: o.value, description: o.description ?? "" })) : [{ key: 0, value: "", description: "" }],
  );
  const [touched, setTouched] = useState(false);
  const [preview, setPreview] = useState(false);

  // A struct field must not point at this type or at any type that contains it, and a global
  // type only refers to global ones.
  const choices = useMemo((): RefChoices => {
    const excluded = type ? typesContaining(type.id, typesById) : new Set<string>();
    const all = sortTypesByPath(typesById.values(), foldersById).filter((t) => !t.workflow_id || t.workflow_id === ownerId);
    return {
      struct: all.filter((t) => t.kind === "struct" && !excluded.has(t.id)),
      enum_ref: all.filter((t) => t.kind === "enum"),
    };
  }, [type, typesById, foldersById, ownerId]);

  const update = (key: number, patch: Partial<TypeFieldSpec>) =>
    setRows((all) => all.map((r) => (r.key === key ? { ...r, spec: { ...r.spec, ...patch } } : r)));
  const move = (index: number, by: -1 | 1) => setRows((all) => moved(all, index, by));
  const add = () => {
    setRows((all) => [...all, { key: nextKey, spec: blankField() }]);
    setNextKey((k) => k + 1);
  };

  const names = rows.map((r) => r.spec.name.trim());
  const fieldErrors = rows.map((r, i) => {
    const n = names[i] ?? "";
    if (!FIELD_NAME_RE.test(n)) return "Letters, digits and _; not starting with a digit";
    if (names.indexOf(n) !== i) return "Duplicate field name";
    return kindError(r.spec.field_type, choices);
  });
  const nameError = TYPE_NAME_RE.test(name.trim()) ? null : "1–64 letters, digits, _ or -";
  const values = options.map((o) => o.value.trim());
  const optionErrors = values.map((v, i) => (v === "" ? "Enter a value" : values.indexOf(v) !== i ? "Duplicate value" : null));
  const contentErrors = kind === "enum" ? optionErrors : fieldErrors;
  const valid = !nameError && contentErrors.length > 0 && contentErrors.every((e) => !e);

  const contents = {
    fields:
      kind === "struct"
        ? rows.map((r) => canonicalField(r.spec))
        : [],
    enum_values: kind === "enum" ? options.map((o) => ({ value: o.value.trim(), description: o.description.trim() })) : [],
  };
  const body = {
    name: name.trim(),
    description: description.trim(),
    kind,
    workflow_id: ownerId,
    folder_id: ownerId ? null : folderId,
    ...contents,
  } satisfies CustomTypeInput;
  // Compared with the saved type (not the one first shown), so a save makes the form clean
  // without remounting it.
  const bodyJson = JSON.stringify(body);
  const [blankJson] = useState(bodyJson);
  const dirty = bodyJson !== (type ? JSON.stringify(typeToInput(type)) : blankJson);
  // Cheap to compute: rebuilt on every render while the preview is open.
  let schema: unknown = null;
  if (preview) {
    const id = type?.id ?? DRAFT_ID;
    const now = new Date().toISOString();
    const draft: CustomType = { ...body, id, created_at: now, updated_at: now };
    schema = compileSchema(id, new Map(typesById).set(id, draft));
  }

  const submit = () => {
    setTouched(true);
    if (valid) onSave(body);
  };

  const fields = (
    <div className="@container flex flex-col gap-4">
      {error !== null && error !== undefined && <ErrorBanner error={error} />}
      {type || lockKind ? (
        <div className="flex gap-2">
          <TypeKindBadge kind={kind} />
          {type?.workflow_id && <LocalBadge />}
        </div>
      ) : (
        <SegmentedControl label="Kind of type" options={KIND_CHOICES} value={kind} onChange={setKind} />
      )}
      {!type && workflowId && <ScopeToggle value={newScope} onChange={setNewScope} />}
      <div className="grid gap-3 @md:grid-cols-[minmax(0,14rem)_1fr]">
        <Field label="Name" required error={touched ? nameError : undefined} hint="Letters, digits, _ or -">
          <input className={inputCls("font-mono")} value={name} onChange={(e) => setName(e.target.value)} placeholder={kind === "enum" ? "PackageStatus" : "InvoiceData"} />
        </Field>
        <Field label="Description">
          <input className={inputClass} value={description} onChange={(e) => setDescription(e.target.value)} placeholder="What it describes" />
        </Field>
      </div>
      {!ownerId && (
        <Field label="Folder">
          <FolderSelect folders={folders.data ?? []} value={folderId} onChange={setFolderId} />
        </Field>
      )}

      {kind === "enum" && <OptionsEditor options={options} errors={touched ? optionErrors : []} onChange={setOptions} />}

      {kind === "struct" && (
        <section className="flex flex-col gap-2">
          <h3 className="text-[11px] font-semibold tracking-wide text-muted uppercase">Fields</h3>
          {rows.length === 0 && <p className="text-[12px] text-accent-red">A type needs at least one field.</p>}
          {rows.map((row, i) => (
            <div key={row.key} className="flex flex-col gap-2 rounded border border-subtle bg-canvas/40 p-2.5">
              <div className="grid grid-cols-[minmax(0,1fr)_9rem_auto] items-start gap-2">
                <input
                  className={inputCls(`font-mono ${touched && fieldErrors[i] && !FIELD_NAME_RE.test(names[i] ?? "") ? "border-accent-red" : ""}`)}
                  value={row.spec.name}
                  onChange={(e) => update(row.key, { name: e.target.value })}
                  placeholder="field_name"
                  aria-label={`Field ${i + 1} name`}
                />
                <select
                  className={inputClass}
                  value={row.spec.field_type.kind}
                  onChange={(e) => update(row.key, { field_type: blankKind(e.target.value as Kind, firstChoice(e.target.value as Kind, choices)) })}
                  aria-label={`Field ${i + 1} type`}
                >
                  {KINDS.map((k) => (
                    <option key={k.kind} value={k.kind}>
                      {k.label}
                    </option>
                  ))}
                </select>
                <div className="flex items-center">
                  <IconButton label="Move up" disabled={i === 0} onClick={() => move(i, -1)} icon={ArrowUp} />
                  <IconButton label="Move down" disabled={i === rows.length - 1} onClick={() => move(i, 1)} icon={ArrowDown} />
                  <IconButton label="Remove field" onClick={() => setRows((all) => all.filter((r) => r.key !== row.key))} icon={Trash2} danger />
                </div>
              </div>
              <KindOptions
                kind={row.spec.field_type}
                choices={choices}
                foldersById={foldersById}
                onChange={(field_type) => update(row.key, { field_type })}
                onOpenNestedType={onOpenNestedType}
              />
              <div className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-2">
                <input
                  className={inputClass}
                  value={row.spec.description ?? ""}
                  onChange={(e) => update(row.key, { description: e.target.value })}
                  placeholder="Description (shown in forms and sent to LLMs)"
                  aria-label={`Field ${i + 1} description`}
                />
                <label className="flex items-center gap-1.5 text-[12px]">
                  <input
                    type="checkbox"
                    checked={row.spec.required === true}
                    onChange={(e) => update(row.key, { required: e.target.checked })}
                    className="size-4 accent-[var(--accent-blue)]"
                  />
                  Required
                </label>
              </div>
              {touched && fieldErrors[i] && <p className="text-[11px] text-accent-red">{fieldErrors[i]}</p>}
            </div>
          ))}
          <Button icon={Plus} size="sm" onClick={add} className="self-start">
            Add field
          </Button>
        </section>
      )}

      <section className="rounded border border-subtle">
        <button
          type="button"
          onClick={() => setPreview((p) => !p)}
          className="flex h-8 w-full items-center gap-1.5 px-2 text-[11px] font-semibold tracking-wide text-muted uppercase hover:text-bright"
          aria-expanded={preview}
        >
          {preview ? <ChevronDown className="size-3" /> : <ChevronRight className="size-3" />}
          JSON Schema preview
        </button>
        {preview && <JsonView value={schema} className="max-h-80 rounded-none border-0 border-t" />}
      </section>
    </div>
  );

  return { fields, dirty, submit };
}

/**
 * Create or edit a Complex Type: a struct (fields) or an enum (options). With `workflowId`, a
 * new type is local to that workflow unless switched to global.
 */
export default function TypeFormDrawer({ onClose, ...props }: TypeFormProps & { onClose: () => void }) {
  const { type, busy } = props;
  const foldersById = useTypeFoldersById();
  const { fields, submit } = useTypeForm(props);
  return (
    <Drawer
      title={type ? `Edit type · ${typeQualifiedName(type, foldersById)}` : "New type"}
      onClose={onClose}
      onSubmit={submit}
      width="max-w-2xl"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button type="submit" variant="primary" busy={busy}>
            {type ? "Save" : "Create"}
          </Button>
        </>
      }
    >
      {fields}
    </Drawer>
  );
}

/** The same form without a modal, filling its container: a scrolling body and a sticky footer. */
export function TypeFormBody({
  onCancel,
  cancelLabel = "Close",
  onDirtyChange,
  notice,
  ...props
}: TypeFormProps & {
  onCancel: () => void;
  cancelLabel?: string;
  onDirtyChange?: (dirty: boolean) => void;
  /** Shown above the fields. */
  notice?: ReactNode;
}) {
  const { type, busy } = props;
  const { fields, dirty, submit } = useTypeForm(props);
  useEffect(() => onDirtyChange?.(dirty), [dirty, onDirtyChange]);
  const onSubmit = (e: FormEvent) => {
    e.preventDefault();
    if (!busy && (dirty || !type)) submit();
  };
  return (
    <form onSubmit={onSubmit} noValidate className="flex min-h-0 flex-1 flex-col">
      <div className="flex min-h-0 flex-1 flex-col gap-4 overflow-auto p-4">
        {notice}
        {fields}
      </div>
      <footer className="flex shrink-0 items-center justify-between gap-2 border-t border-subtle px-4 py-2.5">
        <span className="flex items-center gap-1.5 text-[11px] text-muted" role="status">
          {dirty && <span className="size-1.5 rounded-full bg-accent-amber" aria-hidden />}
          {dirty ? "Unsaved changes" : type ? "Saved" : ""}
        </span>
        <div className="flex gap-2">
          <Button size="sm" onClick={onCancel}>
            {cancelLabel}
          </Button>
          <Button size="sm" type="submit" variant="primary" busy={busy} disabled={!!type && !dirty}>
            {type ? "Save" : "Create"}
          </Button>
        </div>
      </footer>
    </form>
  );
}

function IconButton({
  label,
  icon: Icon,
  onClick,
  disabled,
  danger,
}: {
  label: string;
  icon: typeof Plus;
  onClick: () => void;
  disabled?: boolean;
  danger?: boolean;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      disabled={disabled}
      aria-label={label}
      title={label}
      className={`flex size-8 items-center justify-center rounded text-muted hover:bg-hover disabled:opacity-30 ${danger ? "hover:text-accent-red" : "hover:text-bright"}`}
    >
      <Icon className="size-3.5" />
    </button>
  );
}

/** Extra settings for enums (values), arrays (item type) and references (which type). */
function KindOptions({
  kind,
  choices,
  foldersById,
  onChange,
  onOpenNestedType,
  nested = false,
}: {
  kind: TypeFieldKind;
  choices: RefChoices;
  foldersById: FolderMap;
  onChange: (kind: TypeFieldKind) => void;
  onOpenNestedType?: (typeId: string) => void;
  nested?: boolean;
}) {
  if (kind.kind === "enum") {
    return <EnumValuesInput values={kind.values} onChange={(values) => onChange({ kind: "enum", values })} />;
  }
  if (kind.kind === "struct" || kind.kind === "enum_ref") {
    const isEnum = kind.kind === "enum_ref";
    const canOpen = choices[kind.kind].some((t) => t.id === kind.type_id);
    return (
      <div className="flex items-center gap-1">
        <select
          className={inputCls("min-w-0 flex-1")}
          value={kind.type_id}
          onChange={(e) => onChange({ kind: kind.kind, type_id: e.target.value })}
          aria-label={isEnum ? "Enum type" : "Nested type"}
        >
          <option value="">{choices[kind.kind].length > 0 ? "Choose a type…" : `No ${isEnum ? "enum" : "struct"} types yet`}</option>
          <TypeOptions types={choices[kind.kind]} folders={foldersById} />
        </select>
        {onOpenNestedType && canOpen && <IconButton label="Open referenced type" icon={Pencil} onClick={() => onOpenNestedType(kind.type_id)} />}
      </div>
    );
  }
  if (kind.kind === "array" && !nested) {
    const items = kind.items;
    return (
      <div className="flex flex-col gap-2 border-l-2 border-subtle pl-2">
        <label className="flex items-center gap-2 text-[12px] text-muted">
          Items
          <select
            className={inputCls("w-40")}
            value={items.kind}
            onChange={(e) => onChange({ kind: "array", items: blankKind(e.target.value as Kind, firstChoice(e.target.value as Kind, choices)) })}
            aria-label="Array item type"
          >
            {KINDS.filter((k) => k.kind !== "array").map((k) => (
              <option key={k.kind} value={k.kind}>
                {k.label}
              </option>
            ))}
          </select>
        </label>
        <KindOptions kind={items} choices={choices} foldersById={foldersById} onChange={(next) => onChange({ kind: "array", items: next })} onOpenNestedType={onOpenNestedType} nested />
      </div>
    );
  }
  return null;
}

const KIND_CHOICES: { value: CustomTypeKind; label: string }[] = [
  { value: "struct", label: "Struct (object)" },
  { value: "enum", label: "Enum (options list)" },
];

/** The options of an enum type: a value and optional guidance each. */
function OptionsEditor({
  options,
  errors,
  onChange,
}: {
  options: OptionRow[];
  errors: (string | null)[];
  onChange: (options: OptionRow[]) => void;
}) {
  const patch = (key: number, p: Partial<OptionRow>) => onChange(options.map((o) => (o.key === key ? { ...o, ...p } : o)));
  const add = () => onChange([...options, { key: Math.max(-1, ...options.map((o) => o.key)) + 1, value: "", description: "" }]);
  return (
    <section className="flex flex-col gap-2">
      <h3 className="text-[11px] font-semibold tracking-wide text-muted uppercase">Options</h3>
      {options.length === 0 && <p className="text-[12px] text-accent-red">An enum needs at least one option.</p>}
      {options.map((o, i) => (
        <div key={o.key} className="flex flex-col gap-1">
          <div className="grid grid-cols-[minmax(0,2fr)_minmax(0,3fr)_auto] items-center gap-2 @md:grid-cols-[minmax(0,12rem)_minmax(0,1fr)_auto]">
            <input
              className={inputCls(`font-mono ${errors[i] ? "border-accent-red" : ""}`)}
              value={o.value}
              onChange={(e) => patch(o.key, { value: e.target.value })}
              placeholder="value"
              aria-label={`Option ${i + 1} value`}
            />
            <input
              className={inputClass}
              value={o.description}
              onChange={(e) => patch(o.key, { description: e.target.value })}
              placeholder="Optional guidance for AI classification"
              aria-label={`Option ${i + 1} description`}
            />
            <div className="flex items-center">
              <IconButton label="Move up" disabled={i === 0} onClick={() => onChange(moved(options, i, -1))} icon={ArrowUp} />
              <IconButton label="Move down" disabled={i === options.length - 1} onClick={() => onChange(moved(options, i, 1))} icon={ArrowDown} />
              <IconButton label="Remove option" onClick={() => onChange(options.filter((x) => x.key !== o.key))} icon={Trash2} danger />
            </div>
          </div>
          {errors[i] && <p className="text-[11px] text-accent-red">{errors[i]}</p>}
        </div>
      ))}
      <Button icon={Plus} size="sm" onClick={add} className="self-start">
        Add option
      </Button>
      {options.length < 2 && <p className="text-[11px] text-muted">Add at least 2 options to use it with Gemini Decision.</p>}
    </section>
  );
}

/** Comma-separated enum values, keeping the text as typed. */
export function EnumValuesInput({ values, onChange }: { values: string[]; onChange: (values: string[]) => void }) {
  const [text, setText] = useState(values.join(", "));
  return (
    <input
      className={inputCls("font-mono")}
      value={text}
      placeholder="energy, water, internet"
      aria-label="Enum values (comma-separated)"
      onChange={(e) => {
        setText(e.target.value);
        const parsed = e.target.value.split(",").map((v) => v.trim()).filter(Boolean);
        onChange([...new Set(parsed)]);
      }}
    />
  );
}
