// Form-field list editor for `await_input.fields`, with "Bind type" to generate the
// fields from a Complex Type (and set it as the node's output type).

import { useState } from "react";
import { ArrowDown, ArrowUp, Plus, X } from "lucide-react";
import type { CustomType } from "../../../api/types.ts";
import { inputCls, inputClass } from "../../../components/ui.tsx";
import TypeOptions from "../../types/TypeOptions.tsx";
import { labelOf, promptFieldsFromType, typeQualifiedName, type PromptFieldSpec } from "../../types/typeModel.ts";
import { useTypeFoldersById } from "../../types/typesApi.ts";
import { isObject } from "../graphUtils.ts";
import { ExpressionInput } from "./FieldEditors.tsx";
import type { PickerScope } from "./VariablePickerPopover.tsx";

type FieldType = PromptFieldSpec["field_type"];
const FIELD_TYPES: { value: FieldType; label: string }[] = [
  { value: "text", label: "Text" },
  { value: "number", label: "Number" },
  { value: "bool", label: "Checkbox" },
  { value: "select", label: "Select" },
  { value: "date", label: "Date" },
  { value: "datetime", label: "Date & time" },
];

function defaultPlaceholder(type: FieldType): string {
  if (type === "date") return "Default (YYYY-MM-DD or {{today()}})";
  if (type === "datetime") return "Default (YYYY-MM-DDTHH:MM, RFC 3339, or {{now()}})";
  return "Default (optional, may use {{…}})";
}

interface Row {
  key: number;
  field: PromptFieldSpec;
  /** Select options as typed (comma-separated). */
  optionsText: string;
}

function readFields(value: unknown): PromptFieldSpec[] {
  if (!Array.isArray(value)) return [];
  return value.filter(isObject).map((f) => ({
    name: typeof f.name === "string" ? f.name : "",
    label: typeof f.label === "string" ? f.label : "",
    field_type: FIELD_TYPES.some((t) => t.value === f.field_type) ? (f.field_type as FieldType) : "text",
    required: f.required === true,
    ...(Array.isArray(f.options) ? { options: f.options.filter((o): o is string => typeof o === "string") } : {}),
    ...(f.default !== undefined && f.default !== null ? { default: f.default } : {}),
  }));
}

const toRows = (fields: PromptFieldSpec[], start = 0): Row[] =>
  fields.map((field, i) => ({ key: start + i, field, optionsText: (field.options ?? []).join(", ") }));

/** What the node stores: options only for selects, no empty defaults. */
function clean(field: PromptFieldSpec): PromptFieldSpec {
  const out: PromptFieldSpec = { name: field.name.trim(), label: field.label, field_type: field.field_type, required: field.required };
  if (field.field_type === "select") out.options = field.options ?? [];
  if (field.default !== undefined && field.default !== "") out.default = field.default;
  return out;
}

export default function AwaitInputFieldsEditor({
  value,
  onChange,
  scope,
  types,
  boundTypeId,
  onBindType,
}: {
  value: unknown;
  onChange: (value: PromptFieldSpec[] | undefined) => void;
  scope: PickerScope;
  types: CustomType[];
  boundTypeId: string | null | undefined;
  /** Sets the output type and, when binding, the generated fields: in one change. */
  onBindType: (typeId: string | null, fields?: PromptFieldSpec[]) => void;
}) {
  const foldersById = useTypeFoldersById();
  const [rows, setRows] = useState<Row[]>(() => toRows(readFields(value)));
  const [nextKey, setNextKey] = useState(rows.length);

  const commit = (next: Row[]) => {
    setRows(next);
    onChange(next.length ? next.map((r) => clean(r.field)) : undefined);
  };
  const patch = (key: number, p: Partial<PromptFieldSpec>, optionsText?: string) =>
    commit(rows.map((r) => (r.key === key ? { ...r, field: { ...r.field, ...p }, optionsText: optionsText ?? r.optionsText } : r)));
  const move = (i: number, by: -1 | 1) => {
    const next = [...rows];
    const [row] = next.splice(i, 1);
    if (row) next.splice(i + by, 0, row);
    commit(next);
  };
  const bind = (typeId: string) => {
    const t = types.find((x) => x.id === typeId);
    if (!t) return onBindType(null);
    if (rows.length && !window.confirm(`Replace the ${rows.length} current field(s) with the fields of ${typeQualifiedName(t, foldersById)}?`)) return;
    const generated = toRows(promptFieldsFromType(t, new Map(types.map((x) => [x.id, x]))), nextKey);
    setNextKey((k) => k + generated.length);
    setRows(generated);
    onBindType(t.id, generated.map((r) => clean(r.field)));
  };
  const names = rows.map((r) => r.field.name.trim());

  return (
    <div className="flex flex-col gap-2">
      <label className="flex items-center gap-2 text-[12px] text-muted">
        Bind type
        <select
          className={inputCls("h-7 flex-1")}
          value={boundTypeId && types.some((t) => t.id === boundTypeId) ? boundTypeId : ""}
          onChange={(e) => bind(e.target.value)}
          title="Generates the form from a type's scalar and enum fields and sets it as the output type"
        >
          <option value="">— none —</option>
          <TypeOptions types={types.filter((t) => t.kind === "struct")} folders={foldersById} />
        </select>
      </label>
      {rows.map((r, i) => {
        const dup = !!names[i] && names.indexOf(names[i] ?? "") !== i;
        return (
          <div key={r.key} className="flex flex-col gap-1.5 rounded border border-subtle p-2">
            <div className="flex items-center gap-1.5">
              <input
                className={inputCls(`w-28 shrink-0 font-mono ${!names[i] || dup ? "border-accent-red" : ""}`)}
                value={r.field.name}
                placeholder="name"
                onChange={(e) => {
                  const name = e.target.value;
                  // Keep the label in step while it still mirrors the name.
                  const label = !r.field.label || r.field.label === labelOf(r.field.name) ? labelOf(name) : r.field.label;
                  patch(r.key, { name, label });
                }}
                aria-label={`Field ${i + 1} name`}
                title={dup ? "Duplicate name" : undefined}
              />
              <input
                className={inputClass}
                value={r.field.label}
                placeholder="Label"
                onChange={(e) => patch(r.key, { label: e.target.value })}
                aria-label={`Field ${i + 1} label`}
              />
              <button type="button" disabled={i === 0} onClick={() => move(i, -1)} className="text-muted hover:text-bright disabled:opacity-30" aria-label="Move up">
                <ArrowUp className="size-3.5" />
              </button>
              <button type="button" disabled={i === rows.length - 1} onClick={() => move(i, 1)} className="text-muted hover:text-bright disabled:opacity-30" aria-label="Move down">
                <ArrowDown className="size-3.5" />
              </button>
              <button type="button" onClick={() => commit(rows.filter((x) => x.key !== r.key))} className="text-muted hover:text-accent-red" aria-label={`Remove field ${i + 1}`}>
                <X className="size-3.5" />
              </button>
            </div>
            <div className="flex items-center gap-2">
              <select
                className={inputCls("h-7 w-28")}
                value={r.field.field_type}
                onChange={(e) => patch(r.key, { field_type: e.target.value as FieldType })}
                aria-label={`Field ${i + 1} type`}
              >
                {FIELD_TYPES.map((t) => (
                  <option key={t.value} value={t.value}>
                    {t.label}
                  </option>
                ))}
              </select>
              <label className="flex items-center gap-1 text-[12px]">
                <input
                  type="checkbox"
                  checked={r.field.required}
                  onChange={(e) => patch(r.key, { required: e.target.checked })}
                  className="accent-[var(--accent-blue)]"
                />
                Required
              </label>
            </div>
            {r.field.field_type === "select" && (
              <input
                className={inputCls("h-7 font-mono")}
                value={r.optionsText}
                placeholder="Options: a, b, c"
                onChange={(e) =>
                  patch(
                    r.key,
                    { options: [...new Set(e.target.value.split(",").map((o) => o.trim()).filter(Boolean))] },
                    e.target.value,
                  )
                }
                aria-label={`Field ${i + 1} options`}
              />
            )}
            {r.field.field_type === "bool" ? (
              <select
                className={inputCls("h-7 w-40")}
                value={r.field.default === true ? "true" : r.field.default === false ? "false" : ""}
                onChange={(e) => patch(r.key, { default: e.target.value === "" ? undefined : e.target.value === "true" })}
                aria-label={`Field ${i + 1} default`}
              >
                <option value="">Default: unchecked</option>
                <option value="true">Default: checked</option>
                <option value="false">Default: unchecked (explicit)</option>
              </select>
            ) : (
              <ExpressionInput
                value={typeof r.field.default === "string" ? r.field.default : r.field.default === undefined ? "" : JSON.stringify(r.field.default)}
                onChange={(v) =>
                  patch(r.key, {
                    // Canonical numbers are stored as numbers (so typing "1.0" on the way to
                    // "1.05" is not rewritten); anything else, e.g. a template, stays text.
                    default: v === "" ? undefined : r.field.field_type === "number" && String(Number(v)) === v ? Number(v) : v,
                  })
                }
                scope={scope}
                placeholder={defaultPlaceholder(r.field.field_type)}
                ariaLabel={`Field ${i + 1} default`}
                editorTitle={`${names[i] || `Field ${i + 1}`} default`}
              />
            )}
          </div>
        );
      })}
      <button
        type="button"
        onClick={() => {
          commit([...rows, { key: nextKey, field: { name: "", label: "", field_type: "text", required: false }, optionsText: "" }]);
          setNextKey((k) => k + 1);
        }}
        className="flex items-center gap-1 self-start text-[12px] text-accent-blue hover:underline"
      >
        <Plus className="size-3" /> Add field
      </button>
    </div>
  );
}
