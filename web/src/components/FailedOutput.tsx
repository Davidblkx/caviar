import type { TraceEntry } from "../api/types.ts";

/** The raw reply in a failed attempt's output (e.g. an LLM's unparseable `text`), if any. */
export function failedOutputText(output: unknown): string | null {
  if (output && typeof output === "object" && !Array.isArray(output) && "text" in output) {
    const text = (output as { text: unknown }).text;
    return typeof text === "string" ? text : null;
  }
  return null;
}

/** Latest trace entry per node that recorded a failed/retried attempt's output. */
export function latestFailedOutputs(trace: TraceEntry[]): Record<string, TraceEntry> {
  const out: Record<string, TraceEntry> = {};
  for (const entry of trace) {
    if (entry.output !== undefined && entry.output !== null) out[entry.node_id] = entry;
  }
  return out;
}

/** Shows the `text` of a failed attempt's output prominently, in a scrollable block. */
export function FailedOutputText({ output }: { output: unknown }) {
  const text = failedOutputText(output);
  if (text === null) return null;
  return (
    <pre className="max-h-64 overflow-auto rounded border border-accent-red/40 bg-accent-red/5 p-2 font-mono text-xs leading-relaxed whitespace-pre-wrap text-primary [overflow-wrap:anywhere]">
      {text}
    </pre>
  );
}
