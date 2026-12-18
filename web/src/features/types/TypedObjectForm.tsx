// A form for a value of a Complex Type: one control per field, nested structs as
// fieldsets and arrays as item lists. Values keep their JSON types (numbers, booleans).

import { Plus, X } from "lucide-react";
import type { TypeFieldKind, TypeFieldSpec } from "../../api/types.ts";
import { inputCls, inputClass, textareaClass } from "../../components/ui.tsx";
import { MAX_DEPTH, emptyValue, kindLabel, labelOf, type TypesById } from "./typeModel.ts";
import { useTypeFoldersById } from "./typesApi.ts";

type Obj = Record<string, unknown>;

const asObj = (v: unknown): Obj => (v && typeof v === "object" && !Array.isArray(v) ? (v as Obj) : {});

export default function TypedObjectForm({
  typeId,
  typesById,
  value,
  onChange,
}: {
  typeId: string;
  typesById: TypesById;
  value: Obj;
  onChange: (next: Obj) => void;
}) {
  return <StructFields typeId={typeId} types={typesById} value={value} onChange={onChange} depth={0} />;
}

function StructFields({
  typeId,
  types,
  value,
  onChange,
  depth,
}: {
  typeId: string;
  types: TypesById;
  value: Obj;
  onChange: (next: Obj) => void;
  depth: number;
}) {
  const t = types.get(typeId);
  if (!t) return <p className="text-[12px] text-accent-red">This type no longer exists.</p>;
  if (depth > MAX_DEPTH) return <p className="text-[12px] text-accent-red">Nested too deeply.</p>;
  const set = (name: string, v: unknown) => {
    const next = { ...value };
    if (v === undefined) delete next[name];
    else next[name] = v;
    onChange(next);
  };
  return (
    <div className="flex flex-col gap-3">
      {t.fields.map((f) => (
        <FieldRow key={f.name} field={f} types={types} value={value[f.name]} onChange={(v) => set(f.name, v)} depth={depth} />
      ))}
    </div>
  );
}

function FieldRow({
  field,
  types,
  value,
  onChange,
  depth,
}: {
  field: TypeFieldSpec;
  types: TypesById;
  value: unknown;
  onChange: (v: unknown) => void;
  depth: number;
}) {
  const foldersById = useTypeFoldersById();
  const kind = field.field_type;
  const label = (
    <span className="flex items-baseline gap-1.5 text-[13px]">
      <span className="text-bright">{labelOf(field.name)}</span>
      {field.required && <span className="text-accent-red">*</span>}
      <code className="font-mono text-[10px] text-muted">
        {field.name}: {kindLabel(kind, types, foldersById)}
      </code>
    </span>
  );
  const help = field.description ? <span className="text-[11px] leading-snug text-muted">{field.description}</span> : null;

  if (kind.kind === "boolean") {
    return (
      <div className="flex flex-col gap-0.5">
        <label className="flex items-center gap-2">
          <input
            type="checkbox"
            checked={value === true}
            onChange={(e) => onChange(e.target.checked)}
            className="size-4 accent-[var(--accent-blue)]"
          />
          {label}
        </label>
        {help}
      </div>
    );
  }
  if (kind.kind === "struct" || kind.kind === "array") {
    return (
      <fieldset className="flex flex-col gap-2 rounded border border-subtle p-2.5">
        <legend className="px-1">{label}</legend>
        {help}
        <ValueEditor kind={kind} types={types} value={value} onChange={onChange} depth={depth} ariaLabel={field.name} />
      </fieldset>
    );
  }
  return (
    <label className="flex flex-col gap-1">
      {label}
      <ValueEditor
        kind={kind}
        types={types}
        value={value}
        onChange={onChange}
        depth={depth}
        ariaLabel={field.name}
        multiline={/multi.?line|paragraph|long text|body/i.test(field.description ?? "")}
      />
      {help}
    </label>
  );
}

/** The control for one value of `kind` (also used for array items). */
function ValueEditor({
  kind,
  types,
  value,
  onChange,
  depth,
  ariaLabel,
  multiline = false,
}: {
  kind: TypeFieldKind;
  types: TypesById;
  value: unknown;
  onChange: (v: unknown) => void;
  depth: number;
  ariaLabel: string;
  multiline?: boolean;
}) {
  switch (kind.kind) {
    case "string":
      return multiline ? (
        <textarea
          className={`${textareaClass} h-20 font-sans text-[13px]`}
          value={typeof value === "string" ? value : ""}
          onChange={(e) => onChange(e.target.value === "" ? undefined : e.target.value)}
          aria-label={ariaLabel}
        />
      ) : (
        <input
          className={inputClass}
          value={typeof value === "string" ? value : ""}
          onChange={(e) => onChange(e.target.value === "" ? undefined : e.target.value)}
          aria-label={ariaLabel}
        />
      );
    case "integer":
    case "number":
      return (
        <input
          type="number"
          step={kind.kind === "integer" ? 1 : "any"}
          className={inputCls("font-mono")}
          value={typeof value === "number" ? value : ""}
          onChange={(e) => {
            const raw = e.target.value;
            if (raw === "") return onChange(undefined);
            const n = kind.kind === "integer" ? Math.trunc(Number(raw)) : Number(raw);
            if (!Number.isNaN(n)) onChange(n);
          }}
          aria-label={ariaLabel}
        />
      );
    case "boolean":
      return (
        <input
          type="checkbox"
          checked={value === true}
          onChange={(e) => onChange(e.target.checked)}
          className="size-4 accent-[var(--accent-blue)]"
          aria-label={ariaLabel}
        />
      );
    case "enum":
    case "enum_ref": {
      const options = kind.kind === "enum" ? kind.values.map((v) => ({ value: v, description: "" })) : (types.get(kind.type_id)?.enum_values ?? []);
      return (
        <select
          className={inputClass}
          value={typeof value === "string" ? value : ""}
          onChange={(e) => onChange(e.target.value === "" ? undefined : e.target.value)}
          aria-label={ariaLabel}
        >
          <option value="">Choose…</option>
          {options.map((o) => (
            <option key={o.value} value={o.value}>
              {o.description ? `${o.value} — ${o.description}` : o.value}
            </option>
          ))}
        </select>
      );
    }
    case "struct":
      return (
        <StructFields typeId={kind.type_id} types={types} value={asObj(value)} onChange={onChange} depth={depth + 1} />
      );
    case "array":
      return <ArrayEditor items={kind.items} types={types} value={value} onChange={onChange} depth={depth} ariaLabel={ariaLabel} />;
  }
}

function newItem(kind: TypeFieldKind, types: TypesById): unknown {
  switch (kind.kind) {
    case "boolean":
      return false;
    case "struct":
      return emptyValue(kind.type_id, types);
    case "array":
      return [];
    default:
      return undefined;
  }
}

function ArrayEditor({
  items,
  types,
  value,
  onChange,
  depth,
  ariaLabel,
}: {
  items: TypeFieldKind;
  types: TypesById;
  value: unknown;
  onChange: (v: unknown) => void;
  depth: number;
  ariaLabel: string;
}) {
  const list = Array.isArray(value) ? value : [];
  const setAt = (i: number, v: unknown) => onChange(list.map((old, j) => (j === i ? (v === undefined ? null : v) : old)));
  const nested = items.kind === "struct" || items.kind === "array";
  return (
    <div className="flex flex-col gap-1.5">
      {list.map((item, i) => (
        <div key={i} className={`flex items-start gap-1.5 ${nested ? "rounded border border-subtle p-2" : ""}`}>
          <span className="mt-1.5 w-5 shrink-0 text-right font-mono text-[10px] text-muted">{i + 1}</span>
          <div className="min-w-0 flex-1">
            <ValueEditor
              kind={items}
              types={types}
              value={item ?? undefined}
              onChange={(v) => setAt(i, v)}
              depth={depth + 1}
              ariaLabel={`${ariaLabel} ${i + 1}`}
            />
          </div>
          <button
            type="button"
            onClick={() => onChange(list.filter((_, j) => j !== i))}
            className="mt-1 text-muted hover:text-accent-red"
            aria-label={`Remove item ${i + 1}`}
          >
            <X className="size-3.5" />
          </button>
        </div>
      ))}
      <button
        type="button"
        onClick={() => onChange([...list, newItem(items, types) ?? null])}
        className="flex items-center gap-1 self-start text-[12px] text-accent-blue hover:underline"
      >
        <Plus className="size-3" /> Add item
      </button>
    </div>
  );
}
