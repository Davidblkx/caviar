// Editors for one node input, chosen from the field's declared type. Every editor can
// switch to a `{{ }}` template so values can come from earlier nodes.

import { useRef, useState } from "react";
import type { NodeField } from "../../../api/types.ts";
import DurationInput from "../../../components/DurationInput.tsx";
import { inputCls, textareaClass } from "../../../components/ui.tsx";
import { formatDurationHours, formatDurationSeconds } from "../../../lib/duration.ts";
import ExpandEditorButton from "./ExpandEditorButton.tsx";
import VariablePickerPopover, { type PickerScope } from "./VariablePickerPopover.tsx";

type Mode = "text" | "number" | "duration" | "bool" | "json" | "template";

function initialMode(field: NodeField, value: unknown): Mode {
  const t = field.value_type;
  if (typeof value === "string" && t !== "string" && t !== "any") return "template";
  if (t === "any" && value !== undefined && typeof value !== "string") return "json";
  return nativeMode(field);
}

function nativeMode(field: NodeField): Mode {
  if (field.value_type === "int" && (field.unit === "seconds" || field.unit === "hours")) return "duration";
  switch (field.value_type) {
    case "int":
    case "float":
      return "number";
    case "bool":
      return "bool";
    case "array":
    case "map":
      return "json";
    default:
      return "text";
  }
}

export function FieldEditor({
  field,
  value,
  onChange,
  scope,
}: {
  field: NodeField;
  value: unknown;
  onChange: (value: unknown) => void;
  scope: PickerScope;
}) {
  const [mode, setMode] = useState<Mode>(() => initialMode(field, value));
  const canToggle = field.value_type !== "string";
  const alt: Mode = field.value_type === "any" ? (mode === "json" ? "text" : "json") : mode === "template" ? nativeMode(field) : "template";

  return (
    <div className="flex flex-col gap-1">
      <div className="flex items-center gap-2">
        <span className="min-w-0 flex-1 truncate text-[12px] text-bright" title={field.description}>
          {field.name}
          {field.required && <span className="text-accent-red"> *</span>}
          <span className="ml-1.5 font-mono text-[10px] text-muted">
            {field.unit === "seconds" ? "duration (s)" : field.unit === "hours" ? "duration (h)" : field.value_type}
          </span>
        </span>
        {canToggle && (
          <button
            type="button"
            onClick={() => setMode(alt)}
            className="rounded px-1 font-mono text-[10px] text-muted hover:bg-hover hover:text-bright"
            title={alt === "template" ? "Use a {{ }} template" : `Edit as ${alt}`}
          >
            {alt === "template" ? "{{ }}" : alt}
          </button>
        )}
      </div>
      {mode === "number" && <NumberEditor field={field} value={value} onChange={onChange} />}
      {mode === "duration" && <DurationFieldEditor field={field} value={value} onChange={onChange} />}
      {mode === "bool" && <BoolEditor field={field} value={value} onChange={onChange} />}
      {mode === "json" && <JsonEditor field={field} value={value} onChange={onChange} scope={scope} />}
      {(mode === "text" || mode === "template") && (
        <TextEditor field={field} value={value} onChange={onChange} scope={scope} />
      )}
      {field.description && <p className="text-[11px] leading-snug text-muted">{field.description}</p>}
    </div>
  );
}

function placeholderFor(field: NodeField): string {
  if (field.default === undefined || field.default === null) return field.required ? "Required" : "Optional";
  return `Default: ${typeof field.default === "string" ? field.default : JSON.stringify(field.default)}`;
}

/** Inserts `text` at the textarea's cursor and returns the new value. */
export function useInsertAtCursor(current: string, setValue: (v: string) => void) {
  const ref = useRef<HTMLTextAreaElement>(null);
  const insert = (text: string) => {
    const el = ref.current;
    const start = el?.selectionStart ?? current.length;
    const end = el?.selectionEnd ?? current.length;
    const next = current.slice(0, start) + text + current.slice(end);
    setValue(next);
    requestAnimationFrame(() => {
      el?.focus();
      el?.setSelectionRange(start + text.length, start + text.length);
    });
  };
  return { ref, insert };
}

function TextEditor({
  field,
  value,
  onChange,
  scope,
}: {
  field: NodeField;
  value: unknown;
  onChange: (value: unknown) => void;
  scope: PickerScope;
}) {
  const text = typeof value === "string" ? value : value === undefined ? "" : JSON.stringify(value);
  const set = (v: string) => onChange(v === "" ? undefined : v);
  const { ref, insert } = useInsertAtCursor(text, set);
  const multiline = text.length > 40 || text.includes("\n") || /message|prompt|text|body|template/i.test(field.name);
  return (
    <div className="flex items-start gap-1.5">
      <textarea
        ref={ref}
        rows={multiline ? 3 : 1}
        className={`${textareaClass} min-h-8 resize-y py-1.5`}
        value={text}
        placeholder={placeholderFor(field)}
        onChange={(e) => set(e.target.value)}
        spellCheck={false}
        aria-label={field.name}
      />
      <VariablePickerPopover scope={scope} onInsert={insert} />
      <ExpandEditorButton
        title={field.name}
        subtitle={field.description}
        mode="template"
        initialValue={text}
        scope={scope}
        onSave={set}
      />
    </div>
  );
}

function NumberEditor({ field, value, onChange }: { field: NodeField; value: unknown; onChange: (v: unknown) => void }) {
  return (
    <input
      type="number"
      step={field.value_type === "int" ? 1 : "any"}
      className={inputCls("font-mono")}
      value={typeof value === "number" ? value : ""}
      placeholder={placeholderFor(field)}
      aria-label={field.name}
      onChange={(e) => {
        const raw = e.target.value;
        if (raw === "") return onChange(undefined);
        const n = field.value_type === "int" ? Math.trunc(Number(raw)) : Number(raw);
        if (!Number.isNaN(n)) onChange(n);
      }}
    />
  );
}

function DurationFieldEditor({
  field,
  value,
  onChange,
}: {
  field: NodeField;
  value: unknown;
  onChange: (v: unknown) => void;
}) {
  const hours = field.unit === "hours";
  const format = hours ? formatDurationHours : formatDurationSeconds;
  return (
    <DurationInput
      unit={hours ? "hours" : "seconds"}
      value={typeof value === "number" ? value : undefined}
      onChange={onChange}
      placeholder={
        typeof field.default === "number"
          ? `Default: ${format(field.default)} (${field.default}${hours ? "h" : "s"})`
          : hours
            ? "e.g. 12h, 3d, 1w"
            : "e.g. 30m, 24h, 7d"
      }
      ariaLabel={field.name}
    />
  );
}

function BoolEditor({ field, value, onChange }: { field: NodeField; value: unknown; onChange: (v: unknown) => void }) {
  const effective = typeof value === "boolean" ? value : field.default === true;
  return (
    <label className="flex h-8 items-center gap-2 text-[12px]">
      <input
        type="checkbox"
        checked={effective}
        onChange={(e) => onChange(e.target.checked)}
        className="size-4 accent-[var(--accent-blue)]"
      />
      <span className="text-muted">{effective ? "true" : "false"}</span>
      {typeof value !== "boolean" && <span className="text-[11px] text-muted">(default)</span>}
    </label>
  );
}

function JsonEditor({
  field,
  value,
  onChange,
  scope,
}: {
  field: NodeField;
  value: unknown;
  onChange: (value: unknown) => void;
  scope: PickerScope;
}) {
  const [text, setText] = useState(() => (value === undefined ? "" : JSON.stringify(value, null, 2)));
  const [error, setError] = useState<string | null>(null);

  const commit = (next: string) => {
    setText(next);
    if (next.trim() === "") {
      setError(null);
      onChange(undefined);
      return;
    }
    try {
      const parsed: unknown = JSON.parse(next);
      if (field.value_type === "array" && !Array.isArray(parsed)) throw new Error("Expected a JSON array");
      if (field.value_type === "map" && (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)))
        throw new Error("Expected a JSON object");
      setError(null);
      onChange(parsed);
    } catch (e) {
      setError(e instanceof Error ? e.message : "Invalid JSON");
    }
  };
  const { ref, insert } = useInsertAtCursor(text, commit);

  return (
    <div className="flex flex-col gap-1">
      <div className="flex items-start gap-1.5">
        <textarea
          ref={ref}
          rows={Math.min(12, Math.max(3, text.split("\n").length))}
          className={`${textareaClass} resize-y ${error ? "border-accent-red" : ""}`}
          value={text}
          placeholder={field.value_type === "array" ? "[ ]" : "{ }"}
          onChange={(e) => commit(e.target.value)}
          spellCheck={false}
          aria-label={field.name}
          aria-invalid={!!error}
        />
        <VariablePickerPopover scope={scope} onInsert={(t) => insert(`"${t}"`)} />
        <ExpandEditorButton
          title={field.name}
          subtitle={field.description}
          mode="json"
          expectedJsonKind={field.value_type === "array" || field.value_type === "map" ? field.value_type : "any"}
          initialValue={text}
          scope={scope}
          onSave={commit}
        />
      </div>
      {error && <span className="text-[11px] text-accent-red">{error} (not applied)</span>}
    </div>
  );
}

/** A one-line (growing) template input with a `{ } Var` picker, for structured editors. */
export function ExpressionInput({
  value,
  onChange,
  scope,
  placeholder,
  ariaLabel,
  mode = "template",
  editorTitle = ariaLabel,
}: {
  value: string;
  onChange: (value: string) => void;
  scope: PickerScope;
  placeholder?: string;
  ariaLabel: string;
  /** How the full editor reads the value. */
  mode?: "template" | "expression";
  editorTitle?: string;
}) {
  const { ref, insert } = useInsertAtCursor(value, onChange);
  return (
    <div className="flex min-w-0 flex-1 items-start gap-1.5">
      <textarea
        ref={ref}
        rows={value.includes("\n") || value.length > 48 ? 2 : 1}
        className={`${textareaClass} min-h-8 resize-y py-1.5`}
        value={value}
        placeholder={placeholder}
        onChange={(e) => onChange(e.target.value)}
        spellCheck={false}
        aria-label={ariaLabel}
      />
      <VariablePickerPopover scope={scope} onInsert={insert} />
      <ExpandEditorButton title={editorTitle} mode={mode} initialValue={value} scope={scope} onSave={onChange} />
    </div>
  );
}
