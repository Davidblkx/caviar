import { useState } from "react";
import { Eye, EyeOff, Trash2, Undo2 } from "lucide-react";
import type { ConfigField } from "../../api/types.ts";
import { Field, inputClass, inputCls } from "../../components/ui.tsx";
import { HIDDEN, checkValue, getPath, type ConfigDraft } from "./configModel.ts";

/** One config section's fields, editing the shared draft. */
export default function ConfigSectionTab({
  fields,
  values,
  draft,
  serverErrors,
  onChange,
  onRevert,
}: {
  fields: ConfigField[];
  values: unknown;
  draft: ConfigDraft;
  serverErrors: Record<string, string>;
  onChange: (path: string, value: unknown) => void;
  onRevert: (path: string) => void;
}) {
  return (
    <div className="flex max-w-3xl flex-col gap-5">
      {fields.map((field) => {
        const saved = getPath(values, field.path);
        const edited = field.path in draft;
        const value = edited ? draft[field.path] : saved;
        const error = (edited ? checkValue(field, value) : null) ?? serverErrors[field.path];
        return (
          <div key={field.path} className="flex items-start gap-2">
            <div className="min-w-0 flex-1">
              {field.is_secret ? (
                <SecretField field={field} saved={saved} draft={draft} error={error} onChange={onChange} />
              ) : (
                <PlainField field={field} value={value} error={error} onChange={(v) => onChange(field.path, v)} />
              )}
            </div>
            <div className="w-8 pt-6">
              {edited && (
                <button
                  type="button"
                  onClick={() => onRevert(field.path)}
                  className="flex size-8 items-center justify-center rounded text-muted hover:bg-hover hover:text-bright"
                  title="Undo this change"
                  aria-label={`Undo change to ${field.label}`}
                >
                  <Undo2 className="size-3.5" />
                </button>
              )}
            </div>
          </div>
        );
      })}
    </div>
  );
}

function Label({ field, extra }: { field: ConfigField; extra?: React.ReactNode }) {
  return (
    <span className="flex items-center gap-2">
      <span className="text-primary">{field.label}</span>
      <code className="font-mono text-[10px] text-muted">{field.path}</code>
      {extra}
    </span>
  );
}

function hint(field: ConfigField): string {
  const t = field.value_type;
  const range =
    t.kind === "int" && (t.params.min != null || t.params.max != null)
      ? ` (${t.params.min ?? "…"}–${t.params.max ?? "…"})`
      : "";
  return `${field.description}${range}`;
}

/** A list with one model per line. */
const ASSISTANT_MODELS = "studio.assistant.models";

function PlainField({
  field,
  value,
  error,
  onChange,
}: {
  field: ConfigField;
  value: unknown;
  error?: string | null;
  onChange: (value: unknown) => void;
}) {
  const t = field.value_type;
  if (t.kind === "bool") {
    const on = value === true;
    return (
      <div className="flex flex-col gap-1 text-[13px]">
        <Label field={field} />
        <button
          type="button"
          role="switch"
          aria-checked={on}
          aria-label={field.label}
          onClick={() => onChange(!on)}
          className={`relative h-5 w-9 rounded-full transition-colors ${on ? "bg-accent-blue" : "bg-hover"}`}
        >
          <span className={`absolute top-0.5 size-4 rounded-full bg-[var(--text-bright)] transition-all ${on ? "left-[18px]" : "left-0.5"}`} />
        </button>
        <span className="text-xs text-muted">{field.description}</span>
      </div>
    );
  }
  return (
    <Field label={<Label field={field} />} hint={hint(field)} error={error ?? undefined}>
      {t.kind === "enum" ? (
        <select className={inputClass} value={String(value ?? "")} onChange={(e) => onChange(e.target.value)}>
          {t.params.map((o) => (
            <option key={o} value={o}>
              {o}
            </option>
          ))}
        </select>
      ) : field.path === ASSISTANT_MODELS ? (
        <textarea
          rows={4}
          className={inputCls("min-h-[88px] resize-y py-1.5 font-mono text-[12px]")}
          value={String(value ?? "")}
          placeholder={"gemini/gemini-3.5-flash-lite\nopenrouter/anthropic/claude-sonnet-5-6"}
          spellCheck={false}
          onChange={(e) => onChange(e.target.value)}
        />
      ) : (
        <input
          className={`${inputClass} ${t.kind === "string" ? "" : "max-w-48 font-mono"}`}
          type={t.kind === "string" ? "text" : "number"}
          step={t.kind === "float" ? "any" : 1}
          min={t.kind === "int" ? (t.params.min ?? undefined) : undefined}
          max={t.kind === "int" ? (t.params.max ?? undefined) : undefined}
          value={String(value ?? "")}
          placeholder={field.default !== "" ? String(field.default) : undefined}
          onChange={(e) => onChange(e.target.value)}
        />
      )}
    </Field>
  );
}

/**
 * Secrets never come back from the server: a configured one reads as `**HIDDEN**`.
 * Leaving the field alone keeps it; typing replaces it; Clear removes it.
 */
function SecretField({
  field,
  saved,
  draft,
  error,
  onChange,
}: {
  field: ConfigField;
  saved: unknown;
  draft: ConfigDraft;
  error?: string | null;
  onChange: (path: string, value: unknown) => void;
}) {
  const [reveal, setReveal] = useState(false);
  const configured = saved === HIDDEN;
  const edited = field.path in draft;
  const typed = edited ? String(draft[field.path]) : "";
  const clearing = edited && typed === "" && configured;
  const pill = clearing ? (
    <span className="rounded-full border border-accent-amber/50 px-2 text-[10px] text-accent-amber">Will be cleared</span>
  ) : edited && typed !== "" ? (
    <span className="rounded-full border border-accent-blue/50 px-2 text-[10px] text-accent-blue">Will be replaced</span>
  ) : configured ? (
    <span className="rounded-full border border-accent-green/50 px-2 text-[10px] text-accent-green">Configured</span>
  ) : (
    <span className="rounded-full border border-subtle px-2 text-[10px] text-muted">Not set</span>
  );
  return (
    <Field label={<Label field={field} extra={pill} />} hint={field.description} error={error ?? undefined}>
      <div className="flex gap-2">
        <div className="relative flex-1">
          <input
            className={inputCls("pr-9 font-mono")}
            type={reveal ? "text" : "password"}
            autoComplete="new-password"
            value={typed}
            placeholder={clearing ? "(will be removed on save)" : configured ? "•••••••• (unchanged)" : "Not set"}
            onChange={(e) => onChange(field.path, e.target.value)}
          />
          <button
            type="button"
            onClick={() => setReveal((r) => !r)}
            className="absolute top-1/2 right-2 -translate-y-1/2 text-muted hover:text-bright"
            aria-label={reveal ? "Hide value" : "Show value"}
          >
            {reveal ? <EyeOff className="size-3.5" /> : <Eye className="size-3.5" />}
          </button>
        </div>
        {configured && !clearing && (
          <button
            type="button"
            onClick={() => onChange(field.path, "")}
            className="inline-flex h-8 items-center gap-1 rounded border border-subtle px-2.5 text-[12px] text-muted hover:border-accent-red hover:text-accent-red"
          >
            <Trash2 className="size-3.5" /> Clear
          </button>
        )}
      </div>
    </Field>
  );
}
