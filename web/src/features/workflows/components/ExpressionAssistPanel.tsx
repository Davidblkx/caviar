// "AI" tab of the full editor: a conversation with an LLM that proposes the field's value.
// The server adds the expression docs, removes secrets and checks the syntax of replies.

import { useEffect, useRef, useState } from "react";
import { Link } from "react-router-dom";
import { AlertTriangle, CheckCircle2, Eraser, Loader2, SendHorizontal } from "lucide-react";
import { api, call, errorMessage } from "../../../api/client.ts";
import { useAssistModels } from "../../../api/queries.ts";
import type {
  AssistChatMessage,
  AssistExpressionRequest,
  AssistExpressionResponse,
  ExpectedJsonKind,
  ExpressionMode,
} from "../../../api/types.ts";
import { Button, ErrorBanner, inputCls, Spinner, textareaClass } from "../../../components/ui.tsx";
import type { PickerScope, VariableGroup } from "./VariablePickerPopover.tsx";

const MODEL_KEY = "caviar.expressionAssist.model";
/** What the server puts in place of a secret. */
const REDACTED = "[REDACTED]";

/** One question and its answer; pending while it has neither `result` nor `error`. */
interface Exchange {
  id: number;
  prompt: string;
  result?: AssistExpressionResponse;
  error?: string;
}

function savedModel(): string {
  try {
    return window.localStorage.getItem(MODEL_KEY) ?? "";
  } catch {
    return "";
  }
}

/** Answered exchanges as chat history, then the new prompt. */
function toMessages(exchanges: Exchange[], prompt: string): AssistChatMessage[] {
  const history = exchanges.flatMap(({ prompt, result }): AssistChatMessage[] =>
    result
      ? [
          { role: "user", content: prompt },
          { role: "assistant", content: JSON.stringify({ expression: result.expression, explanation: result.explanation }) },
        ]
      : [],
  );
  return [...history, { role: "user", content: prompt }];
}

/** The graph as it is on the canvas, saved or not, without editor-only data. */
function workflowSnapshot(scope: PickerScope): AssistExpressionRequest["workflow"] {
  return {
    nodes: scope.nodes.map((n) => ({
      id: n.id,
      node_key: n.data.node_key,
      label: n.data.label,
      output_type_id: n.data.output_type_id,
      input: n.data.input,
    })),
    edges: scope.edges.map((e) => ({ source: e.source, sourceHandle: e.sourceHandle, target: e.target })),
  };
}

export default function ExpressionAssistPanel({
  mode,
  expectedJsonKind,
  fieldName,
  fieldDescription,
  currentValue,
  scope,
  groups,
  onReplace,
  onInsert,
}: {
  mode: ExpressionMode;
  expectedJsonKind: ExpectedJsonKind;
  fieldName: string;
  fieldDescription?: string;
  currentValue: string;
  scope: PickerScope;
  groups: VariableGroup[];
  onReplace: (text: string) => void;
  onInsert: (text: string) => void;
}) {
  const models = useAssistModels();
  const [picked, setPicked] = useState(savedModel);
  const [exchanges, setExchanges] = useState<Exchange[]>([]);
  const [prompt, setPrompt] = useState("");
  const end = useRef<HTMLDivElement>(null);
  const last = exchanges.at(-1);
  const pending = !!last && !last.result && last.error === undefined;

  // Keep the newest message in view.
  useEffect(() => {
    if (exchanges.length) end.current?.scrollIntoView({ block: "nearest" });
  }, [exchanges]);

  if (models.error) return <ErrorBanner error={models.error} onRetry={() => void models.refetch()} />;
  if (!models.data) return <Spinner />;
  const options = models.data.models;
  if (options.length === 0) {
    const configured = models.data.gemini_configured || models.data.openrouter_configured;
    return (
      <div className="flex flex-col gap-2 rounded border border-subtle p-3 text-[12px] text-muted">
        <p className="text-bright">{configured ? "No model is configured." : "No AI provider is configured."}</p>
        <p>
          {configured
            ? "Set the default model of your provider, or list models in the Studio settings."
            : "Add a Gemini or OpenRouter API key to describe an expression in words and have it written for you."}
        </p>
        {/* In a new tab, so that unsaved edits here are not lost. */}
        <Link
          to={configured ? "/settings?tab=studio" : "/settings?tab=gemini"}
          target="_blank"
          rel="noopener"
          className="text-accent-blue hover:underline"
        >
          Open Settings
        </Link>
      </div>
    );
  }
  const model = options.some((m) => m.id === picked) ? picked : (models.data.default_model ?? options[0]?.id ?? "");

  const pick = (id: string) => {
    setPicked(id);
    try {
      window.localStorage.setItem(MODEL_KEY, id);
    } catch {
      // Private mode: the choice lasts until the editor closes.
    }
  };

  const send = async () => {
    const text = prompt.trim();
    if (!text || pending) return;
    const id = (last?.id ?? 0) + 1;
    const settle = (outcome: Pick<Exchange, "result" | "error">) =>
      setExchanges((all) => all.map((x) => (x.id === id ? { ...x, ...outcome } : x)));
    setExchanges([...exchanges, { id, prompt: text }]);
    setPrompt("");
    try {
      const result = await call(
        api.POST("/api/v1/expressions/assist", {
          body: {
            model,
            mode,
            expected_json_kind: expectedJsonKind,
            node_id: scope.nodeId,
            node_key: scope.nodes.find((n) => n.id === scope.nodeId)?.data.node_key,
            field_name: fieldName,
            field_description: fieldDescription,
            current_value: currentValue,
            messages: toMessages(exchanges, text),
            variables: groups.map((g) => ({
              title: g.title,
              vars: g.vars.map((v) => ({
                expr: v.expr,
                value_type: v.type,
                description: v.description,
                live: !!v.live,
              })),
            })),
            workflow: workflowSnapshot(scope),
          },
        }),
      );
      settle({ result });
    } catch (e) {
      settle({ error: errorMessage(e) });
      // To try again, unless something else was typed meanwhile.
      setPrompt((current) => current || text);
    }
  };

  return (
    <>
      <div className="flex items-center gap-1.5">
        <select className={inputCls("h-8 min-w-0 flex-1 text-[12px]")} value={model} onChange={(e) => pick(e.target.value)} aria-label="Model">
          {options.map((m) => (
            <option key={m.id} value={m.id}>
              {m.id}
            </option>
          ))}
        </select>
        {exchanges.length > 0 && (
          <Button size="sm" variant="ghost" icon={Eraser} onClick={() => setExchanges([])} disabled={pending}>
            Clear chat
          </Button>
        )}
      </div>
      <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-auto rounded border border-subtle p-2" role="log" aria-label="Conversation">
        {exchanges.length === 0 && (
          <p className="p-1 text-[12px] leading-snug text-muted">
            Describe the value you need. The model sees this workflow, the current text and the available variables, with
            secrets removed.
          </p>
        )}
        {exchanges.map((x) => (
          <div key={x.id} className="flex flex-col gap-1.5 text-[12px]">
            <p className="ml-6 self-end rounded bg-elevated px-2 py-1.5 whitespace-pre-wrap text-bright [overflow-wrap:anywhere]">{x.prompt}</p>
            {x.result ? (
              <Answer result={x.result} onReplace={onReplace} onInsert={onInsert} />
            ) : x.error !== undefined ? (
              <p className="flex items-start gap-1.5 text-accent-red" role="alert">
                <AlertTriangle className="mt-0.5 size-3.5 shrink-0" aria-hidden />
                <span className="min-w-0 [overflow-wrap:anywhere]">{x.error}</span>
              </p>
            ) : (
              <p className="flex items-center gap-1.5 text-muted">
                <Loader2 className="size-3.5 animate-spin" aria-hidden /> Generating…
              </p>
            )}
          </div>
        ))}
        <div ref={end} />
      </div>
      <div className="flex items-end gap-1.5">
        <textarea
          autoFocus
          rows={2}
          className={`${textareaClass} resize-none`}
          value={prompt}
          placeholder={
            exchanges.length ? "Ask for a change…" : "Describe the expression you need… (Enter to send, Shift+Enter for a new line)"
          }
          aria-label="Prompt"
          // Not `disabled`, which would lose the focus for the next message.
          readOnly={pending}
          onChange={(e) => setPrompt(e.target.value)}
          onKeyDown={(e) => {
            // `isComposing`: Enter that accepts an input method suggestion.
            if (e.key !== "Enter" || e.shiftKey || e.nativeEvent.isComposing) return;
            e.preventDefault();
            void send();
          }}
        />
        <Button variant="primary" icon={SendHorizontal} busy={pending} disabled={!prompt.trim()} onClick={() => void send()} aria-label="Send" />
      </div>
    </>
  );
}

function Answer({
  result,
  onReplace,
  onInsert,
}: {
  result: AssistExpressionResponse;
  onReplace: (text: string) => void;
  onInsert: (text: string) => void;
}) {
  return (
    <div className="flex flex-col gap-1.5" title={result.model}>
      <pre className="max-h-60 overflow-auto rounded border border-subtle bg-canvas p-2 font-mono text-[11px] whitespace-pre-wrap text-bright [overflow-wrap:anywhere]">
        {result.expression}
      </pre>
      {result.valid ? (
        <span className="flex items-center gap-1 text-[11px] text-accent-green">
          <CheckCircle2 className="size-3" aria-hidden /> {result.repaired ? "Valid (repaired)" : "Valid"}
        </span>
      ) : (
        <span className="flex items-start gap-1 text-[11px] text-accent-amber">
          <AlertTriangle className="mt-0.5 size-3 shrink-0" aria-hidden />
          <span className="min-w-0 [overflow-wrap:anywhere]">{result.validation_error ?? "Invalid syntax"}</span>
        </span>
      )}
      {result.expression.includes(REDACTED) && (
        <span className="text-[11px] text-accent-amber">
          {REDACTED} stands for a secret that was not sent to the model: put it back before saving.
        </span>
      )}
      {result.explanation && <p className="leading-snug text-muted">{result.explanation}</p>}
      <div className="flex gap-1.5">
        <Button size="sm" variant="primary" onClick={() => onReplace(result.expression)}>
          Replace editor
        </Button>
        <Button size="sm" variant="ghost" onClick={() => onInsert(result.expression)} title="Insert at the cursor">
          Insert
        </Button>
      </div>
    </div>
  );
}
