// `$input` editor for manual and debug runs: a typed form when the workflow has an input
// type, raw JSON otherwise (or on request).

import { useState, type ReactNode } from "react";
import { errorMessage } from "../../api/client.ts";
import { Field, textareaClass } from "../../components/ui.tsx";
import TypedObjectForm from "./TypedObjectForm.tsx";
import { emptyValue, missingRequired, typeQualifiedName } from "./typeModel.ts";
import { useCustomTypes, useTypeFoldersById, useTypesById } from "./typesApi.ts";

type Obj = Record<string, unknown>;

function parseObject(json: string): { value: Obj; error: string | null } {
  if (!json.trim()) return { value: {}, error: null };
  try {
    const parsed: unknown = JSON.parse(json);
    if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) {
      return { value: {}, error: "Input must be a JSON object" };
    }
    return { value: parsed as Obj, error: null };
  } catch (e) {
    return { value: {}, error: errorMessage(e) };
  }
}

/**
 * State and UI for a run's `$input`. `error` blocks running: invalid JSON, or required
 * fields left empty in the typed form. The input type may be local to `workflowId`.
 */
export function useRunInput(inputTypeId: string | null | undefined, workflowId: string, rawRows = 8): {
  input: Obj;
  error: string | null;
  editor: ReactNode;
} {
  const types = useCustomTypes(workflowId);
  const typesById = useTypesById(workflowId);
  const foldersById = useTypeFoldersById();
  const type = inputTypeId ? typesById.get(inputTypeId) : undefined;
  const [mode, setMode] = useState<"form" | "json" | null>(null);
  const [form, setForm] = useState<Obj | null>(null);
  const [json, setJson] = useState("{\n  \n}");

  // Form by default once the type has loaded; raw JSON when there is no (known) type.
  const effective = type ? (mode ?? "form") : "json";
  const formValue = form ?? (type ? emptyValue(type.id, typesById) : {});

  let input: Obj;
  let error: string | null;
  if (effective === "form" && type) {
    input = formValue;
    const missing = missingRequired(type.id, typesById, formValue);
    error = missing.length ? `Required: ${missing.join(", ")}` : null;
  } else {
    ({ value: input, error } = parseObject(json));
  }

  const switchTo = (next: "form" | "json") => {
    if (next === effective) return;
    if (next === "json") setJson(JSON.stringify(formValue, null, 2));
    else {
      const parsed = parseObject(json);
      if (!parsed.error) setForm(parsed.value);
    }
    setMode(next);
  };

  const hint = "JSON object available to every node as {{$input.…}}.";
  const editor = (
    <div className="flex flex-col gap-1.5">
      {type && (
        <div className="flex items-center gap-2 text-[12px]">
          <span className="text-muted">
            Input type <code className="font-mono text-bright">{typeQualifiedName(type, foldersById)}</code>
          </span>
          <div className="ml-auto flex rounded border border-subtle" role="group" aria-label="Input editor">
            {(["form", "json"] as const).map((m) => (
              <button
                key={m}
                type="button"
                onClick={() => switchTo(m)}
                aria-pressed={effective === m}
                className={`px-2 py-0.5 text-[11px] ${effective === m ? "bg-accent-blue/15 text-bright" : "text-muted hover:text-bright"}`}
              >
                {m === "form" ? "Form" : "Raw JSON"}
              </button>
            ))}
          </div>
        </div>
      )}
      {inputTypeId && !type && !types.isLoading && (
        <p className="text-[11px] text-accent-amber">The workflow's input type no longer exists: enter raw JSON.</p>
      )}
      {effective === "form" && type ? (
        <div className="rounded border border-subtle p-3">
          {type.description && <p className="mb-2 text-[12px] text-muted">{type.description}</p>}
          <TypedObjectForm typeId={type.id} typesById={typesById} value={formValue} onChange={setForm} />
          {error && <p className="mt-2 text-[11px] text-accent-red">{error}</p>}
        </div>
      ) : (
        <Field label="Input ($input)" hint={hint} error={error}>
          <textarea
            className={textareaClass}
            rows={rawRows}
            value={json}
            onChange={(e) => setJson(e.target.value)}
            spellCheck={false}
          />
        </Field>
      )}
    </div>
  );
  return { input, error, editor };
}
