// Row editor for `transform.fields`: one row per output key with a template/expression
// value. With an output type, its fields come first, pre-labeled; other keys follow.

import { useState } from "react";
import { Plus, X } from "lucide-react";
import { inputCls } from "../../../components/ui.tsx";
import { kindLabel, typeQualifiedName, type TypesById } from "../../types/typeModel.ts";
import { useTypeFoldersById } from "../../types/typesApi.ts";
import { isObject } from "../graphUtils.ts";
import { ExpressionInput } from "./FieldEditors.tsx";
import type { PickerScope } from "./VariablePickerPopover.tsx";

interface Row {
  key: number;
  name: string;
  value: unknown;
}

/** Text shown for a value: strings as typed, anything else as JSON. */
const asText = (v: unknown) => (typeof v === "string" ? v : v === undefined ? "" : JSON.stringify(v));

export default function TransformFieldsEditor({
  value,
  onChange,
  scope,
  outputTypeId,
  typesById,
  evalExpressions,
  hasBase = false,
}: {
  value: unknown;
  onChange: (value: Record<string, unknown> | undefined) => void;
  scope: PickerScope;
  outputTypeId: string | null | undefined;
  typesById: TypesById;
  /** `eval_expressions` is on: values without `{{ }}` are bare expressions. */
  evalExpressions: boolean;
  /** `base` is set: keys without a value here are inherited from it. */
  hasBase?: boolean;
}) {
  const foldersById = useTypeFoldersById();
  const modeOf = (v: unknown) => (evalExpressions && !asText(v).includes("{{") ? "expression" : "template");
  const fields = isObject(value) ? value : {};
  const type = outputTypeId ? typesById.get(outputTypeId) : undefined;
  const typedNames = new Set(type?.fields.map((f) => f.name) ?? []);
  // Keys outside the type keep their order in local rows (so renaming one does not move it).
  const [rows, setRows] = useState<Row[]>(() =>
    Object.entries(fields)
      .filter(([k]) => !typedNames.has(k))
      .map(([name, v], key) => ({ key, name, value: v })),
  );
  const [nextKey, setNextKey] = useState(rows.length);

  const emit = (typed: Record<string, unknown>, extra: Row[]) => {
    const out: Record<string, unknown> = { ...typed };
    for (const r of extra) {
      const name = r.name.trim();
      if (name && !(name in out)) out[name] = r.value;
    }
    onChange(Object.keys(out).length ? out : undefined);
  };
  const typedValues = (): Record<string, unknown> =>
    Object.fromEntries(Object.entries(fields).filter(([k]) => typedNames.has(k)));
  const setTyped = (name: string, v: string) => {
    const typed = typedValues();
    if (v === "") delete typed[name];
    else typed[name] = v;
    emit(typed, rows);
  };
  const setRowsAndEmit = (next: Row[]) => {
    setRows(next);
    emit(typedValues(), next);
  };

  const names = rows.map((r) => r.name.trim());
  const duplicate = (i: number) => {
    const n = names[i] ?? "";
    return !!n && (typedNames.has(n) || names.indexOf(n) !== i);
  };

  return (
    <div className="flex flex-col gap-1.5">
      {type?.fields.map((f) => (
        <div key={f.name} className="flex flex-col gap-0.5">
          <div className="flex items-baseline gap-1.5 text-[12px]">
            <code className="font-mono text-bright">{f.name}</code>
            {f.required && <span className="text-accent-red">*</span>}
            <span className="rounded bg-elevated px-1 font-mono text-[10px] text-muted">{kindLabel(f.field_type, typesById, foldersById)}</span>
            {f.description && <span className="truncate text-[11px] text-muted">{f.description}</span>}
          </div>
          <ExpressionInput
            value={asText(fields[f.name])}
            onChange={(v) => setTyped(f.name, v)}
            scope={scope}
            placeholder={
              hasBase ? "Inherited from base (override optional)" : f.required ? "Required: {{…}} or expression" : "Optional"
            }
            ariaLabel={`${f.name} value`}
            mode={modeOf(fields[f.name])}
            editorTitle={f.name}
          />
        </div>
      ))}
      {type && rows.length > 0 && <p className="mt-1 text-[11px] text-muted">Other keys</p>}
      {rows.map((r, i) => (
        <div key={r.key} className="flex items-start gap-1.5">
          <input
            className={inputCls(`w-32 shrink-0 font-mono ${duplicate(i) ? "border-accent-red" : ""}`)}
            value={r.name}
            placeholder="key"
            onChange={(e) => setRowsAndEmit(rows.map((x) => (x.key === r.key ? { ...x, name: e.target.value } : x)))}
            aria-label={`Key ${i + 1}`}
            aria-invalid={duplicate(i)}
            title={duplicate(i) ? "Duplicate key: ignored" : undefined}
          />
          <ExpressionInput
            value={asText(r.value)}
            onChange={(v) => setRowsAndEmit(rows.map((x) => (x.key === r.key ? { ...x, value: v } : x)))}
            scope={scope}
            placeholder="{{$amount}} or to_cents($amount)"
            ariaLabel={`Value ${i + 1}`}
            mode={modeOf(r.value)}
            editorTitle={r.name.trim() || "Transform field"}
          />
          <button
            type="button"
            onClick={() => setRowsAndEmit(rows.filter((x) => x.key !== r.key))}
            className="mt-2 text-muted hover:text-accent-red"
            aria-label={`Remove key ${i + 1}`}
          >
            <X className="size-3.5" />
          </button>
        </div>
      ))}
      <button
        type="button"
        onClick={() => {
          setRows([...rows, { key: nextKey, name: "", value: "" }]);
          setNextKey((k) => k + 1);
        }}
        className="flex items-center gap-1 self-start text-[12px] text-accent-blue hover:underline"
      >
        <Plus className="size-3" /> Add field
      </button>
      {type && hasBase && <p className="text-[11px] text-muted">Unset fields are inherited from base.</p>}
      {type && !hasBase && type.fields.some((f) => f.required && asText(fields[f.name]) === "") && (
        <p className="text-[11px] text-accent-amber">Some required fields of {typeQualifiedName(type, foldersById)} have no value.</p>
      )}
    </div>
  );
}
