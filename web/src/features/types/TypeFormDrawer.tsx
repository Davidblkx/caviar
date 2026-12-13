import { useMemo, useState } from "react";
import { ArrowDown, ArrowUp, ChevronDown, ChevronRight, Plus, Trash2 } from "lucide-react";
import type { CustomType, CustomTypeInput, TypeFieldKind, TypeFieldSpec } from "../../api/types.ts";
import Drawer from "../../components/Drawer.tsx";
import { Button, ErrorBanner, Field, JsonView, inputCls, inputClass } from "../../components/ui.tsx";
import {
  FIELD_NAME_RE,
  KINDS,
  TYPE_NAME_RE,
  blankField,
  blankKind,
  compileSchema,
  typesContaining,
  type Kind,
  type TypesById,
} from "./typeModel.ts";

interface Row {
  key: number;
  spec: TypeFieldSpec;
}

const DRAFT_ID = "__draft__";

/** Problems with a field kind (enum without values, struct without a type). */
function kindError(kind: TypeFieldKind): string | null {
  if (kind.kind === "enum" && kind.values.length === 0) return "Add at least one value";
  if (kind.kind === "struct" && !kind.type_id) return "Choose a type";
  if (kind.kind === "array") return kindError(kind.items);
  return null;
}

/** Create or edit a global Complex Type. */
export default function TypeFormDrawer({
  type,
  typesById,
  busy,
  error,
  onSave,
  onClose,
}: {
  type: CustomType | null;
  typesById: TypesById;
  busy: boolean;
  error: unknown;
  onSave: (body: CustomTypeInput) => void;
  onClose: () => void;
}) {
  const [name, setName] = useState(type?.name ?? "");
  const [description, setDescription] = useState(type?.description ?? "");
  const [nextKey, setNextKey] = useState(() => (type?.fields.length ?? 0) + 1);
  const [rows, setRows] = useState<Row[]>(() =>
    type ? type.fields.map((spec, i) => ({ key: i, spec })) : [{ key: 0, spec: blankField() }],
  );
  const [touched, setTouched] = useState(false);
  const [preview, setPreview] = useState(false);

  // A struct field must not point at this type or at any type that contains it.
  const structChoices = useMemo(() => {
    const excluded = type ? typesContaining(type.id, typesById) : new Set<string>();
    return [...typesById.values()].filter((t) => !excluded.has(t.id)).sort((a, b) => a.name.localeCompare(b.name));
  }, [type, typesById]);

  const update = (key: number, patch: Partial<TypeFieldSpec>) =>
    setRows((all) => all.map((r) => (r.key === key ? { ...r, spec: { ...r.spec, ...patch } } : r)));
  const move = (index: number, by: -1 | 1) =>
    setRows((all) => {
      const next = [...all];
      const [row] = next.splice(index, 1);
      if (row) next.splice(index + by, 0, row);
      return next;
    });
  const add = () => {
    setRows((all) => [...all, { key: nextKey, spec: blankField() }]);
    setNextKey((k) => k + 1);
  };

  const names = rows.map((r) => r.spec.name.trim());
  const fieldErrors = rows.map((r, i) => {
    const n = names[i] ?? "";
    if (!FIELD_NAME_RE.test(n)) return "Letters, digits and _; not starting with a digit";
    if (names.indexOf(n) !== i) return "Duplicate field name";
    return kindError(r.spec.field_type);
  });
  const nameError = TYPE_NAME_RE.test(name.trim()) ? null : "1–64 letters, digits, _ or -";
  const valid = !nameError && rows.length > 0 && fieldErrors.every((e) => !e);

  const body: CustomTypeInput = {
    name: name.trim(),
    description: description.trim(),
    fields: rows.map((r) => ({ ...r.spec, name: r.spec.name.trim(), description: (r.spec.description ?? "").trim() })),
  };
  // Cheap to compute: rebuilt on every render while the preview is open.
  let schema: unknown = null;
  if (preview) {
    const id = type?.id ?? DRAFT_ID;
    const now = new Date().toISOString();
    const draft: CustomType = { ...body, description: body.description ?? "", id, created_at: now, updated_at: now };
    schema = compileSchema(id, new Map(typesById).set(id, draft));
  }

  const save = () => {
    setTouched(true);
    if (valid) onSave(body);
  };

  return (
    <Drawer
      title={type ? `Edit type · ${type.name}` : "New type"}
      onClose={onClose}
      onSubmit={save}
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
      <div className="flex flex-col gap-4">
        {error !== null && error !== undefined && <ErrorBanner error={error} />}
        <div className="grid grid-cols-[minmax(0,14rem)_1fr] gap-3">
          <Field label="Name" required error={touched ? nameError : undefined} hint="Letters, digits, _ or -">
            <input className={inputCls("font-mono")} value={name} onChange={(e) => setName(e.target.value)} placeholder="InvoiceData" />
          </Field>
          <Field label="Description">
            <input className={inputClass} value={description} onChange={(e) => setDescription(e.target.value)} placeholder="What it describes" />
          </Field>
        </div>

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
                  onChange={(e) => update(row.key, { field_type: blankKind(e.target.value as Kind, structChoices[0]?.id) })}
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
                structChoices={structChoices}
                onChange={(field_type) => update(row.key, { field_type })}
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
    </Drawer>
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

/** Extra settings for enums (values), arrays (item type) and structs (which type). */
function KindOptions({
  kind,
  structChoices,
  onChange,
  nested = false,
}: {
  kind: TypeFieldKind;
  structChoices: CustomType[];
  onChange: (kind: TypeFieldKind) => void;
  nested?: boolean;
}) {
  if (kind.kind === "enum") {
    return <EnumValuesInput values={kind.values} onChange={(values) => onChange({ kind: "enum", values })} />;
  }
  if (kind.kind === "struct") {
    return (
      <select
        className={inputClass}
        value={kind.type_id}
        onChange={(e) => onChange({ kind: "struct", type_id: e.target.value })}
        aria-label="Nested type"
      >
        <option value="">Choose a type…</option>
        {structChoices.map((t) => (
          <option key={t.id} value={t.id}>
            {t.name}
          </option>
        ))}
      </select>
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
            onChange={(e) => onChange({ kind: "array", items: blankKind(e.target.value as Kind, structChoices[0]?.id) })}
            aria-label="Array item type"
          >
            {KINDS.filter((k) => k.kind !== "array").map((k) => (
              <option key={k.kind} value={k.kind}>
                {k.label}
              </option>
            ))}
          </select>
        </label>
        <KindOptions kind={items} structChoices={structChoices} onChange={(next) => onChange({ kind: "array", items: next })} nested />
      </div>
    );
  }
  return null;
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
