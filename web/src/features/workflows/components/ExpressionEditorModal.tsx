// Full-size editor for one expression, template or JSON field, with live syntax checks and
// a list of everything that can be inserted.

import { useMemo, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { useQuery } from "@tanstack/react-query";
import { AlertTriangle, CheckCircle2, Loader2, Sparkles, WandSparkles } from "lucide-react";
import { api, call } from "../../../api/client.ts";
import { useExpressionFunctions } from "../../../api/queries.ts";
import type { ExpectedJsonKind, ExpressionMode } from "../../../api/types.ts";
import { Button, ErrorBanner, inputClass, Modal, Spinner, Tabs } from "../../../components/ui.tsx";
import { useDebounced } from "../../../lib/hooks.ts";
import CodeMirrorEditor, { type CodeMirrorHandle } from "./codeEditor/CodeMirrorEditor.tsx";
import { charToOffset, computeFuncInsertion, computeVarInsertion, type Insertion } from "./codeEditor/insertion.ts";
import ExpressionAssistPanel from "./ExpressionAssistPanel.tsx";
import { useVariableGroups, type VariableGroup, type PickerScope } from "./VariablePickerPopover.tsx";

export interface ExpressionEditorModalProps {
  title: string;
  subtitle?: string;
  mode: ExpressionMode;
  expectedJsonKind?: ExpectedJsonKind;
  initialValue: string;
  scope: PickerScope;
  onSave: (value: string) => void;
  onClose: () => void;
}

const MODE_LABEL: Record<ExpressionMode, string> = { expression: "Expression", template: "Template", json: "JSON" };

const MODE_HINT: Record<ExpressionMode, string> = {
  expression: "Bare expression (no {{ }})",
  template: "Text with {{ ... }} placeholders",
  json: "JSON with optional {{ ... }} templates in strings",
};

const CATEGORIES = [
  { id: "check", label: "Checks" },
  { id: "string", label: "Text" },
  { id: "number", label: "Numbers" },
  { id: "collection", label: "Lists" },
  { id: "time", label: "Time & dates" },
];

/** Why `text` cannot be saved as JSON, or `null`. Empty text unsets the field. */
function jsonProblem(text: string, kind: ExpectedJsonKind): string | null {
  if (text.trim() === "") return null;
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch (e) {
    return e instanceof Error ? e.message : "Invalid JSON";
  }
  if (kind === "array" && !Array.isArray(parsed)) return "Expected a JSON array";
  if (kind === "map" && (typeof parsed !== "object" || parsed === null || Array.isArray(parsed))) return "Expected a JSON object";
  return null;
}

export default function ExpressionEditorModal({
  title,
  subtitle,
  mode,
  expectedJsonKind = "any",
  initialValue,
  scope,
  onSave,
  onClose,
}: ExpressionEditorModalProps) {
  const editor = useRef<CodeMirrorHandle>(null);
  const [draft, setDraft] = useState(initialValue);
  const source = useDebounced(draft, 300);
  const empty = draft.trim() === "";

  const check = useQuery({
    queryKey: ["expressions", "validate", mode, expectedJsonKind, source],
    queryFn: () =>
      call(api.POST("/api/v1/expressions/validate", { body: { source, mode, expected_json_kind: expectedJsonKind } })),
    enabled: source.trim() !== "",
    staleTime: Infinity,
    gcTime: 60_000,
    retry: false,
  });
  // The last answer only counts while it is about the current text.
  const result = draft === source ? check.data : undefined;
  const localProblem = useMemo(
    () => (mode === "json" ? jsonProblem(draft, expectedJsonKind) : null),
    [mode, draft, expectedJsonKind],
  );
  const problem = localProblem ?? (result && !result.valid ? (result.error ?? "Invalid syntax") : null);
  const errorPos = useMemo(
    () => (result && !result.valid && typeof result.pos === "number" ? charToOffset(draft, result.pos) : null),
    [result, draft],
  );

  const save = () => {
    if (localProblem) return;
    if (draft !== initialValue) onSave(draft);
    onClose();
  };
  const insert = (compute: (doc: string, from: number, to: number) => Insertion) => {
    const view = editor.current;
    if (!view) return;
    const { from, to } = view.getSelection();
    const { text, cursorOffset } = compute(view.getText(), from, to);
    view.insertText(text, cursorOffset);
  };
  const format = () => {
    if (localProblem || empty) return;
    editor.current?.setText(JSON.stringify(JSON.parse(draft), null, 2));
  };

  // In <body>, as the inspector can be a floating pane. `nokey` keeps the canvas behind
  // from reacting to Delete/Backspace.
  return createPortal(
    <div className="nokey">
      <Modal
        title={
          <span className="flex items-center gap-2">
            <span className="font-mono text-[13px]">{title}</span>
            <span className="rounded bg-elevated px-1.5 py-0.5 text-[10px] font-medium text-muted">
              {MODE_LABEL[mode]}
              {mode === "json" && expectedJsonKind !== "any" && ` · ${expectedJsonKind === "map" ? "object" : "array"}`}
            </span>
          </span>
        }
        onClose={onClose}
        width="max-w-5xl"
        footer={
          <>
            <span className="mr-auto self-center text-[12px]" role="status">
              {localProblem ? (
                <span className="text-accent-red">Fix JSON syntax before saving</span>
              ) : (
                problem && <span className="text-accent-amber">Syntax error — you can still save as draft</span>
              )}
            </span>
            <Button onClick={onClose}>Cancel</Button>
            <Button variant="primary" onClick={save} disabled={!!localProblem} title="Ctrl+Enter">
              Save
            </Button>
          </>
        }
      >
        <div className="flex h-[62vh] min-h-[380px] gap-4 max-md:h-auto max-md:flex-col">
          <div className="flex min-w-0 flex-1 flex-col gap-2 max-md:h-[50vh]">
            {subtitle && <p className="text-[12px] text-muted">{subtitle}</p>}
            <div className="flex h-7 shrink-0 items-center gap-2">
              <span className="min-w-0 flex-1 truncate text-[12px] text-muted">{MODE_HINT[mode]}</span>
              {mode === "json" && (
                <Button size="sm" icon={WandSparkles} onClick={format} disabled={!!localProblem || empty}>
                  Format JSON
                </Button>
              )}
            </div>
            <div className="min-h-0 flex-1 overflow-hidden rounded border border-subtle focus-within:border-accent-blue">
              <CodeMirrorEditor
                ref={editor}
                initialValue={initialValue}
                mode={mode}
                onChange={setDraft}
                onSaveShortcut={save}
                errorPos={errorPos}
                ariaLabel={title}
              />
            </div>
            <SyntaxStatus
              empty={empty}
              problem={problem}
              pos={problem && typeof result?.pos === "number" ? result.pos : null}
              valid={result?.valid === true}
              failed={check.isError && draft === source}
            />
          </div>
          <InsertPanel
            scope={scope}
            mode={mode}
            onVariable={(expr) => insert((doc, from, to) => computeVarInsertion(doc, from, to, expr, mode))}
            onFunction={(name) => insert((doc, from, to) => computeFuncInsertion(doc, from, to, name, mode))}
            assistant={(groups) => (
              <ExpressionAssistPanel
                mode={mode}
                expectedJsonKind={expectedJsonKind}
                fieldName={title}
                fieldDescription={subtitle}
                currentValue={draft}
                scope={scope}
                groups={groups}
                onReplace={(text) => editor.current?.setText(text)}
                onInsert={(text) => editor.current?.insertText(text, text.length)}
              />
            )}
          />
        </div>
      </Modal>
    </div>,
    document.body,
  );
}

function SyntaxStatus({
  empty,
  problem,
  pos,
  valid,
  failed,
}: {
  empty: boolean;
  problem: string | null;
  pos: number | null;
  valid: boolean;
  failed: boolean;
}) {
  const row = "flex min-h-7 shrink-0 items-start gap-1.5 rounded px-2 py-1.5 text-[12px]";
  if (problem)
    return (
      <div className={`${row} max-h-24 overflow-auto bg-accent-red/10 text-accent-red`} role="alert">
        <AlertTriangle className="mt-0.5 size-3.5 shrink-0" aria-hidden />
        <span className="min-w-0 [overflow-wrap:anywhere]">
          {problem}
          {pos !== null && <span className="opacity-75"> (character {pos + 1})</span>}
        </span>
      </div>
    );
  if (empty) return <div className={`${row} text-muted`}>Empty</div>;
  if (failed) return <div className={`${row} text-muted`}>Could not check the syntax right now.</div>;
  if (valid)
    return (
      <div className={`${row} text-accent-green`}>
        <CheckCircle2 className="mt-0.5 size-3.5 shrink-0" aria-hidden /> Valid syntax
      </div>
    );
  return (
    <div className={`${row} text-muted`}>
      <Loader2 className="mt-0.5 size-3.5 shrink-0 animate-spin" aria-hidden /> Checking…
    </div>
  );
}

function InsertPanel({
  scope,
  mode,
  onVariable,
  onFunction,
  assistant,
}: {
  scope: PickerScope;
  mode: ExpressionMode;
  onVariable: (expr: string) => void;
  onFunction: (name: string) => void;
  assistant: (groups: VariableGroup[]) => ReactNode;
}) {
  const [tab, setTab] = useState<"variables" | "functions" | "ai">("variables");
  // Mounted on the first visit, then only hidden so that the conversation is kept.
  const [assistantOpened, setAssistantOpened] = useState(false);
  const [query, setQuery] = useState("");
  const { groups, hasLive } = useVariableGroups(scope);
  const functions = useExpressionFunctions();
  const q = query.trim().toLowerCase();

  const variables = groups
    .map((g) => ({ ...g, vars: g.vars.filter((v) => !q || `${v.expr} ${v.description}`.toLowerCase().includes(q)) }))
    .filter((g) => g.vars.length > 0);
  const byCategory = CATEGORIES.map((c) => ({
    ...c,
    items: (functions.data ?? []).filter(
      (f) => f.category === c.id && (!q || `${f.signature} ${f.description}`.toLowerCase().includes(q)),
    ),
  })).filter((c) => c.items.length > 0);

  const heading = "px-2 pt-2 pb-1 text-[10px] font-semibold tracking-wide text-muted uppercase";
  const item = "flex w-full flex-col gap-0.5 rounded px-2 py-1 text-left hover:bg-hover";
  const nothing = <p className="p-2 text-xs text-muted">Nothing matches.</p>;

  return (
    <div
      className={`flex shrink-0 flex-col gap-2 transition-[width] max-md:w-full ${tab === "ai" ? "w-96 max-md:h-[28rem]" : "w-72 max-md:h-72"}`}
    >
      <Tabs
        value={tab}
        onChange={(next) => {
          setTab(next);
          if (next === "ai") setAssistantOpened(true);
        }}
        tabs={[
          {
            id: "variables",
            label: (
              <>
                Variables
                {hasLive && <span className="size-1.5 rounded-full bg-accent-green" title="Includes live debug outputs" />}
              </>
            ),
          },
          { id: "functions", label: "Functions" },
          {
            id: "ai",
            label: (
              <>
                <Sparkles className="size-3" aria-hidden /> AI
              </>
            ),
          },
        ]}
      />
      {assistantOpened && (
        <div className={tab === "ai" ? "flex min-h-0 flex-1 flex-col gap-2" : "hidden"}>{assistant(groups)}</div>
      )}
      <input
        className={tab === "ai" ? "hidden" : inputClass}
        placeholder={`Filter ${tab}`}
        aria-label={`Filter ${tab}`}
        value={query}
        onChange={(e) => setQuery(e.target.value)}
      />
      <div className={tab === "ai" ? "hidden" : "min-h-0 flex-1 overflow-auto rounded border border-subtle p-1"}>
        {tab === "variables" ? (
          <>
            {variables.map((g) => (
              <div key={g.title}>
                <div className={heading}>{g.title}</div>
                {g.vars.map((v) => (
                  <button
                    key={v.expr}
                    type="button"
                    onMouseDown={(e) => e.preventDefault()}
                    onClick={() => onVariable(v.expr)}
                    className={item}
                    title={v.description}
                  >
                    <span className="flex w-full items-baseline gap-2">
                      <code className="truncate font-mono text-[11px] text-bright">{v.expr}</code>
                      {v.live && (
                        <span className="shrink-0 rounded bg-accent-green/15 px-1 font-mono text-[9px] text-accent-green">live</span>
                      )}
                      <span className="ml-auto shrink-0 font-mono text-[10px] text-muted">{v.type}</span>
                    </span>
                    {v.description && <span className="w-full truncate text-[11px] text-muted">{v.description}</span>}
                  </button>
                ))}
              </div>
            ))}
            {variables.length === 0 && nothing}
          </>
        ) : functions.error ? (
          <ErrorBanner error={functions.error} onRetry={() => void functions.refetch()} />
        ) : !functions.data ? (
          <Spinner />
        ) : (
          <>
            {mode !== "expression" && (
              <p className="px-2 pt-1 text-[11px] text-muted">Functions work inside {"{{ }}"}, which is added if needed.</p>
            )}
            {byCategory.map((c) => (
              <div key={c.id}>
                <div className={heading}>{c.label}</div>
                {c.items.map((f) => (
                  <button
                    key={f.name}
                    type="button"
                    onMouseDown={(e) => e.preventDefault()}
                    onClick={() => onFunction(f.name)}
                    className={item}
                    title={`Example: ${f.example}`}
                  >
                    <code className="font-mono text-[11px] text-accent-blue">{f.signature}</code>
                    <span className="text-[11px] leading-snug text-primary">{f.description}</span>
                    <code className="w-full truncate font-mono text-[10px] text-muted">{f.example}</code>
                  </button>
                ))}
              </div>
            ))}
            {byCategory.length === 0 && nothing}
          </>
        )}
      </div>
    </div>
  );
}
